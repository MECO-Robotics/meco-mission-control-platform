pub(crate) use crate::store::audit;
use crate::{
    ApiError, Result,
    auth::Identity,
    store::{Collections, rows},
};
pub(crate) use ApiError::{Bad, Conflict, Forbidden, Missing};
use serde_json::{Value, json};

pub(crate) fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
pub(crate) fn uuid() -> Value {
    json!(uuid::Uuid::new_v4())
}
pub(crate) fn item(v: Value) -> Value {
    json!({"item":v})
}
pub(crate) fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub(crate) fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or(Bad("Required text missing."))
}
pub(crate) fn fields(v: &mut Value, keys: &[&str]) -> Result<()> {
    for (k, value) in v.as_object_mut().ok_or(Bad("Expected an object."))? {
        if !keys.contains(&k.as_str()) {
            return Err(Bad("Unknown field."));
        }
        if let Some(s) = value.as_str() {
            *value = json!(s.trim())
        }
    }
    Ok(())
}
pub(crate) fn merge(record: &mut Value, values: Value) -> Result<()> {
    let Value::Object(map) = values else {
        return Err(Bad("Expected fields."));
    };
    record
        .as_object_mut()
        .ok_or(ApiError::Internal)?
        .extend(map);
    Ok(())
}
pub(crate) fn unique(values: &Value) -> Value {
    let mut result = vec![];
    for value in arr(values) {
        if !value.is_null() && !result.contains(value) {
            result.push(value.clone())
        }
    }
    Value::Array(result)
}
pub(crate) fn find<'a>(d: &'a Collections, table: &str, id: &Value) -> Result<&'a Value> {
    let key = id.as_str().ok_or(Missing)?;
    d[table].position(key).map(|i| &d[table][i]).ok_or(Missing)
}
pub(crate) fn replace(d: &mut Collections, table: &str, v: &Value) -> Result<()> {
    let i = d[table]
        .position(v["id"].as_str().ok_or(Missing)?)
        .ok_or(Missing)?;
    rows(d, table).replace(i, v.clone());
    Ok(())
}
pub(crate) fn remove(d: &mut Collections, table: &str, id: &str) -> Result<Value> {
    let index = d[table].position(id).ok_or(Missing)?;
    Ok(rows(d, table).remove(index))
}
pub(crate) fn mentor(a: &Identity) -> Result<()> {
    if a.is_mentor() {
        Ok(())
    } else {
        Err(Forbidden("Lead or mentor access required."))
    }
}
pub(crate) fn reviewer(a: &Identity) -> Result<()> {
    if a.role == "mentor" || a.is_admin() {
        Ok(())
    } else {
        Err(Forbidden("Mentor or admin access required."))
    }
}
pub(crate) fn linked(a: &Identity) -> Result<&str> {
    a.member_id
        .as_deref()
        .ok_or(Forbidden("A linked roster member is required."))
}
pub(crate) fn active(member: &Value, season: &Value) -> bool {
    member["seasonId"] == *season || contains(&member["activeSeasonIds"], season)
}
pub(crate) fn assigned(t: &Value, id: &str) -> bool {
    t["ownerId"] == id || contains(&t["assigneeIds"], &json!(id))
}
pub(crate) fn check_date(v: &Value) -> Result<()> {
    if !v.is_null()
        && v.as_str()
            .is_none_or(|s| s.len() != 10 || s.parse::<chrono::NaiveDate>().is_err())
    {
        return Err(Bad("Invalid date."));
    }
    Ok(())
}
pub(crate) fn contains(ids: &Value, id: &Value) -> bool {
    arr(ids).contains(id)
}

pub(crate) type Contracts = std::collections::BTreeMap<String, jsonschema::Validator>;
pub(crate) fn contracts(raw: &str) -> Contracts {
    let definitions: std::collections::BTreeMap<String, Value> =
        serde_json::from_str(raw).expect("command contracts");
    definitions
        .into_iter()
        .map(|(name, schema)| {
            (
                name,
                jsonschema::options()
                    .should_validate_formats(true)
                    .build(&schema)
                    .expect("valid command contract"),
            )
        })
        .collect()
}

pub(crate) fn trim_fields(v: &mut Value) {
    match v {
        Value::String(s) => *s = s.trim().to_owned(),
        Value::Array(values) => values.iter_mut().for_each(trim_fields),
        Value::Object(map) => map.values_mut().for_each(trim_fields),
        _ => {}
    }
}
