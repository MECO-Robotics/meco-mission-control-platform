use super::*;
const QUAL: &str = "machineQualifications";
const PAIRS: &str = "machinePairings";
pub(super) fn routes() -> Routes {
    Router::new()
        .route(
            "/api/members/{id}/machine-qualifications",
            read(qualifications).merge(post(qualify)),
        )
        .route(
            "/api/tasks/{id}/machine-pairing",
            read(pairings).merge(post(pair)),
        )
}
fn qualifications(d: &Collections, user: &Identity, key: &str) -> Result<Value> {
    record(d, "members", key)?;
    let items: Vec<_> = records(d, QUAL)
        .iter()
        .filter(|r| r["memberId"] == key)
        .collect();
    Ok(json!({"items":items,"canSign":linked(d,user,REVIEWERS).is_some_and(|a|a["id"]!=key)}))
}
fn latest<'a>(d: &'a Collections, member: &Value, machine: &Value) -> Option<&'a Value> {
    records(d, QUAL)
        .iter()
        .rev()
        .find(|q| q["memberId"] == *member && q["machineId"] == *machine)
}
fn assigned(task: &Value, member: &Value) -> bool {
    task["ownerId"] == *member || list(&task["assigneeIds"]).contains(member)
}
fn pairings(d: &Collections, user: &Identity, key: &str) -> Result<Value> {
    let task = record(d, "tasks", key)?;
    let items: Vec<_> = records(d, PAIRS)
        .iter()
        .filter(|r| r["taskId"] == key)
        .collect();
    let qualifications: Vec<_> = records(d, QUAL)
        .iter()
        .filter(|q| q["memberId"] == task["mentorId"] || assigned(task, &q["memberId"]))
        .collect();
    Ok(
        json!({"items":items,"issue":items.last().and_then(|p|pairing_issue(d,p)),"canSign":linked(d,user,REVIEWERS).is_some(),"qualifications":qualifications}),
    )
}
pub(crate) fn pairing_issue(d: &Collections, p: &Value) -> Option<&'static str> {
    let Some(task) = find(d, "tasks", &p["taskId"]) else {
        return Some("Missing task.");
    };
    let Some(project) = find(d, "projects", &task["projectId"]).filter(|r| {
        r["projectType"] == "robot"
            && task["manufacturingDetails"]["fulfillmentSource"] == "in-house"
    }) else {
        return Some("Choose an in-house robot manufacturing task.");
    };
    let machine = &p["machineId"];
    if !find(d, "materials", machine).is_some_and(|r| r["category"] == "tool") {
        return Some("The machine is unavailable.");
    }
    let operator = &p["operatorId"];
    let supervisor = &p["supervisorId"];
    let eligible = |key: &Value| {
        find(d, "members", key)
            .is_some_and(|r| SHOP.contains(&text(&r["role"])) && active(r, &project["seasonId"]))
    };
    if !eligible(operator) || !assigned(task, operator) {
        return Some("Assign an active operator first.");
    }
    let op = latest(d, operator, machine);
    let sup = latest(d, supervisor, machine);
    if !supervisor.is_null()
        && (!eligible(supervisor)
            || supervisor == operator
            || (!assigned(task, supervisor) && task["mentorId"] != *supervisor)
            || !sup.is_some_and(|q| q["level"] == "independent"))
    {
        return Some("Choose an independently qualified supervisor from the task.");
    }
    if !op.is_some_and(|q| {
        q["level"] == "independent" || (q["level"] == "supervised" && !supervisor.is_null())
    }) {
        return Some("The operator requires a current signoff and any required supervision.");
    }
    if op.map(|q| &q["id"]) != Some(&p["operatorSignoff"])
        || sup.map(|q| &q["id"])
            != p["supervisorSignoff"]
                .as_str()
                .map(|_| &p["supervisorSignoff"])
    {
        return Some("A sign-off changed. Review the pairing before this task uses the machine.");
    }
    None
}
fn qualify(d: &mut Collections, user: &Identity, key: &str, mut v: Value) -> Result<Value> {
    fields(
        &mut v,
        &[
            "operationId",
            "previousId",
            "machineId",
            "level",
            "evidence",
        ],
    )?;
    check(text(&v["evidence"]), 1, 600)?;
    if !matches!(
        text(&v["level"]),
        "exposure" | "supervised" | "independent" | "revoked"
    ) {
        return Err(Bad("Invalid qualification."));
    }
    v["memberId"] = json!(key);
    sign(d, user, QUAL, v)
}
fn pair(d: &mut Collections, user: &Identity, key: &str, mut v: Value) -> Result<Value> {
    fields(
        &mut v,
        &[
            "operationId",
            "previousId",
            "machineId",
            "operatorId",
            "supervisorId",
            "operatorSignoff",
            "supervisorSignoff",
        ],
    )?;
    for k in [
        "operatorId",
        "supervisorId",
        "operatorSignoff",
        "supervisorSignoff",
    ] {
        if k.starts_with("supervisor") && v.get(k) == Some(&Value::Null) {
            continue;
        }
        check(text(&v[k]), 1, 150)?
    }
    v["taskId"] = json!(key);
    sign(d, user, PAIRS, v)
}
fn sign(d: &mut Collections, user: &Identity, table: &str, mut v: Value) -> Result<Value> {
    let reviewer = actor(d, user, REVIEWERS)?;
    for k in ["operationId", "machineId", "previousId"] {
        if k == "previousId" && v.get(k) == Some(&Value::Null) {
            continue;
        }
        check(text(&v[k]), 1, 150)?
    }
    if let Some(old) = records(d, table)
        .iter()
        .find(|r| r["operationId"] == v["operationId"])
    {
        if old["actorId"] == reviewer["id"]
            && v.as_object().unwrap().iter().all(|(k, x)| old[k] == *x)
        {
            return Ok(json!({"item":old}));
        }
        return Err(Conflict("Conflicting machine operation."));
    }
    if table == QUAL {
        let member = find(d, "members", &v["memberId"]).ok_or(Missing)?;
        if reviewer["id"] == member["id"] {
            return Err(Forbidden("An independent reviewer must sign."));
        }
        let previous = latest(d, &member["id"], &v["machineId"]);
        if previous.map_or(&Value::Null, |r| &r["id"]) != &v["previousId"]
            || v["level"] == "revoked" && previous.is_none_or(|r| r["level"] == "revoked")
        {
            return Err(Conflict("Reload the qualification history."));
        }
        v["memberName"] = member["name"].clone();
    } else {
        if records(d, PAIRS)
            .iter()
            .rev()
            .find(|r| r["taskId"] == v["taskId"])
            .map_or(&Value::Null, |r| &r["id"])
            != &v["previousId"]
        {
            return Err(Conflict("Reload the pairing history."));
        }
        if let Some(issue) = pairing_issue(d, &v) {
            return Err(Conflict(issue));
        }
        v["operatorName"] = find(d, "members", &v["operatorId"]).ok_or(Missing)?["name"].clone();
        v["supervisorName"] = find(d, "members", &v["supervisorId"])
            .map(|r| r["name"].clone())
            .unwrap_or_default();
    }
    v["machineName"] = find(d, "materials", &v["machineId"])
        .filter(|r| r["category"] == "tool")
        .ok_or(Missing)?["name"]
        .clone();
    v["id"] = json!(uid());
    v["actorId"] = reviewer["id"].clone();
    v["actorName"] = reviewer["name"].clone();
    v["recordedAt"] = json!(now());
    rows(d, table).push(v.clone());
    Ok(json!({"item":v}))
}
