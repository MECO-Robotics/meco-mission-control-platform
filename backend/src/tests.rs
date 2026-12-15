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
    seed["seasons"] =
        json!([{"id":"season","name":"Trial","type":"season","startDate":null,"endDate":null}]);
    std::fs::write(&file, seed.to_string()).unwrap();
    drop(Store::open(&db, Some(&file)).unwrap());
    assert_eq!(bootstrap(&open(&db)).await, seed);
}

#[tokio::test]
async fn sqlite_write_failure_does_not_publish_partial_state() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite");
    let original = bootstrap(&open(&db)).await;
    // Fail a late collection update after the audit row has been staged.
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER reject_seasons BEFORE UPDATE ON collections
         WHEN NEW.name='seasons' BEGIN SELECT RAISE(ABORT, 'simulate storage failure'); END;",
        )
        .unwrap();
    let api = open(&db);
    assert_eq!(bootstrap(&api).await, original);
    let failed = call(
        &api,
        "POST",
        SEASONS,
        MENTOR,
        json!({"name":"Not committed"}),
    )
    .await;
    assert_eq!(failed.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(bootstrap(&api).await, original);
    drop(api);
    assert_eq!(bootstrap(&open(&db)).await, original);
}
