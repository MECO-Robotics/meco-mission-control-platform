use super::*;
use crate::scope::{field, id};
use std::collections::{HashMap, HashSet};

fn readiness(current: &Value, required: &Value) -> bool {
    let levels = ["not-ready", "blocked", "qa", "ready"];
    let index = |s: &Value| levels.iter().position(|name| s == *name);
    matches!((index(current),index(required)),(Some(a),Some(b)) if a>=b)
}
const TARGETS: [(&str, &str); 3] = [
    ("task", "tasks"),
    ("milestone", "milestones"),
    ("part-instance", "partInstances"),
];

fn meets(edge: &Value, target: Option<&Value>) -> bool {
    if edge["dependencyType"] == "soft" {
        return true;
    }
    let Some(row) = target else { return false };
    match field(edge, "kind") {
        "task" => row["status"] == edge["requiredState"],
        "milestone" => readiness(&row["readinessStatus"], &edge["requiredState"]),
        "part-instance" => {
            let condition = &edge["requiredCondition"];
            match field(condition, "kind") {
                "physical-location" => row["location"]["kind"] == condition["value"],
                "derived-readiness" => readiness(&row["readinessStatus"], &condition["value"]),
                _ => false,
            }
        }
        _ => false,
    }
}
pub(super) fn satisfied(d: &Collections, edge: &Value) -> bool {
    let target = TARGETS
        .iter()
        .find(|(kind, _)| edge["kind"] == *kind)
        .and_then(|(_, table)| find(d, table, &edge["refId"]).ok());
    meets(edge, target)
}

// Batch checks index each target once instead of scanning a collection for every edge.
fn unresolved(d: &Collections) -> impl Iterator<Item = &Value> {
    let mut index = HashMap::new();
    if !d["taskDependencies"].is_empty() {
        for (kind, table) in TARGETS {
            index.extend(d[table].iter().map(|v| ((kind, id(v)), v)));
        }
    }
    d["taskDependencies"].iter().filter(move |e| {
        let target = index.get(&(field(e, "kind"), field(e, "refId"))).copied();
        !meets(e, target)
    })
}

pub(crate) fn protect_completion(before: &Collections, after: &Collections) -> Result<()> {
    if after["taskDependencies"].is_empty()
        || (Arc::ptr_eq(&before["taskDependencies"], &after["taskDependencies"])
            && TARGETS
                .iter()
                .all(|(_, table)| Arc::ptr_eq(&before[*table], &after[*table])))
    {
        return Ok(());
    }
    let completed: HashSet<_> = after["tasks"]
        .iter()
        .filter(|t| t["status"] == "complete")
        .map(id)
        .collect();
    let mut blocked: HashSet<_> = unresolved(after)
        .filter(|e| completed.contains(field(e, "taskId")))
        .map(|e| (field(e, "taskId"), id(e)))
        .collect();
    if blocked.is_empty() {
        return Ok(());
    }
    // An existing unsatisfied edge on a previously completed task must not freeze unrelated edits.
    let previous: HashSet<_> = before["tasks"]
        .iter()
        .filter(|t| t["status"] == "complete")
        .map(id)
        .collect();
    for edge in unresolved(before) {
        let owner = field(edge, "taskId");
        if previous.contains(owner) {
            blocked.remove(&(owner, id(edge)));
        }
    }
    if !blocked.is_empty() {
        return Err(Conflict(
            "Reopen the completed task before invalidating its hard dependencies.",
        ));
    }
    Ok(())
}
pub(super) fn waiting(d: &Collections, t: &Value) -> bool {
    unresolved(d).any(|e| e["taskId"] == t["id"])
}
pub(crate) fn refresh_waiting(d: &mut Collections) {
    let waiting: HashSet<String> = unresolved(d)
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
    let mut graph: HashMap<&str, Vec<&str>> = HashMap::new();
    for edge in d["taskDependencies"]
        .iter()
        .filter(|e| e["kind"] == "task" && e["dependencyType"] == "hard")
    {
        graph
            .entry(field(edge, "taskId"))
            .or_default()
            .push(field(edge, "refId"));
    }
    let mut stack = vec![target];
    let mut visited = HashSet::new();
    while let Some(node) = stack.pop() {
        if node == task {
            return true;
        }
        if visited.insert(node)
            && let Some(next) = graph.get(node)
        {
            stack.extend(next.iter().copied());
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
