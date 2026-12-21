use super::*;
const TABLE: &str = "materials";
const TX: &str = "materialTransactions";
const COUNTS: &str = "physicalCounts";

pub(super) fn routes() -> Routes {
    Router::new()
        .route("/api/materials", create(edit))
        .route(
            "/api/materials/{id}",
            patch(edit).merge(delete(drop_material)),
        )
        .route(
            "/api/materials/{id}/transactions",
            read(history).merge(create(movement)),
        )
        .route(
            "/api/materials/{id}/counts",
            read(counts).merge(post(observe)),
        )
        .route(
            "/api/materials/{id}/counts/{count}/approve",
            axum::routing::post(approve),
        )
}
fn edit(d: &mut Collections, user: &Identity, key: &str, mut input: Value) -> Result<Value> {
    fields(
        &mut input,
        &[
            "name",
            "category",
            "unit",
            "location",
            "reorderPoint",
            "preferredVendorId",
            "notes",
            "photoUrl",
        ],
    )?;
    let at = if key.is_empty() {
        None
    } else {
        Some(pos(d, TABLE, key)?)
    };
    let mut item = if let Some(i) = at {
        d[TABLE][i].clone()
    } else {
        json!({"id":uid(),"onHandQuantity":0,"notes":""})
    };
    apply(&mut item, input)?;
    if item["photoUrl"] == "" {
        item.as_object_mut().unwrap().remove("photoUrl");
    }
    if item["reorderPoint"].as_f64().is_some_and(|n| n < 0.0)
        || (!item["preferredVendorId"].is_null() && text(&item["preferredVendorId"]).is_empty())
        || item
            .get("photoUrl")
            .is_some_and(|url| url::Url::parse(text(url)).is_err())
    {
        return Err(Bad("Invalid reorder point, vendor or photo URL."));
    }
    check(text(&item["name"]), 2, usize::MAX)?;
    check(text(&item["location"]), 1, usize::MAX)?;
    check(text(&item["unit"]), 1, usize::MAX)?;
    if let Some(i) = at {
        let prev = &d[TABLE][i];
        let changed = prev["unit"] != item["unit"];
        if changed
            && (prev["onHandQuantity"].as_f64() != Some(0.0)
                || records(d, "purchaseItems")
                    .iter()
                    .any(|order| order["materialId"] == key))
        {
            return Err(Conflict(
                "Cannot change units on stocked or ordered materials.",
            ));
        }
        if changed || (item["category"] == "tool" && prev["category"] != "tool") {
            if !cuts::pieces(d, key).is_empty() || shop::held(d, key) > 0.0 {
                return Err(Conflict("Remove piece marks and reservations first."));
            }
        }
        if changed
            && records(d, COUNTS)
                .iter()
                .any(|r| r["materialId"] == key && !r["approval"].is_null())
        {
            return Err(Conflict("Reconciled stock unit cannot change."));
        }
    }
    save(d, user, TABLE, "material", at, item)
}
fn drop_material(d: &mut Collections, user: &Identity, key: &str, _: Value) -> Result<Value> {
    if [
        "stockCuts",
        "eventSpares",
        COUNTS,
        TX,
        "purchaseItems",
        "partDefinitions",
    ]
    .iter()
    .any(|k| records(d, k).iter().any(|r| r["materialId"] == key))
        || records(d, "machineQualifications")
            .iter()
            .any(|q| q["machineId"] == key)
        || records(d, "tasks")
            .iter()
            .any(|r| r["manufacturingDetails"]["material"]["materialId"] == key)
    {
        return Err(Conflict("Catalog item is referenced."));
    }
    detach_targets(d, &[("material", &HashSet::from([key.to_owned()]))])?;
    remove(d, user, TABLE, "material", key)
}
fn history(d: &Collections, _: &Identity, key: &str) -> Result<Value> {
    record(d, TABLE, key)?;
    let mut items: Vec<_> = records(d, TX)
        .iter()
        .filter(|t| t["materialId"] == key)
        .collect();
    items.sort_by_key(|t| std::cmp::Reverse(text(&t["recordedAt"])));
    Ok(json!({"items":items}))
}
pub(super) fn last_movement(d: &Collections, key: &str) -> Value {
    records(d, TX)
        .iter()
        .rev()
        .find(|t| t["materialId"] == key)
        .map(|r| r["id"].clone())
        .unwrap_or_default()
}
fn prior<'a>(d: &'a Collections, key: &str, op: &str) -> Option<&'a Value> {
    records(d, TX)
        .iter()
        .find(|r| r["materialId"] == key && r["operationId"] == op)
}
pub(super) fn whole_units(material: &Value) -> bool {
    matches!(
        text(&material["unit"]).trim().to_ascii_lowercase().as_str(),
        "each"
            | "ea"
            | "pc"
            | "pcs"
            | "piece"
            | "pieces"
            | "unit"
            | "units"
            | "kit"
            | "kits"
            | "pack"
            | "packs"
            | "set"
            | "sets"
            | "box"
            | "boxes"
            | "case"
            | "cases"
    )
}

pub(super) fn deposit(d: &mut Collections, key: &str, location: &str, tx: Value) -> Result<()> {
    if prior(d, key, text(&tx["operationId"])).is_some() {
        return Err(Conflict("Duplicate inventory operation."));
    }
    let i = pos(d, TABLE, key)?;
    let item = &mut rows(d, TABLE)[i];
    if let Some(balance) = item["onHandQuantity"].as_f64() {
        if balance == 0.0 {
            item["location"] = json!(location)
        } else if text(&item["location"]).trim() != location {
            return Err(Conflict("Use the existing stock location."));
        }
        item["onHandQuantity"] = json!(round(balance + number(&tx["quantityDelta"])?));
    }
    rows(d, TX).push(tx);
    Ok(())
}
pub(super) fn movement(
    d: &mut Collections,
    user: &Identity,
    key: &str,
    mut body: Value,
) -> Result<Value> {
    fields(
        &mut body,
        &[
            "operationId",
            "movementType",
            "quantity",
            "reason",
            "adjustmentDirection",
            "taskId",
            "projectId",
        ],
    )?;
    let op = text(&body["operationId"]);
    check(op, 1, 200)?;
    let reason = text(&body["reason"]);
    check(reason, 1, 1000)?;
    let qty = body["quantity"]
        .as_f64()
        .or_else(|| text(&body["quantity"]).parse::<f64>().ok())
        .filter(|n| n.is_finite() && *n <= 1_000_000.0 && round(*n) > 0.0)
        .ok_or(Bad("Invalid quantity."))?;
    let kind = text(&body["movementType"]);
    let delta = match (kind, body.get("adjustmentDirection").map(text)) {
        ("receipt", None) | ("adjustment", Some("increase")) => round(qty),
        ("consumption", None) | ("adjustment", Some("decrease")) => -round(qty),
        _ => return Err(Bad("Invalid movement type or direction.")),
    };
    let i = pos(d, TABLE, key)?;
    let item = &d[TABLE][i];
    if let Some(prev) = prior(d, key, op) {
        if prev["purchaseItemId"].is_null()
            && prev["purchaseReceiptId"].is_null()
            && prev["quantityDelta"].as_f64() == Some(delta)
            && ["movementType", "reason", "projectId", "taskId"]
                .iter()
                .all(|k| prev[*k] == body[*k])
        {
            return Ok(json!({"item":item,"transaction":prev,"replayed":true}));
        }
        return Err(Conflict("Inventory operation ID already used."));
    }
    if whole_units(item) && qty.fract() != 0.0 {
        return Err(Bad("Enter a whole number of stock units."));
    }
    if kind == "consumption" && item["category"] == "tool" {
        return Err(Bad("Tools cannot be consumed."));
    }
    let mut tx = json!({"id":uid(),"operationId":op,"movementType":kind,"materialId":key,"quantityDelta":delta,"reason":reason,"actorMemberId":user.member_id,"recordedAt":now()});
    for (k, table) in [("taskId", "tasks"), ("projectId", "projects")] {
        if let Some(v) = body.get(k) {
            if find(d, table, v).is_none() {
                return Err(Bad("Invalid inventory movement reference."));
            }
            tx[k] = v.clone()
        }
    }
    let balance = item["onHandQuantity"].as_f64().map(|n| round(n + delta));
    if delta < 0.0 && balance.is_none_or(|n| n < 0.0) {
        return Err(Conflict("Insufficient or unknown stock."));
    }
    if kind == "consumption" && balance.unwrap_or_default() < shop::held(d, key) {
        return Err(Conflict("Stock reserved for an event."));
    }
    rows(d, TABLE)[i]["onHandQuantity"] = json!(balance);
    rows(d, TX).push(tx.clone());
    audit(d, user, "create", "material-transaction", &tx);
    Ok(json!({"item":d[TABLE][i],"transaction":tx,"replayed":false}))
}
pub(super) fn withdraw(d: &mut Collections, user: &Identity, key: &str, body: Value) -> Result<()> {
    let result = movement(d, user, key, body)?;
    if result["replayed"] == true {
        return Err(Conflict("Movement already recorded."));
    }
    Ok(())
}

fn counts(d: &Collections, user: &Identity, key: &str) -> Result<Value> {
    let item = record(d, TABLE, key)?;
    let history: Vec<_> = records(d, COUNTS)
        .iter()
        .filter(|r| r["materialId"] == key)
        .collect();
    Ok(
        json!({"material":item,"history":history,"previousMovementId":last_movement(d,key),
        "previousCountId":history.last().map(|v|&v["id"]),"canCount":linked(d,user,SHOP).is_some(),"canApprove":linked(d,user,REVIEWERS).is_some()}),
    )
}
fn check_count(sheet: &Value, obs: &Value, expected: &Value) -> Result<()> {
    if sheet["previousMovementId"] != obs["previousMovementId"]
        || sheet["previousCountId"] != *expected
        || sheet["material"]["location"] != obs["location"]
        || sheet["material"]["unit"] != obs["unit"]
    {
        return Err(Conflict(
            "Stock, location or count changed. Refresh and recount.",
        ));
    }
    Ok(())
}
fn observe(d: &mut Collections, user: &Identity, key: &str, mut obs: Value) -> Result<Value> {
    let counter = actor(d, user, SHOP)?;
    let allowed = [
        "operationId",
        "previousMovementId",
        "previousCountId",
        "countedQuantity",
        "location",
        "unit",
        "note",
    ];
    if !obs.is_object()
        || obs
            .as_object()
            .unwrap()
            .keys()
            .any(|k| !allowed.contains(&k.as_str()))
    {
        return Err(Bad("Invalid observation."));
    }
    for k in ["previousMovementId", "previousCountId"] {
        if !obs
            .get(k)
            .is_some_and(|v| v.is_null() || !text(v).is_empty())
        {
            return Err(Bad("Missing count anchor."));
        }
    }
    if let Some(id) = obs["previousCountId"].as_str() {
        check(id, 1, 120)?;
        obs["previousCountId"] = json!(id.trim());
    }
    if !obs["location"].is_string()
        || !obs["unit"].is_string()
        || obs.get("note").is_some_and(|v| !v.is_string())
    {
        return Err(Bad("Invalid count fields."));
    }
    obs["note"] = json!(text(&obs["note"]).trim());
    check(text(&obs["note"]), 0, 500)?;
    obs["operationId"] = json!(text(&obs["operationId"]).trim());
    let op = text(&obs["operationId"]);
    check(op, 1, 120)?;
    let n = number(&obs["countedQuantity"])?;
    if !(0.0..=1e9).contains(&n) || n != round(n) {
        return Err(Bad("Invalid count."));
    }
    let sheet = counts(d, user, key)?;
    if whole_units(&sheet["material"]) && n.fract() != 0.0 {
        return Err(Bad("Enter a whole number of stock units."));
    }
    if let Some(prev) = records(d, COUNTS).iter().find(|v| v["id"] == op) {
        if prev["materialId"] == key
            && prev["counterId"] == counter["id"]
            && prev["observation"] == obs
        {
            return Ok(json!({"item":prev}));
        }
        return Err(Conflict("Count operation ID already used."));
    }
    check_count(&sheet, &obs, &obs["previousCountId"])?;
    let row = json!({"id":op,"materialId":key,"observation":obs,"counterId":counter["id"],"observedAt":now(),"expectedQuantity":sheet["material"]["onHandQuantity"],"approval":null});
    rows(d, COUNTS).push(row.clone());
    Ok(json!({"item":row}))
}
async fn approve(
    State(store): State<Arc<Store>>,
    Extension(user): Extension<Identity>,
    Path((key, count)): Path<(String, String)>,
) -> Result<Json<Value>> {
    blocking(move || store.mutate(move |d| reconcile(d, &user, &key, &count)))
        .await
        .map(Json)
}
fn reconcile(d: &mut Collections, user: &Identity, key: &str, count: &str) -> Result<Value> {
    let reviewer = actor(d, user, REVIEWERS)?;
    let sheet = counts(d, user, key)?;
    let i = pos(d, COUNTS, count)?;
    let mut row = d[COUNTS][i].clone();
    if row["materialId"] != key {
        return Err(Missing);
    }
    if !row["approval"].is_null() {
        return Ok(json!({"item":row}));
    }
    let obs = &row["observation"];
    check_count(&sheet, obs, &row["id"])?;
    let at = now();
    let mut op = format!("count-{count}");
    while prior(d, key, &op).is_some() {
        op = uid()
    }
    let tx = json!({"id":uid(),"operationId":op,"movementType":"physical-count","materialId":key,"countedQuantity":obs["countedQuantity"],
        "quantityDelta":null,"recordedAt":at,"actorMemberId":reviewer["id"],"reason":if text(&obs["note"]).is_empty(){"Physical count verified"}else{text(&obs["note"])}});
    row["approval"] = json!({"at":at,"reviewerId":reviewer["id"]});
    let j = pos(d, TABLE, key)?;
    rows(d, TABLE)[j]["onHandQuantity"] = tx["countedQuantity"].clone();
    rows(d, TX).push(tx.clone());
    rows(d, COUNTS)[i] = row.clone();
    audit(d, user, "create", "material-transaction", &tx);
    Ok(json!({"item":row}))
}
