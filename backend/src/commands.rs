use crate::{ApiError, Result, store::Collections};
use chrono::{NaiveDate, Utc};
use serde_json::{Value, json};
use std::sync::Arc;
use uuid::Uuid;

const PROJECTS: [&str; 6] = [
    "Robot",
    "Media",
    "Outreach",
    "Operations",
    "Strategy",
    "Training",
];

pub enum Command {
    Season(Value),
    Project(Option<String>, Value),
    Workstream(Option<String>, Value),
    Process(Option<String>, Value),
}

fn rows<'a>(d: &'a mut Collections, key: &str) -> &'a mut Vec<Value> {
    Arc::make_mut(d.get_mut(key).expect("validated collection"))
}

fn input(mut body: Value, allowed: &[&str]) -> Result<Value> {
    let obj = body
        .as_object_mut()
        .ok_or(ApiError::bad("Expected an object."))?;
    for (key, v) in obj {
        if !allowed.contains(&key.as_str()) {
            return Err(ApiError::bad("Unknown command field."));
        }
        if let Some(text) = v.as_str()
            && text.trim().len() != text.len()
        {
            if matches!(
                key.as_str(),
                "startDate" | "endDate" | "type" | "status" | "projectType"
            ) {
                return Err(ApiError::bad("Unexpected whitespace in command field."));
            }
            *v = Value::String(text.trim().to_owned())
        }
    }
    Ok(body)
}

fn text<'a>(v: &'a Value, key: &str, min: usize) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| s.chars().count() >= min)
        .ok_or(ApiError::bad("A required text field is invalid."))
}

impl Command {
    pub fn apply(self, d: &mut Collections) -> Result<Value> {
        let (table, kind, key) = match &self {
            Self::Season(_) => ("seasons", "season", None),
            Self::Project(key, _) => ("projects", "project", key.as_deref()),
            Self::Workstream(key, _) => ("workstreams", "workstream", key.as_deref()),
            Self::Process(key, _) => (
                "manufacturingProcesses",
                "manufacturing-process",
                key.as_deref(),
            ),
        };
        let index = key
            .map(|id| {
                d[table]
                    .iter()
                    .position(|r| r["id"] == id)
                    .ok_or(ApiError::Missing)
            })
            .transpose()?;
        let old = index.map(|i| &d[table][i]);
        let mut item = match self {
            Self::Season(v) => season(d, v)?,
            Self::Project(_, v) => project(d, index, v)?,
            Self::Workstream(_, v) => workstream(d, old, v)?,
            Self::Process(_, v) => process(d, old, v)?,
        };
        let mut changed = Vec::new();
        let operation = if let Some(i) = index {
            let current = &mut rows(d, table)[i];
            for (key, value) in item.as_object_mut().ok_or(ApiError::Internal)? {
                if current[key] != *value {
                    changed.push(key.clone());
                    current[key] = value.take();
                }
            }
            item = current.clone();
            "update"
        } else {
            rows(d, table).push(item.clone());
            "create"
        };
        let project = if kind == "project" {
            &item["id"]
        } else {
            &item["projectId"]
        };
        let action = json!({"id":Uuid::new_v4(),"timestamp":Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis,true),
            "operation":operation,"entityType":kind,"entityId":item["id"],"entityLabel":item["name"],
            "message":format!("{operation} {kind}"),"changedFields":changed,"requestId":null,"projectId":project,
            "taskId":null,"subsystemId":null,"actorMemberId":null,"memberIds":[]});
        rows(d, "actions").insert(0, action);
        Ok(item)
    }
}

fn season(d: &mut Collections, v: Value) -> Result<Value> {
    let mut item = input(v, &["name", "type", "startDate", "endDate"])?;
    let name = text(&item, "name", 2)?.to_owned();
    let key = Uuid::new_v4().to_string();
    item["id"] = json!(key);
    if item.get("type").is_none() {
        item["type"] = json!("season");
    }
    if !matches!(
        item["type"].as_str(),
        Some("season" | "offseason" | "initiative")
    ) {
        return Err(ApiError::bad("Invalid season type."));
    }
    let year = Utc::now().format("%Y").to_string();
    for (key, suffix) in [("startDate", "01-01"), ("endDate", "12-31")] {
        if item.get(key).is_none() {
            item[key] = json!(format!("{year}-{suffix}"))
        }
        if !item[key].is_null() {
            let date = text(&item, key, 10)?;
            if date.len() != 10 || date.parse::<NaiveDate>().is_err() {
                return Err(ApiError::bad("Invalid season date."));
            }
        }
    }
    if let (Some(start), Some(end)) = (item["startDate"].as_str(), item["endDate"].as_str())
        && start > end
    {
        return Err(ApiError::bad("Season dates are reversed."));
    }
    for label in PROJECTS {
        let p = new_project(
            d,
            &key,
            label,
            json!({"description":format!("{label} scope for {name}."),"status":"active"}),
        );
        rows(d, "projects").push(p);
    }
    Ok(item)
}

fn new_project(d: &mut Collections, season: &str, name: &str, mut item: Value) -> Value {
    let key = Uuid::new_v4().to_string();
    item["id"] = json!(key);
    item["teamId"] = json!(
        d["projects"]
            .iter()
            .filter_map(|p| p["teamId"].as_str())
            .map(str::trim)
            .find(|id| !id.is_empty())
            .unwrap_or("default-team")
    );
    item["seasonId"] = json!(season);
    item["name"] = json!(name);
    item["projectType"] = json!(name.to_ascii_lowercase());
    if name == "Robot" {
        let sub = Uuid::new_v4().to_string();
        rows(d,"subsystems").push(json!({"id":sub,"projectId":key,"name":"Drivetrain",
            "description":"Core drivetrain with four swerve modules and chassis integration.",
            "iteration":1,"isArchived":false,"isCore":true,"parentSubsystemId":null,"responsibleEngineerId":null,
            "mentorIds":[],"cadSource":"manual","cadImportSource":"MANUAL","cadEditedAfterImport":false,"cadSourceLabel":"Manual","cadUpdatedAt":null}));
        for (label, corner) in [
            ("Left Front Module", "front-left"),
            ("Right Front Module", "front-right"),
            ("Left Back Module", "rear-left"),
            ("Right Back Module", "rear-right"),
            ("Chassis", ""),
        ] {
            let description = if corner.is_empty() {
                "Primary frame rails and structural mounting interfaces.".to_owned()
            } else {
                format!("Swerve drive and steering assembly for the {corner} corner.")
            };
            rows(d,"mechanisms").push(json!({"id":Uuid::new_v4(),"subsystemId":sub,"name":label,"description":description,
                "iteration":1,"isArchived":false,"cadSource":"manual","cadImportSource":"MANUAL","cadEditedAfterImport":false,"cadSourceLabel":"Manual","cadUpdatedAt":null}));
        }
    }
    item
}

fn project(d: &mut Collections, old: Option<usize>, v: Value) -> Result<Value> {
    if let Some(old) = old {
        let patch = input(v, &["name", "description", "status"])?;
        if let Some(name) = patch.get("name")
            && name != &d["projects"][old]["name"]
        {
            return Err(ApiError::bad("Project names are canonical."));
        }
        return Ok(patch);
    }
    let mut item = input(
        v,
        &["name", "seasonId", "projectType", "description", "status"],
    )?;
    if item.get("status").is_none() {
        item["status"] = json!("active")
    }
    if item.get("description").is_none() {
        item["description"] = json!("")
    }
    let name = text(&item, "name", 1)?.to_owned();
    let season = text(&item, "seasonId", 1)?.to_owned();
    if !d["seasons"].iter().any(|s| s["id"] == season) {
        return Err(ApiError::bad("Unknown season."));
    }
    if item.get("projectType").is_none() {
        item["projectType"] = json!("robot")
    }
    if !PROJECTS.contains(&name.as_str())
        || item["projectType"] != name.to_ascii_lowercase()
        || d["projects"]
            .iter()
            .any(|p| p["seasonId"] == season && p["projectType"] == item["projectType"])
    {
        return Err(ApiError::Conflict(
            "Expected one canonical project per type and season.",
        ));
    }
    Ok(new_project(d, &season, &name, item))
}

fn workstream(d: &Collections, old: Option<&Value>, v: Value) -> Result<Value> {
    let mut item = input(
        v,
        &["name", "projectId", "color", "description", "isArchived"],
    )?;
    for (field, min) in [("name", 2), ("description", 3), ("projectId", 1)] {
        if old.is_none() || item.get(field).is_some() {
            text(&item, field, min)?;
        }
    }
    let project = item
        .get("projectId")
        .or_else(|| old.map(|row| &row["projectId"]))
        .ok_or(ApiError::Missing)?;
    if !d["projects"].iter().any(|p| &p["id"] == project) {
        return Err(ApiError::bad("Unknown project."));
    }
    if let Some(old) = old {
        if &old["projectId"] != project
            && d["tasks"].iter().any(|t| {
                t["workstreamIds"]
                    .as_array()
                    .is_some_and(|ids| ids.contains(&old["id"]))
            })
        {
            return Err(ApiError::Conflict(
                "Move linked tasks before changing this workstream's project.",
            ));
        }
    } else {
        item["id"] = json!(Uuid::new_v4());
        if item.get("isArchived").is_none() {
            item["isArchived"] = json!(false)
        }
    }
    if let Some(color) = item.get("color")
        && !color
            .as_str()
            .and_then(|s| s.strip_prefix('#'))
            .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(ApiError::bad("Invalid color."));
    }
    Ok(item)
}

fn process(d: &Collections, old: Option<&Value>, v: Value) -> Result<Value> {
    if let Some(old) = old {
        if v != json!({"isActive":false}) {
            return Err(ApiError::bad("Expected an archive command."));
        }
        if d["tasks"]
            .iter()
            .any(|t| t["manufacturingDetails"]["processId"] == old["id"])
        {
            return Err(ApiError::Conflict("Process is in use."));
        }
        return Ok(v);
    }
    let mut item = input(v, &["code", "name"])?;
    let code = text(&item, "code", 1)?;
    text(&item, "name", 1)?;
    if !code
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(ApiError::bad("Invalid process code."));
    }
    if d["manufacturingProcesses"]
        .iter()
        .any(|p| p["code"] == code)
    {
        return Err(ApiError::Conflict("Process code in use."));
    }
    item["id"] = json!(Uuid::new_v4());
    item["isActive"] = json!(true);
    Ok(item)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workstream_updates_validate_only_supplied_fields_and_preserve_links() {
        let mut data = Collections::from([
            ("actions".into(), Arc::default()),
            (
                "projects".into(),
                Arc::new(vec![json!({"id":"a"}), json!({"id":"b"})]),
            ),
            (
                "tasks".into(),
                Arc::new(vec![json!({"workstreamIds":["w"]})]),
            ),
            (
                "workstreams".into(),
                Arc::new(vec![
                    json!({"id":"w","projectId":"a","name":"QA","description":"","isArchived":false}),
                ]),
            ),
        ]);
        let update = |body| Command::Workstream(Some("w".into()), body);
        assert!(matches!(
            update(json!({"projectId":"b"})).apply(&mut data),
            Err(ApiError::Conflict(_))
        ));
        assert!(update(json!({"description":" "})).apply(&mut data).is_err());
        let item = update(json!({"isArchived":true})).apply(&mut data).unwrap();
        assert_eq!(item["projectId"], "a");
        assert_eq!(item["isArchived"], true);
        assert_eq!(data["actions"].len(), 1);
        assert_eq!(data["actions"][0]["changedFields"], json!(["isArchived"]));
    }

    #[test]
    fn process_archive_preserves_referenced_records() {
        let mut data = Collections::from([
            ("actions".into(), Arc::default()),
            (
                "tasks".into(),
                Arc::new(vec![json!({"manufacturingDetails":{"processId":"p"}})]),
            ),
            (
                "manufacturingProcesses".into(),
                Arc::new(vec![
                    json!({"id":"p","name":"Print","code":"print","isActive":true}),
                ]),
            ),
        ]);
        let archive = || Command::Process(Some("p".into()), json!({"isActive":false}));
        assert!(matches!(
            archive().apply(&mut data),
            Err(ApiError::Conflict(_))
        ));
        assert_eq!(data["manufacturingProcesses"][0]["isActive"], true);
        rows(&mut data, "tasks").clear();
        let item = archive().apply(&mut data).unwrap();
        assert_eq!(item["code"], "print");
        assert_eq!(item["isActive"], false);
    }
}
