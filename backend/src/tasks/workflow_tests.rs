use super::*;
const TASK: &str = "swerve-sensor-bundle";
const MENTOR: &str = "demo-member-5";
const OWNER: &str = "demo-member-1";
const PROJECT: &str = "project-robot-2026";
fn mentor_account() -> Identity {
    Identity::test("mentor", Some(MENTOR))
}
fn review() -> Value {
    json!({"reportType":"qa","projectId":PROJECT,"targetRefs":[{"kind":"task","id":TASK}],"createdByMemberId":OWNER,"participantIds":[OWNER],"mentorId":null,"requestedById":null,"result":"pass","summary":"QA","notes":"Pass","evidenceNotes":"Evidence","createdAt":"2099-01-01T00:00:00.000Z","status":"reviewed","reviewedById":"spoofed","reviewedAt":"2099-01-01T00:00:00.000Z"})
}
fn log() -> Value {
    json!({"taskId":TASK,"notes":"Checked assembly","participantIds":[OWNER],"date":"2026-10-15","hours":1,"submissionId":"log-id"})
}
fn pending() -> Store {
    let s = Store::tutorial().unwrap();
    s.mutate(|d| {
        rows(d, "workLogs").retain(|log| log["taskId"] != TASK);
        let mut task = find(d, "tasks", &json!(TASK))?.clone();
        task["actualHours"] = json!(0);
        task["status"] = json!("waiting-for-qa");
        task["requiresDocumentation"] = json!(false);
        task["completionScopeReviewOrder"] = json!(1000);
        replace(d, "tasks", &task)?;
        Ok(Value::Null)
    })
    .unwrap();
    s
}

#[test]
fn linked_review_preserves_watermark_and_requires_work_evidence() {
    let s = pending();
    let a = mentor_account();
    for actor in [
        Identity::test("lead", Some(MENTOR)),
        Identity::test("mentor", None),
        Identity::test("mentor", Some(OWNER)),
    ] {
        assert!(matches!(
            s.mutate(|d| qa::submit(d, &actor, "", review())),
            Err(Forbidden(_))
        ));
    }
    assert!(s.mutate(|d| qa::qa_report(d, &a, "", review())).is_err());
    assert!(s.mutate(|d| qa::report(d, &a, "", review())).is_err());
    let state = || find(&s.read().unwrap().data, "tasks", &json!(TASK)).unwrap()["status"].clone();
    let mut draft = review();
    draft["status"] = json!("draft");
    let saved = s.mutate(|d| qa::submit(d, &a, "", draft)).unwrap();
    assert!(saved["item"]["reviewedById"].is_null());
    assert_eq!(state(), "waiting-for-qa");
    s.mutate(|d| qa::submit(d, &a, "", review())).unwrap();
    assert_eq!(state(), "in-progress");
    s.mutate(|d| logs::add(d, &a, "", log())).unwrap();
    let req = json!({"projectId":PROJECT,"targetRefs":[{"kind":"task","id":TASK}],"mentorId":MENTOR,"requestedById":"spoofed","subject":"Review task"});
    let pending = s
        .mutate(|d| qa::request(d, &Identity::test("student", Some(OWNER)), "", req))
        .unwrap();
    assert_eq!(pending["item"]["requestedById"], OWNER);
    let saved = s.mutate(|d| qa::submit(d, &a, "", review())).unwrap();
    let report = &saved["item"];
    assert_eq!(report["reviewedById"], MENTOR);
    assert_ne!(report["reviewedAt"], review()["reviewedAt"]);
    assert!(report["reviewOrder"].as_u64().unwrap() > 1000);
    assert_eq!(report["requestedById"], OWNER);
    assert_eq!(state(), "complete");
    assert!(s.mutate(|d| qa::submit(d, &a, "", review())).is_err());
}

#[test]
fn short_work_logs_keep_minutes_and_reject_subminute_edits() {
    let s = pending();
    let a = mentor_account();
    let mut draft = log();
    draft["hours"] = json!(1.0 / 60.0);
    let saved = s.mutate(|d| logs::add(d, &a, "", draft)).unwrap();
    let id = saved["item"]["id"].as_str().unwrap();
    let edit = |hours: f64| s.mutate(|d| logs::edit(d, &a, id, json!({"hours":hours})));
    assert!(edit(0.01).is_err());
    assert_eq!(edit(0.25).unwrap()["item"]["hours"], 0.25);
    let d = &s.read().unwrap().data;
    assert_eq!(find(d, "tasks", &json!(TASK)).unwrap()["actualHours"], 0.25);
}

#[test]
fn replayable_work_logs_remain_scoped_to_member() {
    let s = pending();
    let student = Identity::test("student", Some(OWNER));
    let post = |a: &Identity, v| s.mutate(|d| logs::add(d, a, "", v));
    let first = post(&student, log()).unwrap();
    let again = post(&student, log()).unwrap();
    assert_eq!(again["item"], first["item"]);
    assert_eq!(again["replayed"], true);
    let mut change = log();
    change["hours"] = json!(2);
    assert!(matches!(post(&student, change), Err(Conflict(_))));
    let other = post(&mentor_account(), log()).unwrap();
    assert_ne!(other["item"]["id"], first["item"]["id"]);
    let mut invalid = log();
    invalid["recordType"] = json!("reconstructed");
    assert!(post(&student, invalid).is_err());
    let d = &s.read().unwrap().data;
    assert_eq!(
        find(d, "tasks", &json!(TASK)).unwrap()["actualHours"].as_f64(),
        Some(2.0)
    );
}

#[test]
fn stale_edits_preserve_unrelated_changes_and_unmet_dependencies_prevent_completion() {
    let s = pending();
    let a = mentor_account();
    let original = find(&s.read().unwrap().data, "tasks", &json!(TASK))
        .unwrap()
        .clone();
    let patch = |v| s.mutate(|d| edit::edit(d, &a, TASK, v));
    let title = json!({"title":"Updated","expected":{"title":original["title"]}});
    let first = patch(title.clone()).unwrap();
    let mut event = s.read().unwrap().data["actions"][0].clone();
    let fields = event.as_object_mut().unwrap();
    assert_eq!(fields.remove("afterJson").unwrap(), first["item"]);
    assert_eq!(fields.remove("beforeJson").unwrap(), original);
    assert_eq!(first["delta"]["action"], event);
    let second =
        patch(json!({"summary":"Independent","expected":{"summary":original["summary"]}})).unwrap();
    assert_eq!(
        second["delta"]["previousActionId"],
        first["delta"]["action"]["id"]
    );
    let replay = patch(title).unwrap();
    assert_eq!(replay["item"]["summary"], "Independent");
    assert!(replay.get("delta").is_none());
    assert!(matches!(
        patch(json!({"title":"Conflict","expected":{"title":original["title"]}})),
        Err(Conflict(_))
    ));
    let edge = json!({"taskId":TASK,"refId":"wire-swerve-module","kind":"task","dependencyType":"hard","requiredState":"waiting-for-qa"});
    patch(json!({"dependencyEdit":{"before":[],"after":[edge]}})).unwrap();
    let prior = s.read().unwrap();
    assert!(
        patch(json!({"title":"Rolled back","dependencyEdit":{"before":[],"after":[]}})).is_err()
    );
    assert!(matches!(
        s.mutate(|d| qa::submit(d, &a, "", review())),
        Err(Conflict(_))
    ));
    assert!(Arc::ptr_eq(&prior, &s.read().unwrap()));
}

#[test]
fn invalid_test_result_cannot_publish_a_verification() {
    let s = pending();
    let a = mentor_account();
    let before = s.read().unwrap();
    for status in ["approved", "reviewed", ""] {
        assert!(matches!(
            s.mutate(|d| qa::test_result(
                d,
                &a,
                "",
                json!({"projectId":PROJECT,"title":"wrong enum","status":status,"targetRefs":[]})
            )),
            Err(Bad(_))
        ));
    }
    assert!(Arc::ptr_eq(&before, &s.read().unwrap()));
}

#[test]
fn authorized_retest_is_audited_once_and_updates_the_linked_risk() {
    let s = pending();
    let a = mentor_account();
    let mut report = review();
    report["result"] = json!("iteration-worthy");
    let submitted = s.mutate(|d| qa::submit(d, &a, "", report)).unwrap();
    let risk = &submitted["item"]["followUpRiskId"];
    let finding = s.read().unwrap().data["qaFindings"]
        .iter()
        .find(|r| r["riskId"] == *risk)
        .unwrap()["id"]
        .clone();
    let retest = |actor: &Identity, v| {
        s.mutate(|d| findings::retest(d, actor, finding.as_str().unwrap(), v))
    };
    let mut pass =
        json!({"result":"pass","sourceType":"qa","notes":"Verified","operationId":"retry-key"});
    assert!(matches!(
        retest(&Identity::test("mentor", Some(OWNER)), pass.clone()),
        Err(Forbidden(_))
    ));
    let first = retest(&a, pass.clone()).unwrap();
    assert_eq!(first, retest(&a, pass.clone()).unwrap());
    pass["notes"] = json!("Changed");
    assert!(matches!(retest(&a, pass), Err(Conflict(_))));
    let d = &s.read().unwrap().data;
    let saved = find(d, "qaFindings", &finding).unwrap();
    assert_eq!(arr(&saved["retests"]).len(), 1);
    assert_eq!(saved["retests"][0]["reviewedById"], MENTOR);
    assert_eq!(find(d, "risks", risk).unwrap()["status"], "resolved");
    assert_eq!(
        d["actions"]
            .iter()
            .filter(|action| action["entityType"] == "qa-finding-retest"
                && action["entityId"] == finding
                && action["actorMemberId"] == MENTOR)
            .count(),
        1
    );
}
#[test]
fn traveler_conserves_quantity_and_rejects_stale_moves() {
    let s = pending();
    let a = mentor_account();
    s.mutate(|d| {
        let mut t = find(d, "tasks", &json!(TASK))?.clone();
        t["manufacturingDetails"]["fulfillmentSource"] = json!("in-house");
        t["manufacturingDetails"]["quantity"] = json!(3);
        replace(d, "tasks", &t)?;
        Ok(Value::Null)
    })
    .unwrap();
    let post = |cmd| s.mutate(|d| traveler::record(d, &a, TASK, cmd));
    post(json!({"kind":"start","operationId":"init","stages":["assemble"],"quantity":3})).unwrap();
    let mut movement = json!({"kind":"move","operationId":"first","version":0,"stage":0,"source":"waiting","advance":1,"scrap":1,"rework":1,"note":"replace"});
    let first = post(movement.clone()).unwrap();
    assert_eq!(first, post(movement.clone()).unwrap());
    assert_eq!(first["item"]["finished"], 1);
    assert_eq!(first["item"]["stages"][0]["rework"], 1);
    movement["operationId"] = json!("second");
    assert!(matches!(post(movement.clone()), Err(Conflict(_))));
    movement["version"] = json!(1);
    assert!(matches!(post(movement), Err(Conflict(_))));
    let mut check = json!({"kind":"move","operationId":"review","version":1,"stage":0,"source":"rework","holdId":"first","advance":1,"scrap":0,"rework":0,"note":" "});
    assert!(matches!(post(check.clone()), Err(Conflict(_))));
    check["note"] = json!("Bore remeasured 28.00 mm after rework");
    check["holdId"] = json!("unknown");
    assert!(matches!(post(check.clone()), Err(Conflict(_))));
    check["holdId"] = json!("first");
    let result = post(check.clone()).unwrap();
    assert_eq!(result["item"]["holds"], json!([]));
    assert_eq!(post(check).unwrap(), result);
    assert_eq!(result["item"]["finished"], 2);
    assert_eq!(result["item"]["scrapped"], 1);
    assert_eq!(result["item"]["stages"][0]["rework"], 0);
}

#[test]
fn create_infers_part_ancestors_and_deleted_tasks_cannot_be_replayed() {
    let s = Store::tutorial().unwrap();
    let a = mentor_account();
    let part = "pi-swerve-encoder-bracket-front-left";
    let cmd = json!({"operationId":"new-task","title":"Part inspection","summary":"","partInstanceIds":[part,part],"workTypeId":"robot:design","ownerId":OWNER,"mentorId":MENTOR,"dueDate":"2026-10-01","priority":"medium","status":"not-started","estimatedHours":2});
    let post = |v| s.mutate(|d| create(d, &a, v));
    let task = &post(cmd.clone()).unwrap()["item"];
    let id = task["id"].as_str().unwrap();
    assert_eq!(task["projectId"], PROJECT);
    assert_eq!(task["partInstanceIds"], json!([part]));
    assert_eq!(task["mechanismIds"], json!(["swerve-module"]));
    assert_eq!(task["subsystemIds"], json!(["drive"]));
    assert_eq!(task["workstreamIds"], json!([]));
    let patch = |v| s.mutate(|d| edit::edit(d, &a, id, v));
    patch(json!({"title":"Updated","workstreamIds":["workstream-drive","workstream-drive"]}))
        .unwrap();
    let replay = post(cmd.clone()).unwrap();
    assert_eq!(replay["item"]["title"], "Updated");
    assert_eq!(replay["item"]["partInstanceIds"], json!([part]));
    assert_eq!(replay["item"]["workstreamIds"], json!(["workstream-drive"]));
    assert!(matches!(
        patch(json!({"subsystemIds":["missing"]})),
        Err(Bad(_))
    ));
    s.mutate(|d| edit::remove(d, &a, id, json!({}))).unwrap();
    assert!(matches!(post(cmd), Err(Conflict(_))));
}

#[test]
fn identical_finding_ids_require_explicit_source_and_shared_risk_stays_open() {
    let s = pending();
    let a = mentor_account();
    let mut report = review();
    report["result"] = json!("iteration-worthy");
    let submitted = s.mutate(|d| qa::submit(d, &a, "", report)).unwrap();
    let risk = &submitted["item"]["followUpRiskId"];
    let id=s.mutate(|d|{
 let mut twin=d["qaFindings"].iter().find(|r|r["riskId"]==*risk).unwrap().clone();
 let test=qa::test_result(d,&a,"",json!({"projectId":PROJECT,"title":"Check","status":"fail","targetRefs":twin["targetRefs"]}))?;
 twin["reportId"]=Value::Null;
 twin["testResultId"]=test["item"]["id"].clone();
 let id=twin["id"].clone();
 rows(d,"testFindings").push(twin);Ok(id)
 }).unwrap();
    let retest = |v| s.mutate(|d| findings::retest(d, &a, id.as_str().unwrap(), v));
    let mut pass = json!({"result":"pass","notes":"Verified"});
    assert!(matches!(retest(pass.clone()), Err(Conflict(_))));
    pass["sourceType"] = json!("qa");
    retest(pass).unwrap();
    let d = &s.read().unwrap().data;
    assert_eq!(find(d, "qaFindings", &id).unwrap()["status"], "resolved");
    assert_eq!(find(d, "testFindings", &id).unwrap()["status"], "open");
    assert_eq!(find(d, "risks", risk).unwrap()["status"], "open");
}

#[test]
fn completed_task_retains_evidence_across_log_moves_and_deletions() {
    let s = pending();
    let actor = mentor_account();
    let first = s.mutate(|d| logs::add(d, &actor, "", log())).unwrap();
    let id = first["item"]["id"].as_str().unwrap();
    s.mutate(|d| qa::submit(d, &actor, "", review())).unwrap();
    let state = s.read().unwrap();
    assert_eq!(
        find(&state.data, "tasks", &json!(TASK)).unwrap()["status"],
        "complete"
    );
    let move_log = || {
        s.mutate(|d| {
            logs::edit(
                d,
                &actor,
                id,
                json!({"taskId":"manufacture-sensor-bracket"}),
            )
        })
    };
    assert!(matches!(move_log(), Err(Conflict(_))));
    assert!(matches!(
        s.mutate(|d| logs::remove(d, &actor, id, Value::Null)),
        Err(Conflict(_))
    ));
    assert!(Arc::ptr_eq(&state, &s.read().unwrap()));
    let mut extra = log();
    extra["submissionId"] = json!("second");
    extra["hours"] = json!(2);
    s.mutate(|d| logs::add(d, &actor, "", extra)).unwrap();
    s.mutate(|d| {
        logs::edit(
            d,
            &actor,
            id,
            json!({"photoUrl":"https://example.org/work.jpg"}),
        )
    })
    .unwrap();
    assert!(matches!(move_log(), Err(Conflict(_))));
    let moved = s
        .mutate(|d| {
            logs::edit(
                d,
                &actor,
                id,
                json!({"taskId":"manufacture-sensor-bracket","photoUrl":""}),
            )
        })
        .unwrap();
    assert_eq!(moved["item"]["photoUrl"], "");
    let ws = s.read().unwrap();
    let task = find(&ws.data, "tasks", &json!(TASK)).unwrap();
    assert_eq!(task["actualHours"], 2.0);
    assert_eq!(task["status"], "complete");
    assert_eq!(logs::evidence(&ws.data, &task["id"]).count(), 1);
}

fn set_prerequisite(s: &Store, mut edge: Value) {
    merge(&mut edge, json!({"dependencyType":"hard","taskId":TASK})).unwrap();
    s.mutate(|d| {
        edit::edit(
            d,
            &mentor_account(),
            TASK,
            json!({"dependencyEdit":{"before":[],"after":[edge]}}),
        )
    })
    .unwrap();
}

#[test]
fn reopen_dependent_before_changing_a_required_task_state() {
    let s = Store::tutorial().unwrap();
    let target = "pdh-labels";
    set_prerequisite(
        &s,
        json!({"kind":"task","refId":target,"requiredState":"complete"}),
    );
    let prior = s.read().unwrap();
    let reopen = |task| {
        s.mutate(|d| edit::edit(d, &mentor_account(), task, json!({"status":"in-progress"})))
    };
    assert!(matches!(reopen(target), Err(Conflict(_))));
    assert!(Arc::ptr_eq(&prior, &s.read().unwrap()));
    reopen(TASK).unwrap();
    reopen(target).unwrap();
    let state = s.read().unwrap();
    assert_eq!(
        find(&state.data, "tasks", &json!(TASK)).unwrap()["isWaitingOnDependency"],
        true
    );
}

#[test]
fn completed_task_protects_part_location_and_derived_readiness() {
    let part = "pi-pdh-label-set";
    let s = Store::tutorial().unwrap();
    set_prerequisite(
        &s,
        json!({"kind":"part-instance","refId":part,"requiredCondition":{"kind":"physical-location","value":"installed"}}),
    );
    let prior = s.read().unwrap();
    let relocate = s.mutate(|d| {
        let mut row = find(d, "partInstances", &json!(part))?.clone();
        row["location"] = json!({"kind":"stock","location":"Shelf"});
        replace(d, "partInstances", &row)?;
        Ok(Value::Null)
    });
    assert!(matches!(relocate, Err(Conflict(_))));
    assert!(Arc::ptr_eq(&prior, &s.read().unwrap()));

    let s = Store::tutorial().unwrap();
    let test = |d: &mut Collections, status: &str| {
        qa::test_result(
            d,
            &mentor_account(),
            "",
            json!({
                "title":"Inspect labels","status":status,"projectId":PROJECT,"targetRefs":[{"kind":"part-instance","id":part}]
            }),
        )
    };
    s.mutate(|d| test(d, "pass")).unwrap();
    set_prerequisite(
        &s,
        json!({"kind":"part-instance","refId":part,"requiredCondition":{"kind":"derived-readiness","value":"ready"}}),
    );
    let prior = s.read().unwrap();
    assert!(matches!(s.mutate(|d| test(d, "fail")), Err(Conflict(_))));
    assert!(Arc::ptr_eq(&prior, &s.read().unwrap()));
}

#[test]
fn milestone_dependency_is_checked_after_recomputing_requirements() {
    let s = Store::tutorial().unwrap();
    let milestone = "tallahassee-practice";
    let artifact = "artifact-sponsor-recap-apr";
    s.mutate(|d|{
        rows(d,"risks").clear();
        rows(d,"milestoneRequirements").push(json!({
            "id":"published","milestoneId":milestone,"required":true,"sortOrder":1,"notes":"",
            "targetRefs":[{"kind":"artifact","id":artifact}],"conditionType":"workflow-state","conditionValue":"state=COMPLETE"
        }));Ok(Value::Null)
    }).unwrap();
    set_prerequisite(
        &s,
        json!({"kind":"milestone","refId":milestone,"requiredState":"ready"}),
    );
    let prior = s.read().unwrap();
    let publish =
        s.mutate(|d| evidence::patch(d, &mentor_account(), artifact, json!({"status":"draft"})));
    assert!(matches!(publish, Err(Conflict(_))));
    assert!(Arc::ptr_eq(&prior, &s.read().unwrap()));
}
