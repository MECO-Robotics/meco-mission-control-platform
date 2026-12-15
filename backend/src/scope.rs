use crate::{ApiError, Result, store::Workspace};
use serde::{Deserialize, ser::SerializeMap};
use serde_json::{
    Value,
    value::{RawValue, to_raw_value},
};
use std::collections::{HashMap, HashSet};

#[derive(Default, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    #[serde(default, deserialize_with = "scope_id")]
    pub season_id: Option<String>,
    #[serde(default, deserialize_with = "scope_id")]
    pub project_id: Option<String>,
    #[serde(default, deserialize_with = "scope_id")]
    pub person_id: Option<String>,
}
fn scope_id<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(input)?.and_then(|value| {
        let id = value.trim();
        (!id.is_empty()).then(|| id.to_owned())
    }))
}

type Ids<'a> = HashSet<&'a str>;
fn field<'a>(r: &'a Value, k: &str) -> &'a str {
    r[k].as_str().unwrap_or_default()
}
fn id(r: &Value) -> &str {
    field(r, "id")
}
fn array<'a>(r: &'a Value, k: &str) -> &'a [Value] {
    r[k].as_array().map(Vec::as_slice).unwrap_or_default()
}
fn contains(r: &Value, k: &str, key: &str) -> bool {
    array(r, k).iter().any(|v| v == key)
}
fn links(r: &Value, k: &str, ids: &Ids) -> bool {
    let values = array(r, k);
    values.is_empty()
        || values
            .iter()
            .any(|v| v.as_str().is_some_and(|s| ids.contains(s)))
}
fn ids<'a>(rows: &'a [Value], test: impl Fn(&Value) -> bool) -> Ids<'a> {
    rows.iter().filter(|r| test(r)).map(id).collect()
}

// Group tasks that have identical scope criteria. Eligibility depends on the
// current projects and subsystems, so only the criteria are indexed at write time.
pub struct TaskIndex {
    by_id: HashMap<String, usize>,
    encoded: Vec<Box<RawValue>>,
    group_for_task: Vec<usize>,
    representatives: Vec<usize>,
}

impl TaskIndex {
    pub fn new(tasks: &[Value]) -> Result<Self> {
        let mut index = Self {
            by_id: HashMap::with_capacity(tasks.len()),
            encoded: Vec::with_capacity(tasks.len()),
            group_for_task: Vec::with_capacity(tasks.len()),
            representatives: Vec::new(),
        };
        let mut groups = HashMap::new();
        for (i, t) in tasks.iter().enumerate() {
            if id(t).is_empty() {
                return Err(ApiError::bad("Missing task ID."));
            }
            index.by_id.insert(id(t).to_owned(), i);
            let criteria = (field(t, "projectId"), array(t, "subsystemIds"));
            let group = groups.entry(criteria).or_insert_with(|| {
                index.representatives.push(i);
                index.representatives.len() - 1
            });
            index.group_for_task.push(*group);
            index.encoded.push(to_raw_value(t)?);
        }
        Ok(index)
    }

    fn eligible_groups(&self, tasks: &[Value], projects: &Ids, subsystems: &Ids) -> Vec<bool> {
        self.representatives
            .iter()
            .map(|&i| {
                let task = &tasks[i];
                projects.contains(field(task, "projectId"))
                    && links(task, "subsystemIds", subsystems)
            })
            .collect()
    }

    fn selected(&self, groups: &[bool]) -> Vec<&RawValue> {
        // Traverse in document order, even for interleaved projects.
        self.group_for_task
            .iter()
            .enumerate()
            .filter(|&(_, &group)| groups[group])
            .map(|(i, _)| self.encoded[i].as_ref())
            .collect()
    }
}

pub struct Scope<'a> {
    ws: &'a Workspace,
    query: &'a Selection,
    projects: Ids<'a>,
    subsystems: Ids<'a>,
    mechanisms: Ids<'a>,
    parts: Ids<'a>,
    milestones: Ids<'a>,
    task_groups: Vec<bool>,
    restricted: bool,
}

impl<'a> Scope<'a> {
    pub fn new(ws: &'a Workspace, q: &'a Selection) -> Self {
        let d = &ws.data;
        let season = q.season_id.as_deref();
        let project = q.project_id.as_deref();
        let mut projects = ids(&d["projects"], |p| {
            season.is_none_or(|s| p["seasonId"] == s)
        });
        let chosen = project.filter(|p| projects.contains(p));
        if let Some(key) = chosen {
            projects.retain(|p| *p == key);
        }
        let subsystems = ids(&d["subsystems"], |s| {
            projects.contains(field(s, "projectId"))
        });
        let mechanisms = ids(&d["mechanisms"], |m| {
            subsystems.contains(field(m, "subsystemId"))
        });
        let parts = ids(&d["partInstances"], |p| {
            let loc = &p["location"];
            let (sub, mech) = if loc["kind"] == "installed" {
                (field(loc, "subsystemId"), field(loc, "mechanismId"))
            } else {
                (
                    field(p, "intendedSubsystemId"),
                    field(p, "intendedMechanismId"),
                )
            };
            subsystems.contains(sub) && (mech.is_empty() || mechanisms.contains(mech))
        });
        let task_groups = ws
            .tasks
            .eligible_groups(&d["tasks"], &projects, &subsystems);
        let mut scope = Self {
            ws,
            query: q,
            task_groups,
            projects,
            subsystems,
            mechanisms,
            parts,
            milestones: Ids::new(),
            restricted: season.is_some() || chosen.is_some(),
        };
        scope.milestones = ids(&d["milestones"], |m| scope.schedule(m));
        scope
    }
    fn schedule(&self, r: &Value) -> bool {
        self.query.season_id.as_deref().is_none_or(|s| {
            r["seasonId"]
                .as_str()
                .map_or_else(|| !array(r, "projectIds").is_empty(), |id| id == s)
        }) && links(r, "projectIds", &self.projects)
    }
    pub fn in_project(&self, r: &Value) -> bool {
        self.projects.contains(field(r, "projectId"))
    }
    fn task(&self, key: &str) -> Option<&'a Value> {
        let i = *self.ws.tasks.by_id.get(key)?;
        self.task_groups[self.ws.tasks.group_for_task[i]].then(|| &self.ws.data["tasks"][i])
    }
    fn requirement_target(&self, kind: &str, key: &str) -> bool {
        match kind {
            "project" => self.projects.contains(key),
            "subsystem" => self.subsystems.contains(key),
            "mechanism" => self.mechanisms.contains(key),
            "part-instance" => self.parts.contains(key),
            "artifact" => self.ws.data["artifacts"]
                .iter()
                .any(|a| id(a) == key && self.in_project(a)),
            _ => true,
        }
    }
    pub fn dependency(&self, e: &Value) -> bool {
        if self.task(field(e, "taskId")).is_none() {
            return false;
        }
        let key = field(e, "refId");
        let kind = field(e, "kind");
        if !self.restricted {
            return true;
        }
        let visible = match kind {
            "milestone" => self.milestones.contains(key),
            "task" => self.task(key).is_some(),
            "part-instance" => self.parts.contains(key),
            _ => false,
        };
        if visible {
            return true;
        }
        // An unresolved prerequisite stays visible even when its target is out of scope.
        if e["dependencyType"] == "soft" {
            return false;
        }
        let d = &self.ws.data;
        if kind == "task" {
            return self
                .ws
                .tasks
                .by_id
                .get(key)
                .is_none_or(|&i| d["tasks"][i]["status"] != e["requiredState"]);
        }
        let rows = if kind == "milestone" {
            &d["milestones"]
        } else {
            &d["partInstances"]
        };
        let Some(record) = rows.iter().find(|r| id(r) == key) else {
            return true;
        };
        let cond = &e["requiredCondition"];
        if cond["kind"] == "physical-location" {
            return record["location"]["kind"] != cond["value"];
        }
        let rank = |s: &str| {
            ["not-ready", "blocked", "qa", "ready"]
                .iter()
                .position(|&v| v == s)
        };
        let state = if kind == "milestone" {
            field(e, "requiredState")
        } else {
            field(cond, "value")
        };
        rank(field(record, "readinessStatus")) < rank(state)
    }
}

pub fn bootstrap(ws: &Workspace, q: &Selection) -> Result<Vec<u8>> {
    let scope = Scope::new(ws, q);
    let d = &ws.data;
    let season = q.season_id.as_deref();
    let person = q.person_id.as_deref();
    let within = |r: &Value| season.is_none_or(|s| r["seasonId"] == s);
    let active = |r: &Value| within(r) || season.is_some_and(|s| contains(r, "activeSeasonIds", s));
    let members = season.map(|_| ids(&d["members"], active));
    let dates = d["seasons"].iter().find(|r| Some(id(r)) == season);
    let types: Ids = d["projects"]
        .iter()
        .filter(|p| scope.projects.contains(id(p)))
        .map(|p| field(p, "projectType"))
        .collect();
    let work_types = ids(&d["workTypes"], |t| types.contains(field(t, "projectType")));
    let mut groups = Vec::new();
    for group in d["responsibleGroups"]
        .iter()
        .filter(|r| within(r) && links(r, "projectIds", &scope.projects))
    {
        let mut group = group.clone();
        if let Some(keys) = group["workTypeIds"].as_array_mut() {
            keys.retain(|v| v.as_str().is_some_and(|k| work_types.contains(k)))
        }
        groups.push(group);
    }
    let include = |name: &str, r: &Value| match name {
        "seasons" => season.is_none_or(|s| id(r) == s),
        "projects" => within(r),
        "workTypes" => work_types.contains(id(r)),
        "members" | "partDefinitions" => active(r),
        "subsystems" => scope.subsystems.contains(id(r)),
        "mechanisms" => scope.mechanisms.contains(id(r)),
        "partInstances" => scope.parts.contains(id(r)),
        "milestones" => scope.milestones.contains(id(r)),
        "workstreams" | "reports" | "artifacts" | "designIterations" | "qaFindings"
        | "testResults" | "testFindings" => scope.in_project(r),
        "meetings" => scope.schedule(r),
        "events" => within(r) && links(r, "projectIds", &scope.projects),
        "taskDependencies" => scope.dependency(r),
        "risks" => {
            scope.in_project(r)
                && r["mitigationTaskId"]
                    .as_str()
                    .is_none_or(|t| scope.task(t).is_some())
        }
        "workLogs" => {
            scope.task(field(r, "taskId")).is_some()
                && person.is_none_or(|p| contains(r, "participantIds", p))
        }
        "qaRequests" => {
            (q.project_id.is_none()
                || array(r, "targetRefs")
                    .iter()
                    .any(|t| t["kind"] == "task" && scope.task(id(t)).is_some()))
                && person.is_none_or(|p| r["mentorId"] == p || r["requestedById"] == p)
        }
        "purchaseItems" => {
            let task = scope.task(field(r, "taskId"));
            (task.is_some() || scope.in_project(r))
                && person.is_none_or(|p| {
                    task.is_some_and(|t| {
                        t["requestedById"] == p
                            || t["ownerId"] == p
                            || contains(t, "assigneeIds", p)
                    })
                })
        }
        "milestoneRequirements" => {
            scope.milestones.contains(field(r, "milestoneId"))
                && !array(r, "targetRefs").is_empty()
                && array(r, "targetRefs")
                    .iter()
                    .all(|t| scope.requirement_target(field(t, "kind"), id(t)))
        }
        "attendanceRecords" => {
            person.is_none_or(|p| r["memberId"] == p)
                && members
                    .as_ref()
                    .is_none_or(|ids| ids.contains(field(r, "memberId")))
                && dates.is_none_or(|s| {
                    let day = field(r, "date");
                    !field(s, "startDate").is_empty()
                        && day >= field(s, "startDate")
                        && day <= field(s, "endDate")
                })
        }
        "actions" => {
            let in_scope = if array(r, "projectIds").is_empty() {
                r["projectId"].is_null() || scope.in_project(r)
            } else {
                links(r, "projectIds", &scope.projects)
            };
            in_scope
                && (r["operation"] == "delete"
                    || (r["taskId"].as_str().is_none_or(|k| scope.task(k).is_some())
                        && r["subsystemId"]
                            .as_str()
                            .is_none_or(|k| scope.subsystems.contains(k))))
                && person.is_none_or(|p| r["actorMemberId"] == p || contains(r, "memberIds", p))
        }

        _ => false,
    };
    let tasks = ws.tasks.selected(&scope.task_groups);
    let mut body = Vec::with_capacity(tasks.iter().map(|t| t.get().len()).sum::<usize>() + 65536);
    let mut encoder = serde_json::Serializer::new(&mut body);
    let mut map = serde::Serializer::serialize_map(&mut encoder, Some(d.len()))?;
    for (name, rows) in d {
        match name.as_str() {
            "vendors" | "materials" | "materialTransactions" | "manufacturingProcesses" => {
                map.serialize_entry(name, rows.as_slice())?
            }
            "tasks" => map.serialize_entry(name, &tasks)?,
            "responsibleGroups" => map.serialize_entry(name, &groups)?,
            _ => {
                let mut records: Vec<_> = rows.iter().filter(|r| include(name, r)).collect();
                if name == "actions" {
                    records.sort_by_key(|r| std::cmp::Reverse(field(r, "timestamp")))
                }
                map.serialize_entry(name, &records)?;
            }
        }
    }
    map.end()?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn blank_scope_ids_are_absent_and_project_ids_are_trimmed() {
        let scope: Selection = serde_json::from_value(json!({
            "personId":" ", "seasonId":"", "projectId":" robot "
        }))
        .unwrap();
        assert_eq!(scope.person_id, None);
        assert_eq!(scope.season_id, None);
        assert_eq!(scope.project_id.as_deref(), Some("robot"));
    }

    #[test]
    fn indexed_tasks_require_a_selected_project_and_any_matching_subsystem() {
        let tasks = [
            json!({"id":"first","projectId":"one","subsystemIds":["missing","drive"]}),
            json!({"id":"other","projectId":"two","subsystemIds":[]}),
            json!({"id":"orphan","projectId":"one","subsystemIds":["missing"]}),
            json!({"id":"last","projectId":"one","subsystemIds":["missing","drive"]}),
        ];
        let index = TaskIndex::new(&tasks).unwrap();
        let selected = |projects: Ids, subsystems: Ids| {
            let groups = index.eligible_groups(&tasks, &projects, &subsystems);
            index
                .selected(&groups)
                .iter()
                .map(|row| id(&serde_json::from_str::<Value>(row.get()).unwrap()).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            selected(Ids::from(["one", "two"]), Ids::from(["drive"])),
            ["first", "other", "last"]
        );
        assert_eq!(
            selected(Ids::from(["one"]), Ids::from(["missing"])),
            ["first", "orphan", "last"]
        );
        assert!(selected(Ids::from(["one"]), Ids::new()).is_empty());
    }
}
