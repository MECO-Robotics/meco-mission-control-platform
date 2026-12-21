use super::*;
fn op(n: usize, c: Value) -> Value {
    json!({"id":"local-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","operationId":format!("local-{n:032x}"),"revision":n,"command":c})
}
fn mentor() -> Identity {
    Identity::test("mentor", Some("demo-member-5"))
}
fn student() -> Identity {
    Identity::test("student", Some("demo-member-1"))
}

#[test]
fn grant_uses_the_signed_packet_even_after_source_corrections() {
    let store = Store::tutorial().unwrap();
    let p = json!("project-outreach-2026");
    let event = json!("stem-night");
    store.mutate(|d|{
        rows(d,"artifacts").push(json!({"id":"src","projectId":p,"title":"Notes","uri":"docs","summary":"","targetRefs":[],"kind":"document","status":"published"}));
        Ok(Value::Null)
    }).unwrap();
    let revise = |v| store.mutate(|d| outreach::revise(d, &p, &event, v).map(|_| Value::Null));
    let freeze = |v| store.mutate(|d| outreach::packet(d, &p, v).map(|_| Value::Null));
    let mut log = json!({"revision":0,"visits":30,"volunteers":2,"durationHours":1.5,"volunteerHours":3,"estimatedReach":50,"sourceId":"src","date":"2026-04-03"});
    let mut invalid = log.clone();
    invalid["durationHours"] = json!(-1);
    assert!(matches!(revise(invalid), Err(Bad(_))));
    revise(log.clone()).unwrap();
    revise(log.clone()).unwrap();
    let packet = json!({"id":"local-bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","revisions":{"stem-night":1},"from":"2026-04-01","through":"2026-04-30","title":"April"});
    freeze(packet.clone()).unwrap();
    let frozen = store.read().unwrap().data["awardPackets"][0]["evidence"][0].clone();
    assert_eq!(
        (
            frozen["durationHours"].as_f64(),
            frozen["volunteerHours"].as_u64(),
            frozen["estimatedReach"].as_u64()
        ),
        (Some(1.5), Some(3), Some(50))
    );
    log["volunteerHours"] = json!(8);
    log["visits"] = json!(40);
    assert!(matches!(revise(log.clone()), Err(Conflict(_))));
    log["revision"] = json!(1);
    revise(log).unwrap();
    freeze(packet.clone()).unwrap();
    let apply = |who: &Identity, v| store.mutate(|d| grants::change(d, who, &p, v));
    let request = op(
        0,
        json!({"kind":"open","title":"Activities","funder":"Fund","requestedCents":100,"deadline":"2026-09-22","leadId":"demo-member-1"}),
    );
    let first = apply(&student(), request.clone()).unwrap();
    assert_eq!(first, apply(&student(), request.clone()).unwrap());
    assert!(matches!(apply(&mentor(), request), Err(Conflict(_))));
    apply(
        &student(),
        op(
            1,
            json!({"kind":"screen","eligible":true,"criteria":"Local team"}),
        ),
    )
    .unwrap();
    let result=apply(&student(),op(2,json!({"kind":"submit","packetId":packet["id"],"reference":"Submission","submitted":"2026-05-01"}))).unwrap();
    let signed = &result["item"]["grants"][0]["entries"][2]["packet"];
    assert_eq!(signed["visits"], 30);
    assert_eq!(signed["volunteers"], 2);
    assert_eq!(signed["estimatedReach"], 50);
    assert_eq!(signed["volunteerHours"], 3.0);
    assert_eq!(signed["durationHours"], 1.5);
    assert_eq!(
        store.read().unwrap().data["outreachEvidence"][0]["visits"],
        40
    );
    let award = op(
        3,
        json!({"kind":"decision","outcome":"awarded","awardedCents":100,"reference":"Decision","reports":[]}),
    );
    assert!(matches!(
        apply(&student(), award.clone()),
        Err(Forbidden(_))
    ));
    apply(&mentor(), award).unwrap();
}
#[test]
fn only_incoming_sponsor_lead_can_accept() {
    let store = Store::tutorial().unwrap();
    let apply = |who: &Identity, v| {
        store.mutate(|d| sponsors::change(d, who, &json!("project-operations-2026"), v))
    };
    apply(&mentor(),op(0,json!({"kind":"open","leadId":"demo-member-5","sponsor":"Company","agreement":"Contract","renewal":"2026-09-01"}))).unwrap();
    apply(
        &mentor(),
        op(
            1,
            json!({"kind":"handoff","leadId":"demo-member-1","note":"Passed files"}),
        ),
    )
    .unwrap();
    let accept = op(2, json!({"kind":"accept","note":"Received files"}));
    assert!(matches!(
        apply(&mentor(), accept.clone()),
        Err(Forbidden(_))
    ));
    let saved = apply(&student(), accept).unwrap();
    assert_eq!(saved["item"]["records"][0]["owner"]["id"], "demo-member-1");
}
#[test]
fn transferring_a_duty_requires_a_separate_witness() {
    let store = Store::tutorial().unwrap();
    let key = json!("default-season");
    let apply = |who: &Identity, v| store.mutate(|d| succession::change(d, who, &key, v));
    let plan = json!({"kind":"plan","operationId":"new","fromSeasonId":key,"outgoingId":"demo-member-5","successorId":"demo-member-1","duty":"Count","procedure":"Check stock","criterion":"Exact","exception":"Shortage"});
    apply(&mentor(), plan).unwrap();
    let proof = json!({"kind":"demonstrate","handoffId":"new","previousId":"new","operationId":"demo","proof":"observed","sourceId":null,"evidence":"Counted"});
    apply(&student(), proof).unwrap();
    let transfer = json!({"kind":"assess","handoffId":"new","previousId":"demo","operationId":"done","outcome":"transfer","observation":"Correct"});
    assert!(matches!(
        apply(&student(), transfer.clone()),
        Err(Forbidden(_))
    ));
    apply(&mentor(), transfer).unwrap();
    store
        .mutate(|d| {
            let actor = rows(d, "members")
                .iter_mut()
                .find(|m| m["id"] == "demo-member-5")
                .unwrap();
            actor["seasonId"] = json!("old");
            actor["activeSeasonIds"] = json!(["old"]);
            Ok(Value::Null)
        })
        .unwrap();
    let sheet = succession::view(&store.read().unwrap().data, &mentor(), &key).unwrap();
    assert_eq!(sheet["handoffs"][0]["transferred"], true);
    assert_eq!(sheet["former"], json!([]));
    assert_eq!(sheet["students"], json!([]));
}
