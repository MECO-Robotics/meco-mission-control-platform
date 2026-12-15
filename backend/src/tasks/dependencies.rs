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

// Imports have no task index yet. Resolve their references in one sweep.
fn referenced<'a>(
    table: &'a crate::store::Rows,
    mut needed: HashSet<&'a str>,
) -> HashMap<&'a str, &'a Value> {
    let mut found = HashMap::new();
    if table.has_index() {
        for key in needed {
            if let Some(i) = table.position(key) {
                found.insert(key, &table[i]);
            }
        }
    } else {
        for row in table.iter() {
            if needed.is_empty() {
                break;
            }
            let key = id(row);
            if needed.remove(key) {
                found.insert(key, row);
            }
        }
    }
    found
}

fn unresolved<'a>(d: &'a Collections, owner: Option<&Value>) -> impl Iterator<Item = &'a Value> {
    let edges: Vec<_> = d["taskDependencies"]
        .iter()
        .filter(|e| owner.is_none_or(|key| &e["taskId"] == key) && e["dependencyType"] != "soft")
        .collect();
    let mut index = HashMap::new();
    for (kind, table) in TARGETS {
        let needed: HashSet<_> = edges
            .iter()
            .filter(|e| e["kind"] == kind)
            .map(|e| field(e, "refId"))
            .collect();
        if !needed.is_empty() {
            for (key, row) in referenced(&d[table], needed) {
                index.insert((kind, key), row);
            }
        }
    }
    edges.into_iter().filter(move |e| {
        let target = index.get(&(field(e, "kind"), field(e, "refId"))).copied();
        !meets(e, target)
    })
}

fn blocked_completed(d: &Collections) -> HashSet<(&str, &str)> {
    let pending: Vec<_> = unresolved(d, None)
        .map(|edge| (field(edge, "taskId"), id(edge)))
        .collect();
    let owners = referenced(&d["tasks"], pending.iter().map(|&(key, _)| key).collect());
    pending
        .into_iter()
        .filter(|(owner, _)| owners.get(owner).is_some_and(|t| t["status"] == "complete"))
        .collect()
}

pub(crate) fn protect_completion(before: &Collections, after: &Collections) -> Result<()> {
    if after["taskDependencies"].is_empty()
        || (before["taskDependencies"].same(&after["taskDependencies"])
            && !after["tasks"].fields_changed(&before["tasks"], &["id", "status"])
            && TARGETS
                .iter()
                .filter(|(_, table)| *table != "tasks")
                .all(|(_, table)| before[*table].same(&after[*table])))
    {
        return Ok(());
    }
    let blocked = blocked_completed(after);
    // An existing unsatisfied edge on a previously completed task must not freeze unrelated edits.
    if !blocked.is_empty() && !blocked.is_subset(&blocked_completed(before)) {
        return Err(Conflict(
            "Reopen the completed task before invalidating its hard dependencies.",
        ));
    }
    Ok(())
}
pub(super) fn waiting(d: &Collections, t: &Value) -> bool {
    unresolved(d, Some(&t["id"])).next().is_some()
}
pub(crate) fn refresh_waiting(d: &mut Collections, old: Option<&Collections>) {
    let waiting: HashSet<String> = unresolved(d, None)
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
    let tasks = &d["tasks"];
    let update = |i: usize| {
        let task = &tasks[i];
        let waiting = is_waiting(task);
        let blocked = is_blocked(task);
        (task["isWaitingOnDependency"] != waiting || task["isBlocked"] != blocked)
            .then_some((i, waiting, blocked))
    };
    // With stable risks, edges and IDs, only modified tasks and dependency
    // owners can change flags. Include owners whose last blocker just cleared.
    let updates: Vec<_> = if let Some(before) = old
        && tasks.has_index()
        && d["risks"].same(&before["risks"])
        && d["taskDependencies"].same(&before["taskDependencies"])
        && (tasks.single_append(&before["tasks"])
            || !tasks.fields_changed(&before["tasks"], &["id"]))
    {
        let mut affected: HashSet<_> = d["taskDependencies"]
            .iter()
            .filter_map(|e| tasks.position(field(e, "taskId")))
            .collect();
        affected.extend((0..tasks.len()).filter(|&i| !tasks.unchanged(&before["tasks"], i)));
        affected.into_iter().filter_map(update).collect()
    } else {
        (0..tasks.len()).filter_map(update).collect()
    };
    for (i, waiting, blocked) in updates {
        let task = &mut rows(d, "tasks")[i];
        task["isWaitingOnDependency"] = json!(waiting);
        task["isBlocked"] = json!(blocked);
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
    fn single_and_batch_waiting_resolve_only_matching_kinds_and_owners() {
        let mut d = Collections::new();
        for (table, items) in [
            (
                "tasks",
                vec![
                    json!({"id":"shared","status":"complete"}),
                    json!({"id":"other"}),
                ],
            ),
            (
                "milestones",
                vec![json!({"id":"shared","readinessStatus":"blocked"})],
            ),
            (
                "taskDependencies",
                vec![
                    json!({"kind":"task","taskId":"other","refId":"shared","dependencyType":"hard","requiredState":"complete"}),
                    json!({"kind":"task","taskId":"other","refId":"missing","dependencyType":"soft"}),
                    json!({"kind":"milestone","taskId":"A","refId":"shared","dependencyType":"hard","requiredState":"ready"}),
                    json!({"kind":"task","taskId":"B","refId":"missing","dependencyType":"hard"}),
                ],
            ),
        ] {
            d.insert(table.into(), items.into());
        }
        for (owner, expected) in [("other", false), ("A", true), ("B", true), ("none", false)] {
            assert_eq!(waiting(&d, &json!({"id":owner})), expected);
            assert_eq!(unresolved(&d, None).any(|e| e["taskId"] == owner), expected);
        }
    }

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
