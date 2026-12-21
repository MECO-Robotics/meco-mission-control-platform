use super::{Keys, Store, app};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
use tempfile::tempdir;
use tower::ServiceExt;

const MENTOR: &str = "test-mentor-00000000000000000000000000000000";
const READER: &str = "test-reader-00000000000000000000000000000000";
const BOOT: &str = "/api/bootstrap";
const SEASONS: &str = "/api/seasons";

fn open(path: &Path) -> Router {
    let store = Store::open(path, None).unwrap();
    app(
        Arc::new(store),
        Keys {
            mentor: MENTOR.into(),
            reader: Some(READER.into()),
        },
    )
}

async fn call(api: &Router, method: &str, path: &str, token: &str, body: Value) -> Response {
    let mut req = Request::builder().method(method).uri(path);
    if !token.is_empty() {
        req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let req = if body.is_null() {
        req.body(Body::empty())
    } else {
        req.header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
    };
    api.clone().oneshot(req.unwrap()).await.unwrap()
}

async fn bootstrap(api: &Router) -> Value {
    let response = call(api, "GET", BOOT, READER, Value::Null).await;
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn authorization_precedes_cache_hits_and_commands() {
    let dir = tempdir().unwrap();
    let api = open(&dir.path().join("workspace.db"));
    let empty = bootstrap(&api).await;
    for token in ["", "test-mentor-00000000000000000000000000000001"] {
        assert_eq!(
            call(&api, "GET", BOOT, token, Value::Null).await.status(),
            StatusCode::UNAUTHORIZED
        );
    }
    let denied = call(&api, "POST", SEASONS, READER, json!({"name":"Denied"})).await;
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    assert_eq!(bootstrap(&api).await, empty);
}

#[tokio::test]
async fn season_creation_invalidates_bootstrap_and_survives_restart() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("workspace.db");
    let api = open(&db);
    assert_eq!(bootstrap(&api).await["seasons"], json!([]));
    assert!(
        call(&api, "POST", SEASONS, MENTOR, json!({"name":"Regional"}))
            .await
            .status()
            .is_success()
    );
    let updated = bootstrap(&api).await;
    assert_eq!(updated["seasons"][0]["name"], "Regional");
    assert_eq!(updated["projects"].as_array().unwrap().len(), 6);
    assert_eq!(
        updated["actions"][0]["entityId"],
        updated["seasons"][0]["id"]
    );
    let contract: Value = serde_json::from_str(include_str!(
        "../../contracts/platform/bootstrap/v1/contract.json"
    ))
    .unwrap();
    assert!(
        jsonschema::validator_for(&contract)
            .unwrap()
            .is_valid(&updated)
    );
    drop(api);
    assert_eq!(bootstrap(&open(&db)).await, updated);
}

#[tokio::test]
async fn invalid_season_rolls_back_derived_projects_and_audit_entry() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("workspace.db");
    let api = open(&db);
    let original = bootstrap(&api).await;
    let rejected = call(
        &api,
        "POST",
        SEASONS,
        MENTOR,
        json!({"name":"Invalid","type":"unknown"}),
    )
    .await;
    assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
    assert_eq!(bootstrap(&api).await, original);
    drop(api);
    assert_eq!(bootstrap(&open(&db)).await, original);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_project_patches_preserve_both_changes() {
    let dir = tempdir().unwrap();
    let api = open(&dir.path().join("workspace.db"));
    assert!(
        call(&api, "POST", SEASONS, MENTOR, json!({"name":"Regional"}))
            .await
            .status()
            .is_success()
    );
    let before = bootstrap(&api).await;
    let id = before["projects"][0]["id"].as_str().unwrap();
    let path = format!("/api/projects/{id}");
    let (status, description) = tokio::join!(
        call(&api, "PATCH", &path, MENTOR, json!({"status":"paused"})),
        call(
            &api,
            "PATCH",
            &path,
            MENTOR,
            json!({"description":"Pit plan"})
        )
    );
    assert!(status.status().is_success() && description.status().is_success());
    let after = bootstrap(&api).await;
    let project = after["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id)
        .unwrap();
    assert_eq!(project["status"], "paused");
    assert_eq!(project["description"], "Pit plan");
    assert_eq!(after["actions"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn invalid_seed_cannot_partially_initialize_the_database() {
    let dir = tempdir().unwrap();
    let source = open(&dir.path().join("source.db"));
    let mut seed = bootstrap(&source).await;
    seed["workstreams"] = json!([{"id":"missing-required-fields"}]);
    let file = dir.path().join("seed.json");
    std::fs::write(&file, seed.to_string()).unwrap();
    let db = dir.path().join("workspace.db");
    assert!(Store::open(&db, Some(&file)).is_err());

    seed["workstreams"] = json!([]);
    seed["tasks"] = json!([null]);
    std::fs::write(&file, seed.to_string()).unwrap();
    assert!(Store::open(&db, Some(&file)).is_err());
    seed["tasks"] = json!([]);
    seed["seasons"] =
        json!([{"id":"season","name":"Trial","type":"season","startDate":null,"endDate":null}]);
    std::fs::write(&file, seed.to_string()).unwrap();
    drop(Store::open(&db, Some(&file)).unwrap());
    assert_eq!(bootstrap(&open(&db)).await, seed);
}

#[test]
fn failed_validation_rolls_back_staged_audit_entries() {
    use crate::store::{audit, rows};
    let dir = tempdir().unwrap();
    let db = dir.path().join("workspace.redb");
    let store = Store::open(&db, None).unwrap();
    let original = store.read().unwrap();
    let error = store.mutate(|data| {
        audit(
            data,
            &crate::auth::Identity::test("mentor", None),
            "create",
            "season",
            &json!({"id":"new"}),
        );
        rows(data, "seasons").push(json!({"id":"invalid"}));
        Ok(Value::Null)
    });
    assert!(error.is_err());
    assert!(Arc::ptr_eq(&original, &store.read().unwrap()));
    drop(store);
    let reopened = Store::open(&db, None).unwrap();
    assert_eq!(reopened.read().unwrap().data, original.data);
}

async fn request_json(api: &Router, method: &str, path: &str, token: &str, data: Value) -> Value {
    let res = call(api, method, path, token, data).await;
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 2 * 1024 * 1024).await.unwrap();
    assert!(
        status.is_success(),
        "{method} {path} {status} {}",
        String::from_utf8_lossy(&bytes)
    );
    serde_json::from_slice(&bytes).unwrap()
}
#[tokio::test]
async fn tutorial_sessions_and_public_demo_never_share_writes() {
    let dir = tempdir().unwrap();
    let api = open(&dir.path().join("tutorial.db"));
    let public = "/api/bootstrap?seasonId=default-season";
    let demo = request_json(&api, "GET", public, "", Value::Null).await;
    assert!(
        demo["members"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m.get("email").is_none())
    );
    let instances = demo["partInstances"].as_array().unwrap();
    let definitions = demo["partDefinitions"].as_array().unwrap();
    let cad: std::collections::HashMap<_, _> = instances
        .iter()
        .filter(|p| p["cadSource"] == "step")
        .map(|p| (p["id"].as_str().unwrap(), p))
        .collect();
    assert_eq!(cad.len(), 655);
    for (id, part) in &cad {
        assert!(id.starts_with("step-occurrence-"));
        assert!(
            definitions
                .iter()
                .any(|def| def["id"] == part["partDefinitionId"] && def["cadSource"] == "step")
        );
        assert!(
            demo["mechanisms"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["id"] == part["location"]["mechanismId"]
                    && m["subsystemId"] == part["location"]["subsystemId"])
        );
    }
    for task in demo["tasks"].as_array().unwrap() {
        for id in task["partInstanceIds"].as_array().unwrap() {
            let part = instances.iter().find(|p| p["id"] == *id).unwrap();
            assert!(
                task["mechanismIds"]
                    .as_array()
                    .unwrap()
                    .contains(&part["intendedMechanismId"])
            );
            assert!(
                task["subsystemIds"]
                    .as_array()
                    .unwrap()
                    .contains(&part["intendedSubsystemId"])
            );
        }
    }
    let start = request_json(
        &api,
        "POST",
        "/api/tutorial/session/start",
        MENTOR,
        Value::Null,
    )
    .await;
    assert_eq!(start["tutorial"]["missingProjectNames"], json!([]));
    request_json(
        &api,
        "POST",
        SEASONS,
        MENTOR,
        json!({"name":"Private tutorial"}),
    )
    .await;
    assert_eq!(
        request_json(&api, "GET", BOOT, MENTOR, Value::Null).await["seasons"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(bootstrap(&api).await["seasons"], json!([]));
    assert_eq!(
        request_json(&api, "GET", public, "", Value::Null).await,
        demo
    );
    request_json(
        &api,
        "POST",
        "/api/tutorial/session/reset",
        MENTOR,
        json!({"mode":"session"}),
    )
    .await;
    assert_eq!(
        request_json(&api, "GET", BOOT, MENTOR, Value::Null).await,
        bootstrap(&api).await
    );
}
#[tokio::test]
async fn clean_workspace_supports_engineering_calendar_and_risks() {
    let dir = tempdir().unwrap();
    let api = open(&dir.path().join("planning.db"));
    request_json(&api, "POST", SEASONS, MENTOR, json!({"name":"Winter"})).await;
    let data = bootstrap(&api).await;
    let robot = &data["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["projectType"] == "robot")
        .unwrap()["id"];
    let member = request_json(
        &api,
        "POST",
        "/api/members",
        MENTOR,
        json!({"name":"Test Engineer","role":"student"}),
    )
    .await;
    let sub=request_json(&api,"POST","/api/subsystems",MENTOR,json!({"projectId":robot,"name":"Intake","description":"Intake frame","responsibleEngineerId":member["item"]["id"]})).await;
    request_json(
        &api,
        "POST",
        "/api/mechanisms",
        MENTOR,
        json!({"subsystemId":sub["item"]["id"],"name":"Pivot","description":"Arm pivot"}),
    )
    .await;
    let data = bootstrap(&api).await;
    assert_eq!(data["tasks"][0]["title"], "Wire Pivot");
    request_json(&api,"POST","/api/risks",MENTOR,json!({"projectId":robot,"title":"Motor","detail":"Supply issue","severity":"high","category":"supply","source":{"kind":"manual"},"relatedTargets":[{"kind":"project","id":robot}]})).await;
    request_json(
        &api,
        "POST",
        "/api/milestones",
        MENTOR,
        json!({"projectIds":[robot],"type":"demo","title":"Scrimmage","startAt":null,"endAt":null}),
    )
    .await;
    request_json(
        &api,
        "POST",
        "/api/meetings",
        MENTOR,
        json!({"title":"Practice","startAt":null}),
    )
    .await;
    let data = bootstrap(&api).await;
    assert_eq!(data["milestones"][0]["readinessStatus"], "blocked");
    assert_eq!(
        data["milestoneRequirements"][0]["targetRefs"][0]["id"],
        *robot
    );
    assert!(data.get("taskOperations").is_none());
}

#[tokio::test]
async fn bootstrap_contract_and_registered_methods() {
    let dir = tempdir().unwrap();
    let api = open(&dir.path().join("inventory.db"));
    let mut missing = Vec::new();
    for route in include_str!("../../contracts/platform/routes.txt").lines() {
        let (method, template) = route.split_once(' ').unwrap();
        let path = template
            .split('/')
            .map(|v| if v.starts_with(':') { "probe" } else { v })
            .collect::<Vec<_>>()
            .join("/");
        let response = call(&api, "TRACE", &path, MENTOR, Value::Null).await;
        let methods = response
            .headers()
            .get(header::ALLOW)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        if !methods.split(',').any(|v| v.trim() == method) {
            missing.push((route, response.status(), methods.to_owned()))
        }
    }
    assert!(missing.is_empty(), "Missing methods {missing:?}");
    let contract: Value = serde_json::from_str(include_str!(
        "../../contracts/platform/bootstrap/v1/contract.json"
    ))
    .unwrap();
    let validator = jsonschema::options()
        .should_validate_formats(true)
        .build(&contract)
        .unwrap();
    let fresh = request_json(&api, "GET", BOOT, MENTOR, Value::Null).await;
    assert!(validator.is_valid(&fresh));
    assert!(
        fresh["vendors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["isArchived"] == false)
    );
    let demo = request_json(
        &api,
        "GET",
        "/api/bootstrap?seasonId=default-season",
        "",
        Value::Null,
    )
    .await;
    assert!(validator.is_valid(&demo));
    for schema in contract["x_commands"].as_object().unwrap().values() {
        jsonschema::validator_for(schema).unwrap();
    }
}

#[tokio::test]
async fn roster_authority_and_csv_export_are_checked_on_the_server() {
    use crate::{auth::Identity, store::rows};
    use axum::Extension;
    let store = Arc::new(Store::tutorial().unwrap());
    let user = |role: &str| Identity::test(role, Some("demo-member-5"));
    let app = |role: &str| {
        crate::tutorial::routes(
            Router::new()
                .merge(crate::planning::routes())
                .merge(crate::insights::routes()),
            store.clone(),
        )
        .layer(Extension(user(role)))
    };
    for role in ["external", "unknown"] {
        assert_eq!(
            call(&app(role), "GET", "/api/dashboard", "", Value::Null)
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
    }
    let audit = "/api/audit/export?format=csv&seasonId=default-season";
    assert_eq!(
        call(&app("mentor"), "GET", audit, "", Value::Null)
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let path = "/api/members/demo-member-5";
    assert_eq!(
        call(&app("lead"), "PATCH", path, "", json!({"role":"admin"}))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app("student"), "POST", "/api/mechanisms", "", json!({}))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    store
        .mutate(|d| {
            let row = rows(d, "members")
                .iter_mut()
                .find(|m| m["id"] == "demo-member-5")
                .unwrap();
            row["role"] = json!("admin");
            Ok(Value::Null)
        })
        .unwrap();
    let api = app("admin");
    assert_eq!(
        call(&api, "DELETE", path, "", Value::Null).await.status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(&api, "PATCH", path, "", json!({"role":"mentor"}))
            .await
            .status(),
        StatusCode::CONFLICT
    );
    request_json(
        &api,
        "POST",
        "/api/members",
        "",
        json!({"role":"student","name":"=Formula, Test"}),
    )
    .await;
    let res = call(&api, "GET", audit, "", Value::Null).await;
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = to_bytes(res.into_body(), 65536).await.unwrap();
    let csv = std::str::from_utf8(&bytes).unwrap();
    assert!(csv.contains("\"'=Formula, Test\""));
    assert!(csv.contains("demo-member-5"));
}
#[tokio::test]
async fn packing_checks_revisions_counts_and_retries() {
    use crate::auth::Identity;
    let api = crate::planning::routes()
        .with_state(Arc::new(Store::tutorial().unwrap()))
        .layer(axum::Extension(Identity::test(
            "student",
            Some("demo-member-1"),
        )));
    let path = "/api/milestones/orlando-drive-review/packing";
    let mut body = json!({"revision":0,"lines":[{"id":"a","container":"Bin","item":"Cap","planned":3,"packed":2,"returned":1,"consumed":1}]});
    for _ in 0..2 {
        let v = request_json(&api, "PUT", path, "", body.clone()).await;
        assert_eq!(v["item"]["revision"], 1)
    }
    body["lines"][0]["item"] = json!("New");
    for rev in [0, 1] {
        body["revision"] = json!(rev);
        assert_eq!(
            call(&api, "PUT", path, "", body.clone()).await.status(),
            StatusCode::CONFLICT
        )
    }
    body["lines"][0]["returned"] = json!(2);
    assert_eq!(
        call(&api, "PUT", path, "", body).await.status(),
        StatusCode::BAD_REQUEST
    );
    let v = request_json(&api, "GET", path, "", Value::Null).await;
    assert_eq!(v["item"]["lines"][0]["item"], "Cap");
}
#[tokio::test]
async fn shop_prevents_double_booking_and_rechecks_pairing_before_use() {
    use crate::{auth::Identity, store::rows};
    let store = Arc::new(Store::tutorial().unwrap());
    let key = "manufacture-sensor-bracket";
    store.mutate(|d|{
 let t=rows(d,"tasks").iter_mut().find(|v|v["id"]==key).unwrap();
 t["ownerId"]=json!("demo-member-1");
 t["assigneeIds"]=json!(["demo-member-1"]);
 t["mentorId"]=json!("demo-member-5");
 t["manufacturingDetails"]["fulfillmentSource"]=json!("in-house");
 let tool=&mut rows(d,"materials")[0];
 tool["category"]=json!("tool");
 let machine=tool["id"].clone();
 for (id,member,level) in [("q1","demo-member-1","supervised"),("q2","demo-member-5","independent")]{
 rows(d,"machineQualifications").push(json!({"id":id,"memberId":member,"machineId":machine,"level":level}));
 }
 rows(d,"machinePairings").push(json!({"id":"p","taskId":key,"machineId":machine,"operatorId":"demo-member-1","supervisorId":"demo-member-5","operatorSignoff":"q1","supervisorSignoff":"q2"}));
 Ok(Value::Null)
 }).unwrap();
    let api = crate::planning::routes()
        .with_state(store.clone())
        .layer(axum::Extension(Identity::test(
            "student",
            Some("demo-member-1"),
        )));
    let path = &format!("/api/tasks/{key}/shop-appointments");
    let mut body = json!({"kind":"book","pairingId":"p","operationId":"slot","start":"2099-09-11T08:00:00Z","end":"2099-09-11T09:00:00Z"});
    for _ in 0..2 {
        request_json(&api, "POST", path, "", body.clone()).await;
    }
    body["operationId"] = json!("duplicate");
    assert_eq!(
        call(&api, "POST", path, "", body).await.status(),
        StatusCode::CONFLICT
    );
    store
        .mutate(|d| {
            rows(d, "machineQualifications")[0]["level"] = json!("revoked");
            Ok(Value::Null)
        })
        .unwrap();
    let sheet = request_json(&api, "GET", path, "", Value::Null).await;
    assert_eq!(sheet["canBook"], false);
    assert!(sheet["slots"][0]["issue"].is_string());
    request_json(
        &api,
        "POST",
        path,
        "",
        json!({"kind":"withdraw","operationId":"w","appointmentId":"slot","reason":"Recheck"}),
    )
    .await;
}

#[test]
fn seeded_readiness_and_task_flags_are_derived_before_first_read_and_persisted() {
    fn snapshot(store: Store) -> Value {
        serde_json::from_slice(&store.read().unwrap().bootstrap(Default::default()).unwrap())
            .unwrap()
    }
    let dir = tempdir().unwrap();
    let db = dir.path().join("workspace.redb");
    let file = dir.path().join("seed.json");
    let expected = snapshot(Store::tutorial().unwrap());
    let mut invalid = expected.clone();
    invalid["tasks"] = json!([42]);
    std::fs::write(&file, invalid.to_string()).unwrap();
    assert!(Store::open(&db, Some(&file)).is_err());
    let mut seed = expected.clone();
    for part in seed["partInstances"].as_array_mut().unwrap() {
        assert!(
            part.as_object_mut()
                .unwrap()
                .remove("readinessStatus")
                .is_some()
        );
    }
    let task = &mut seed["tasks"][0];
    task["isWaitingOnDependency"] = json!(!task["isWaitingOnDependency"].as_bool().unwrap());
    std::fs::write(&file, seed.to_string()).unwrap();
    for source in [Some(file.as_path()), None] {
        let actual = snapshot(Store::open(&db, source).unwrap());
        for key in ["partInstances", "tasks"] {
            assert_eq!(actual[key], expected[key]);
        }
    }
}

#[test]
fn task_edits_are_atomic_across_rows() {
    use crate::store::rows;
    let dir = tempdir().unwrap();
    let db = dir.path().join("workspace.redb");
    let file = dir.path().join("seed.json");
    let seed = Store::tutorial()
        .unwrap()
        .read()
        .unwrap()
        .bootstrap(Default::default())
        .unwrap();
    std::fs::write(&file, &seed).unwrap();
    drop(Store::open(&db, Some(&file)).unwrap());

    let store = Store::open(&db, None).unwrap();
    store
        .mutate(|data| {
            rows(data, "tasks")[0]["title"] = json!("Longer title on just one task");
            Ok(Value::Null)
        })
        .unwrap();
    let committed = store.read().unwrap();
    assert!(
        store
            .mutate(|data| {
                let tasks = rows(data, "tasks");
                tasks[0]["title"] = json!("Must roll back");
                tasks[1]["title"] = json!(123);
                Ok(Value::Null)
            })
            .is_err()
    );
    assert_eq!(committed.data["tasks"], store.read().unwrap().data["tasks"]);
    drop(store);
    let reopened = Store::open(&db, None).unwrap();
    assert_eq!(
        committed.data["tasks"],
        reopened.read().unwrap().data["tasks"]
    );
}

#[test]
fn task_storage_preserves_order_and_rejects_invalid_edits() {
    use crate::store::rows;
    let dir = tempdir().unwrap();
    let db = dir.path().join("workspace.redb");
    let seed = Store::tutorial()
        .unwrap()
        .read()
        .unwrap()
        .bootstrap(Default::default())
        .unwrap();
    let original: Value = serde_json::from_slice(&seed).unwrap();
    let file = dir.path().join("seed.json");
    std::fs::write(&file, &seed).unwrap();
    let store = Store::open(&db, Some(&file)).unwrap();
    let tasks = &store.read().unwrap().data["tasks"];
    assert_eq!(json!(tasks), original["tasks"]);
    for (key, bad) in [("id", tasks[1]["id"].clone()), ("title", json!(123))] {
        assert!(
            store
                .mutate(|data| {
                    rows(data, "tasks")[0][key] = bad;
                    Ok(Value::Null)
                })
                .is_err()
        );
    }
    store
        .mutate(|data| {
            let items = rows(data, "tasks");
            items.swap(0, 1);
            items.pop();
            Ok(Value::Null)
        })
        .unwrap();
    let updated = store.read().unwrap();
    assert_eq!(updated.data["tasks"][0]["id"], tasks[1]["id"]);
    assert_eq!(updated.data["tasks"].len(), tasks.len() - 1);
    drop(store);
    assert_eq!(
        Store::open(&db, None).unwrap().read().unwrap().data["tasks"],
        updated.data["tasks"]
    );
}

#[test]
fn task_rows_keep_order_through_delete_edit_append_and_restart() {
    use crate::store::rows;
    let dir = tempdir().unwrap();
    let db = dir.path().join("workspace.redb");
    let seed = dir.path().join("seed.json");
    std::fs::write(
        &seed,
        Store::tutorial()
            .unwrap()
            .read()
            .unwrap()
            .bootstrap(Default::default())
            .unwrap(),
    )
    .unwrap();
    let s = Store::open(&db, Some(&seed)).unwrap();
    let removed = s.mutate(|d| Ok(rows(d, "tasks").remove(0))).unwrap();
    s.mutate(|d| {
        rows(d, "tasks")[0]["title"] = json!("Updated after removal");
        Ok(Value::Null)
    })
    .unwrap();
    s.mutate(|d| {
        rows(d, "tasks").push(removed);
        Ok(Value::Null)
    })
    .unwrap();
    let expected = s.read().unwrap();
    drop(s);
    assert_eq!(
        expected.data,
        Store::open(&db, None).unwrap().read().unwrap().data
    );
}

#[test]
fn repeated_audit_ids_rollback_both_rows_and_index() {
    use crate::store::{audit, rows};
    let dir = tempdir().unwrap();
    let db = dir.path().join("workspace.redb");
    let store = Store::open(&db, None).unwrap();
    let mut action = Value::Null;
    assert!(
        store
            .mutate(|d| {
                audit(
                    d,
                    &crate::auth::Identity::test("mentor", None),
                    "create",
                    "season",
                    &json!({"id":"new"}),
                );
                action = d["actions"][0].clone();
                rows(d, "actions").insert(0, action.clone());
                Ok(Value::Null)
            })
            .is_err()
    );
    store
        .mutate(|d| {
            rows(d, "actions").insert(0, action.clone());
            Ok(Value::Null)
        })
        .unwrap();
    drop(store);
    let reopened = Store::open(&db, None).unwrap();
    assert_eq!(reopened.read().unwrap().data["actions"][0], action);
}
