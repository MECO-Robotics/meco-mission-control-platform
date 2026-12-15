use crate::{
    scope::{field, id},
    store::{Collections, rows},
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

fn values(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
fn find<'a>(d: &'a Collections, table: &str, key: &str) -> Option<&'a Value> {
    d[table].iter().find(|v| id(v) == key)
}

struct Inspection<'a> {
    part: &'a Value,
    revision: &'a Value,
    tasks: HashSet<&'a str>,
}
impl Inspection<'_> {
    fn related(&self, r: &Value) -> bool {
        match field(r, "kind") {
            "task" => self.tasks.contains(id(r)),
            "part-instance" => id(r) == id(self.part),
            _ => false,
        }
    }
    fn targets(&self, r: &Value) -> bool {
        values(&r["targetRefs"]).any(|t| {
            self.related(t)
                || t["kind"] == "part-definition" && t["id"] == self.part["partDefinitionId"]
        })
    }
    fn current(&self, r: &Value) -> bool {
        !self.revision.is_null()
            && &r["targetRevisions"][field(self.part, "partDefinitionId")] == self.revision
            && values(&r["inspectedPartInstanceIds"]).any(|v| v == id(self.part))
    }
    fn cleared(&self, findings: &[&Value], key: &str, source: &Value, order: u64) -> bool {
        let mut linked = false;
        for f in findings.iter().filter(|f| f[key] == source["id"]) {
            linked = true;
            if !values(&f["retests"]).any(|r| {
                r["result"] == "pass"
                    && r["supersedesId"] == source["id"]
                    && r["verificationOrder"].as_u64().is_some_and(|n| n > order)
                    && self.current(r)
            }) {
                return false;
            }
        }
        linked
    }
    fn status(&self, d: &Collections, waiting: bool) -> &'static str {
        if d["risks"].iter().any(|r| {
            r["status"] != "resolved" && values(&r["relatedTargets"]).any(|v| self.related(v))
        }) {
            return "blocked";
        }
        let linked = |table: &str| {
            d[table]
                .iter()
                .filter(|r| self.targets(r))
                .collect::<Vec<_>>()
        };
        let qa = linked("qaFindings");
        let tests = linked("testFindings");
        if qa.iter().chain(&tests).any(|f| f["status"] != "resolved") {
            return "blocked";
        }
        let mut cleared = false;
        let mut pass = false;
        if let Some((n, r)) = d["reports"]
            .iter()
            .filter(|r| {
                r["reportType"] == "qa"
                    && r["status"] == "reviewed"
                    && self.current(r)
                    && self.targets(r)
            })
            .filter_map(|r| Some((r["reviewOrder"].as_u64()?, r)))
            .max_by_key(|(n, _)| *n)
        {
            match field(r, "result") {
                "pass" => pass = true,
                "minor-fix" | "iteration-worthy" => {
                    if !self.cleared(&qa, "reportId", r, n) {
                        return if r["result"] == "minor-fix" {
                            "qa"
                        } else {
                            "blocked"
                        };
                    }
                    cleared = true;
                }
                _ => (),
            }
        }
        let mut latest = HashMap::new();
        for r in d["testResults"]
            .iter()
            .filter(|r| !field(r, "createdAt").is_empty() && self.current(r) && self.targets(r))
        {
            let Some(n) = r["verificationOrder"].as_u64() else {
                continue;
            };
            let entry = latest.entry(field(r, "title")).or_insert((n, r));
            if entry.0 < n {
                *entry = (n, r)
            }
        }
        for (n, r) in latest.into_values() {
            match field(r, "status") {
                "pass" => pass = true,
                "fail" | "blocked" => {
                    if !self.cleared(&tests, "testResultId", r, n) {
                        return "blocked";
                    }
                    cleared = true;
                }
                _ => (),
            }
        }
        // A retest can clear a failure without certifying a new pass.
        if cleared {
            "not-ready"
        } else if pass {
            "ready"
        } else if waiting {
            "qa"
        } else {
            "not-ready"
        }
    }
}
fn matches_iteration(actual: &Value, s: &str) -> bool {
    let Some(n) = actual.as_u64() else {
        return false;
    };
    let Some(s) = s.trim().strip_prefix("iteration") else {
        return false;
    };
    let s = s.trim_start();
    let op = s.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
    let Ok(target) = s[op.len()..].trim().parse::<u64>() else {
        return false;
    };
    let target = target.max(1);
    match op {
        ">" => n > target,
        "<" => n < target,
        ">=" => n >= target,
        "<=" => n <= target,
        "=" | "==" | "" => n == target,
        _ => false,
    }
}
fn normalize(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}
pub fn matches_condition(d: &Collections, r: &Value, t: &Value) -> bool {
    let s = field(r, "conditionValue").trim().to_ascii_lowercase();
    if r["conditionType"] == "custom" {
        return s == "in_scope";
    }
    let Some(row) = (match field(t, "kind") {
        "subsystem" => find(d, "subsystems", id(t)),
        "mechanism" => find(d, "mechanisms", id(t)),
        "part-instance" => find(d, "partInstances", id(t)),
        "artifact" => find(d, "artifacts", id(t)),
        _ => None,
    }) else {
        return false;
    };
    if r["conditionType"] == "iteration" {
        let target = match field(t, "kind") {
            "part-instance" => find(d, "partDefinitions", field(row, "partDefinitionId")),
            "artifact" => None,
            _ => Some(row),
        };
        return target.is_some_and(|v| matches_iteration(&v["iteration"], &s));
    }
    let state = normalize(
        s.split_once('=')
            .filter(|(k, _)| k.trim() == "state")
            .map_or(&s, |(_, v)| v),
    );
    match field(t, "kind") {
        "artifact" => {
            normalize(field(row, "status")) == state
                || row["status"] == "published"
                    && matches!(state.as_str(), "complete" | "qa_passed")
        }
        "part-instance" => normalize(field(row, "readinessStatus")) == state,
        _ => false,
    }
}
fn milestone(d: &Collections, m: &Value) -> &'static str {
    if d["risks"].iter().any(|r| {
        r["status"] != "resolved"
            && values(&r["relatedTargets"]).any(|t| match field(t, "kind") {
                "milestone" => id(t) == id(m),
                "project" => values(&m["projectIds"]).any(|p| p == id(t)),
                _ => false,
            })
    }) {
        return "blocked";
    }
    let mut verified = false;
    let mut qa = false;
    for r in d["milestoneRequirements"]
        .iter()
        .filter(|r| r["milestoneId"] == id(m) && r["required"] == true)
    {
        if values(&r["targetRefs"]).next().is_none() {
            return "not-ready";
        }
        verified |= r["conditionType"] != "custom";
        for t in values(&r["targetRefs"]) {
            if !matches_condition(d, r, t) {
                return "not-ready";
            }
            qa |= t["kind"] == "part-instance"
                && find(d, "partInstances", id(t)).is_some_and(|v| v["readinessStatus"] == "qa");
        }
    }
    if !verified {
        "not-ready"
    } else if qa {
        "qa"
    } else {
        "ready"
    }
}
fn update(d: &mut Collections, table: &str, status: impl Fn(&Collections, &Value) -> &'static str) {
    let changes = d[table]
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let next = status(d, v);
            (v["readinessStatus"] != next).then_some((i, next))
        })
        .collect::<Vec<_>>();
    for (i, next) in changes {
        rows(d, table)[i]["readinessStatus"] = next.into()
    }
}
fn waiting_for_qa(task: &Value) -> bool {
    task["status"] == "waiting-for-qa"
}

pub fn refresh(d: &mut Collections, old: Option<&Collections>) {
    let changed = |table: &str| old.is_none_or(|old| !d[table].same(&old[table]));
    let removed = old.and_then(|old| {
        d["tasks"]
            .single_removal(&old["tasks"])
            .map(|i| &old["tasks"][i])
    });
    let parts = old.is_none_or(|old| {
        if let Some(task) = removed {
            return values(&task["partInstanceIds"]).next().is_some();
        }
        let tasks = &d["tasks"];
        let before = &old["tasks"];
        if tasks.single_append(before) {
            return values(&tasks[before.len()]["partInstanceIds"])
                .next()
                .is_some();
        }
        // Inspection only depends on linked task identities and whether any await QA.
        tasks.fields_changed(before, &["id", "partInstanceIds"])
            || (!tasks.same(before)
                && tasks.iter().enumerate().any(|(i, task)| {
                    !tasks.unchanged(before, i)
                        && values(&task["partInstanceIds"]).next().is_some()
                        && waiting_for_qa(task) != waiting_for_qa(&before[i])
                }))
    }) || [
        "risks",
        "qaFindings",
        "testFindings",
        "reports",
        "testResults",
        "partDefinitions",
        "partInstances",
    ]
    .into_iter()
    .any(changed);
    let milestones = parts
        || [
            "milestones",
            "milestoneRequirements",
            "artifacts",
            "mechanisms",
            "subsystems",
        ]
        .into_iter()
        .any(changed);
    let dependencies = milestones
        || changed("taskDependencies")
        || old.is_some_and(|old| {
            if let Some(task) = removed {
                return d["taskDependencies"]
                    .iter()
                    .any(|edge| edge["kind"] == "task" && edge["refId"] == task["id"]);
            }
            d["tasks"].fields_changed(
                &old["tasks"],
                &["status", "isBlocked", "isWaitingOnDependency"],
            )
        });
    if parts {
        let tasks = d["tasks"].clone();
        let mut index: HashMap<&str, Vec<&Value>> = HashMap::new();
        for task in tasks.iter() {
            for key in values(&task["partInstanceIds"]).filter_map(Value::as_str) {
                index.entry(key).or_default().push(task)
            }
        }
        update(d, "partInstances", |d, part| {
            let linked = index.get(id(part)).into_iter().flatten();
            let revision = find(d, "partDefinitions", field(part, "partDefinitionId"))
                .map_or(&Value::Null, |v| &v["revision"]);
            Inspection {
                part,
                revision,
                tasks: linked.clone().map(|t| id(t)).collect(),
            }
            .status(d, linked.into_iter().any(|t| waiting_for_qa(t)))
        });
    }
    if milestones {
        update(d, "milestones", milestone)
    }
    if dependencies {
        crate::tasks::refresh_waiting(d, old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use serde_json::json;

    #[test]
    fn task_status_refresh_matches_full_refresh_and_clears_waiting_owners() {
        let mut data = Store::tutorial().unwrap().read().unwrap().data.clone();
        let last = data["tasks"].len() - 1;
        let target = data["tasks"][last]["id"].clone();
        rows(&mut data, "tasks")[last]["partInstanceIds"] = json!(["test-part"]);
        rows(&mut data, "tasks")[last]["status"] = json!("not-started");
        rows(&mut data, "tasks")[0]["status"] = json!("in-progress");
        rows(&mut data, "tasks")[1]["status"] = json!("in-progress");
        rows(&mut data, "partInstances").push(json!({"id":"test-part"}));
        data.insert("risks".into(), Default::default());
        data.insert("taskDependencies".into(), vec![
            json!({"kind":"task","taskId":data["tasks"][0]["id"],"refId":target,"requiredState":"complete","dependencyType":"hard"}),
            json!({"kind":"part-instance","taskId":data["tasks"][1]["id"],"refId":"test-part","requiredCondition":{"kind":"derived-readiness","value":"qa"},"dependencyType":"hard"}),
        ].into());
        refresh(&mut data, None);
        for status in ["complete", "waiting-for-qa", "in-progress"] {
            let before = data.clone();
            rows(&mut data, "tasks")[last]["status"] = json!(status);
            let mut expected = data.clone();
            refresh(&mut expected, None);
            refresh(&mut data, Some(&before));
            assert_eq!(
                data["tasks"][0]["isWaitingOnDependency"],
                status != "complete"
            );
            assert_eq!(
                data["tasks"][1]["isWaitingOnDependency"],
                status != "waiting-for-qa"
            );
            assert_eq!(data, expected);
        }
    }
}
