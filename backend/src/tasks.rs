pub(crate) use edit::insert as generated_task;
pub(crate) use evidence::validate as validate_targets;
mod api;
mod queue;
pub(crate) use queue::EditQueue;
mod dependencies;
mod edit;
mod evidence;
mod findings;
mod logs;
mod qa;
mod shared;
mod traveler;
use crate::{
    auth::Identity,
    store::{Store, rows},
};
pub use api::routes;
use axum::Router;
pub(crate) use dependencies::{protect_completion, refresh_waiting};
pub(crate) use edit::eligible;
pub(crate) use shared::current_order;
use shared::*;
use std::sync::Arc;

use crate::{
    ApiError, Page, Result,
    scope::Selection,
    store::{Collections, Workspace},
};
use serde_json::{Value, json};

fn targets(record: &Value, task: &Value) -> bool {
    record["targetRefs"].as_array().is_some_and(|refs| {
        refs.iter()
            .any(|r| r["kind"] == "task" && r["id"] == task["id"])
    })
}

fn approved(report: &Value, task: &Value, data: &Collections) -> bool {
    if report["result"] != "pass"
        || report["reviewedById"].is_null()
        || report["reviewedAt"].is_null()
        || !report["targetRevisions"].is_object()
        || !report["inspectedPartInstanceIds"].is_array()
    {
        return false;
    }
    task["partInstanceIds"].as_array().is_some_and(|parts| {
        parts.iter().all(|id| {
            contains(&report["inspectedPartInstanceIds"], id)
                && data["partInstances"]
                    .iter()
                    .find(|part| &part["id"] == id)
                    .and_then(|part| {
                        data["partDefinitions"]
                            .iter()
                            .find(|d| d["id"] == part["partDefinitionId"])
                    })
                    .is_some_and(|d| {
                        report["targetRevisions"][d["id"].as_str().unwrap()] == d["revision"]
                    })
        })
    })
}

fn completion(task: &Value, data: &Collections) -> Value {
    let logs = logs::evidence(data, &task["id"]).count();
    let mut count = 0;
    let mut latest = None;
    let mut order = task["completionScopeReviewOrder"].as_f64().unwrap_or(0.);
    for report in data["reports"]
        .iter()
        .filter(|r| r["reportType"] == "qa" && targets(r, task))
    {
        count += 1;
        if report["status"] == "reviewed"
            && let Some(next) = report["reviewOrder"].as_f64()
            && next > order
        {
            latest = Some(report);
            order = next;
        }
    }
    let mut missing = Vec::new();
    if logs == 0 {
        missing.push("required work log");
    }
    if task["requiresDocumentation"] == true && !data["artifacts"].iter().any(|a| targets(a, task))
    {
        missing.push("notebook or documentation evidence");
    }
    if !latest.is_some_and(|r| approved(r, task, data)) {
        missing.push("mentor-backed QA approval");
    }
    json!({"status":task["status"],"canFinalize":missing.is_empty(),"missing":missing,
        "workLogCount":logs,"qaReportCount":count})
}

// The task list filters by person only. Project and season apply to bootstrap.
pub fn list(ws: &Workspace, q: &Selection, page: &Page) -> Result<Value> {
    let tasks = &ws.data["tasks"];
    let mut result = if let Some(person) = q.person_id.as_deref() {
        let matches = ws.tasks.for_person(person, tasks.iter());
        page.response_by(matches.len(), |i| &tasks[matches[i]])
    } else {
        page.response_by(tasks.len(), |i| &tasks[i])
    };
    for task in result["items"].as_array_mut().ok_or(ApiError::Internal)? {
        let gate = completion(task, &ws.data);
        let label = match task["status"].as_str() {
            Some("not-started") => "Not Started",
            Some("in-progress") => "In Progress",
            Some("waiting-for-qa") => "QA",
            Some("complete") => "Complete",
            _ => "Unrecorded",
        };
        let record = task.as_object_mut().ok_or(ApiError::Internal)?;
        for key in [
            "createdAt",
            "serialNumber",
            "serial",
            "photoUrl",
            "completionScopeReviewOrder",
            "checklistItems",
        ] {
            record.remove(key);
        }
        task["rawStatus"] = task["status"].take();
        task["status"] = json!(label);
        task["gate"] = gate;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_pages_clamp_to_last_match_and_follow_reassignment() {
        let store = Store::tutorial().unwrap();
        let q = Selection {
            person_id: Some("test-owner".into()),
            ..Default::default()
        };
        let page = Page {
            page: Some(99),
            page_size: Some(15),
        };
        let read = || list(&store.read().unwrap(), &q, &page).unwrap();
        assert_eq!(read()["items"], json!([]));
        store
            .mutate(|data| {
                for task in rows(data, "tasks").iter_mut().take(16) {
                    task["ownerId"] = json!("test-owner");
                }
                Ok(Value::Null)
            })
            .unwrap();
        let result = read();
        assert_eq!(result["pagination"]["totalItems"], 16);
        assert_eq!(result["pagination"]["page"], 2);
        assert_eq!(result["items"].as_array().unwrap().len(), 1);
        assert_eq!(
            result["items"][0]["id"],
            store.read().unwrap().data["tasks"][15]["id"]
        );
    }

    #[test]
    fn completion_requires_current_review_and_real_evidence() {
        let task = json!({"id":"task","status":"waiting-for-qa","requiresDocumentation":true,
            "partInstanceIds":["part"],"completionScopeReviewOrder":5});
        let refs = json!([{"kind":"task","id":"task"}]);
        let mut data = Collections::from([
            (
                "workLogs".into(),
                vec![json!({"taskId":"task","recordType":"reconstructed"})].into(),
            ),
            ("artifacts".into(), vec![].into()),
            ("reports".into(), vec![].into()),
            (
                "partInstances".into(),
                vec![json!({"id":"part","partDefinitionId":"definition"})].into(),
            ),
            (
                "partDefinitions".into(),
                vec![json!({"id":"definition","revision":"B"})].into(),
            ),
        ]);
        let gate = completion(&task, &data);
        assert_eq!(
            gate["missing"],
            json!([
                "required work log",
                "notebook or documentation evidence",
                "mentor-backed QA approval"
            ])
        );
        assert_eq!(gate["workLogCount"], 0);
        data.insert(
            "workLogs".into(),
            vec![json!({"taskId":"task","recordType":"recorded"})].into(),
        );
        data.insert("artifacts".into(), vec![json!({"targetRefs":refs})].into());
        let mut qa = json!({"reportType":"qa","status":"reviewed","result":"pass","reviewedById":"mentor",
            "reviewedAt":"2026-01-01","targetRefs":refs,"reviewOrder":5,
            "targetRevisions":{"definition":"B"},"inspectedPartInstanceIds":["part"]});
        let mut check = |reports: Vec<Value>| {
            data.insert("reports".into(), reports.into());
            completion(&task, &data)
        };
        assert_eq!(check(vec![qa.clone()])["canFinalize"], false);
        qa["reviewOrder"] = json!(6);
        assert_eq!(check(vec![qa.clone()])["canFinalize"], true);
        let mut newer = qa.clone();
        newer["reviewOrder"] = json!(7);
        newer["targetRevisions"]["definition"] = json!("A");
        let stale = check(vec![newer, qa]);
        assert_eq!(stale["qaReportCount"], 2);
        assert_eq!(stale["canFinalize"], false);
    }
}

pub(crate) fn create(d: &mut Collections, user: &Identity, mut body: Value) -> Result<Value> {
    mentor(user)?;
    trim_fields(&mut body);
    crate::store::validate_command("task", &body)?;
    let key = &body["operationId"];
    if let Some(id) = replay(d, "task", &user.account_id, key, &body)? {
        return Ok(item(
            find(d, "tasks", &id)
                .map_err(|_| Conflict("This operation's task was deleted."))?
                .clone(),
        ));
    }
    let task = edit::insert(d, user, body.clone())?;
    receipt(d, "task", &user.account_id, key, &body, &task["id"]);
    Ok(item(task))
}
pub(crate) fn satisfied(edge: &Value, d: &Collections) -> bool {
    dependencies::satisfied(d, edge)
}

#[cfg(test)]
mod workflow_tests;
