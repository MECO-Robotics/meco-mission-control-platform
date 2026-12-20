use super::*;
use axum::{
    Extension, Json,
    extract::{Path, State},
};

const MAX: u64 = 9_007_199_254_740_991;
fn number(v: &Value, k: &str) -> Result<u64> {
    v[k].as_u64()
        .filter(|n| *n <= MAX)
        .ok_or(Bad("Invalid piece count or version."))
}
fn balances(v: &Value) -> Result<Value> {
    let mut stations:Vec<_>=arr(&v["stages"]).iter().enumerate().map(|(i,name)|json!({"name":name,"waiting":if i==0{v["quantity"].clone()}else{json!(0)},"rework":0})).collect();
    let mut holds: Vec<Value> = Vec::new();
    let (mut finished, mut scrapped) = (0, 0);
    for movement in arr(&v["history"]) {
        let stage = number(movement, "stage")? as usize;
        let source = text(movement, "source")?;
        let (advance, rework, scrap) = (
            number(movement, "advance")?,
            number(movement, "rework")?,
            number(movement, "scrap")?,
        );
        if source == "rework" {
            let hold = holds
                .iter_mut()
                .find(|h| h["id"] == movement["holdId"] && h["stage"] == stage)
                .ok_or(Conflict("Select a hold at this operation."))?;
            let left = number(hold, "remaining")?
                .checked_sub(advance + scrap)
                .ok_or(Conflict("Reinspection exceeds this hold."))?;
            hold["remaining"] = json!(left);
        } else if rework > 0 {
            holds.push(json!({"id":movement["operationId"],"stage":stage,"remaining":rework,"reason":movement["note"]}));
        }
        let station = stations
            .get_mut(stage)
            .ok_or(Conflict("Unknown traveler stage."))?;
        let remaining = number(station, source)?
            .checked_sub(advance + rework + scrap)
            .ok_or(Conflict("Movement exceeds available pieces."))?;
        station[source] = json!(remaining);
        station["rework"] = json!(number(station, "rework")? + rework);
        scrapped += scrap;
        if let Some(next) = stations.get_mut(stage + 1) {
            next["waiting"] = json!(number(next, "waiting")? + advance)
        } else {
            finished += advance;
        }
    }
    holds.retain(|h| h["remaining"] != 0);
    Ok(
        json!({"holds":holds,"quantity":v["quantity"],"stages":stations,"history":v["history"],"finished":finished,"scrapped":scrapped}),
    )
}

pub(super) async fn get(
    State(store): State<Arc<Store>>,
    Extension(a): Extension<Identity>,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let ws = store.read()?;
    let t = find(&ws.data, "tasks", &json!(id))?;
    let traveler = find(&ws.data, "taskTravelers", &t["id"])
        .ok()
        .map(balances)
        .transpose()?;
    Ok(Json(
        json!({"item":traveler,"canStart":a.is_mentor(),"canMove":a.is_mentor()||a.member_id.as_deref().is_some_and(|id|assigned(t,id))}),
    ))
}

pub(super) fn record(d: &mut Collections, a: &Identity, id: &str, mut v: Value) -> Result<Value> {
    validate_extra("traveler", &mut v)?;
    let t = find(d, "tasks", &json!(id))?;
    let details = &t["manufacturingDetails"];
    let start = v["kind"] == "start";
    if !a.is_mentor() && (start || !assigned(t, linked(a)?)) {
        return Err(Forbidden("Assigned operators or leads only."));
    }
    if details["fulfillmentSource"] != "in-house" {
        return Err(Conflict("In-house manufacturing task required."));
    }
    let current = find(d, "taskTravelers", &t["id"]).ok();
    if start {
        if let Some(saved) = current {
            if v["operationId"] == saved["operationId"]
                && v["quantity"] == saved["quantity"]
                && v["stages"] == saved["stages"]
            {
                return Ok(item(balances(saved)?));
            }
            return Err(Conflict("Traveler already started."));
        }
        if v["quantity"] != details["quantity"] {
            return Err(Conflict("Batch quantity changed."));
        }
        v["id"] = json!(id);
        v["history"] = json!([]);
        let output = balances(&v)?;
        rows(d, "taskTravelers").push(v);
        return Ok(item(output));
    }
    let source = text(&v, "source")?;
    let note = v["note"].as_str().ok_or(Bad("Note required."))?;
    let saved = current.ok_or(Conflict("Start the traveler first."))?;
    let history = arr(&saved["history"]);
    if let Some(old) = history
        .iter()
        .find(|e| e["operationId"] == v["operationId"])
    {
        if [
            "stage", "version", "source", "holdId", "advance", "rework", "scrap", "note",
        ]
        .iter()
        .any(|k| v[*k] != old[*k])
        {
            return Err(Conflict("Movement ID reused."));
        }
        return Ok(item(balances(saved)?));
    }
    if v["operationId"] == saved["operationId"] || number(&v, "version")? != history.len() as u64 {
        return Err(Conflict("Traveler changed."));
    }
    let rework = number(&v, "rework")?;
    let scrap = number(&v, "scrap")?;
    if number(&v, "advance")? + rework + scrap == 0
        || (source == "rework") != v.get("holdId").is_some()
        || (source == "rework" && rework > 0)
        || ((rework + scrap > 0 || source == "rework") && note.trim().is_empty())
    {
        return Err(Conflict(
            "Record reinspection evidence for rework and reasons for holds or scrap.",
        ));
    }
    let mut next = saved.clone();
    v["actor"] = json!(a.member_id);
    v["recordedAt"] = json!(now());
    next["history"]
        .as_array_mut()
        .ok_or(ApiError::Internal)?
        .push(v);
    let output = balances(&next)?;
    replace(d, "taskTravelers", &next)?;
    Ok(item(output))
}
