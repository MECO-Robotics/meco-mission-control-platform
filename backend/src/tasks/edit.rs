use super::*;

fn reference<'a>(d: &'a Collections, table: &str, id: &Value) -> Result<&'a Value> {
    find(d, table, id).map_err(|_| Bad("Unknown task reference."))
}

const TARGETS: [&str; 4] = [
    "subsystemIds",
    "mechanismIds",
    "partInstanceIds",
    "workstreamIds",
];
fn append(task: &mut Value, k: &str, v: &Value) {
    if !v.is_null() && !contains(&task[k], v) {
        task[k]
            .as_array_mut()
            .expect("normalized targets")
            .push(v.clone())
    }
}
fn normalize(d: &Collections, t: &mut Value) -> Result<()> {
    for k in TARGETS.into_iter().chain(["assigneeIds"]) {
        t[k] = unique(&t[k]);
    }
    if arr(&t["assigneeIds"]).is_empty() {
        let owner = t["ownerId"].clone();
        append(t, "assigneeIds", &owner);
    }
    let mut parents = vec![];
    for id in arr(&t["partInstanceIds"]).to_vec() {
        let p = reference(d, "partInstances", &id)?;
        let loc = &p["location"];
        let (mechanism, subsystem) = if loc["kind"] == "installed" {
            (&loc["mechanismId"], &loc["subsystemId"])
        } else {
            (&p["intendedMechanismId"], &p["intendedSubsystemId"])
        };
        append(t, "mechanismIds", mechanism);
        parents.push(subsystem);
    }
    for id in arr(&t["mechanismIds"]).to_vec() {
        append(
            t,
            "subsystemIds",
            &reference(d, "mechanisms", &id)?["subsystemId"],
        )
    }
    for id in parents {
        append(t, "subsystemIds", id)
    }
    if t["projectId"].is_null() {
        t["projectId"] = reference(d, "subsystems", &t["subsystemIds"][0])?["projectId"].clone();
    }
    Ok(())
}

pub(crate) fn eligible(task: &Value, member: &Value, season: &Value) -> bool {
    let role = member["role"].as_str().unwrap_or_default();
    active(member, season)
        && matches!(role, "student" | "lead" | "mentor" | "unknown")
        && (member["id"] != task["ownerId"] || matches!(role, "student" | "lead"))
        && (member["id"] != task["mentorId"] || role == "mentor")
}

fn validate(d: &Collections, t: &Value, old: &Value) -> Result<()> {
    let p = reference(d, "projects", &t["projectId"])?;
    let ty = reference(d, "workTypes", &t["workTypeId"])?;
    if ty["projectType"] != p["projectType"] || ty["isActive"] != true {
        return Err(Bad("Work type does not belong to this project."));
    }
    if p["projectType"] == "robot" && arr(&t["subsystemIds"]).is_empty() {
        return Err(Bad("Choose a robot subsystem."));
    }
    for (k, table) in [
        ("subsystemIds", "subsystems"),
        ("workstreamIds", "workstreams"),
    ] {
        for id in arr(&t[k]) {
            if reference(d, table, id)?["projectId"] != p["id"] {
                return Err(Bad("Task target belongs to another project."));
            }
        }
    }
    for id in arr(&t["assigneeIds"])
        .iter()
        .chain([&t["ownerId"], &t["mentorId"]])
        .filter(|id| !id.is_null())
    {
        let m = reference(d, "members", id)?;
        if !eligible(t, m, &p["seasonId"]) {
            return Err(Bad("Invalid assignment or season."));
        }
    }
    if !t["responsibleGroupId"].is_null() {
        let g = reference(d, "responsibleGroups", &t["responsibleGroupId"])?;
        if (g["isArchived"] == true && old["responsibleGroupId"] != g["id"])
            || g["seasonId"] != p["seasonId"]
            || (!arr(&g["projectIds"]).is_empty() && !contains(&g["projectIds"], &p["id"]))
            || arr(&g["projectIds"]).iter().any(|id| {
                reference(d, "projects", id)
                    .is_ok_and(|project| project["seasonId"] == g["seasonId"])
                    == false
            })
        {
            return Err(Bad("Invalid responsible group."));
        }
    }
    for r in arr(&t["scheduleRefs"]) {
        reference(
            d,
            match r["kind"].as_str() {
                Some("meeting") => "meetings",
                Some("event") => "events",
                Some("milestone") => "milestones",
                _ => return Err(Bad("Invalid schedule reference.")),
            },
            &r["id"],
        )?;
    }
    let m = &t["manufacturingDetails"];
    if !m.is_null() {
        if p["projectType"] != "robot"
            || ty["code"] != "manufacturing"
            || reference(d, "manufacturingProcesses", &m["processId"])?["isActive"] != true
        {
            return Err(Bad("Choose an active robot manufacturing process."));
        }
        if m["part"]["kind"] == "part-definition" {
            reference(d, "partDefinitions", &m["part"]["partDefinitionId"])?;
        }
        if m["material"]["kind"] == "inventory-material" {
            reference(d, "materials", &m["material"]["materialId"])?;
        }
        for id in arr(&m["fileArtifactIds"]) {
            reference(d, "artifacts", id)?;
        }
    }
    for k in ["startDate", "dueDate"] {
        check_date(&t[k])?;
    }
    Ok(())
}

fn serial(d: &Collections, t: &mut Value) {
    let sub = &t["subsystemIds"][0];
    let n = d["tasks"].next_serial(sub);
    let alias = find(d, "subsystems", sub)
        .map(|s| {
            if let Some(alias) = s["serialAlias"].as_str() {
                return alias.to_owned();
            }
            let name = s["name"].as_str().unwrap_or_default();
            let initials: String = name
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter_map(|w| w.chars().next())
                .take(8)
                .collect();
            if initials.len() >= 2 {
                initials.to_ascii_uppercase()
            } else {
                name.chars()
                    .filter(char::is_ascii_alphanumeric)
                    .take(2)
                    .collect::<String>()
                    .to_ascii_uppercase()
            }
        })
        .unwrap_or_else(|_| "SYS".into());
    t["serialNumber"] = json!(n);
    t["serial"] = json!(format!("T-{alias}{n}"));
}

pub(crate) fn insert(d: &mut Collections, a: &Identity, mut t: Value) -> Result<Value> {
    if t["status"] == "complete" {
        return Err(Conflict("A new task cannot start complete."));
    }
    let mut record = json!({"responsibleGroupId":null,"requestedById":null,"scheduleRefs":[],"manufacturingDetails":null,"photoUrl":"","checklistItems":[],"requiresDocumentation":false,"startDate":t["dueDate"]});
    for k in [
        "operationId",
        "serial",
        "serialNumber",
        "completionScopeReviewOrder",
    ] {
        if let Some(o) = t.as_object_mut() {
            o.remove(k);
        }
    }
    merge(&mut record, t)?;
    merge(
        &mut record,
        json!({"id":uuid(),"createdAt":now(),"actualHours":0,"isBlocked":false,"isWaitingOnDependency":false}),
    )?;
    normalize(d, &mut record)?;
    validate(d, &record, &Value::Null)?;
    serial(d, &mut record);
    rows(d, "tasks").push(record.clone());
    audit(d, a, "create", "task", &record);
    Ok(record)
}
pub(super) fn create(d: &mut Collections, a: &Identity, _: &str, v: Value) -> Result<Value> {
    super::create(d, a, v)
}

fn in_shop(d: &Collections, id: &Value) -> bool {
    d["shopAppointments"].iter().any(|r| {
        r["taskId"] == *id
            && r["withdrawal"].is_null()
            && r["booked"]["end"]
                .as_str()
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .is_some_and(|end| end > chrono::Utc::now())
    })
}

pub(super) fn save(d: &mut Collections, a: &Identity, old: &Value, mut t: Value) -> Result<Value> {
    normalize(d, &mut t)?;
    validate(d, &t, old)?;
    let new = &t["manufacturingDetails"];
    let prev = &old["manufacturingDetails"];
    let moving = t["projectId"] != old["projectId"];
    let changed = |k: &str| new[k] != prev[k];
    if (moving || changed("fulfillmentSource")) && in_shop(d, &old["id"]) {
        return Err(Conflict("Withdraw active shop appointments first."));
    }
    if d["fabricationReleases"]
        .iter()
        .any(|r| r["taskId"] == old["id"])
        && (moving
            || new["fulfillmentSource"] != "outsourced"
            || (changed("part")
                && !(new["part"]["kind"] == "provisional"
                    && prev["part"]["kind"] == "provisional"
                    && new["part"]["partNumber"] == prev["part"]["partNumber"])))
    {
        return Err(Conflict("Released fabrication scope cannot change."));
    }
    if find(d, "taskTravelers", &old["id"]).is_ok()
        && (moving
            || ["fulfillmentSource", "quantity", "part", "processId"]
                .iter()
                .any(|field| changed(field)))
    {
        return Err(Conflict("Cannot change a running batch."));
    }
    let scope_changed = moving
        || t["requiresDocumentation"] != old["requiresDocumentation"]
        || TARGETS.iter().any(|k| {
            let previous = arr(&old[*k]);
            let current = arr(&t[*k]);
            previous.len() != current.len() || current.iter().any(|id| !previous.contains(id))
        });
    if scope_changed {
        t["completionScopeReviewOrder"] = json!(current_order(d));
    }
    let waiting = dependencies::waiting(d, &t);
    if t["status"] == "complete"
        && (old["status"] != "complete" || scope_changed)
        && (t["isBlocked"] == true || waiting || completion(&t, d)["canFinalize"] != true)
    {
        return Err(Conflict(
            "Completion requires current evidence, reviewed QA and no blockers.",
        ));
    }
    t["isWaitingOnDependency"] = json!(t["status"] != "complete" && waiting);
    if t["subsystemIds"][0] != old["subsystemIds"][0] {
        serial(d, &mut t);
    }
    replace(d, "tasks", &t)?;
    audit(d, a, "update", "task", &t);
    let event = &mut rows(d, "actions")[0];
    event["changedFields"] = json!(
        t.as_object()
            .unwrap()
            .keys()
            .filter(|k| old[*k] != t[*k])
            .collect::<Vec<_>>()
    );
    event["beforeJson"] = old.clone();
    event["afterJson"] = t.clone();
    Ok(t)
}

pub(super) fn edit(d: &mut Collections, a: &Identity, id: &str, mut v: Value) -> Result<Value> {
    mentor(a)?;
    trim_fields(&mut v);
    crate::store::validate_command("taskPatch", &v)?;
    let old = find(d, "tasks", &json!(id))?.clone();
    let patch = v.as_object_mut().ok_or(Bad("Expected a patch."))?;
    let edit = patch.remove("dependencyEdit");
    let expected = patch.remove("expected");
    let conditional = expected.is_some();
    if let Some(expected) = expected {
        let mut normalized = old.clone();
        merge(&mut normalized, json!(patch))?;
        normalize(d, &mut normalized)?;
        for k in patch.keys().cloned().collect::<Vec<_>>() {
            let initial = expected.get(&k).ok_or(Bad("Missing original field."))?;
            let current = old.get(&k).cloned().unwrap_or_else(|| {
                if k == "photoUrl" {
                    json!("")
                } else {
                    Value::Null
                }
            });
            if current == normalized[&k] || initial == &patch[&k] {
                patch.remove(&k);
            } else if &current != initial {
                return Err(Conflict("Task changed since editing began."));
            }
        }
    } else if !patch.contains_key("projectId") && !arr(&v["subsystemIds"]).is_empty() {
        v["projectId"] = reference(d, "subsystems", &v["subsystemIds"][0])?["projectId"].clone();
    }
    if let Some(e) = &edit
        && old["status"] != "complete"
    {
        dependencies::apply(d, a, id, e)?;
    }
    let mut t = old.clone();
    let fields = v.as_object().unwrap();
    let text_only = conditional
        && edit.is_none()
        && !fields.is_empty()
        && fields
            .keys()
            .all(|key| matches!(key.as_str(), "title" | "summary"));
    if !fields.is_empty() {
        merge(&mut t, v)?;
        t = save(d, a, &old, t)?;
    }
    if let Some(e) = &edit
        && old["status"] == "complete"
    {
        dependencies::apply(d, a, id, e)?;
    }
    t["isWaitingOnDependency"] = json!(t["status"] != "complete" && dependencies::waiting(d, &t));
    // A plain text edit has one audit event and cannot change dependent tasks.
    // Capture its predecessor inside this command, even in a batched transaction.
    let mut response = item(t);
    if text_only {
        let mut events = d["actions"].iter();
        // The workspace activity list needs metadata, not two more copies of a task photo.
        let action = events
            .next()
            .and_then(Value::as_object)
            .ok_or(ApiError::Internal)?;
        let metadata: serde_json::Map<_, _> = action
            .iter()
            .filter(|(key, _)| !matches!(key.as_str(), "beforeJson" | "afterJson"))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        response["delta"] = json!({
            "action": metadata,
            "previousActionId": events.next().map(|event| &event["id"]),
        });
    }
    Ok(response)
}
pub(super) fn claim(d: &mut Collections, a: &Identity, id: &str, mut v: Value) -> Result<Value> {
    fields(&mut v, &["start"])?;
    if v.get("start").is_some_and(|v| !v.is_boolean()) {
        return Err(Bad("Expected a start flag."));
    }
    let owner = json!(linked(a)?);
    let member = find(d, "members", &owner)?;
    if !matches!(member["role"].as_str(), Some("student" | "lead")) {
        return Err(Forbidden("Only students or leads may claim tasks."));
    }
    let old = find(d, "tasks", &json!(id))?.clone();
    if !old["ownerId"].is_null() && old["ownerId"] != owner {
        return Err(Conflict("Already claimed."));
    }
    let mut t = old.clone();
    t["ownerId"] = owner.clone();
    append(&mut t, "assigneeIds", &owner);
    if v["start"] == true
        && t["status"] != "complete"
        && t["isBlocked"] != true
        && !dependencies::waiting(d, &t)
    {
        t["status"] = json!("in-progress");
    }
    Ok(item(save(d, a, &old, t)?))
}
fn assign(d: &mut Collections, a: &Identity, id: &str, owner: Value) -> Result<Value> {
    let old = find(d, "tasks", &json!(id))?.clone();
    let mut t = old.clone();
    t["assigneeIds"] = json!(
        arr(&old["assigneeIds"])
            .iter()
            .filter(|v| **v != old["ownerId"])
            .collect::<Vec<_>>()
    );
    append(&mut t, "assigneeIds", &owner);
    t["ownerId"] = owner;
    Ok(item(save(d, a, &old, t)?))
}
pub(super) fn release(d: &mut Collections, a: &Identity, id: &str, _: Value) -> Result<Value> {
    if !a.is_mentor() && find(d, "tasks", &json!(id))?["ownerId"] != linked(a)? {
        return Err(Forbidden("Only owners or leads may release tasks."));
    }
    assign(d, a, id, Value::Null)
}
pub(super) fn reassign(d: &mut Collections, a: &Identity, id: &str, mut v: Value) -> Result<Value> {
    mentor(a)?;
    fields(&mut v, &["ownerId"])?;
    let owner = v.get("ownerId").ok_or(Bad("Missing owner."))?;
    if !owner.is_null() {
        text(&v, "ownerId")?;
    }
    assign(d, a, id, owner.clone())
}
pub(super) fn remove(d: &mut Collections, a: &Identity, id: &str, _: Value) -> Result<Value> {
    mentor(a)?;
    let key = json!(id);
    if in_shop(d, &key)
        || [
            "purchaseItems",
            "materialTransactions",
            "fabricationReleases",
        ]
        .iter()
        .any(|k| d[*k].iter().any(|r| r["taskId"] == id))
        || d["taskDependencies"]
            .iter()
            .any(|e| e["kind"] == "task" && e["refId"] == id)
        || d["risks"].iter().any(|r| r["mitigationTaskId"] == id)
        || d["reports"].iter().any(|r| r["followUpTaskId"] == id)
        || ["qaFindings", "testFindings"]
            .iter()
            .any(|k| d[*k].iter().any(|r| r["correctiveTaskId"] == id))
    {
        return Err(Conflict("Remove retained task links first."));
    }
    let ids = std::collections::HashSet::from([id.to_owned()]);
    crate::inventory::detach_targets(d, &[("task", &ids), ("manufacturing-details", &ids)])?;
    for e in d["taskDependencies"].iter().filter(|e| e["taskId"] == id) {
        evidence::ensure_detached(d, "task-dependency", &e["id"])?;
    }
    let mut t = shared::remove(d, "tasks", id)?;
    for table in ["workLogs", "taskDependencies"] {
        rows(d, table).retain(|v| v["taskId"] != id);
    }
    rows(d, "taskTravelers").retain(|v| v["id"] != id);
    t["isWaitingOnDependency"] = json!(false);
    audit(d, a, "delete", "task", &t);
    Ok(item(t))
}
