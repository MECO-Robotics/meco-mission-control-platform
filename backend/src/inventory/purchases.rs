use super::*;

pub(super) fn routes() -> Routes {
    Router::new()
        .route("/api/purchases", get(index).merge(create(submit)))
        .route(
            "/api/purchases/{id}",
            patch(submit).merge(delete(drop_item)),
        )
        .route("/api/purchases/{id}/transition", post(transition))
        .route("/api/purchases/{id}/receipts", post(receive))
}
async fn index(
    State(store): State<Arc<Store>>,
    Query(page): Query<Page>,
    Query(filter): Query<Selection>,
) -> Result<Json<Value>> {
    let ws = store.read()?;
    let tasks = filter.person_id.map(|person| {
        ws.data["tasks"]
            .iter()
            .filter(|t| {
                t["ownerId"] == person
                    || t["requestedById"] == person
                    || list(&t["assigneeIds"]).iter().any(|v| v == &person)
            })
            .map(|t| text(&t["id"]))
            .collect::<HashSet<_>>()
    });
    let items = ws.data["purchaseItems"]
        .iter()
        .filter(|v| {
            tasks
                .as_ref()
                .is_none_or(|ids| ids.contains(text(&v["taskId"])))
        })
        .collect();
    Ok(Json(page.response(items)))
}

const TABLE: &str = "purchaseItems";
const PROTECTED: &[&str] = &[
    "taskId",
    "kind",
    "approvalStatus",
    "approvedById",
    "approvedAt",
    "orderStatus",
    "finalCost",
    "purchaseOrderNumber",
    "orderedAt",
    "deliveredAt",
];
fn validate_destination(item: &Value) -> Result<()> {
    if !item["partDefinitionId"].is_null() && !item["materialId"].is_null() {
        return Err(Bad("Choose either a part or a material for receiving."));
    }
    Ok(())
}

fn validate_shipping(v: &Value) -> Result<()> {
    crate::records::check_date(&v["expectedDeliveryDate"])?;
    if !v["trackingNumber"].is_null() {
        check(text(&v["trackingNumber"]), 1, 200)?;
    }
    if !v["trackingUrl"].is_null()
        && !url::Url::parse(text(&v["trackingUrl"]))
            .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
    {
        return Err(Bad("Enter an HTTP or HTTPS tracking URL."));
    }
    Ok(())
}

fn validate(d: &Collections, v: &Value) -> Result<()> {
    validate_shipping(v)?;
    validate_destination(v)?;
    let task = find(d, "tasks", &v["taskId"]);
    if task.is_none() && v["sourceReference"].is_null() {
        return Err(Bad("The procurement task does not exist."));
    }
    if v["kind"] == "manufacturing-service" {
        let task = task.ok_or(Bad("Missing manufacturing task."))?;
        let project = find(d, "projects", &task["projectId"]);
        let work = find(d, "workTypes", &task["workTypeId"]);
        if task["manufacturingDetails"]["fulfillmentSource"] != "outsourced"
            || !project.is_some_and(|p| p["projectType"] == "robot")
            || !work.is_some_and(|w| w["projectType"] == "robot" && w["code"] == "manufacturing")
        {
            return Err(Bad("Select an outsourced robot manufacturing task."));
        }
    } else {
        if task.is_some_and(|t| !t["manufacturingDetails"].is_null()) {
            return Err(Bad("COTS purchases cannot target manufacturing tasks."));
        }
        if (!v["partDefinitionId"].is_null()
            || find(d, "materials", &v["materialId"]).is_some_and(materials::whole_units))
            && !v["quantity"]
                .as_f64()
                .is_some_and(|n| n > 0.0 && n.fract() == 0.0 && n <= 9007199254740991.0)
        {
            return Err(Bad("Countable purchases require whole quantities."));
        }
    }
    for (key, collection) in [
        ("partDefinitionId", "partDefinitions"),
        ("materialId", "materials"),
    ] {
        if !v[key].is_null() && find(d, collection, &v[key]).is_none() {
            return Err(Bad("Invalid inventory reference."));
        }
    }
    let quotes = list(&v["quotes"]);
    if quotes
        .iter()
        .any(|q| find(d, "vendors", &q["vendorId"]).is_none())
        || (!v["selectedQuoteId"].is_null()
            && !quotes.iter().any(|q| q["id"] == v["selectedQuoteId"]))
    {
        return Err(Bad("Unknown quote or vendor."));
    }
    Ok(())
}
fn normalize(v: &mut Value) -> Result<()> {
    if let Some(s) = v["quantity"].as_str() {
        v["quantity"] = json!(
            s.trim()
                .parse::<f64>()
                .map_err(|_| Bad("Invalid purchase quantity."))?
        )
    }
    if let Some(quotes) = v.get_mut("quotes").and_then(Value::as_array_mut) {
        for quote in quotes {
            for key in ["id", "vendorId"] {
                if let Some(id) = quote[key].as_str() {
                    quote[key] = json!(id.trim());
                }
            }
        }
    }
    for k in [
        "taskId",
        "title",
        "selectedQuoteId",
        "materialId",
        "partDefinitionId",
        "approvedById",
    ] {
        if let Some(s) = v[k].as_str() {
            v[k] = json!(s.trim())
        }
    }
    Ok(())
}
pub(super) fn add(d: &mut Collections, user: &Identity, _: &str, mut item: Value) -> Result<Value> {
    normalize(&mut item)?;
    crate::validate_command("purchaseItem", &item)?;
    if item["approvalStatus"] != "pending"
        || item["orderStatus"] != "not-ordered"
        || [
            "approvedById",
            "approvedAt",
            "finalCost",
            "purchaseOrderNumber",
            "orderedAt",
            "deliveredAt",
        ]
        .iter()
        .any(|k| !item[*k].is_null())
    {
        return Err(Forbidden(
            "Approval and order state must use the purchasing workflow.",
        ));
    }
    validate(d, &item)?;
    let task = find(d, "tasks", &item["taskId"]).ok_or(Bad("Missing task."))?;
    let project = find(d, "projects", &task["projectId"]).ok_or(Bad("Missing project."))?;
    item["id"] = json!(uid());
    item["seasonId"] = project["seasonId"].clone();
    item["projectId"] = task["projectId"].clone();
    item["receipts"] = json!([]);
    save(d, user, TABLE, "purchase-item", None, item)
}
fn received(item: &Value) -> f64 {
    round(
        list(&item["receipts"])
            .iter()
            .filter_map(|r| r["quantity"].as_f64())
            .sum(),
    )
}
fn exceeds(n: f64, limit: f64) -> bool {
    n - limit > f64::EPSILON * 8.0 * n.max(limit).max(1.0)
}
// JSON from a browser round-trips integral quantities and prices as integers.
fn same_terms(mut item: Value, mut expected: Value) -> bool {
    for value in [&mut item, &mut expected] {
        if let Some(n) = value["quantity"].as_f64() {
            value["quantity"] = json!(n);
        }
        if let Some(n) = value["finalCost"]["amount"].as_f64() {
            value["finalCost"]["amount"] = json!(n);
        }
        if let Some(quotes) = value["quotes"].as_array_mut() {
            for quote in quotes {
                if let Some(n) = quote["amount"]["amount"].as_f64() {
                    quote["amount"]["amount"] = json!(n);
                }
            }
        }
    }
    [
        "id",
        "taskId",
        "kind",
        "title",
        "quantity",
        "materialId",
        "partDefinitionId",
        "quotes",
        "selectedQuoteId",
        "approvalStatus",
        "orderStatus",
        "trackingNumber",
        "trackingUrl",
        "expectedDeliveryDate",
        "purchaseOrderNumber",
        "finalCost",
    ]
    .iter()
    .all(|k| item[*k] == expected[*k])
}

// The store commits the request, review and order change together or discards all three.
fn submit(d: &mut Collections, user: &Identity, key: &str, mut body: Value) -> Result<Value> {
    let fields = body
        .as_object_mut()
        .ok_or(Bad("Invalid purchase request."))?;
    let decision = fields.remove("decision");
    let order = fields.remove("transition");
    let mut result = if key.is_empty() {
        add(d, user, key, body)?
    } else {
        let expected = fields
            .remove("expected")
            .ok_or(Bad("Missing original purchase."))?;
        let i = pos(d, TABLE, key)?;
        if !same_terms(d[TABLE][i].clone(), expected) {
            return Err(Conflict(
                "This purchase changed. Reopen it and review the current terms.",
            ));
        }
        edit(d, user, key, body)?
    };
    let id = text(&result["item"]["id"]).to_owned();
    if let Some(decision) = decision {
        result = approval(d, user, &id, decision)?;
    }
    if let Some(order) = order {
        result = transition(d, user, &id, order)?;
    }
    Ok(result)
}
fn edit(d: &mut Collections, user: &Identity, key: &str, mut body: Value) -> Result<Value> {
    normalize(&mut body)?;
    let i = pos(d, TABLE, key)?;
    let current = &d[TABLE][i];
    let mut next = current.clone();
    let patch = body.as_object().ok_or(Bad("Invalid purchase change."))?;
    // Source records may have unknown quantities. Editors must always send known values.
    if patch
        .get("quantity")
        .is_some_and(|v| v.as_f64().is_none_or(|n| n < 1.0))
        || patch.get("taskId").is_some_and(|v| text(v).is_empty())
        || patch.keys().any(|k| {
            matches!(
                k.as_str(),
                "id" | "receipts" | "sourceReference" | "sourceStatus" | "projectId" | "seasonId"
            ) || current.get(k).is_none()
        })
    {
        return Err(Bad("Invalid purchase field."));
    }
    apply(&mut next, body)?;
    if current == &next {
        return Ok(json!({"item":current}));
    }
    if !list(&current["receipts"]).is_empty()
        && (["taskId", "kind", "partDefinitionId", "materialId"]
            .iter()
            .any(|k| current[*k] != next[*k])
            || next["quantity"]
                .as_f64()
                .is_none_or(|qty| exceeds(received(current), qty)))
    {
        return Err(Conflict("Receipt history prevents this purchase change."));
    }
    if PROTECTED.iter().any(|k| current[*k] != next[*k]) {
        return Err(if REVIEWERS.contains(&user.role.as_str()) {
            Conflict("Use approval or transition for workflow fields.")
        } else {
            Forbidden("Purchase workflow fields require an approver.")
        });
    }
    if current["approvalStatus"] != "pending" || current["orderStatus"] != "not-ordered" {
        return Err(Conflict("Only pending requests can be edited."));
    }
    validate(d, &next)?;
    save(d, user, TABLE, "purchase-item", Some(i), next)
}
fn approval(d: &mut Collections, user: &Identity, key: &str, decision: Value) -> Result<Value> {
    let reviewer = actor(d, user, REVIEWERS)?;
    if !matches!(text(&decision), "approved" | "rejected") {
        return Err(Bad("Invalid decision."));
    }
    let i = pos(d, TABLE, key)?;
    let mut item = d[TABLE][i].clone();
    if item["approvalStatus"] == decision {
        return Ok(json!({"item":item}));
    }
    if item["orderStatus"] != "not-ordered"
        || item["approvalStatus"] != "pending"
        || item["selectedQuoteId"].is_null()
        || !list(&item["quotes"])
            .iter()
            .any(|q| q["id"] == item["selectedQuoteId"])
    {
        return Err(Conflict(
            "Select a quote on a pending purchase before recording a decision.",
        ));
    }
    item["approvalStatus"] = decision;
    item["approvedById"] = reviewer["id"].clone();
    item["approvedAt"] = json!(now());
    save(d, user, TABLE, "purchase-item", Some(i), item)
}
fn transition(d: &mut Collections, user: &Identity, key: &str, mut body: Value) -> Result<Value> {
    actor(d, user, REVIEWERS)?;
    fields(
        &mut body,
        &[
            "orderStatus",
            "purchaseOrderNumber",
            "finalCost",
            "trackingNumber",
            "trackingUrl",
            "expectedDeliveryDate",
        ],
    )?;
    if body["purchaseOrderNumber"] == "" {
        return Err(Bad("Enter a purchase order number."));
    }
    let i = pos(d, TABLE, key)?;
    let mut item = d[TABLE][i].clone();
    let current = text(&item["orderStatus"]);
    let next = body.get("orderStatus").map_or(current, text);
    let shipping = ["trackingNumber", "trackingUrl", "expectedDeliveryDate"]
        .iter()
        .any(|k| body.get(*k).is_some());
    if shipping {
        if item["approvalStatus"] != "approved" || current == "cancelled" {
            return Err(Conflict(
                "Shipping updates require an approved, active purchase.",
            ));
        }
        validate_shipping(&body)?;
    } else if body.get("orderStatus").is_none() {
        return Err(Bad("Missing purchase order status."));
    }
    if !matches!(
        next,
        "not-ordered" | "ordered" | "shipped" | "delivered" | "cancelled"
    ) {
        return Err(Bad("Invalid purchase order status."));
    }
    if next == "ordered" && item["approvalStatus"] != "approved" {
        return Err(Conflict("Approval is required before ordering."));
    }
    if current != next {
        match (current, next) {
            ("not-ordered", "ordered") => item["orderedAt"] = json!(now()),
            ("ordered", "shipped") => {}
            ("shipped", "delivered") => item["deliveredAt"] = json!(now()),
            (_, "cancelled") if current != "delivered" => {}
            _ => return Err(Conflict("Invalid purchase transition.")),
        }
    }
    apply(&mut item, body)?;
    if item == d[TABLE][i] {
        return Ok(json!({"item":item}));
    }
    save(d, user, TABLE, "purchase-item", Some(i), item)
}
fn drop_item(d: &mut Collections, user: &Identity, key: &str, _: Value) -> Result<Value> {
    actor(d, user, REVIEWERS)?;
    if !list(&record(d, TABLE, key)?["receipts"]).is_empty() {
        return Err(Conflict("Purchase has receipt history."));
    }
    detach_targets(d, &[("purchase-item", &HashSet::from([key.to_owned()]))])?;
    remove(d, user, TABLE, "purchase-item", key)
}
fn receive(d: &mut Collections, user: &Identity, key: &str, mut body: Value) -> Result<Value> {
    actor(d, user, REVIEWERS)?;
    fields(&mut body, &["operationId", "quantity", "location"])?;
    let op = text(&body["operationId"]);
    let location = text(&body["location"]);
    check(op, 1, 200)?;
    check(location, 1, 200)?;
    let raw = number(&body["quantity"])?;
    let qty = round(raw);
    if qty <= 0.0 || raw > 1000.0 {
        return Err(Bad("Invalid receipt quantity."));
    }
    let i = pos(d, TABLE, key)?;
    let mut item = d[TABLE][i].clone();
    if let Some(r) = list(&item["receipts"])
        .iter()
        .find(|r| r["operationId"] == op)
    {
        if r["location"] != location || r["quantity"].as_f64() != Some(qty) {
            return Err(Conflict("Conflicting receipt replay."));
        }
        return Ok(json!({"item":item,"receipt":r}));
    }
    validate_destination(&item)?;
    let total = item["quantity"]
        .as_f64()
        .ok_or(Conflict("Unknown purchase quantity."))?;
    if !matches!(
        text(&item["orderStatus"]),
        "ordered" | "shipped" | "delivered"
    ) || exceeds(received(&item) + qty, total)
    {
        return Err(Conflict(
            "Purchase not ordered or receipt exceeds remaining quantity.",
        ));
    }
    let task = find(d, "tasks", &item["taskId"]);
    if task.is_none() && !item["taskId"].is_null() {
        return Err(Missing);
    }
    let project = task
        .map(|t| &t["projectId"])
        .or_else(|| item.get("projectId").filter(|v| !v.is_null()))
        .or_else(|| {
            records(d, "projects")
                .iter()
                .find(|p| p["projectType"] == "operations" && p["seasonId"] == item["seasonId"])
                .map(|p| &p["id"])
        })
        .ok_or(Missing)?
        .clone();
    let stamp = now();
    let receipt_id = uid();
    let mut ids = Vec::new();
    if item["kind"] != "manufacturing-service" {
        if !item["partDefinitionId"].is_null() {
            if raw.fract() != 0.0 {
                return Err(Bad("Expected whole part quantities."));
            }
            if find(d, "partDefinitions", &item["partDefinitionId"]).is_none() {
                return Err(Conflict("Missing part definition."));
            }
            let sub = task
                .map(|t| t["subsystemIds"][0].clone())
                .unwrap_or_default();
            for _ in 0..qty as usize {
                let part = parts::stock_part(&item["partDefinitionId"], &sub, location);
                ids.push(part["id"].clone());
                rows(d, "partInstances").push(part);
            }
        } else if let Some(material) = item["materialId"].as_str() {
            if raw.fract() != 0.0 && materials::whole_units(record(d, "materials", material)?) {
                return Err(Bad("Enter a whole number of stock units."));
            }
            let mut tx = json!({"id":uid(),"materialId":material,"operationId":op,"movementType":"receipt",
                "quantityDelta":qty,"reason":format!("Purchase receipt {key}"),"purchaseItemId":key,"purchaseReceiptId":receipt_id,
                "projectId":project,"recordedAt":stamp,"occurredAt":&stamp[..10],"actorMemberId":user.member_id,
                "sourceReference":format!("Purchase item {key}, receipt {receipt_id}")});
            if !item["taskId"].is_null() {
                tx["taskId"] = item["taskId"].clone()
            }
            materials::deposit(d, material, location, tx)?;
        }
    }
    let receipt = json!({"id":receipt_id,"operationId":op,"quantity":qty,"location":location,"receivedAt":stamp,"partInstanceIds":ids});
    if item["receipts"].is_null() {
        item["receipts"] = json!([])
    }
    item["receipts"]
        .as_array_mut()
        .ok_or(ApiError::Internal)?
        .push(receipt.clone());
    let mut result = save(d, user, TABLE, "purchase-item", Some(i), item)?;
    result["receipt"] = receipt;
    Ok(result)
}
