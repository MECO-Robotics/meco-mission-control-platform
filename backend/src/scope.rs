use crate::store::Rows;
use crate::{ApiError, Result, store::Workspace};
use serde::{Deserialize, ser::SerializeMap};
use serde_json::{
    Value,
    value::{RawValue, to_raw_value},
};
use std::{
    cell::OnceCell,
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock},
};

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
pub(crate) fn field<'a>(r: &'a Value, k: &str) -> &'a str {
    r[k].as_str().unwrap_or_default()
}
pub(crate) fn id(r: &Value) -> &str {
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
fn ids<'a>(rows: &'a crate::store::Rows, test: impl Fn(&Value) -> bool) -> Ids<'a> {
    rows.iter().filter(|r| test(r)).map(id).collect()
}

// Stable ordinals let an append or removal share the ID map with older
// snapshots, even when a deletion shifts the visible page positions.
#[derive(Clone, Default, Debug)]
pub(crate) struct TaskPositions {
    by_id: imbl::HashMap<Arc<str>, usize>,
    order: imbl::Vector<(usize, Arc<str>)>,
}

impl TaskPositions {
    fn push(&mut self, key: &str) -> Result<()> {
        let ordinal = self.order.back().map_or(0, |(last, _)| last + 1);
        let key = Arc::<str>::from(key);
        if key.trim().is_empty() || self.by_id.insert(key.clone(), ordinal).is_some() {
            return Err(ApiError::bad("Missing or duplicate task ID."));
        }
        self.order.push_back((ordinal, key));
        Ok(())
    }

    fn remove(&mut self, i: usize) {
        let (_, key) = self.order.remove(i);
        self.by_id.remove(&key);
    }

    pub(crate) fn position(&self, key: &str) -> Option<usize> {
        let ordinal = *self.by_id.get(key)?;
        if self.order.get(ordinal).is_some_and(|(n, _)| *n == ordinal) {
            Some(ordinal)
        } else {
            self.order.binary_search_by_key(&ordinal, |(n, _)| *n).ok()
        }
    }
}

// Group tasks that have identical scope criteria. Eligibility depends on the
// current projects and subsystems, so only the criteria are indexed at write time.
struct TaskLayout {
    by_id: Arc<TaskPositions>,
    group_for_task: imbl::Vector<usize>,
    representatives: Vec<usize>,
}

pub struct TaskIndex {
    layout: Arc<TaskLayout>,
    by_person: Arc<OnceLock<HashMap<String, Vec<usize>>>>,
    encoded: imbl::Vector<Arc<RawValue>>,
}

impl TaskIndex {
    pub fn new(tasks: &Rows) -> Result<Self> {
        Self::build(tasks, None)
    }

    pub fn build(tasks: &Rows, previous: Option<(&Rows, &Self)>) -> Result<Self> {
        let encoded =
            if let Some((old, index)) = previous.filter(|(old, _)| old.len() == tasks.len()) {
                let mut encoded = index.encoded.clone();
                for i in tasks.changed_indices(old) {
                    encoded[i] = Arc::from(to_raw_value(&tasks[i])?);
                }
                encoded
            } else {
                tasks
                    .iter()
                    .map(|task| to_raw_value(task).map(Arc::from))
                    .collect::<serde_json::Result<_>>()?
            };
        let layout = match previous {
            Some((old, index))
                if !tasks.fields_changed(old, &["id", "projectId", "subsystemIds"]) =>
            {
                index.layout.clone()
            }
            _ => {
                let mut by_id = TaskPositions::default();
                let mut group_for_task = imbl::Vector::new();
                let mut representatives = Vec::new();
                let mut groups = HashMap::new();
                for (i, t) in tasks.iter().enumerate() {
                    by_id.push(id(t))?;
                    let criteria = (field(t, "projectId"), array(t, "subsystemIds"));
                    let group = groups.entry(criteria).or_insert_with(|| {
                        representatives.push(i);
                        representatives.len() - 1
                    });
                    group_for_task.push_back(*group);
                }
                Arc::new(TaskLayout {
                    by_id: Arc::new(by_id),
                    group_for_task,
                    representatives,
                })
            }
        };
        Ok(Self {
            layout,
            encoded,
            by_person: match previous {
                Some((old, index))
                    if !tasks
                        .fields_changed(old, &["id", "ownerId", "mentorId", "assigneeIds"]) =>
                {
                    index.by_person.clone()
                }
                _ => Arc::default(),
            },
        })
    }

    pub(crate) fn appended(&self, tasks: &Rows) -> Result<Self> {
        let i = self.encoded.len();
        let task = &tasks[i];
        let key = id(task);
        let mut by_id = (*self.layout.by_id).clone();
        by_id.push(key)?;
        let mut group_for_task = self.layout.group_for_task.clone();
        let mut representatives = self.layout.representatives.clone();
        let group = representatives
            .iter()
            .position(|&j| {
                field(&tasks[j], "projectId") == field(task, "projectId")
                    && array(&tasks[j], "subsystemIds") == array(task, "subsystemIds")
            })
            .unwrap_or_else(|| {
                representatives.push(i);
                representatives.len() - 1
            });
        group_for_task.push_back(group);
        let mut encoded = self.encoded.clone();
        encoded.push_back(Arc::from(to_raw_value(task)?));
        Ok(Self {
            layout: Arc::new(TaskLayout {
                by_id: Arc::new(by_id),
                group_for_task,
                representatives,
            }),
            encoded,
            by_person: Arc::default(),
        })
    }

    // A deletion preserves all other documents and their relative order. Rebuild
    // compact group numbers from the old positions without inspecting JSON.
    pub(crate) fn without(&self, deleted: usize) -> Self {
        let mut by_id = (*self.layout.by_id).clone();
        by_id.remove(deleted);
        let mut group_for_task = self.layout.group_for_task.clone();
        group_for_task.remove(deleted);
        let mut representatives = Vec::new();
        let mut groups = vec![None; self.layout.representatives.len()];
        for (i, &group) in group_for_task.iter().enumerate() {
            groups[group].get_or_insert(i);
        }
        if groups.iter().all(Option::is_some) {
            representatives.extend(groups.into_iter().flatten());
        } else {
            let mut remap = vec![0; groups.len()];
            for (group, representative) in groups.into_iter().enumerate() {
                if let Some(i) = representative {
                    remap[group] = representatives.len();
                    representatives.push(i);
                }
            }
            for group in group_for_task.iter_mut() {
                *group = remap[*group];
            }
        }
        let mut encoded = self.encoded.clone();
        encoded.remove(deleted);
        Self {
            layout: Arc::new(TaskLayout {
                by_id: Arc::new(by_id),
                group_for_task,
                representatives,
            }),
            encoded,
            by_person: Arc::default(),
        }
    }

    pub(crate) fn positions(&self) -> Arc<TaskPositions> {
        self.layout.by_id.clone()
    }
    pub(crate) fn position(&self, id: &str) -> Option<usize> {
        self.layout.by_id.position(id)
    }
    pub(crate) fn ids(&self) -> impl Iterator<Item = &str> {
        self.layout.by_id.order.iter().map(|(_, key)| key.as_ref())
    }
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.layout, &other.layout)
    }
    pub(crate) fn for_person<'a>(
        &self,
        person: &str,
        tasks: impl Iterator<Item = &'a Value>,
    ) -> &[usize] {
        let positions = self.by_person.get_or_init(|| {
            let mut people: HashMap<&str, Vec<usize>> = HashMap::new();
            for (position, task) in tasks.enumerate() {
                let roles = [&task["ownerId"], &task["mentorId"]];
                for key in roles
                    .into_iter()
                    .chain(array(task, "assigneeIds"))
                    .filter_map(Value::as_str)
                {
                    let matches = people.entry(key).or_default();
                    // A person can hold several roles on one task.
                    if matches.last() != Some(&position) {
                        matches.push(position);
                    }
                }
            }
            people
                .into_iter()
                .map(|(key, rows)| (key.to_owned(), rows))
                .collect()
        });
        positions.get(person).map(Vec::as_slice).unwrap_or_default()
    }

    pub(crate) fn encoded_at(&self, position: usize) -> Option<&[u8]> {
        self.encoded.get(position).map(|row| row.get().as_bytes())
    }

    fn eligible_groups(&self, tasks: &Rows, projects: &Ids, subsystems: &Ids) -> Vec<bool> {
        self.layout
            .representatives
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
        self.layout
            .group_for_task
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
    subsystems: OnceCell<Ids<'a>>,
    mechanisms: OnceCell<Ids<'a>>,
    parts: OnceCell<Ids<'a>>,
    milestones: OnceCell<Ids<'a>>,
    task_groups: OnceCell<Vec<bool>>,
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
        Self {
            ws,
            query: q,
            projects,
            subsystems: OnceCell::new(),
            mechanisms: OnceCell::new(),
            parts: OnceCell::new(),
            milestones: OnceCell::new(),
            task_groups: OnceCell::new(),
            restricted: season.is_some() || chosen.is_some(),
        }
    }

    // Reports only need projects. Dependency reads can also skip unrelated target kinds.
    fn subsystems(&self) -> &Ids<'a> {
        self.subsystems
            .get_or_init(|| ids(&self.ws.data["subsystems"], |s| self.in_project(s)))
    }
    fn mechanisms(&self) -> &Ids<'a> {
        self.mechanisms.get_or_init(|| {
            ids(&self.ws.data["mechanisms"], |m| {
                self.subsystems().contains(field(m, "subsystemId"))
            })
        })
    }
    fn parts(&self) -> &Ids<'a> {
        self.parts.get_or_init(|| {
            ids(&self.ws.data["partInstances"], |p| {
                let loc = &p["location"];
                let (sub, mech) = if loc["kind"] == "installed" {
                    (field(loc, "subsystemId"), field(loc, "mechanismId"))
                } else {
                    (
                        field(p, "intendedSubsystemId"),
                        field(p, "intendedMechanismId"),
                    )
                };
                self.subsystems().contains(sub)
                    && (mech.is_empty() || self.mechanisms().contains(mech))
            })
        })
    }
    fn milestones(&self) -> &Ids<'a> {
        self.milestones
            .get_or_init(|| ids(&self.ws.data["milestones"], |m| self.schedule(m)))
    }
    fn task_groups(&self) -> &[bool] {
        self.task_groups.get_or_init(|| {
            self.ws
                .tasks
                .eligible_groups(&self.ws.data["tasks"], &self.projects, self.subsystems())
        })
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
    pub(crate) fn task(&self, key: &str) -> Option<&'a Value> {
        let i = self.ws.tasks.position(key)?;
        self.task_groups()[self.ws.tasks.layout.group_for_task[i]]
            .then(|| &self.ws.data["tasks"][i])
    }
    fn requirement_target(&self, kind: &str, key: &str) -> bool {
        match kind {
            "project" => self.projects.contains(key),
            "subsystem" => self.subsystems().contains(key),
            "mechanism" => self.mechanisms().contains(key),
            "part-instance" => self.parts().contains(key),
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
            "milestone" => self.milestones().contains(key),
            "task" => self.task(key).is_some(),
            "part-instance" => self.parts().contains(key),
            _ => false,
        };
        if visible {
            return true;
        }
        // An unresolved prerequisite stays visible even when its target is out of scope.
        if e["dependencyType"] == "soft" {
            return false;
        }
        !crate::tasks::satisfied(e, &self.ws.data)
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
        "subsystems" => scope.subsystems().contains(id(r)),
        "mechanisms" => scope.mechanisms().contains(id(r)),
        "partInstances" => scope.parts().contains(id(r)),
        "milestones" => scope.milestones().contains(id(r)),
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
            scope.milestones().contains(field(r, "milestoneId"))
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
                            .is_none_or(|k| scope.subsystems().contains(k))))
                && person.is_none_or(|p| r["actorMemberId"] == p || contains(r, "memberIds", p))
        }

        _ => false,
    };
    let tasks = ws.tasks.selected(scope.task_groups());
    let mut body = Vec::with_capacity(tasks.iter().map(|t| t.get().len()).sum::<usize>() + 65536);
    let mut encoder = serde_json::Serializer::new(&mut body);
    let mut map = serde::Serializer::serialize_map(&mut encoder, Some(d.len()))?;
    for (name, rows) in d {
        if crate::store::is_private(name) {
            continue;
        }
        match name.as_str() {
            "vendors" | "materials" | "materialTransactions" | "manufacturingProcesses" => {
                map.serialize_entry(name, rows)?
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
    fn deleting_group_representatives_preserves_membership_and_selection() {
        let mut tasks = Rows::from(vec![
            json!({"id":"a","projectId":"one","ownerId":"x"}),
            json!({"id":"b","projectId":"two","ownerId":"x"}),
            json!({"id":"c","projectId":"one","ownerId":"x"}),
        ]);
        let mut index = TaskIndex::new(&tasks).unwrap();
        assert_eq!(index.for_person("x", tasks.iter()), &[0, 1, 2]);
        for expected in [vec!["b", "c"], vec!["c"], vec![]] {
            let before = tasks.clone();
            tasks.remove(0);
            index = index.without(tasks.single_removal(&before).unwrap());
            let groups = index.eligible_groups(&tasks, &Ids::from(["one", "two"]), &Ids::new());
            let selected = index
                .selected(&groups)
                .iter()
                .map(|v| serde_json::from_str::<Value>(v.get()).unwrap()["id"].clone())
                .collect::<Vec<_>>();
            assert_eq!(selected, expected);
            assert_eq!(index.for_person("x", tasks.iter()).len(), expected.len());
            for (i, key) in expected.iter().enumerate() {
                assert_eq!(index.position(key), Some(i));
            }
        }
    }

    #[test]
    fn appending_tasks_keeps_group_and_person_indexes_in_sync() {
        let mut tasks = Rows::default();
        let mut index = TaskIndex::new(&tasks).unwrap();
        for (i, project) in ["one", "two", "one"].into_iter().enumerate() {
            let before = tasks.clone();
            tasks.push(json!({"id":i.to_string(),"projectId":project,"mentorId":"y"}));
            assert!(tasks.single_append(&before));
            index = index.appended(&tasks).unwrap();
            assert_eq!(index.for_person("y", tasks.iter()).len(), i + 1);
        }
        let groups = index.eligible_groups(&tasks, &Ids::from(["one"]), &Ids::new());
        assert_eq!(index.selected(&groups).len(), 2);
        let before = tasks.clone();
        tasks.push(tasks[0].clone());
        assert!(index.appended(&tasks).is_err());
        tasks[0]["title"] = json!("changed");
        assert!(!tasks.single_append(&before));
    }

    #[test]
    fn task_membership_preserves_order_and_counts_each_matching_task_once() {
        let tasks = [
            json!({"id":"a","ownerId":"x","assigneeIds":["x","y","x"]}),
            json!({"id":"b","mentorId":"y"}),
            json!({"id":"c","mentorId":"x"}),
        ];
        let tasks = crate::store::Rows::from(Vec::from(tasks));
        let index = TaskIndex::new(&tasks).unwrap();
        assert_eq!(index.for_person("x", tasks.iter()), &[0, 2]);
        assert_eq!(index.for_person("y", tasks.iter()), &[0, 1]);
        assert!(index.for_person("absent", tasks.iter()).is_empty());
    }

    #[test]
    fn indexed_tasks_require_a_selected_project_and_any_matching_subsystem() {
        let tasks = [
            json!({"id":"first","projectId":"one","subsystemIds":["missing","drive"]}),
            json!({"id":"other","projectId":"two","subsystemIds":[]}),
            json!({"id":"orphan","projectId":"one","subsystemIds":["missing"]}),
            json!({"id":"last","projectId":"one","subsystemIds":["missing","drive"]}),
        ];
        let tasks = crate::store::Rows::from(Vec::from(tasks));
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
