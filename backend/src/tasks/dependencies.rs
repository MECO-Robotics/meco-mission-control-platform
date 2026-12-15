use super::*;
use std::collections::HashSet;

fn readiness(current: &Value, required: &Value) -> bool {
    let levels = ["not-ready", "blocked", "qa", "ready"];
    let index = |s: &Value| levels.iter().position(|name| s == *name);
    matches!((index(current),index(required)),(Some(a),Some(b)) if a>=b)
}
pub(super) fn satisfied(d: &Collections, e: &Value) -> bool {
    if e["dependencyType"] == "soft" {
        return true;
    }
    let target = |k: &str| find(d, k, &e["refId"]);
    match e["kind"].as_str() {
        Some("task") => target("tasks").is_ok_and(|t| t["status"] == e["requiredState"]),
        Some("milestone") => target("milestones")
            .is_ok_and(|m| readiness(&m["readinessStatus"], &e["requiredState"])),
        Some("part-instance") => target("partInstances").is_ok_and(|p| {
            let c = &e["requiredCondition"];
            if c["kind"] == "physical-location" {
                p["location"]["kind"] == c["value"]
            } else {
                readiness(&p["readinessStatus"], &c["value"])
            }
        }),
        _ => false,
    }
}
pub(super) fn waiting(d: &Collections, t: &Value) -> bool {
    d["taskDependencies"]
        .iter()
        .any(|e| e["taskId"] == t["id"] && !satisfied(d, e))
}
pub(crate) fn refresh_waiting(d: &mut Collections) {
    let waiting: HashSet<String> = d["taskDependencies"]
        .iter()
        .filter(|e| !satisfied(d, e))
        .filter_map(|e| e["taskId"].as_str().map(str::to_owned))
        .collect();
    let is_waiting = |t: &Value| {
        t["status"] != "complete" && t["id"].as_str().is_some_and(|id| waiting.contains(id))
    };
    let blocked: HashSet<String> = d["risks"]
        .iter()
        .filter(|r| r["blocksWork"] == true && r["status"] != "resolved")
        .flat_map(|r| arr(&r["relatedTargets"]))
        .filter(|r| r["kind"] == "task")
        .filter_map(|r| r["id"].as_str().map(str::to_owned))
        .collect();
    let is_blocked = |t: &Value| t["id"].as_str().is_some_and(|id| blocked.contains(id));
    if d["tasks"]
        .iter()
        .any(|t| t["isWaitingOnDependency"] != is_waiting(t) || t["isBlocked"] != is_blocked(t))
    {
        for t in rows(d, "tasks") {
            t["isWaitingOnDependency"] = json!(is_waiting(t));
            t["isBlocked"] = json!(is_blocked(t));
        }
    }
}

fn cycle(d: &Collections, task: &str, target: &str) -> bool {
    let mut stack = vec![target];
    let mut visited = HashSet::new();
    while let Some(id) = stack.pop() {
        if id == task {
            return true;
        }
        if visited.insert(id) {
            stack.extend(
                d["taskDependencies"]
                    .iter()
                    .filter(|e| {
                        e["taskId"] == id && e["kind"] == "task" && e["dependencyType"] == "hard"
                    })
                    .filter_map(|e| e["refId"].as_str()),
            )
        }
    }
    false
}
fn diff(saved: &[Value], wanted: &[Value]) -> (Vec<Value>, Vec<Value>) {
    let mut left = saved.to_vec();
    let mut added = Vec::new();
    for desired in wanted {
        if let Some(i) = left.iter().position(|e| {
            let mut fields = e.clone();
            if let Some(o) = fields.as_object_mut() {
                o.remove("id");
                o.remove("createdAt");
            }
            fields == *desired
        }) {
            left.remove(i);
        } else {
            added.push(desired.clone())
        }
    }
    (left, added)
}
pub(super) fn apply(d: &mut Collections, user: &Identity, id: &str, edit: &Value) -> Result<()> {
    let before = arr(&edit["before"]);
    let after = arr(&edit["after"]);
    if before.iter().chain(after).any(|e| e["taskId"] != id) {
        return Err(Bad("Invalid dependency owner."));
    }
    let existing: Vec<_> = d["taskDependencies"]
        .iter()
        .filter(|e| e["taskId"] == id)
        .cloned()
        .collect();
    let (mut removed, added) = diff(&existing, after);
    if removed.is_empty() && added.is_empty() {
        return Ok(());
    }
    if diff(&existing, before) != (vec![], vec![]) {
        return Err(Conflict("Dependencies changed. Refresh to continue."));
    }
    let complete = find(d, "tasks", &json!(id))?["status"] == "complete";
    let mut changes = vec![];
    for mut edge in added {
        let table = match edge["kind"].as_str() {
            Some("task") => {
                let target = text(&edge, "refId")?;
                if id == target || (edge["dependencyType"] == "hard" && cycle(d, id, target)) {
                    return Err(Bad("Circular task dependency."));
                }
                "tasks"
            }
            Some("milestone") => "milestones",
            Some("part-instance") => "partInstances",
            _ => return Err(Bad("Invalid dependency type.")),
        };
        find(d, table, &edge["refId"]).map_err(|_| Bad("Unknown dependency target."))?;
        if complete && !satisfied(d, &edge) {
            return Err(Conflict(
                "Reopen the task before adding an unresolved dependency.",
            ));
        }
        let op = if let Some(i) = removed
            .iter()
            .position(|e| e["kind"] == edge["kind"] && e["refId"] == edge["refId"])
        {
            let old = removed.remove(i);
            edge["id"] = old["id"].clone();
            edge["createdAt"] = old["createdAt"].clone();
            "update"
        } else {
            edge["id"] = uuid();
            edge["createdAt"] = json!(now());
            "create"
        };
        changes.push((op, edge));
    }
    for e in removed {
        evidence::ensure_detached(d, "task-dependency", &e["id"])?;
        shared::remove(d, "taskDependencies", text(&e, "id")?)?;
        audit(d, user, "delete", "task-dependency", &e);
    }
    for (op, e) in changes {
        if op == "update" {
            replace(d, "taskDependencies", &e)?;
        } else {
            rows(d, "taskDependencies").push(e.clone())
        }
        audit(d, user, op, "task-dependency", &e);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn soft_edges_do_not_form_hard_cycles() {
        let mut d = Collections::new();
        d.insert(
            "taskDependencies".into(),
            vec![
                json!({"kind":"task","taskId":"A","refId":"B","dependencyType":"hard"}),
                json!({"kind":"task","taskId":"B","refId":"C","dependencyType":"soft"}),
            ]
            .into(),
        );
        assert!(cycle(&d, "B", "A"));
        assert!(!cycle(&d, "C", "A"));
    }
}
