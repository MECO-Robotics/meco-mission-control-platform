//! Catalog and shop routes. Recheck permissions and stock anchors inside the transaction.
use crate::records::{active, arr as list, fields, merge as apply, now};
use crate::{
    ApiError::{self, Bad, Conflict, Forbidden, Missing},
    Page, Result,
    auth::Identity,
    blocking,
    scope::Selection,
    store::{Collections, Rows, Store, audit, rows},
};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{MethodFilter, MethodRouter, get, on},
};
use chrono::Utc;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use uuid::Uuid;

mod cuts;
mod machines;
mod materials;
mod parts;
mod purchases;
mod shop;
pub(crate) use shop::has_reservations;

type Changes = fn(&mut Collections, &Identity, &str, Value) -> Result<Value>;
type Routes = Router<Arc<Store>>;
type Endpoint = MethodRouter<Arc<Store>>;
fn write(method: MethodFilter, op: Changes, created: bool) -> Endpoint {
    on(
        method,
        move |State(store): State<Arc<Store>>,
              Extension(user): Extension<Identity>,
              Path(params): Path<HashMap<String, String>>,
              input: Option<Json<Value>>| async move {
            let body = input.map(|Json(v)| v).unwrap_or(Value::Null);
            let result = blocking(move || {
                store.mutate(move |d| {
                    op(
                        d,
                        &user,
                        params.get("id").map(String::as_str).unwrap_or_default(),
                        body,
                    )
                })
            })
            .await?;
            let status = if created && result["replayed"] != true {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            };
            Ok::<_, ApiError>((status, Json(result)))
        },
    )
}
fn create(op: Changes) -> Endpoint {
    write(MethodFilter::POST, op, true)
}
fn post(op: Changes) -> Endpoint {
    write(MethodFilter::POST, op, false)
}
fn patch(op: Changes) -> Endpoint {
    write(MethodFilter::PATCH, op, false)
}
fn delete(op: Changes) -> Endpoint {
    write(MethodFilter::DELETE, op, false)
}
fn read(op: fn(&Collections, &Identity, &str) -> Result<Value>) -> Endpoint {
    get(
        move |State(store): State<Arc<Store>>,
              Extension(user): Extension<Identity>,
              Path(id): Path<String>| async move {
            let ws = store.read()?;
            op(&ws.data, &user, &id).map(Json)
        },
    )
}
pub fn routes() -> Routes {
    Router::new()
        .merge(purchases::routes())
        .merge(materials::routes())
        .merge(parts::routes())
        .merge(cuts::routes())
        .merge(shop::routes())
        .merge(machines::routes())
        .merge(revisions::routes())
        .merge(fabrication::routes())
}
fn uid() -> String {
    Uuid::new_v4().to_string()
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn records<'a>(d: &'a Collections, key: &str) -> &'a Rows {
    static EMPTY: std::sync::LazyLock<Rows> = std::sync::LazyLock::new(Rows::default);
    d.get(key).unwrap_or(&EMPTY)
}
fn find<'a>(d: &'a Collections, table: &str, key: &Value) -> Option<&'a Value> {
    key.as_str()
        .and_then(|s| records(d, table).iter().find(|r| r["id"] == s))
}
fn pos(d: &Collections, table: &str, key: &str) -> Result<usize> {
    records(d, table)
        .iter()
        .position(|r| r["id"] == key)
        .ok_or(Missing)
}
fn record<'a>(d: &'a Collections, table: &str, key: &str) -> Result<&'a Value> {
    Ok(&d[table][pos(d, table, key)?])
}
fn parse<T: DeserializeOwned>(body: Value) -> Result<T> {
    serde_json::from_value(body).map_err(|_| Bad("Invalid inventory command."))
}
fn check(text: &str, min: usize, max: usize) -> Result<()> {
    if (min..=max).contains(&text.trim().chars().count()) {
        Ok(())
    } else {
        Err(Bad("Invalid text length."))
    }
}
fn linked<'a>(d: &'a Collections, user: &Identity, roles: &[&str]) -> Option<&'a Value> {
    if !roles.contains(&user.role.as_str()) {
        return None;
    }
    let member = record(d, "members", user.member_id.as_deref()?).ok()?;
    roles.contains(&text(&member["role"])).then_some(member)
}
const SHOP: &[&str] = &["student", "lead", "mentor", "admin"];
const LEADS: &[&str] = &["lead", "mentor", "admin"];
const REVIEWERS: &[&str] = &["mentor", "admin"];
fn actor<'a>(d: &'a Collections, user: &Identity, roles: &[&str]) -> Result<&'a Value> {
    linked(d, user, roles).ok_or(Forbidden(
        "A roster member with the required role must sign in.",
    ))
}
fn save(
    d: &mut Collections,
    user: &Identity,
    table: &str,
    kind: &str,
    at: Option<usize>,
    row: Value,
) -> Result<Value> {
    let operation = if let Some(i) = at {
        rows(d, table)[i] = row.clone();
        "update"
    } else {
        rows(d, table).push(row.clone());
        "create"
    };
    audit(d, user, operation, kind, &row);
    Ok(json!({"item":row}))
}
fn remove(
    d: &mut Collections,
    user: &Identity,
    table: &str,
    kind: &str,
    key: &str,
) -> Result<Value> {
    let item = crate::records::remove(d, table, key)?;
    audit(d, user, "delete", kind, &item);
    Ok(json!({"item":item}))
}
fn round(n: f64) -> f64 {
    (n * 1e12).round() / 1e12
}
fn number(v: &Value) -> Result<f64> {
    v.as_f64().ok_or(Bad("Expected a finite number."))
}

mod fabrication;
mod revisions;
pub(crate) use machines::pairing_issue;
pub(crate) use parts::{detach_targets, provenance};
fn valid_key(key: &str) -> bool {
    (8..=100).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[cfg(test)]
mod tests;
