//! Event commands use the frozen JSON Schema registry plus domain checks for permissions,
//! assignments, transitions, replay and concurrency. Each change owns one snapshot transaction.
use crate::{
    ApiError, Result,
    auth::Identity,
    records::*,
    store::{Collections, Store, rows},
};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, LazyLock},
};
mod pit;
mod retro;
mod reviews;
mod robots;
mod scouting;
mod strategy;

static COMMANDS: LazyLock<Contracts> =
    LazyLock::new(|| contracts(include_str!("events/commands.json")));
type Handler = fn(&mut Collections, &Identity, &str, &str, Option<Value>) -> Result<Value>;
pub fn routes() -> Router<Arc<Store>> {
    let mut router = Router::new();
    for (path, key, handler) in [
        (
            "/api/milestones/{id}/pit-assistance",
            "assistance",
            pit::run as Handler,
        ),
        (
            "/api/milestones/{id}/scouting/schedule",
            "schedule",
            pit::run,
        ),
        ("/api/milestones/{id}/turnaround", "turnaround", pit::run),
        ("/api/battery-fleet/{id}", "battery", robots::run),
        ("/api/robot-faults/{id}", "fault", robots::run),
        (
            "/api/robot-configurations/{id}",
            "configuration",
            robots::run,
        ),
        ("/api/event-retrospectives/{id}", "retro", retro::run),
        ("/api/milestones/{id}/scouting", "sheet", scouting::run),
        (
            "/api/milestones/{id}/scouting/prepare",
            "prepare",
            scouting::run,
        ),
        (
            "/api/milestones/{id}/scouting/import",
            "import",
            scouting::run,
        ),
        (
            "/api/milestones/{id}/scouting/forms",
            "forms",
            scouting::run,
        ),
        (
            "/api/milestones/{id}/scouting/coverage",
            "coverage",
            scouting::run,
        ),
        (
            "/api/milestones/{id}/scouting/reviews",
            "reviews",
            reviews::run,
        ),
        (
            "/api/milestones/{id}/scouting/pit-visits",
            "visits",
            reviews::run,
        ),
        (
            "/api/milestones/{id}/scouting/selection",
            "selection",
            strategy::run,
        ),
        (
            "/api/milestones/{id}/scouting/match-briefs",
            "briefs",
            strategy::run,
        ),
    ] {
        let read = get(
            move |State(s): State<Arc<Store>>,
                  Extension(a): Extension<Identity>,
                  Path(id): Path<String>| async move {
                let ws = s.read()?;
                handler(&mut ws.data.clone(), &a, &id, key, None).map(Json)
            },
        );
        let write = post(
            move |State(s): State<Arc<Store>>,
                  Extension(a): Extension<Identity>,
                  Path(id): Path<String>,
                  Json(mut v): Json<Value>| async move {
                trim_fields(&mut v);
                let schema = match key {
                    "assistance" => "pitAssistance",
                    "schedule" => "schedule",
                    "turnaround" => "matchTurnaround",
                    "battery" => "batteryFleet",
                    "fault" => "robotFault",
                    "configuration" => "robotConfiguration",
                    "retro" => "eventRetrospective",
                    "prepare" => "prepare",
                    "import" => "scoutingSheet",
                    "forms" => "scoutingForm",
                    "coverage" => "scoutCoverage",
                    "reviews" => "observationReview",
                    "visits" => "pitInterview",
                    "selection" => "allianceSelection",
                    "briefs" => "matchBrief",
                    _ => return Err(Missing),
                };
                if !COMMANDS[schema].is_valid(&v) {
                    return Err(Bad("Invalid event command."));
                }
                crate::blocking(move || s.mutate(move |d| handler(d, &a, &id, key, Some(v))))
                    .await
                    .map(Json)
            },
        );
        router = router.route(
            path,
            match key {
                "sheet" => read,
                "prepare" | "import" | "schedule" => write,
                _ => read.merge(write),
            },
        );
    }
    router
}

pub(crate) fn competition_projects<'a>(
    d: &'a Collections,
    event: &Value,
) -> impl Iterator<Item = &'a Value> {
    d["projects"].iter().filter(move |p| {
        event["type"] == "competition" && p["projectType"] == "robot" && relevant(event, p)
    })
}

fn relevant(m: &Value, p: &Value) -> bool {
    if arr(&m["projectIds"]).is_empty() {
        m["seasonId"] == p["seasonId"]
    } else {
        contains(&m["projectIds"], &p["id"])
    }
}

struct Crew {
    actor: Value,
    members: Vec<Value>,
    manager: bool,
    approver: bool,
}
impl Crew {
    fn new(d: &Collections, a: &Identity, season: &Value) -> Self {
        let roles = ["student", "lead", "mentor", "admin"];
        let mut actor = Value::Null;
        let mut manager = false;
        let mut approver = false;
        let mut members = vec![];
        for m in d["members"]
            .iter()
            .filter(|m| active(m, season) && roles.contains(&strval(&m["role"])))
        {
            let row = json!({"id":m["id"],"name":m["name"]});
            if roles.contains(&a.role.as_str()) && a.member_id.as_deref() == m["id"].as_str() {
                actor = row.clone();
                manager = a.is_mentor() && m["role"] != "student";
                approver = reviewer(a).is_ok() && matches!(strval(&m["role"]), "mentor" | "admin");
            }
            members.push(row);
        }
        Self {
            actor,
            members,
            manager,
            approver,
        }
    }
    fn event(d: &Collections, a: &Identity, id: &str) -> Result<Self> {
        let event = find(d, "milestones", &json!(id))?;
        let p = competition_projects(d, event)
            .next()
            .ok_or(Bad("Choose a robot competition."))?;
        Ok(Self::new(
            d,
            a,
            if event["seasonId"].is_null() {
                &p["seasonId"]
            } else {
                &event["seasonId"]
            },
        ))
    }
    fn authorize(&self, lead: bool) -> Result<()> {
        if self.actor.is_null() || (lead && !self.manager) {
            return Err(Forbidden(
                "A linked event team member with appropriate permissions is required.",
            ));
        }
        Ok(())
    }
    fn member(&self, id: &Value) -> Result<&Value> {
        self.members
            .iter()
            .find(|m| m["id"] == *id)
            .ok_or(Conflict("Choose a current crew member."))
    }
    fn sign(&self, command: &Value) -> Value {
        json!({"actorId":self.actor["id"],"actorName":self.actor["name"],"command":command,"at":now()})
    }
}

fn strval(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn last(v: &Value) -> &Value {
    arr(v).last().unwrap_or(&Value::Null)
}
fn push(v: &mut Value, item: Value) -> Result<()> {
    v.as_array_mut().ok_or(ApiError::Internal)?.push(item);
    Ok(())
}
fn upsert(d: &mut Collections, k: &str, row: &Value) {
    let entries = rows(d, k);
    if let Some(saved) = entries.iter_mut().find(|saved| saved["id"] == row["id"]) {
        *saved = row.clone()
    } else {
        entries.push(row.clone())
    }
}
fn duplicate(history: &Value, c: &Crew, cmd: &Value) -> Result<bool> {
    if let Some(previous) = arr(history)
        .iter()
        .find(|h| h["command"]["operationId"] == cmd["operationId"])
    {
        if previous["actorId"] != c.actor["id"] || previous["command"] != *cmd {
            return Err(Conflict("Operation ID already used."));
        }
        return Ok(true);
    }
    Ok(false)
}
fn hash(bytes: &[u8]) -> String {
    use ring::digest::{SHA256, digest};
    digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .map(|n| format!("{n:02x}"))
        .collect()
}
fn digest(v: &Value) -> String {
    hash(v.to_string().as_bytes())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod router_tests;
