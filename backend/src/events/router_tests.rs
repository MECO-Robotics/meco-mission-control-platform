use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use tower::ServiceExt;

const BOARD: &str = "/api/milestones/tallahassee-competition/scouting/selection";
const BRIEFS: &str = "/api/milestones/tallahassee-competition/scouting/match-briefs";
const CONFIG: &str = "/api/robot-configurations/drive";
const FAULTS: &str = "/api/robot-faults/drive";

fn as_member(store: &Arc<Store>, role: &str, id: Option<&str>) -> Router {
    routes()
        .with_state(store.clone())
        .layer(Extension(Identity::test(role, id)))
}
fn student(store: &Arc<Store>) -> Router {
    as_member(store, "student", Some("demo-member-1"))
}
fn manager(store: &Arc<Store>) -> Router {
    as_member(store, "mentor", Some("demo-member-5"))
}
async fn call(api: &Router, path: &str, command: Value, status: u16) -> Value {
    let req = Request::builder().uri(path);
    let req = if command.is_null() {
        req.body(Body::empty())
    } else {
        req.method("POST")
            .header("content-type", "application/json")
            .body(Body::from(command.to_string()))
    };
    let response = api.clone().oneshot(req.unwrap()).await.unwrap();
    let code = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    assert_eq!(
        code.as_u16(),
        status,
        "{path} {command} returned {}",
        String::from_utf8_lossy(&bytes)
    );
    serde_json::from_slice(&bytes).unwrap()
}
#[tokio::test]
async fn selection_requires_both_roster_and_session_authority_and_a_named_alliance() {
    let store = Arc::new(Store::tutorial().unwrap());
    let rank = json!({"operationId":"rank","previousId":null,"kind":"rank","team":12,"role":"Support","position":1,"reason":"Reliable"});
    for api in [
        student(&store),
        as_member(&store, "mentor", None),
        as_member(&store, "admin", Some("demo-member-1")),
        as_member(&store, "student", Some("demo-member-5")),
        as_member(&store, "reader", Some("demo-member-5")),
    ] {
        assert_eq!(
            call(&api, BOARD, Value::Null, 200).await["canManage"],
            false
        );
        call(&api, BOARD, rank.clone(), 403).await;
    }
    let lead = as_member(&store, "lead", Some("demo-member-5"));
    let first = call(&lead, BOARD, rank.clone(), 200).await;
    assert_eq!(first["roles"][0]["ranked"][0]["team"], 12);
    assert_eq!(first, call(&lead, BOARD, rank, 200).await);
    let mut invite = json!({"operationId":"invite","previousId":"rank","kind":"invitation","team":12,"outcome":"joinedOther","alliance":"  ","reason":"Selected"});
    call(&lead, BOARD, invite.clone(), 409).await;
    invite["alliance"] = json!("Fifth");
    let view = call(&manager(&store), BOARD, invite, 200).await;
    assert_eq!(view["invitations"][0]["alliance"], "Fifth");
    let mut undo = json!({"operationId":"undo","previousId":"rank","kind":"undo","targetId":"invite","reason":"Correction"});
    call(&lead, BOARD, undo.clone(), 409).await;
    undo["previousId"] = json!("invite");
    let board = call(
        &as_member(&store, "admin", Some("demo-member-5")),
        BOARD,
        undo,
        200,
    )
    .await;
    assert_eq!(board["invitations"], json!([]));
    assert_eq!(arr(&board["history"]).len(), 3);
}

#[tokio::test]
async fn match_brief_requires_three_confirmations_and_keeps_an_issued_snapshot() {
    let store = Arc::new(Store::tutorial().unwrap());
    let lead = manager(&store);
    let member = student(&store);
    let start = json!({"kind":"start","operationId":"plan","match":"Q1","alliance":"Blue","teams":[1,2,3],"positions":["left","middle","right"]});
    call(&member, BRIEFS, start.clone(), 403).await;
    call(&lead, BRIEFS, start, 200).await;
    let mut last = json!("plan");
    for team in 1..=3 {
        let op = format!("proposal-{team}");
        call(&member,BRIEFS,json!({"kind":"propose","operationId":op,"briefId":"plan","previousId":last,"team":team,"start":team-1,"opening":"turn","role":"support","contingency":"wait"}),200).await;
        last = json!(op);
    }
    let mut issue = json!({"kind":"issue","operationId":"issued","briefId":"plan","previousId":last,"queueNote":"Ready"});
    call(&lead, BRIEFS, issue.clone(), 409).await;
    for team in 1..=3 {
        let op = format!("confirmed-{team}");
        call(&member,BRIEFS,json!({"kind":"confirm","operationId":op,"briefId":"plan","previousId":last,"team":team,"contact":"Team lead","method":"In person"}),200).await;
        last = json!(op);
    }
    issue["previousId"] = last;
    call(&member, BRIEFS, issue.clone(), 403).await;
    call(&lead, BRIEFS, issue, 200).await;
    call(&lead,BRIEFS,json!({"kind":"replace","operationId":"swap","briefId":"plan","previousId":"issued","team":2,"replacement":4,"reason":"Lineup change"}),200).await;
    let view = call(&member, BRIEFS, Value::Null, 200).await;
    let brief = &view["briefs"][0];
    assert_eq!(brief["teams"], json!([1, 4, 3]));
    assert_eq!(brief["confirmations"], json!([]));
    assert_eq!(brief["issued"][0]["teams"], json!([1, 2, 3]));
    assert_eq!(arr(&brief["issued"][0]["confirmations"]).len(), 3);
}

#[tokio::test]
async fn configuration_rejects_stale_subsystem_wide_evidence_and_replay_by_another_member() {
    let store = Arc::new(Store::tutorial().unwrap());
    store.mutate(|d|{
 rows(d,"testResults").push(json!({"id":"drive-test","projectId":"project-robot-2026","title":"Drive test","status":"pass","targetRefs":[{"kind":"subsystem","id":"drive"}],"targetRevisions":{"pd-swerve-encoder-bracket":"B"}}));
 Ok(Value::Null)
 }).unwrap();
    let member = student(&store);
    let sheet = call(&member, CONFIG, Value::Null, 200).await;
    assert!(
        arr(&sheet["installed"])
            .windows(2)
            .all(|pair| strval(&pair[0]["instanceId"]) < strval(&pair[1]["instanceId"]))
    );
    let proof = arr(&sheet["results"])
        .iter()
        .find(|r| r["id"] == "drive-test")
        .unwrap();
    let mut cmd = json!({"operationId":"drive-config","robot":"practice","basis":sheet["basis"],"sourceId":null,"label":"Week zero","changes":[],"additions":[],"evidence":[{"id":"drive-test","basis":proof["basis"]}]});
    let absent = as_member(&store, "mentor", None);
    assert_eq!(
        call(&absent, CONFIG, Value::Null, 200).await["canCapture"],
        false
    );
    call(&absent, CONFIG, cmd.clone(), 403).await;
    let first = call(&member, CONFIG, cmd.clone(), 200).await;
    assert_eq!(call(&member, CONFIG, cmd.clone(), 200).await, first);
    call(&manager(&store), CONFIG, cmd.clone(), 409).await;
    cmd["operationId"] = json!("changed-configuration");
    cmd["sourceId"] = first["item"]["id"].clone();
    cmd["changes"] = json!([{"instanceId":"pi-swerve-encoder-bracket-front-left","revision":"C","installed":true}]);
    call(&member, CONFIG, cmd.clone(), 409).await;
    cmd["evidence"] = json!([]);
    cmd["basis"] = json!("stale");
    call(&member, CONFIG, cmd, 409).await;
    assert_eq!(
        arr(&call(&member, CONFIG, Value::Null, 200).await["history"]).len(),
        1
    );
}

#[tokio::test]
async fn fault_reopens_only_after_recurrence() {
    let store = Arc::new(Store::tutorial().unwrap());
    let member = student(&store);
    let evidence = json!({"session":"Q1","reference":"test","timeReference":"start"});
    let start = json!({"kind":"observe","operationId":"case-one","componentId":"pi-swerve-encoder-bracket-front-left","symptom":"Missing reading","evidence":evidence});
    let reader = as_member(&store, "reader", Some("demo-member-1"));
    assert_eq!(
        call(&reader, FAULTS, Value::Null, 200).await["canWrite"],
        false
    );
    call(&reader, FAULTS, start.clone(), 403).await;
    let first = call(&member, FAULTS, start.clone(), 200).await;
    assert_eq!(first["item"]["state"], "observed");
    assert_eq!(call(&member, FAULTS, start.clone(), 200).await, first);
    call(&manager(&store), FAULTS, start, 409).await;
    let mut close = json!({"kind":"close","operationId":"decision","previousEntryId":"case-one","caseId":"case-one","decision":"Reviewed"});
    call(&member, FAULTS, close.clone(), 409).await;
    let work = json!({"kind":"intervene","operationId":"work-one","caseId":"case-one","previousEntryId":"case-one","work":"Reviewed data","changedComponent":""});
    assert_eq!(
        call(&member, FAULTS, work, 200).await["item"]["state"],
        "awaiting check"
    );
    let mut check = json!({"kind":"check","operationId":"check-one","caseId":"case-one","previousEntryId":"case-one","outcome":"not-reproduced","observation":"No recurrence","evidence":evidence});
    call(&member, FAULTS, check.clone(), 409).await;
    check["previousEntryId"] = json!("work-one");
    assert_eq!(
        call(&member, FAULTS, check.clone(), 200).await["item"]["state"],
        "monitoring"
    );
    close["previousEntryId"] = json!("check-one");
    assert_eq!(
        call(&member, FAULTS, close, 200).await["item"]["state"],
        "closed"
    );
    check["operationId"] = json!("check-two");
    check["previousEntryId"] = json!("decision");
    call(&member, FAULTS, check.clone(), 409).await;
    check["outcome"] = json!("symptom-returned");
    call(&member, FAULTS, check, 200).await;
    let sheet = call(&reader, FAULTS, Value::Null, 200).await;
    assert_eq!(sheet["cases"][0]["state"], "recurred");
    assert_eq!(arr(&sheet["cases"][0]["entries"]).len(), 5);
}
