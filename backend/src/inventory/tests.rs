use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use tower::ServiceExt;

#[tokio::test]
async fn ledger_replays_without_double_credit_and_persists_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.db");
    let api = routes()
        .with_state(Arc::new(Store::open(&path, None).unwrap()))
        .layer(Extension(Identity::test("mentor", None)));
    let material = json!({"name":"Tube","category":"metal","unit":"mm","reorderPoint":null,"location":"Shelf","preferredVendorId":null});
    let result = send(&api, "POST", "/api/materials", material, 201).await;
    let key = text(&result["item"]["id"]);
    let url = format!("/api/materials/{key}/transactions");
    let mut v = json!({"operationId":"receive-001","movementType":"receipt","quantity":1.25,"reason":"Delivery"});
    let material_url = format!("/api/materials/{key}");
    for invalid in [
        json!({"reorderPoint":-1}),
        json!({"photoUrl":"invalid"}),
        json!({"onHandQuantity":10}),
    ] {
        send(&api, "PATCH", &material_url, invalid, 400).await;
    }
    send(&api, "POST", &url, v.clone(), 201).await;
    send(&api, "POST", &url, v.clone(), 200).await;
    send(&api, "PATCH", &material_url, json!({"unit":"each"}), 409).await;
    v["quantity"] = json!(8);
    send(&api, "POST", &url, v, 409).await;
    drop(api);
    let store = Store::open(&path, None).unwrap();
    let ws = store.read().unwrap();
    assert_eq!(ws.data["materials"][0]["onHandQuantity"], 1.25);
    assert_eq!(ws.data["materialTransactions"].len(), 1)
}
fn client(store: &Arc<Store>, role: &str, member: &str) -> Router {
    routes()
        .with_state(store.clone())
        .layer(Extension(Identity::test(role, Some(member))))
}
async fn send(api: &Router, method: &str, path: &str, body: Value, status: u16) -> Value {
    let mut request = Request::builder().method(method).uri(path);
    let payload = if body.is_null() {
        Body::empty()
    } else {
        request = request.header("content-type", "application/json");
        Body::from(body.to_string())
    };
    let res = api
        .clone()
        .oneshot(request.body(payload).unwrap())
        .await
        .unwrap();
    let code = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    assert_eq!(
        code,
        status,
        "{method} {path}: {}",
        String::from_utf8_lossy(&bytes)
    );
    if status >= 400 {
        return Value::Null;
    }
    serde_json::from_slice(&bytes).unwrap()
}
#[tokio::test]
async fn receipts_require_approval_and_atomically_credit_stock() {
    let store = Arc::new(Store::tutorial().unwrap());
    let student = client(&store, "student", "demo-member-1");
    let mentor = client(&store, "mentor", "demo-member-5");
    let mut order = json!({"taskId":"wire-swerve-module","kind":"cots-goods","title":"Ferrules","partDefinitionId":null,"materialId":"mat-ferrules","quantity":2,
    "quotes":[{"id":"q","vendorId":"vendor-mcmaster-carr","reference":null,"amount":null,"quotedAt":null}],"selectedQuoteId":"q","approvalStatus":"pending","approvedById":null,"approvedAt":null,"purchaseOrderNumber":null,"orderStatus":"not-ordered","finalCost":null,"expectedDeliveryDate":null,"trackingNumber":null,"trackingUrl":null,"orderedAt":null,"deliveredAt":null});
    let mut fractional = order.clone();
    fractional["quantity"] = json!(1.25);
    send(&student, "POST", "/api/purchases", fractional, 400).await;
    send(
        &mentor,
        "POST",
        "/api/purchases/purchase-long-screws/receipts",
        json!({"operationId":"half","quantity":0.5,"location":"Fastener drawers"}),
        400,
    )
    .await;
    order["materialId"] = json!("mat-12awg-wire");
    let mut invalid = order.clone();
    invalid["quotes"][0]["amount"] = json!(-5);
    send(&student, "POST", "/api/purchases", invalid, 400).await;
    let purchase = send(&student, "POST", "/api/purchases", order.clone(), 201).await;
    let path = format!("/api/purchases/{}", text(&purchase["item"]["id"]));
    send(
        &student,
        "PATCH",
        &path,
        json!({"expected":purchase["item"],"quantity":null}),
        400,
    )
    .await;
    let approval = json!({"expected":purchase["item"],"decision":"approved"});
    let receipt = json!({"operationId":"receipt-1","quantity":1.25,"location":"Wire rack"});
    let receipts = format!("{path}/receipts");
    send(&mentor, "POST", &receipts, receipt.clone(), 409).await;
    send(&student, "PATCH", &path, approval.clone(), 403).await;
    let mut invalid = approval.clone();
    invalid["title"] = json!("Changed wire");
    invalid["transition"] = json!({"orderStatus":"shipped"});
    send(&mentor, "PATCH", &path, invalid, 409).await;
    let corrected = send(
        &mentor,
        "PATCH",
        &path,
        json!({"expected":purchase["item"],"quantity":20,"transition":{"orderStatus":"not-ordered","finalCost":{"amount":10.0,"currency":"USD"}}}),
        200,
    )
    .await;
    assert_eq!(corrected["item"]["approvalStatus"], "pending");
    assert_eq!(corrected["item"]["title"], purchase["item"]["title"]);
    send(&mentor, "PATCH", &path, approval, 409).await;
    let mut reviewed = corrected["item"].clone();
    reviewed["finalCost"]["amount"] = json!(10);
    let approved = send(
        &mentor,
        "PATCH",
        &path,
        json!({"expected":reviewed,"decision":"approved","transition":{"orderStatus":"ordered"}}),
        200,
    )
    .await;
    assert_eq!(approved["item"]["quantity"], 20);
    send(
        &student,
        "PATCH",
        &path,
        json!({"expected":approved["item"],"quantity":100}),
        409,
    )
    .await;
    let transition = format!("{path}/transition");
    let shipping = json!({"trackingNumber":"BOX-901","trackingUrl":"https://example.org/901","expectedDeliveryDate":"2026-04-12"});
    send(&student, "POST", &transition, shipping.clone(), 403).await;
    for bad in [
        json!({"expectedDeliveryDate":"2026-02-31"}),
        json!({"trackingUrl":"file:///bad"}),
        json!({"trackingNumber":"x","quantity":25}),
    ] {
        send(&mentor, "POST", &transition, bad, 400).await;
    }
    let updated = send(&mentor, "POST", &transition, shipping.clone(), 200).await;
    assert_eq!(updated["item"]["trackingNumber"], "BOX-901");
    assert_eq!(updated["item"]["orderStatus"], "ordered");
    assert_eq!(
        updated,
        send(&mentor, "POST", &transition, shipping, 200).await
    );
    send(&student, "POST", &receipts, receipt.clone(), 403).await;
    let result = send(&mentor, "POST", &receipts, receipt.clone(), 200).await;
    assert_eq!(result, send(&mentor, "POST", &receipts, receipt, 200).await);
    send(
        &mentor,
        "POST",
        &receipts,
        json!({"operationId":"receipt-2","quantity":1,"location":"Shelf"}),
        409,
    )
    .await;
    send(
        &mentor,
        "POST",
        &receipts,
        json!({"operationId":"receipt-2","quantity":0.5,"location":"Elsewhere"}),
        409,
    )
    .await;
    send(&mentor, "DELETE", &path, Value::Null, 409).await;
    order["partDefinitionId"] = json!("pd-tablet-mount-bracket");
    send(&student, "POST", "/api/purchases", order.clone(), 400).await;
    order["materialId"] = Value::Null;
    let parts = send(&student, "POST", "/api/purchases", order, 201).await;
    let path = format!("/api/purchases/{}", text(&parts["item"]["id"]));
    send(
        &mentor,
        "PATCH",
        &path,
        json!({"expected":parts["item"],"decision":"approved"}),
        200,
    )
    .await;
    send(
        &mentor,
        "POST",
        &format!("{path}/transition"),
        json!({"orderStatus":"ordered"}),
        200,
    )
    .await;
    let receipts = format!("{path}/receipts");
    send(
        &mentor,
        "POST",
        &receipts,
        json!({"operationId":"parts-1","quantity":0.5,"location":"Stores"}),
        400,
    )
    .await;
    let batch = send(
        &mentor,
        "POST",
        &receipts,
        json!({"operationId":"parts-1","quantity":2,"location":"Stores"}),
        200,
    )
    .await;
    let ids = list(&batch["receipt"]["partInstanceIds"]);
    assert_eq!(ids.len(), 2);
    send(
        &mentor,
        "DELETE",
        &format!("/api/part-instances/{}", text(&ids[0])),
        Value::Null,
        409,
    )
    .await;
    let ws = store.read().unwrap();
    let material = record(&ws.data, "materials", "mat-12awg-wire").unwrap();
    assert_eq!(material["location"], "Wire rack");
    assert_eq!(material["onHandQuantity"], 79.25);
    let tx = ws.data["materialTransactions"]
        .iter()
        .filter(|t| t["purchaseReceiptId"] == result["receipt"]["id"])
        .collect::<Vec<_>>();
    assert_eq!(tx.len(), 1);
    assert_eq!(tx[0]["quantityDelta"], 1.25);
}
#[tokio::test]
async fn cut_debits_measured_stock_and_invalidates_pending_count() {
    let store = Arc::new(Store::tutorial().unwrap());
    let student = client(&store, "student", "demo-member-1");
    let mentor = client(&store, "mentor", "demo-member-5");
    let cut = "/api/materials/mat-6061-angle/cutting";
    let counts = "/api/materials/mat-6061-angle/counts";
    let s = send(&student, "GET", cut, Value::Null, 200).await;
    let obs = json!({"operationId":"count-1","previousCountId":null,"previousMovementId":s["anchor"]["movementId"],"countedQuantity":12,"location":s["anchor"]["location"],"unit":s["anchor"]["unit"]});
    send(&student, "POST", counts, obs, 200).await;
    let measure = json!({"operationId":"piece-001","type":"measure","anchor":s["anchor"],"mark":"A","length":10});
    send(&student, "POST", cut, measure.clone(), 200).await;
    let mut stale = measure;
    stale["operationId"] = json!("piece-002");
    stale["mark"] = json!("B");
    send(&student, "POST", cut, stale, 409).await;
    let fresh = send(&student, "GET", cut, Value::Null, 200).await;
    let list =
        json!({"job":"rails","kerf":0.25,"parts":[{"label":"side","length":4,"quantity":2}]});
    let layout = send(
        &student,
        "POST",
        &format!("{cut}/layout"),
        json!({"list":list,"anchor":fresh["anchor"]}),
        200,
    )
    .await;
    assert_eq!(layout["allocation"][0]["predicted"], 1.5);
    let command = json!({"type":"cut","operationId":"cut-00001","anchor":fresh["anchor"],"list":list,"offcuts":[{"pieceId":"piece-001","length":1.25}]});
    let result = send(&student, "POST", cut, command.clone(), 200).await;
    assert_eq!(send(&student, "POST", cut, command, 200).await, result);
    let actual = send(&student, "GET", cut, Value::Null, 200).await;
    assert_eq!(
        actual["available"],
        s["available"].as_f64().unwrap() - (10.0 - 1.25)
    );
    assert_eq!(actual["pieces"][0]["length"], 1.25);
    send(
        &student,
        "POST",
        &format!("{counts}/count-1/approve"),
        Value::Null,
        403,
    )
    .await;
    send(
        &mentor,
        "POST",
        &format!("{counts}/count-1/approve"),
        Value::Null,
        409,
    )
    .await;
    let obs = json!({"operationId":"count-2","previousCountId":"count-1","previousMovementId":actual["anchor"]["movementId"],"countedQuantity":5,"location":s["anchor"]["location"],"unit":s["anchor"]["unit"]});
    send(&student, "POST", counts, obs, 200).await;
    let url = format!("{counts}/count-2/approve");
    let approval = send(&mentor, "POST", &url, Value::Null, 200).await;
    assert_eq!(
        approval,
        send(&mentor, "POST", &url, Value::Null, 200).await
    );
    let reconciled = send(&student, "GET", counts, Value::Null, 200).await;
    assert_eq!(reconciled["material"]["onHandQuantity"], 5);
}
#[tokio::test]
async fn fabrication_requires_current_drawing_and_independent_revision_verification() {
    const TASK: &str = "manufacture-tablet-bracket-cut";
    let store = Arc::new(Store::tutorial().unwrap());
    store.mutate(|d|{
        let i=pos(d,"tasks",TASK)?;
        rows(d,"tasks")[i]["manufacturingDetails"]["fileArtifactIds"]=json!(["drawing"]);
        rows(d,"artifacts").push(json!({"id":"drawing","projectId":"project-robot-2026","title":"Mount drawing","summary":"","targetRefs":[],"kind":"document","status":"published","uri":"https://example.org/mount.pdf","updatedAt":"2026-12-01T00:00:00.000Z"}));
        Ok(Value::Null)
    }).unwrap();
    let student = client(&store, "student", "demo-member-1");
    let mentor = client(&store, "mentor", "demo-member-5");
    let url = format!("/api/tasks/{TASK}/fabrication-releases");
    let part = "/api/part-definitions/pd-tablet-mount-bracket";
    let changes = "/api/revision-dispositions/pd-tablet-mount-bracket";
    let s = send(&mentor, "GET", &url, Value::Null, 200).await;
    assert_eq!(s["issue"], Value::Null);
    let mut issue = json!({"kind":"issue","operationId":"issue-1","previousId":null,"recipient":"Shop","instructions":"Follow drawing","basis":s["basis"],"fileHashes":{"drawing":"a".repeat(64)},"keepUnderPriorRevision":0});
    send(&student, "POST", &url, issue.clone(), 403).await;
    send(&student, "PATCH", part, json!({"revision":"B"}), 403).await;
    let preview = send(&mentor, "GET", changes, Value::Null, 200).await;
    assert!(preview["preview"]["basis"].is_string());
    assert!(send(&student, "GET", changes, Value::Null, 200).await["preview"].is_null());
    send(
        &mentor,
        "PATCH",
        part,
        json!({"revision":"B","revisionBasis":preview["preview"]["basis"]}),
        200,
    )
    .await;
    send(
        &mentor,
        "PATCH",
        part,
        json!({"revision":"C","revisionBasis":preview["preview"]["basis"]}),
        409,
    )
    .await;
    send(&mentor, "POST", &url, issue.clone(), 409).await;
    let latest = send(&mentor, "GET", &url, Value::Null, 200).await;
    assert_ne!(s["basis"], latest["basis"]);
    issue["basis"] = latest["basis"].clone();
    let issued = send(&mentor, "POST", &url, issue.clone(), 200).await;
    assert_eq!(issued["item"]["packet"]["revision"], "B");
    assert_eq!(issued, send(&mentor, "POST", &url, issue, 200).await);
    let before_ack = send(&mentor, "GET", changes, Value::Null, 200).await;
    let mut ack = json!({"kind":"acknowledge","operationId":"ack-1","previousId":null,"releaseId":"issue-1","contact":"Shop","communication":"Call"});
    send(&mentor, "POST", &url, ack.clone(), 409).await;
    ack["previousId"] = json!("issue-1");
    send(&mentor, "POST", &url, ack, 200).await;
    send(
        &mentor,
        "PATCH",
        part,
        json!({"revision":"C","revisionBasis":before_ack["preview"]["basis"]}),
        409,
    )
    .await;
    let mut inspect = json!({"kind":"inspect","operationId":"inspection-1","previousId":"ack-1","releaseId":"issue-1","accepted":9,"rejected":0,"evidence":"Gauged","receipt":null});
    send(&mentor, "POST", &url, inspect.clone(), 409).await;
    inspect["accepted"] = json!(8);
    send(&mentor, "POST", &url, inspect, 200).await;
    let sheet = send(&mentor, "GET", changes, Value::Null, 200).await;
    let record = &sheet["changes"][0];
    assert_eq!(record["fromRevision"], "A");
    let target = &record["targets"][0]["id"];
    let assign = json!({"kind":"decide","operationId":"assign","previousId":null,"changeId":record["id"],"targetId":target,"decision":"rework","ownerId":"demo-member-5","rationale":"Adjust shape"});
    send(&mentor, "POST", changes, assign, 200).await;
    let complete = json!({"kind":"complete","operationId":"done","previousId":"assign","changeId":record["id"],"targetId":target,"evidence":"Reworked"});
    send(&student, "POST", changes, complete.clone(), 403).await;
    send(&mentor, "POST", changes, complete, 200).await;
    let verify = json!({"kind":"verify","operationId":"review","previousId":"done","changeId":record["id"],"targetId":target,"evidence":"Measured","accepted":true});
    send(&mentor, "POST", changes, verify.clone(), 403).await;
    let witness = client(&store, "mentor", "demo-member-6");
    send(&witness, "POST", changes, verify, 200).await;
    let sheet = send(&student, "GET", changes, Value::Null, 200).await;
    assert_eq!(sheet["changes"][0]["targets"][0]["status"], "closed");
}
#[tokio::test]
async fn signoff_revocation_invalidates_machine_pairing() {
    let store = Arc::new(Store::tutorial().unwrap());
    let mentor = client(&store, "mentor", "demo-member-5");
    let student = client(&store, "student", "demo-member-1");
    let machine=send(&mentor,"POST","/api/materials",json!({"name":"Router","category":"tool","unit":"each","location":"Shop","reorderPoint":null,"preferredVendorId":null}),201).await;
    let id = &machine["item"]["id"];
    let qual = "/api/members/demo-member-1/machine-qualifications";
    let pairing = "/api/tasks/manufacture-sensor-bracket/machine-pairing";
    let demonstration = json!({"operationId":"demonstration","machineId":id,"previousId":null,"level":"independent","evidence":"Supervised demonstration"});
    send(
        &mentor,
        "POST",
        "/api/members/demo-member-5/machine-qualifications",
        demonstration.clone(),
        403,
    )
    .await;
    send(&student, "POST", qual, demonstration.clone(), 403).await;
    let signed = send(&mentor, "POST", qual, demonstration.clone(), 200).await;
    assert_eq!(
        signed,
        send(&mentor, "POST", qual, demonstration, 200).await
    );
    send(
        &mentor,
        "DELETE",
        &format!("/api/materials/{}", text(id)),
        Value::Null,
        409,
    )
    .await;
    let pair = json!({"operationId":"pair","machineId":id,"previousId":null,"operatorId":"demo-member-1","operatorSignoff":signed["item"]["id"],"supervisorId":null,"supervisorSignoff":null});
    send(&mentor, "POST", pairing, pair, 200).await;
    let valid = send(&student, "GET", pairing, Value::Null, 200).await;
    assert!(valid["issue"].is_null());
    let mut revoke = json!({"operationId":"revoke","machineId":id,"previousId":null,"level":"revoked","evidence":"Needs retraining"});
    send(&mentor, "POST", qual, revoke.clone(), 409).await;
    revoke["previousId"] = signed["item"]["id"].clone();
    send(&mentor, "POST", qual, revoke, 200).await;
    let invalid = send(&student, "GET", pairing, Value::Null, 200).await;
    assert!(invalid["issue"].is_string());
}

#[tokio::test]
async fn deleting_inventory_preserves_evidence_subjects_and_detaches_optional_links() {
    let store = Arc::new(Store::tutorial().unwrap());
    let mentor = client(&store, "mentor", "demo-member-5");
    let material=send(&mentor,"POST","/api/materials",json!({"name":"Test tube","category":"metal","unit":"mm","location":"Shelf","reorderPoint":null,"preferredVendorId":null}),201).await;
    let key = &material["item"]["id"];
    let link = json!({"kind":"material","id":key});
    let group = "team-mechanical";
    store
        .mutate(|d| {
            rows(d, "artifacts")[0]["targetRefs"] = json!([link]);
            rows(d, "testResults")[0]["targetRefs"] =
                json!([link,{"kind":"responsible-group","id":group}]);
            detach_targets(
                d,
                &[("responsible-group", &HashSet::from([group.to_owned()]))],
            )?;
            Ok(Value::Null)
        })
        .unwrap();
    let url = format!("/api/materials/{}", text(key));
    send(&mentor, "DELETE", &url, Value::Null, 409).await;
    let ws = store.read().unwrap();
    assert_eq!(ws.data["testResults"][0]["targetRefs"], json!([link]));
    assert_eq!(ws.data["artifacts"][0]["targetRefs"], json!([link]));
    store
        .mutate(|d| {
            rows(d, "testResults")[0]["targetRefs"] =
                json!([{"kind":"milestone","id":"orlando-drive-review"}]);
            Ok(Value::Null)
        })
        .unwrap();
    send(&mentor, "DELETE", &url, Value::Null, 200).await;
    assert_eq!(
        store.read().unwrap().data["artifacts"][0]["targetRefs"],
        json!([])
    );
}

#[tokio::test]
async fn event_holds_use_stock_units_for_every_change() {
    let store = Arc::new(Store::tutorial().unwrap());
    let api = client(&store, "mentor", "demo-member-5");
    let path = "/api/materials/mat-socket-1032/event-spares";
    let mut reserve = json!({"kind":"reserve","eventId":"tallahassee-competition","operationId":"hold","expiresOn":"2099-01-01","quantity":0.5});
    send(&api, "POST", path, reserve.clone(), 400).await;
    let wire = "/api/materials/mat-12awg-wire/event-spares";
    reserve["operationId"] = json!("wire");
    send(&api, "POST", wire, reserve.clone(), 200).await;
    reserve["operationId"] = json!("hold");
    reserve["quantity"] = json!(2);
    let sheet = send(&api, "POST", path, reserve, 200).await;
    assert_eq!(sheet["held"], 2.0);
    for kind in ["consume", "release"] {
        let change = json!({"kind":kind,"reservationId":"hold","previousId":"hold","operationId":kind,"quantity":0.5});
        send(&api, "POST", path, change, 400).await;
    }
    let release = json!({"kind":"release","reservationId":"hold","previousId":"hold","operationId":"release","quantity":2});
    assert_eq!(send(&api, "POST", path, release, 200).await["held"], 0.0);
}
