use super::*;

fn fixture() -> Collections {
    let mut d = Collections::new();
    for k in [
        "members",
        "projects",
        "milestones",
        "pitAssistance",
        "matchTurnarounds",
        "retrospectiveActions",
        "packingManifests",
        "tasks",
        "workLogs",
    ] {
        d.insert(k.into(), Default::default());
    }
    for m in ["a", "b"] {
        rows(&mut d, "members").push(json!({"id":m,"name":m,"role":"student","seasonId":"s"}));
    }
    rows(&mut d, "projects").push(json!({"id":"p","projectType":"robot","seasonId":"s"}));
    for (id, date) in [("e", "2021-01-01"), ("f", "2021-01-03")] {
        rows(&mut d, "milestones")
            .push(json!({"id":id,"date":date,"seasonId":"s","type":"competition","title":id}));
    }
    d
}

#[test]
fn replay_is_bound_to_crew_command_and_event() {
    let mut d = fixture();
    let cmd = json!({"operationId":"request-one","kind":"request","team":123,"need":"tape","meetingPoint":"pit","neededBy":"now"});
    assert!(COMMANDS["pitAssistance"].is_valid(&cmd));
    let mut attempt = |actor, event, v: Value| {
        pit::run(
            &mut d,
            &Identity::test("student", Some(actor)),
            event,
            "assistance",
            Some(v),
        )
    };
    let first = attempt("a", "e", cmd.clone()).unwrap();
    assert_eq!(first, attempt("a", "e", cmd.clone()).unwrap());
    assert!(attempt("b", "e", cmd.clone()).is_err());
    assert!(attempt("a", "f", cmd.clone()).is_err());
    let mut different = cmd.clone();
    different["need"] = json!("paper");
    assert!(attempt("a", "e", different.clone()).is_err());
    different["actorId"] = json!("a");
    assert!(!COMMANDS["pitAssistance"].is_valid(&different));
    assert_eq!(d["pitAssistance"].len(), 1);
}
#[test]
fn repairs_require_independent_verification() {
    let mut d = fixture();
    let mut act = |actor, cmd: Value| {
        assert!(COMMANDS["matchTurnaround"].is_valid(&cmd));
        pit::run(
            &mut d,
            &Identity::test("student", Some(actor)),
            "e",
            "turnaround",
            Some(cmd),
        )
    };
    act(
        "a",
        json!({"operationId":"m","kind":"start","match":"Q1","checks":["power"]}),
    )
    .unwrap();
    act("a",json!({"operationId":"bad","kind":"fail","matchId":"m","check":0,"previousId":null,"note":"offline","assigneeId":"b"})).unwrap();
    let fix = json!({"operationId":"fix","kind":"repair","matchId":"m","check":0,"previousId":"bad","note":"charged"});
    assert!(act("a", fix.clone()).is_err());
    act("b", fix).unwrap();
    let verify = json!({"operationId":"ok","kind":"verify","matchId":"m","check":0,"previousId":"fix","note":"online"});
    assert!(act("b", verify.clone()).is_err());
    act("a", verify).unwrap();
}
#[test]
fn retrospective_excludes_reconstructed_work_and_out_of_scope_events() {
    let mut d = fixture();
    rows(&mut d, "tasks").push(json!({"id":"t","projectId":"p","title":"Plan"}));
    rows(&mut d, "workLogs").push(json!({"taskId":"t","recordType":"reconstructed"}));
    rows(&mut d, "milestones")[1]["projectIds"] = json!(["other"]);
    let sheet = retro::run(
        &mut d,
        &Identity::test("student", Some("a")),
        "p",
        "retro",
        None,
    )
    .unwrap();
    assert_eq!(sheet["workLogs"], json!([]));
    assert_eq!(arr(&sheet["events"]).len(), 1);
}
#[test]
fn qualification_aliases_distinguish_replays() {
    let key = |v| scouting::match_key(&json!(v));
    assert_eq!(key("Qualification 001"), key("QM1"));
    assert_ne!(key("Q1 replay"), key("Q1"));
}

#[test]
fn scout_import_is_event_bound_and_deduplicates_aliases() {
    let mut d = fixture();
    for k in ["scoutingForms", "scoutingSheets", "scoutCoverage"] {
        d.insert(k.into(), Default::default());
    }
    let token = "b".repeat(64);
    let submit = |d: &mut Collections, event, actor, key, v: Value| {
        scouting::run(
            d,
            &Identity::test("student", Some(actor)),
            event,
            key,
            Some(v),
        )
    };
    submit(&mut d, "e", "a", "prepare", json!({"token":token})).unwrap();
    assert!(submit(&mut d, "e", "b", "prepare", json!({"token":token})).is_err());
    let mut sheet = json!({"version":1,"eventId":"e","token":token,"observations":[{"id":"r","team":23,"match":"Qualification 5","status":"observed","cycles":1,"note":""}]});
    assert!(COMMANDS["scoutingSheet"].is_valid(&sheet));
    assert!(submit(&mut d, "f", "a", "import", sheet.clone()).is_err());
    assert_eq!(
        submit(&mut d, "e", "a", "import", sheet.clone()).unwrap()["saved"],
        1
    );
    assert_eq!(
        submit(&mut d, "e", "a", "import", sheet.clone()).unwrap()["saved"],
        0
    );
    sheet["observations"][0]["id"] = json!("new");
    sheet["observations"][0]["match"] = json!("QM05");
    assert!(matches!(
        submit(&mut d, "e", "a", "import", sheet),
        Err(Conflict(_))
    ));
    assert_eq!(arr(&d["scoutingSheets"][0]["entries"]).len(), 1);
}
#[test]
fn battery_clear_requires_mentor_session_and_active_roster_role() {
    let mut d = fixture();
    d.insert("batteryPacks".into(), Default::default());
    rows(&mut d, "members")[1]["role"] = json!("mentor");
    let mut act = |actor, role, v: Value| {
        assert!(COMMANDS["batteryFleet"].is_valid(&v));
        robots::run(
            &mut d,
            &Identity::test(role, Some(actor)),
            "p",
            "battery",
            Some(v),
        )
    };
    act(
        "a",
        "student",
        json!({"kind":"register","operationId":"pack","label":"One"}),
    )
    .unwrap();
    act("a","student",json!({"kind":"hold","packId":"pack","previousId":"pack","operationId":"hold","note":"Needs inspection"})).unwrap();
    let cmd = json!({"kind":"clear","packId":"pack","previousId":"hold","operationId":"clear","note":"Inspected"});
    assert!(matches!(act("a", "mentor", cmd.clone()), Err(Forbidden(_))));
    assert!(matches!(
        act("b", "student", cmd.clone()),
        Err(Forbidden(_))
    ));
    act("b", "mentor", cmd).unwrap();
}

#[test]
fn published_schedule_is_shared_without_resetting_checks() {
    let mut d = fixture();
    rows(&mut d, "members")[0]["role"] = json!("mentor");
    rows(&mut d, "matchTurnarounds").push(json!({"id":"e","rounds":[{"match":"Q1"}]}));
    let actor = Identity::test("mentor", Some("a"));
    let mut cmd = json!({"revision":null,"team":1,"matches":[{"match":1,"teams":[1,2,3,4,5,6]}]});
    assert!(COMMANDS["schedule"].is_valid(&cmd));
    assert!(
        pit::run(
            &mut d,
            &Identity::test("student", Some("b")),
            "e",
            "schedule",
            Some(cmd.clone())
        )
        .is_err()
    );
    let saved = pit::run(&mut d, &actor, "e", "schedule", Some(cmd.clone())).unwrap();
    assert_eq!(
        saved,
        pit::run(&mut d, &actor, "e", "schedule", Some(cmd.clone())).unwrap()
    );
    cmd["team"] = json!(2);
    assert!(pit::run(&mut d, &actor, "e", "schedule", Some(cmd.clone())).is_err());
    let item = &pit::run(&mut d, &actor, "e", "turnaround", None).unwrap()["item"];
    assert_eq!(item["rounds"][0]["match"], "Q1");
    assert_eq!(item["schedule"], saved);
    for k in ["scoutingForms", "scoutingSheets", "scoutCoverage"] {
        d.insert(k.into(), Default::default());
    }
    let shift = json!({"operationId":"shift","first":1,"last":1,"station":"Blue 2","fromScout":null,"toScout":"b","previousId":null});
    scouting::run(&mut d, &actor, "e", "coverage", Some(shift)).unwrap();
    let scout = Identity::test("student", Some("b"));
    let token = "c".repeat(64);
    let prepared =
        scouting::run(&mut d, &scout, "e", "prepare", Some(json!({"token":token}))).unwrap();
    assert_eq!(prepared["schedule"], saved);
    assert_eq!(prepared["assignments"][0]["station"], "Blue 2");
    for team in [8, 5] {
        let sheet = json!({"version":1,"eventId":"e","token":token,"observations":[{"id":team.to_string(),"team":team,"station":"Blue 2","match":"Q1","status":"observed","cycles":1,"note":""}]});
        scouting::run(&mut d, &scout, "e", "import", Some(sheet)).unwrap();
        let view = scouting::run(&mut d, &actor, "e", "coverage", None).unwrap();
        assert_eq!(view["slots"][0]["expectedTeam"], 5);
        assert_eq!(view["slots"][0]["complete"], team == 5);
    }
    cmd["revision"] = saved["revision"].clone();
    cmd["matches"][0]["teams"][1] = json!(1);
    assert!(!COMMANDS["schedule"].is_valid(&cmd));
}
