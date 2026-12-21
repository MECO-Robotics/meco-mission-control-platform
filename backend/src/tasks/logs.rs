use super::*;
use std::collections::HashSet;
fn validate(d: &Collections, log: &mut Value) -> Result<()> {
    find(d, "tasks", &log["taskId"]).map_err(|_| Bad("Unknown work log task."))?;
    if !log["participantIds"].is_array() {
        return Err(Bad("Participants are required."));
    }
    log["participantIds"] = unique(&log["participantIds"]);
    for id in arr(&log["participantIds"]) {
        find(d, "members", id).map_err(|_| Bad("Unknown work log participant."))?;
    }
    check_date(&log["date"])?;
    match log["recordType"].as_str().unwrap_or("recorded") {
        "recorded"
            if log["hours"]
                .as_f64()
                .is_some_and(|n| n >= 1.0 / 60.0 && n.is_finite())
                && !arr(&log["participantIds"]).is_empty()
                && !log["date"].is_null() =>
        {
            Ok(())
        }
        "source-evidence"
            if log["hours"].is_null()
                && log["sourceReference"].as_str().is_some_and(|s| {
                    s.starts_with("https://")
                        && s.parse::<axum::http::Uri>()
                            .is_ok_and(|u| u.host().is_some())
                }) =>
        {
            Ok(())
        }
        _ => Err(Bad(
            "Recorded work requires a date, at least one minute and participants. Source evidence requires an HTTPS source and null hours.",
        )),
    }
}

pub(super) fn evidence<'a>(d: &'a Collections, id: &Value) -> impl Iterator<Item = &'a Value> {
    d["workLogs"]
        .iter()
        .filter(move |log| log["taskId"] == *id && log["recordType"] != "reconstructed")
}

// Check the proposed log set before publishing either a move or a deletion.
fn update_hours(d: &mut Collections, id: &Value) -> Result<()> {
    let mut logs = evidence(d, id).peekable();
    if logs.peek().is_none() && find(d, "tasks", id)?["status"] == "complete" {
        return Err(Conflict("A completed task must retain work evidence."));
    }
    let total: f64 = logs.filter_map(|l| l["hours"].as_f64()).sum();
    let i = d["tasks"]
        .position(id.as_str().ok_or(Missing)?)
        .ok_or(Missing)?;
    rows(d, "tasks")[i]["actualHours"] = json!(total);
    Ok(())
}

fn event(d: &mut Collections, a: &Identity, op: &str, v: &Value) {
    let mut log = v.clone();
    if let Ok(t) = find(d, "tasks", &v["taskId"]) {
        log["projectId"] = t["projectId"].clone();
        log["title"] = t["title"].clone();
        log["subsystemId"] = t["subsystemIds"][0].clone();
    }
    audit(d, a, op, "worklog", &log);
    rows(d, "actions")[0]["memberIds"] = v["participantIds"].clone();
}

pub(super) fn add(d: &mut Collections, a: &Identity, _: &str, mut v: Value) -> Result<Value> {
    validate_extra("workLog", &mut v)?;
    fields(
        &mut v,
        &[
            "submissionId",
            "date",
            "taskId",
            "hours",
            "participantIds",
            "notes",
            "photoUrl",
            "recordType",
            "dateBasis",
            "sourceReference",
        ],
    )?;
    let mut log = json!({"recordType":"recorded","notes":"","photoUrl":""});
    merge(&mut log, v)?;
    let key = log["submissionId"].clone();
    if !key.is_null() {
        if log["recordType"] != "recorded" || text(&log, "submissionId")?.len() > 200 {
            return Err(Bad("Invalid submission ID."));
        }
        if let Some(id) = replay(d, "log", linked(a)?, &key, &log)? {
            return Ok(
                json!({"item":find(d,"workLogs",&id).ok(),"replayed":true,"_existing":true}),
            );
        }
    }
    let original = log.clone();
    validate(d, &mut log)?;
    if log["recordType"] == "source-evidence" {
        reviewer(a)?;
        if let Some(existing) = d["workLogs"].iter().find(|l| {
            l["recordType"] == "source-evidence"
                && l["taskId"] == log["taskId"]
                && l["date"] == log["date"]
                && l["sourceReference"] == log["sourceReference"]
        }) {
            return Ok(json!({"item":existing,"_existing":true}));
        }
    }
    log["id"] = uuid();
    log["createdById"] = json!(a.member_id);
    if !key.is_null() {
        receipt(d, "log", linked(a)?, &key, &original, &log["id"]);
    }
    rows(d, "workLogs").push(log.clone());
    update_hours(d, &log["taskId"])?;
    event(d, a, "create", &log);
    Ok(item(log))
}

fn editable(d: &Collections, a: &Identity, id: &str) -> Result<Value> {
    reviewer(a)?;
    let log = find(d, "workLogs", &json!(id))?;
    if !log["recordType"].is_null() && log["recordType"] != "recorded" {
        return Err(Conflict("Only recorded work can be edited."));
    }
    Ok(log.clone())
}
pub(super) fn edit(d: &mut Collections, a: &Identity, id: &str, mut v: Value) -> Result<Value> {
    validate_extra("workLogPatch", &mut v)?;
    let mut log = editable(d, a, id)?;
    let previous = log["taskId"].clone();
    fields(
        &mut v,
        &[
            "taskId",
            "date",
            "hours",
            "participantIds",
            "notes",
            "photoUrl",
        ],
    )?;
    if v.get("taskId").is_some_and(|target| *target != previous)
        && log["photoUrl"].as_str().is_some_and(|url| !url.is_empty())
        && v["photoUrl"] != ""
    {
        return Err(Conflict(
            "Unlink the work photo before moving this log to another task.",
        ));
    }
    merge(&mut log, v)?;
    validate(d, &mut log)?;
    replace(d, "workLogs", &log)?;
    update_hours(d, &previous)?;
    if previous != log["taskId"] {
        update_hours(d, &log["taskId"])?;
    }
    event(d, a, "update", &log);
    Ok(item(log))
}
pub(super) fn remove(d: &mut Collections, a: &Identity, id: &str, _: Value) -> Result<Value> {
    let log = editable(d, a, id)?;
    shared::remove(d, "workLogs", id)?;
    update_hours(d, &log["taskId"])?;
    event(d, a, "delete", &log);
    Ok(item(log))
}
pub(super) fn reconstruct(d: &mut Collections, a: &Identity, _: &str, v: Value) -> Result<Value> {
    reviewer(a)?;
    if v["acknowledgement"]
        != "I understand these are reconstructed coverage markers, not work evidence."
    {
        return Err(Bad("Reconstruction acknowledgement required."));
    }
    let existing: HashSet<_> = d["workLogs"]
        .iter()
        .filter_map(|l| l["taskId"].as_str())
        .collect();
    let mut logs = vec![];
    for t in d["tasks"]
        .iter()
        .filter(|t| t["id"].as_str().is_some_and(|id| !existing.contains(id)))
    {
        let meeting = arr(&t["scheduleRefs"])
            .iter()
            .filter(|r| r["kind"] == "meeting")
            .find_map(|r| find(d, "meetings", &r["id"]).ok()?["date"].as_str());
        let (basis, date) = [
            ("planned-start", t["startDate"].as_str()),
            ("planned-due", t["dueDate"].as_str()),
            ("meeting-date", meeting),
            (
                "created-at",
                t["createdAt"].as_str().and_then(|s| s.get(..10)),
            ),
        ]
        .into_iter()
        .find(|(_, date)| date.is_some())
        .unwrap_or(("unknown", None));
        logs.push(json!({"id":format!("log-reconstructed-{}",text(t,"id")?),"taskId":t["id"],"recordType":"reconstructed","participantIds":[],"hours":null,"dateBasis":basis,"date":date,"createdById":null,
 "notes":"RECONSTRUCTED COVERAGE MARKER: not evidence of work. Date is inferred. No work duration or participant attribution was recorded."}));
    }
    for log in &logs {
        event(d, a, "create", log)
    }
    rows(d, "workLogs").extend(logs.iter().cloned());
    Ok(json!({"created":logs.len(),"items":logs}))
}
