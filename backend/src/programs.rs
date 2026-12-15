//! Season-scoped program desks. Each signature is checked against the version
//! current inside Store::mutate, including retries and linked roster changes.
use crate::{
    ApiError, Result,
    auth::Identity,
    blocking,
    records::*,
    store::{Collections, Store, rows},
};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    routing::{get, post, put},
};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::Arc};
type Routes = Router<Arc<Store>>;
type View = fn(&Collections, &Identity, &Value) -> Result<Value>;
type Update = fn(&mut Collections, &Identity, &Value, Value) -> Result<Value>;

mod grants;
mod outreach;
mod sponsors;
mod succession;

pub fn routes() -> Routes {
    Router::new()
        .route("/api/grants/{id}", desk(grants::view, grants::change))
        .route("/api/sponsors/{id}", desk(sponsors::view, sponsors::change))
        .route(
            "/api/student-handoffs/{id}",
            desk(succession::view, succession::change),
        )
        .route("/api/outreach/{id}", get(outreach::view))
        .route(
            "/api/outreach/{id}/activities/{milestone}",
            put(outreach::record),
        )
        .route("/api/outreach/{id}/packets", post(outreach::freeze))
}
fn desk(view: View, change: Update) -> axum::routing::MethodRouter<Arc<Store>> {
    get(
        move |State(store): State<Arc<Store>>,
              Extension(user): Extension<Identity>,
              Path(key): Path<String>| async move {
            let ws = store.read()?;
            view(&ws.data, &user, &json!(key)).map(Json)
        },
    )
    .post(
        move |State(store): State<Arc<Store>>,
              Extension(user): Extension<Identity>,
              Path(key): Path<String>,
              Json(v): Json<Value>| async move {
            blocking(move || store.mutate(move |d| change(d, &user, &json!(key), v)))
                .await
                .map(Json)
        },
    )
}
fn internal(v: &str) -> bool {
    matches!(v, "student" | "lead" | "mentor" | "admin")
}
fn party(member: &Value) -> Value {
    json!({"id":member["id"],"name":member["name"]})
}
fn role(member: &Value) -> &str {
    member["role"].as_str().unwrap_or_default()
}
fn signer<'a>(d: &'a Collections, user: &Identity) -> Result<&'a Value> {
    let member = find(d, "members", &json!(linked(user)?))
        .map_err(|_| Forbidden("Linked roster member required."))?;
    if !internal(&user.role) || !internal(role(member)) {
        return Err(Forbidden("Team member access required."));
    }
    Ok(member)
}
struct Desk<'a> {
    project: &'a Value,
    actor: &'a Value,
    approver: bool,
}
impl<'a> Desk<'a> {
    fn open(d: &'a Collections, user: &Identity, key: &Value) -> Result<Self> {
        let project = find(d, "projects", key)?;
        if project["projectType"] == "robot" {
            return Err(Missing);
        }
        let actor = signer(d, user)?;
        if !active(actor, &project["seasonId"]) {
            return Err(Forbidden("Active project-season membership required."));
        }
        Ok(Self {
            project,
            actor,
            approver: reviewer(user).is_ok() && matches!(role(actor), "mentor" | "admin"),
        })
    }
}
fn required<'a>(v: &'a Value, key: &str, limit: usize) -> Result<&'a str> {
    let s = text(v, key)?;
    if s.chars().count() > limit {
        Err(Bad("Text too long."))
    } else {
        Ok(s)
    }
}
fn date<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    let s = required(v, key, 10)?;
    if s.len() != 10 {
        return Err(Bad("Invalid date."));
    }
    check_date(&v[key])?;
    Ok(s)
}
fn local(v: &Value, key: &str) -> Result<()> {
    let id = text(v, key)?
        .strip_prefix("local-")
        .ok_or(Bad("Invalid local ID."))?;
    if id.len() != 32
        || !id
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    {
        return Err(Bad("Invalid local ID."));
    }
    Ok(())
}
fn choice(v: &Value, key: &str, choices: &[&str]) -> Result<()> {
    if choices.contains(&text(v, key)?) {
        Ok(())
    } else {
        Err(Bad("Invalid command option."))
    }
}
fn count(v: &Value, key: &str, min: u64, max: u64) -> Result<u64> {
    v[key]
        .as_u64()
        .filter(|n| (min..=max).contains(n))
        .ok_or(Bad("Invalid count."))
}
fn command(c: &mut Value, allowed: &[&str]) -> Result<()> {
    let mut keys = vec!["kind"];
    keys.extend_from_slice(allowed);
    fields(c, &keys)?;
    if allowed.iter().any(|k| c.get(*k).is_none()) {
        return Err(Bad("Missing command field."));
    }
    Ok(())
}
fn request(v: &mut Value) -> Result<()> {
    fields(v, &["id", "operationId", "revision", "command"])?;
    local(v, "id")?;
    local(v, "operationId")?;
    count(v, "revision", 0, 9_007_199_254_740_991)?;
    text(&v["command"], "kind")?;
    Ok(())
}
fn replay(history: &[Value], request: &Value, actor: &Value) -> Result<bool> {
    if let Some((index, entry)) = history
        .iter()
        .enumerate()
        .find(|(_, r)| r["operationId"] == request["operationId"])
    {
        let by = entry.get("actor").unwrap_or(&entry["signer"]["id"]);
        if by == actor && entry["command"] == request["command"] && request["revision"] == index {
            return Ok(true);
        }
        return Err(Conflict("Operation ID already used."));
    }
    if request["revision"] != history.len() {
        return Err(Conflict("Record changed. Refresh before signing."));
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
