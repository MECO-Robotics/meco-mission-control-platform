mod attendance;
mod calendar;
mod engineering;
mod packing;
mod risks;
mod roster;
mod shop;
use crate::{
    ApiError::{self, *},
    Result,
    auth::Identity,
    blocking,
    records::*,
    scope::{field, id},
    store::{Collections, Store, audit, rows},
    validate_command,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::{Method, StatusCode},
    routing::{get, patch, post},
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Clone, Copy, PartialEq)]
enum Resource {
    Member,
    Team,
    Risk,
    Meeting,
    Milestone,
    Subsystem,
    Mechanism,
}
use Resource::*;
impl Resource {
    fn spec(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Member => ("members", "members", "member"),
            Team => (
                "responsible-groups",
                "responsibleGroups",
                "responsible-group",
            ),
            Risk => ("risks", "risks", "risk"),
            Meeting => ("meetings", "meetings", "meeting"),
            Milestone => ("milestones", "milestones", "milestone"),
            Subsystem => ("subsystems", "subsystems", "subsystem"),
            Mechanism => ("mechanisms", "mechanisms", "mechanism"),
        }
    }
    fn change(
        self,
        d: &mut Collections,
        actor: &Identity,
        key: &str,
        method: Method,
        mut input: Value,
    ) -> Result<Value> {
        let (_, table, kind) = self.spec();
        let create = method == Method::POST;
        let delete = method == Method::DELETE;
        if matches!(self, Team | Member | Meeting | Subsystem | Mechanism) {
            mentor(actor)?
        }
        if !delete {
            trim_fields(&mut input);
            static COMMANDS: std::sync::LazyLock<Contracts> = std::sync::LazyLock::new(|| {
                let mut schemas: Value =
                    serde_json::from_str(include_str!("planning/commands.json"))
                        .expect("planning schema");
                let mut validators = contracts(include_str!("planning/commands.json"));
                for (name, schema) in schemas.as_object_mut().unwrap() {
                    schema.as_object_mut().unwrap().remove("required");
                    validators.insert(
                        format!("{name}Patch"),
                        jsonschema::options()
                            .should_validate_formats(true)
                            .build(schema)
                            .expect("patch schema"),
                    );
                }
                validators
            });
            let schema = if create {
                kind.to_owned()
            } else {
                format!("{kind}Patch")
            };
            if COMMANDS
                .get(&schema)
                .is_some_and(|validator| !validator.is_valid(&input))
            {
                return Err(Bad("Invalid planning fields."));
            }
        }
        let mut row = if create {
            json!({"id":uuid()})
        } else {
            find(d, table, &json!(key))?.clone()
        };
        if !input.is_object() || !create && !delete && input == json!({}) {
            return Err(Bad("Expected nonempty changes."));
        }
        let before = row.clone();
        match self {
            Member => roster::member(d, actor, &mut row, &mut input, create, delete)?,
            Team => roster::team(d, &mut row, &mut input, create, delete)?,
            Risk => risks::edit(d, actor, &mut row, &mut input, create, delete)?,
            Meeting | Milestone => calendar::edit(d, self, &mut row, &mut input, create, delete)?,
            Subsystem | Mechanism => {
                engineering::edit(d, self, &mut row, &mut input, create, delete)?
            }
        }
        if delete {
            remove(d, table, key)?;
        } else if create {
            rows(d, table).push(row.clone())
        } else {
            replace(d, table, &row)?
        }
        if create {
            engineering::generate(d, actor, self, &row)?
        }
        if matches!(self, Member | Team) {
            roster::primaries(d, id(&row), arr(&input["primaryMemberIds"]));
            if !delete && self == Team {
                row = find(d, table, &row["id"])?.clone()
            }
        }
        let action = if create {
            "create"
        } else if delete {
            "delete"
        } else {
            "update"
        };
        audit(d, actor, action, kind, &row);
        if !create && !delete {
            rows(d, "actions")[0]["changedFields"] = json!(
                input
                    .as_object()
                    .ok_or(Internal)?
                    .keys()
                    .filter(|k| before[*k] != row[*k])
                    .collect::<Vec<_>>()
            );
        }
        Ok(json!({"item":row}))
    }
}
pub fn routes() -> Router<Arc<Store>> {
    let mut api = Router::new()
        .route(
            "/api/tasks/{id}/shop-appointments",
            get(shop::read).post(shop::post),
        )
        .route(
            "/api/milestones/{id}/packing",
            get(packing::read).put(packing::put),
        )
        .route("/api/meetings", get(calendar::meetings))
        .route(
            "/api/meetings/{meetingId}/attendance",
            post(attendance::confirm),
        );
    for resource in [Member, Team, Risk, Meeting, Milestone, Subsystem, Mechanism] {
        let path = format!("/api/{}", resource.spec().0);
        let save = move |State(store): State<Arc<Store>>,
                         Extension(user): Extension<Identity>,
                         Path(params): Path<HashMap<String, String>>,
                         method: Method,
                         body: Option<Json<Value>>| async move {
            let status = if method == Method::POST {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            };
            let id = params.get("id").cloned().unwrap_or_default();
            let body = body.map_or_else(|| json!({}), |b| b.0);
            let response =
                blocking(move || store.mutate(|d| resource.change(d, &user, &id, method, body)))
                    .await?;
            Ok::<_, ApiError>((status, Json(response)))
        };
        api = api
            .route(&path, post(save))
            .route(&format!("{path}/{{id}}"), patch(save).delete(save));
    }
    api
}
fn update(row: &mut Value, input: &Value, defaults: Value, create: bool) -> Result<()> {
    if create {
        merge(row, defaults)?
    }
    merge(row, input.clone())
}
fn season(d: &Collections) -> Value {
    d["seasons"]
        .first()
        .map_or_else(|| json!("default-season"), |s| s["id"].clone())
}
fn links(d: &Collections, r: &mut Value, k: &str, table: &str) -> Result<()> {
    if !r[k].is_array()
        || arr(&r[k])
            .iter()
            .any(|key| !key.is_string() || find(d, table, key).is_err())
    {
        return Err(Bad("Invalid linked records."));
    }
    r[k] = unique(&r[k]);
    Ok(())
}
fn detach(d: &mut Collections, kind: &str, row: &Value) -> Result<()> {
    crate::inventory::detach_targets(d, &[(kind, &HashSet::from([id(row).to_owned()]))])
}
