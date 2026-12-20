use super::*;
use axum::{
    Extension, Json,
    extract::{MatchedPath, Path, Query, State},
    http::StatusCode,
    routing::{MethodFilter, get, on},
};
use std::collections::HashMap;

type Command = fn(&mut Collections, &Identity, &str, Value) -> Result<Value>;

fn endpoint(
    method: MethodFilter,
    f: Command,
    created: bool,
) -> axum::routing::MethodRouter<Arc<Store>> {
    on(
        method,
        move |State(s): State<Arc<Store>>,
              Extension(actor): Extension<Identity>,
              Path(params): Path<HashMap<String, String>>,
              input: Option<Json<Value>>| async move {
            let id = params.get("id").cloned().unwrap_or_default();
            let body = input.map(|Json(v)| v).unwrap_or_else(|| json!({}));
            if !body.is_object() {
                return Err(ApiError::bad("Expected an object."));
            }
            let mut response =
                crate::blocking(move || s.mutate(move |d| f(d, &actor, &id, body))).await?;
            let existing = response
                .as_object_mut()
                .and_then(|o| o.remove("_existing"))
                .is_some();
            Ok((
                if created && !existing {
                    StatusCode::CREATED
                } else {
                    StatusCode::OK
                },
                Json(response),
            ))
        },
    )
}

async fn update_task(
    State(store): State<Arc<Store>>,
    Extension(actor): Extension<Identity>,
    Path(id): Path<String>,
    input: Option<Json<Value>>,
) -> Result<Json<Value>> {
    let patch = input.map(|Json(v)| v).unwrap_or_else(|| json!({}));
    let fields = patch
        .as_object()
        .ok_or(ApiError::bad("Expected an object."))?;
    let result = if fields
        .keys()
        .all(|k| matches!(k.as_str(), "title" | "summary" | "expected"))
    {
        EditQueue::submit(store, actor, id, patch).await?
    } else {
        crate::blocking(move || store.mutate(|d| edit::edit(d, &actor, &id, patch))).await?
    };
    Ok(Json(result))
}

pub fn routes() -> Router<Arc<Store>> {
    let create = |f| endpoint(MethodFilter::POST, f, true);
    let act = |f| endpoint(MethodFilter::POST, f, false);
    let patch = |f| endpoint(MethodFilter::PATCH, f, false);
    let delete = |f| endpoint(MethodFilter::DELETE, f, false);
    Router::new()
        .route("/api/tasks", create(edit::create))
        .route(
            "/api/tasks/{id}",
            axum::routing::patch(update_task).merge(delete(edit::remove)),
        )
        .route("/api/tasks/{id}/claim", act(edit::claim))
        .route("/api/tasks/{id}/release", act(edit::release))
        .route("/api/tasks/{id}/reassign", act(edit::reassign))
        .route(
            "/api/tasks/{id}/traveler",
            get(traveler::get).merge(act(traveler::record)),
        )
        .route("/api/tasks/{id}/milestones", get(milestones))
        .route("/api/milestones/{id}/tasks", get(milestones))
        .route("/api/task-targets", get(read))
        .route("/api/work-logs", create(logs::add))
        .route(
            "/api/work-logs/{id}",
            patch(logs::edit).merge(delete(logs::remove)),
        )
        .route(
            "/api/work-logs/reconstruct-coverage",
            create(logs::reconstruct),
        )
        .route("/api/artifacts", create(evidence::create))
        .route(
            "/api/artifacts/{id}",
            patch(evidence::patch).merge(delete(evidence::remove)),
        )
        .route("/api/reports", create(qa::report))
        .route("/api/qa-reports", get(read).merge(create(qa::qa_report)))
        .route("/api/qa-reports/submit", create(qa::submit))
        .route("/api/qa-requests", get(read).merge(create(qa::request)))
        .route(
            "/api/test-results",
            get(read).merge(create(qa::test_result)),
        )
        .route("/api/findings", get(read))
        .route(
            "/api/report-findings",
            get(read).merge(create(findings::create)),
        )
        .route("/api/report-findings/{id}/retest", act(findings::retest))
}

async fn milestones(
    State(s): State<Arc<Store>>,
    path: MatchedPath,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let ws = s.read()?;
    let reverse = path.as_str().starts_with("/api/milestones/");
    find(
        &ws.data,
        if reverse { "milestones" } else { "tasks" },
        &json!(id),
    )?;
    let mut items = Vec::new();
    for t in ws.data["tasks"].iter().filter(|t| reverse || t["id"] == id) {
        let mut refs = evidence::refs(t);
        for a in ws.data["artifacts"].iter().filter(|a| targets(a, t)) {
            refs.push(json!({"kind":"artifact","id":a["id"]}));
        }
        for m in ws.data["milestones"]
            .iter()
            .filter(|m| !reverse || m["id"] == id)
        {
            let explicit = refs
                .iter()
                .any(|r| r["kind"] == "milestone" && r["id"] == m["id"]);
            let mut ids = vec![];
            for target in &refs {
                for r in ws.data["milestoneRequirements"]
                    .iter()
                    .filter(|r| r["milestoneId"] == m["id"] && contains(&r["targetRefs"], target))
                {
                    if !ids.contains(&r["id"])
                        && (r["conditionType"] == "custom"
                            || crate::readiness::matches_condition(&ws.data, r, target))
                    {
                        ids.push(r["id"].clone());
                    }
                }
            }
            if explicit || !ids.is_empty() {
                let mut row = json!({"matchedRequirementIds":ids,"isExplicitScheduleRef":explicit});
                if reverse {
                    row["taskId"] = t["id"].clone()
                } else {
                    row["milestoneId"] = m["id"].clone()
                }
                items.push(row);
            }
        }
    }
    Ok(Json(if reverse {
        json!({"milestoneId":id,"items":items})
    } else {
        json!({"taskId":id,"items":items})
    }))
}
async fn read(
    State(s): State<Arc<Store>>,
    path: MatchedPath,
    Query(page): Query<Page>,
    Query(q): Query<Selection>,
) -> Result<Json<Value>> {
    let ws = s.read()?;
    let d = &ws.data;
    let mut response = match path.as_str() {
        "/api/qa-requests" => page.response(d["qaRequests"].iter().collect()),
        "/api/qa-reports" => page.response(
            d["reports"]
                .iter()
                .filter(|r| r["reportType"] == "qa")
                .collect(),
        ),
        "/api/test-results" => page.response(d["testResults"].iter().collect()),
        "/api/task-targets" => page.response(evidence::links(d).iter().collect()),
        "/api/findings" | "/api/report-findings" => {
            let scoped = path.as_str() == "/api/report-findings";
            let items: Vec<_> = ["qaFindings", "testFindings"]
                .iter()
                .flat_map(|key| d[*key].iter())
                .filter(|r| {
                    !scoped
                        || d["projects"].iter().any(|p| {
                            p["id"] == r["projectId"]
                                && q.season_id.as_deref().is_none_or(|id| p["seasonId"] == id)
                        })
                })
                .map(findings::view)
                .collect();
            page.response(items.iter().collect())
        }
        _ => return Err(ApiError::Missing),
    };
    if matches!(path.as_str(), "/api/qa-reports" | "/api/test-results") {
        for row in response["items"].as_array_mut().ok_or(ApiError::Internal)? {
            let test = path.as_str() == "/api/test-results";
            if !test && row["status"] != "reviewed" {
                continue;
            }
            let missing = if test {
                row["verificationOrder"].is_null()
            } else {
                row["reviewOrder"].is_null()
                    || row["reviewedAt"].is_null()
                    || row["reviewedById"].is_null()
            };
            if missing
                || row["targetRevisions"].is_null()
                || row["inspectedPartInstanceIds"].is_null()
            {
                row["needsReverification"] = json!(true);
            }
        }
    }
    Ok(Json(response))
}
