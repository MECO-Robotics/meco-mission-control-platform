use super::*;
use std::collections::{BTreeSet, HashSet, VecDeque};

fn table(kind: &str) -> Result<&'static str> {
    Ok(match kind {
        "task" | "manufacturing-details" => "tasks",
        "task-dependency" => "taskDependencies",
        "project" => "projects",
        "workstream" => "workstreams",
        "responsible-group" => "responsibleGroups",
        "subsystem" => "subsystems",
        "mechanism" => "mechanisms",
        "part-definition" => "partDefinitions",
        "part-instance" => "partInstances",
        "material" => "materials",
        "vendor" => "vendors",
        "purchase-item" => "purchaseItems",
        "meeting" => "meetings",
        "event" => "events",
        "milestone" => "milestones",
        "qa-request" => "qaRequests",
        "test-result" => "testResults",
        "report" => "reports",
        "artifact" => "artifacts",
        "qa-finding" => "qaFindings",
        "test-finding" => "testFindings",
        "risk" => "risks",
        "design-iteration" => "designIterations",
        _ => return Err(Bad("Unknown target kind.")),
    })
}

pub(crate) fn validate(d: &Collections, v: &Value) -> Result<()> {
    find(d, "projects", &v["projectId"]).map_err(|_| Bad("Invalid evidence project."))?;
    for r in v["targetRefs"]
        .as_array()
        .ok_or(Bad("Provide target references."))?
    {
        let kind = text(r, "kind")?;
        let row = find(d, table(kind)?, &r["id"]).map_err(|_| Bad("Unknown evidence target."))?;
        if kind == "task" && row["projectId"] != v["projectId"] {
            return Err(Bad("Task and evidence project must agree."));
        }
        if kind == "manufacturing-details" && row["manufacturingDetails"].is_null() {
            return Err(Bad("Missing manufacturing details."));
        }
    }
    for id in arr(&v["participantIds"]) {
        find(d, "members", id).map_err(|_| Bad("Unknown participant."))?;
    }
    Ok(())
}

pub(super) fn ensure_detached(d: &Collections, k: &str, id: &Value) -> Result<()> {
    let linked = |r: &Value| r["kind"] == k && r["id"] == *id;
    for table in [
        "artifacts",
        "milestoneRequirements",
        "reports",
        "qaRequests",
        "testResults",
        "qaFindings",
        "testFindings",
        "designIterations",
    ] {
        if d[table]
            .iter()
            .any(|r| arr(&r["targetRefs"]).iter().any(linked))
        {
            return Err(Conflict("Remove linked evidence first."));
        }
    }
    if d["risks"]
        .iter()
        .any(|v| linked(&v["source"]) || arr(&v["relatedTargets"]).iter().any(linked))
    {
        return Err(Conflict("Remove linked risks first."));
    }
    Ok(())
}

pub(super) fn refs(t: &Value) -> Vec<Value> {
    let mut out = vec![json!({"kind":"project","id":t["projectId"]})];
    for (k, field) in [
        ("workstream", "workstreamIds"),
        ("subsystem", "subsystemIds"),
        ("mechanism", "mechanismIds"),
        ("part-instance", "partInstanceIds"),
    ] {
        out.extend(arr(&t[field]).iter().map(|id| json!({"kind":k,"id":id})));
    }
    out.extend(
        arr(&t["scheduleRefs"])
            .iter()
            .filter(|r| r["kind"] == "milestone")
            .cloned(),
    );
    out
}
fn link(t: &Value, k: &str, id: &str) -> Value {
    let key = t["id"].as_str().unwrap_or_default();
    json!({"id":format!("{key}:{k}:{id}"),"taskId":key,"taskTitle":t["title"],"projectId":t["projectId"],"workstreamId":t["workstreamIds"][0],
 "subsystemId":t["subsystemIds"][0].as_str().unwrap_or_default(),"targetType":k,"targetId":id})
}
pub(super) fn links(d: &Collections) -> Vec<Value> {
    let mut result = Vec::new();
    for t in d["tasks"].iter() {
        for r in refs(t) {
            result.push(link(
                t,
                r["kind"].as_str().unwrap_or_default(),
                r["id"].as_str().unwrap_or_default(),
            ))
        }
    }
    for a in d["artifacts"].iter() {
        for r in arr(&a["targetRefs"]) {
            if r["kind"] == "task"
                && let Ok(t) = find(d, "tasks", &r["id"])
            {
                result.push(link(t, "artifact", a["id"].as_str().unwrap_or_default()))
            }
        }
    }
    result
}

// Resolve transitive evidence once, retaining the inspected identities and revision at review time.
pub(super) fn capture(d: &Collections, v: &mut Value, inspected: bool) -> Result<()> {
    let mut pending: VecDeque<_> = arr(&v["targetRefs"]).iter().collect();
    let mut seen = HashSet::new();
    let mut parts = BTreeSet::new();
    let mut definitions = HashSet::new();
    let mut tasks = HashSet::new();
    while let Some(r) = pending.pop_front() {
        let k = text(r, "kind")?;
        let id = text(r, "id")?;
        if !seen.insert((k, id)) {
            continue;
        }
        if k == "part-definition" {
            definitions.insert(id);
            for p in d["partInstances"]
                .iter()
                .filter(|p| p["partDefinitionId"] == id)
            {
                parts.insert(text(p, "id")?);
            }
        }
        if k == "part-instance" {
            parts.insert(id);
        }
        if k == "task" {
            tasks.insert(id);
        }
        if matches!(
            k,
            "qa-request"
                | "report"
                | "test-result"
                | "qa-finding"
                | "test-finding"
                | "artifact"
                | "design-iteration"
        ) {
            if let Ok(parent) = find(d, table(k)?, &r["id"]) {
                pending.extend(arr(&parent["targetRefs"]));
            }
        }
    }
    for t in d["tasks"].iter() {
        let id = text(t, "id")?;
        if tasks.contains(id)
            && let Some(def) = t["manufacturingDetails"]["part"]["partDefinitionId"].as_str()
        {
            definitions.insert(def);
        }
        if tasks.contains(id)
            || t["responsibleGroupId"]
                .as_str()
                .is_some_and(|id| seen.contains(&("responsible-group", id)))
            || refs(t).iter().any(|target| {
                seen.contains(&(
                    target["kind"].as_str().unwrap_or_default(),
                    target["id"].as_str().unwrap_or_default(),
                ))
            })
        {
            parts.extend(arr(&t["partInstanceIds"]).iter().filter_map(Value::as_str));
        }
    }
    for p in d["partInstances"].iter() {
        if parts.contains(text(p, "id")?) {
            definitions.insert(text(p, "partDefinitionId")?);
        }
    }
    let mut revisions = json!({});
    for p in d["partDefinitions"].iter() {
        let id = text(p, "id")?;
        if definitions.contains(id) {
            revisions[id] = p["revision"].clone();
        }
    }
    let ids = json!(parts);
    v["targetRevisions"] = revisions;
    if inspected {
        v["inspectedPartInstanceIds"] = ids;
    }
    Ok(())
}

fn invalidate(d: &mut Collections, before: &Value, after: &Value) -> Result<()> {
    let old = arr(&before["targetRefs"]);
    let new = arr(&after["targetRefs"]);
    if old.len() == new.len() && old.iter().all(|r| new.contains(r)) {
        return Ok(());
    }
    let order = current_order(d);
    for i in 0..d["tasks"].len() {
        let t = &d["tasks"][i];
        let touched = old.iter().chain(new).any(|r| match r["kind"].as_str() {
            Some("task") => r["id"] == t["id"],
            Some("workstream" | "subsystem" | "mechanism" | "part-instance") => refs(t).contains(r),
            _ => false,
        });
        if touched {
            if t["status"] == "complete" {
                return Err(Conflict("Reopen the task before changing its evidence."));
            }
            rows(d, "tasks")[i]["completionScopeReviewOrder"] = json!(order);
        }
    }
    Ok(())
}
fn artifact(d: &mut Collections, a: &Identity, id: Option<&str>, mut v: Value) -> Result<Value> {
    validate_extra(
        if id.is_some() {
            "artifactPatch"
        } else {
            "artifact"
        },
        &mut v,
    )?;
    fields(
        &mut v,
        &[
            "projectId",
            "targetRefs",
            "kind",
            "title",
            "summary",
            "status",
            "uri",
            "updatedAt",
        ],
    )?;
    let old = if let Some(key) = id {
        find(d, "artifacts", &json!(key))?.clone()
    } else {
        Value::Null
    };
    let mut next = if old.is_null() {
        json!({"id":uuid(),"summary":"","status":"draft","uri":"","targetRefs":[]})
    } else {
        old.clone()
    };
    if v.get("updatedAt").is_none() {
        v["updatedAt"] = json!(now());
    }
    merge(&mut next, v)?;
    validate(d, &next)?;
    invalidate(d, &old, &next)?;
    if id.is_some() {
        replace(d, "artifacts", &next)?
    } else {
        rows(d, "artifacts").push(next.clone())
    }
    audit(
        d,
        a,
        if id.is_some() { "update" } else { "create" },
        "artifact",
        &next,
    );
    Ok(item(next))
}
pub(super) fn create(d: &mut Collections, a: &Identity, _: &str, v: Value) -> Result<Value> {
    artifact(d, a, None, v)
}
pub(super) fn patch(d: &mut Collections, a: &Identity, id: &str, v: Value) -> Result<Value> {
    artifact(d, a, Some(id), v)
}
pub(super) fn remove(d: &mut Collections, a: &Identity, id: &str, _: Value) -> Result<Value> {
    ensure_detached(d, "artifact", &json!(id))?;
    if d["tasks"]
        .iter()
        .any(|t| contains(&t["manufacturingDetails"]["fileArtifactIds"], &json!(id)))
    {
        return Err(Conflict("Artifact used by manufacturing."));
    }
    let old = shared::remove(d, "artifacts", id)?;
    invalidate(d, &old, &Value::Null)?;
    audit(d, a, "delete", "artifact", &old);
    Ok(item(old))
}
