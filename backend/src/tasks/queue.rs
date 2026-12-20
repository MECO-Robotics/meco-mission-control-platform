use super::*;
use std::sync::OnceLock;
use tokio::sync::{mpsc, oneshot};

// Only independent text patches can share a readiness pass. Keep the queue
// local to one workspace, including for disposable tutorial workspaces.
#[derive(Default)]
pub(crate) struct EditQueue(OnceLock<mpsc::Sender<Edit>>);

struct Edit {
    store: Arc<Store>,
    actor: Identity,
    id: String,
    patch: Value,
    reply: oneshot::Sender<Result<Value>>,
}

impl EditQueue {
    pub(super) async fn submit(
        store: Arc<Store>,
        actor: Identity,
        id: String,
        patch: Value,
    ) -> Result<Value> {
        let queue = store.edits.0.get_or_init(|| {
            let (sender, mut receiver) = mpsc::channel(128);
            tokio::spawn(async move {
                loop {
                    let mut edits = Vec::new();
                    if receiver.recv_many(&mut edits, 16).await == 0 {
                        break;
                    }
                    // Let requests from the same burst share a durable commit.
                    // A full queue drains immediately.
                    if edits.len() < 16 {
                        tokio::time::sleep(std::time::Duration::from_millis(8)).await;
                        while edits.len() < 16
                            && let Ok(edit) = receiver.try_recv()
                        {
                            edits.push(edit);
                        }
                    }
                    if tokio::task::spawn_blocking(move || commit(edits))
                        .await
                        .is_err()
                    {
                        eprintln!("Task edit worker failed");
                    }
                }
            });
            sender
        });
        let (reply, result) = oneshot::channel();
        queue
            .send(Edit {
                store: store.clone(),
                actor,
                id,
                patch,
                reply,
            })
            .await
            .map_err(|_| ApiError::Internal)?;
        result.await.map_err(|_| ApiError::Internal)?
    }
}

fn commit(edits: Vec<Edit>) {
    let mut responses = Vec::with_capacity(edits.len());
    let result = edits[0].store.mutate(|data| {
        for e in &edits {
            responses.push(edit::edit(data, &e.actor, &e.id, e.patch.clone())?);
        }
        Ok(Value::Null)
    });
    match result {
        Ok(_) => {
            for (e, response) in edits.into_iter().zip(responses) {
                let _ = e.reply.send(Ok(response));
            }
        }
        // A rejected command discards the draft. Replay in order so an
        // unauthorized or stale edit cannot reject unrelated requests.
        Err(err) if edits.len() == 1 => {
            let _ = edits.into_iter().next().unwrap().reply.send(Err(err));
        }
        Err(ApiError::Internal) => {
            for e in edits {
                let _ = e.reply.send(Err(ApiError::Internal));
            }
        }
        Err(_) => {
            for e in edits {
                let result = e.store.mutate(|d| edit::edit(d, &e.actor, &e.id, e.patch));
                let _ = e.reply.send(result);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_edits_isolate_rejections_and_keep_audit_order() {
        let store = Arc::new(Store::tutorial().unwrap());
        let task = "swerve-sensor-bundle";
        let make = |role: &str, patch| {
            let (reply, result) = oneshot::channel();
            (
                Edit {
                    store: store.clone(),
                    actor: Identity::test(role, Some("demo-member-5")),
                    id: task.into(),
                    patch,
                    reply,
                },
                result,
            )
        };
        let initial = store.read().unwrap().data["actions"].len();
        let (a, ra) = make("mentor", json!({"title":"First"}));
        let (b, rb) = make("student", json!({"title":"Unauthorized"}));
        let (c, rc) = make(
            "mentor",
            json!({"title":"Stale","expected":{"title":"Outdated"}}),
        );
        let (d, rd) = make(
            "mentor",
            json!({"title":"Last","expected":{"title":"First"}}),
        );
        commit(vec![a, b, c, d]);
        assert!(ra.blocking_recv().unwrap().is_ok());
        assert!(matches!(
            rb.blocking_recv().unwrap(),
            Err(ApiError::Forbidden(_))
        ));
        assert!(matches!(
            rc.blocking_recv().unwrap(),
            Err(ApiError::Conflict(_))
        ));
        assert!(rd.blocking_recv().unwrap().is_ok());
        let state = store.read().unwrap();
        let audit = &state.data["actions"];
        assert_eq!(audit.len(), initial + 2);
        assert_eq!(audit[0]["beforeJson"]["title"], "First");
        assert_eq!(audit[0]["afterJson"]["title"], "Last");
    }
}
