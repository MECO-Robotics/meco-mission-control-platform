use super::*;
const SPARES: &str = "eventSpares";
const LOANS: &str = "pitLoans";
pub(super) fn routes() -> Routes {
    Router::new()
        .route("/api/event-spares/stock", get(stock))
        .route(
            "/api/materials/{id}/event-spares",
            read(sheet).merge(post(change)),
        )
        .route("/api/pit-loans", get(loans).merge(post(loan)))
        .route("/api/pit-loans/{id}/returns", post(loan))
}
pub(crate) fn has_reservations(d: &Collections, event: &Value) -> bool {
    let today = Utc::now().date_naive().to_string();
    records(d, SPARES).iter().any(|r| {
        &r["eventId"] == event && text(&r["expiresOn"]) >= today.as_str() && remaining(r) > 0.
    })
}
fn remaining(row: &Value) -> f64 {
    round(
        list(&row["history"])
            .iter()
            .map(|entry| {
                let c = &entry["command"];
                let n = c["quantity"].as_f64().unwrap_or_default();
                if c["kind"] == "reserve" { n } else { -n }
            })
            .sum(),
    )
}
pub(super) fn held(d: &Collections, key: &str) -> f64 {
    let today = Utc::now().date_naive().to_string();
    round(
        records(d, SPARES)
            .iter()
            .filter(|v| v["materialId"] == key && text(&v["expiresOn"]) >= today.as_str())
            .map(remaining)
            .sum(),
    )
}
async fn stock(State(store): State<Arc<Store>>) -> Result<Json<Value>> {
    let ws = store.read()?;
    let stock:Vec<_>=ws.data["materials"].iter().map(|m|json!({"id":m["id"],"onHand":m["onHandQuantity"],"held":held(&ws.data,text(&m["id"]))})).collect();
    Ok(Json(json!({"stock":stock})))
}
async fn loans(State(store): State<Arc<Store>>) -> Result<Json<Value>> {
    Ok(Json(json!({"items":records(&store.read()?.data,LOANS)})))
}
fn sheet(d: &Collections, user: &Identity, key: &str) -> Result<Value> {
    let item = record(d, "materials", key)?;
    let rows: Vec<_> = records(d, SPARES)
        .iter()
        .filter(|r| r["materialId"] == key)
        .collect();
    let held = held(d, key);
    Ok(
        json!({"records":rows,"held":held,"onHand":item["onHandQuantity"],"today":Utc::now().date_naive().to_string(),
        "canWrite":linked(d,user,LEADS).is_some(),"available":item["onHandQuantity"].as_f64().map(|n|round((n-held).max(0.0)))}),
    )
}
fn change(d: &mut Collections, user: &Identity, key: &str, mut v: Value) -> Result<Value> {
    let signer = actor(d, user, LEADS)?;
    let material = record(d, "materials", key)?;
    if material["category"] == "tool" {
        return Err(Missing);
    }
    let reserve = v["kind"] == "reserve";
    if reserve {
        fields(
            &mut v,
            &["kind", "eventId", "operationId", "quantity", "expiresOn"],
        )?;
        check(text(&v["eventId"]), 1, 120)?;
        text(&v["expiresOn"])
            .parse::<chrono::NaiveDate>()
            .map_err(|_| Bad("Invalid expiration date."))?;
    } else {
        fields(
            &mut v,
            &[
                "kind",
                "reservationId",
                "operationId",
                "quantity",
                "previousId",
            ],
        )?;
        if !matches!(text(&v["kind"]), "consume" | "release") {
            return Err(Bad("Invalid reservation operation."));
        }
        for k in ["reservationId", "previousId"] {
            check(text(&v[k]), 1, 120)?
        }
    }
    let op = text(&v["operationId"]);
    check(op, 1, 120)?;
    let qty = number(&v["quantity"])?;
    if qty <= 0.0 || qty > 1e6 || round(qty) != qty {
        return Err(Bad("Invalid quantity."));
    }
    for r in records(d, SPARES).iter() {
        if let Some(entry) = list(&r["history"])
            .iter()
            .find(|e| e["command"]["operationId"] == op)
        {
            if r["materialId"] == key && entry["command"] == v && entry["actorId"] == signer["id"] {
                return sheet(d, user, key);
            }
            return Err(Conflict("Reservation operation ID was already used."));
        }
    }
    if materials::whole_units(material) && qty.fract() != 0.0 {
        return Err(Bad("Enter a whole number of stock units."));
    }
    let at = now();
    let entry =
        json!({"actorId":signer["id"],"actorName":signer["name"],"recordedAt":at,"command":v});
    let held = held(d, key);
    if reserve {
        let event = find(d, "milestones", &v["eventId"])
            .filter(|e| {
                e["status"] != "complete"
                    && matches!(text(&e["type"]), "competition" | "practice" | "demo")
            })
            .ok_or(Bad("Choose a competition, practice or demo."))?;
        if text(&v["expiresOn"]) < &at[..10]
            || material["onHandQuantity"]
                .as_f64()
                .is_none_or(|n| qty > round(n - held))
        {
            return Err(Conflict("Insufficient stock or expired reservation."));
        }
        let r = json!({"id":op,"materialId":key,"unit":material["unit"],"eventId":event["id"],"eventTitle":event["title"],"expiresOn":v["expiresOn"],"history":[entry]});
        rows(d, SPARES).push(r)
    } else {
        let i = pos(d, SPARES, text(&v["reservationId"]))?;
        let r = &d[SPARES][i];
        if r["materialId"] != key {
            return Err(Missing);
        }
        if text(&r["expiresOn"]) < &at[..10]
            || qty > remaining(r)
            || list(&r["history"])
                .last()
                .is_none_or(|e| e["command"]["operationId"] != v["previousId"])
        {
            return Err(Conflict("Stale or insufficient reservation."));
        }
        if v["kind"] == "consume" && material["onHandQuantity"].as_f64().is_none_or(|n| n < held) {
            return Err(Conflict("Reserved stock exceeds balance."));
        }
        let reason = format!("Event spare used at {}", text(&r["eventTitle"]));
        rows(d, SPARES)[i]["history"]
            .as_array_mut()
            .ok_or(ApiError::Internal)?
            .push(entry);
        if v["kind"] == "consume" {
            materials::withdraw(
                d,
                user,
                key,
                json!({"operationId":format!("event-spare-{op}"),"movementType":"consumption","quantity":qty,"reason":reason}),
            )?
        }
    }
    sheet(d, user, key)
}
fn loan(d: &mut Collections, user: &Identity, key: &str, mut v: Value) -> Result<Value> {
    let returning = !key.is_empty();
    if returning {
        fields(&mut v, &["operationId", "quantity"])?
    } else {
        fields(
            &mut v,
            &[
                "operationId",
                "quantity",
                "team",
                "disposition",
                "materialId",
                "due",
            ],
        )?;
        if !v["team"]
            .as_u64()
            .is_some_and(|t| (1..=999999).contains(&t))
            || !matches!(text(&v["disposition"]), "loan" | "donation")
            || !v.get("due").is_some_and(|t| {
                t.is_null()
                    || v["disposition"] == "loan" && text(t).parse::<chrono::NaiveDate>().is_ok()
            })
        {
            return Err(Bad("Invalid loan terms."));
        }
    }
    let op = text(&v["operationId"]);
    if !valid_key(op) {
        return Err(Bad("Invalid loan operation ID."));
    }
    let qty = v["quantity"]
        .as_u64()
        .filter(|n| (1..=1_000_000).contains(n))
        .ok_or(Bad("Invalid quantity."))?;
    let existing = records(d, LOANS)
        .iter()
        .find(|r| r["id"] == if returning { key } else { op });
    if returning && existing.is_none() {
        return Err(Missing);
    }
    if let Some(row) = existing {
        if (!returning
            && ["materialId", "team", "disposition", "quantity", "due"]
                .iter()
                .all(|k| row[*k] == v[*k]))
            || (returning
                && list(&row["returns"])
                    .iter()
                    .any(|r| r["id"] == op && r["quantity"] == qty))
        {
            return Ok(json!({"item":row}));
        }
    }
    if records(d, LOANS)
        .iter()
        .any(|row| row["id"] == op || list(&row["returns"]).iter().any(|r| r["id"] == op))
    {
        return Err(Conflict("Loan operation ID already used."));
    }
    let at = now();
    let mut row=existing.cloned().unwrap_or_else(||json!({"id":op,"materialId":v["materialId"],"team":v["team"],"disposition":v["disposition"],"quantity":qty,"due":v["due"],"issuedAt":at,"actorMemberId":user.member_id,"returns":[]}));
    let material = text(&row["materialId"]).to_owned();
    let item = record(d, "materials", &material)?;
    if returning {
        let returned: u64 = list(&row["returns"])
            .iter()
            .filter_map(|r| r["quantity"].as_u64())
            .sum();
        if row["disposition"] != "loan" || returned + qty > row["quantity"].as_u64().unwrap_or(0) {
            return Err(Conflict("Return exceeds outstanding loan."));
        }
        row["returns"]
            .as_array_mut()
            .ok_or(ApiError::Internal)?
            .push(json!({"id":op,"quantity":qty,"at":at,"actorMemberId":user.member_id}));
    } else if (row["disposition"] == "donation" && item["category"] == "tool")
        || item["onHandQuantity"]
            .as_f64()
            .is_none_or(|n| round(n - held(d, &material)) < qty as f64)
    {
        return Err(Conflict(
            "Insufficient available stock or invalid donation.",
        ));
    }
    let reason = if returning {
        "Return from"
    } else if row["disposition"] == "loan" {
        "Loan to"
    } else {
        "Donation to"
    };
    materials::withdraw(
        d,
        user,
        &material,
        json!({"operationId":op,"movementType":"adjustment","adjustmentDirection":if returning{"increase"}else{"decrease"},
        "quantity":qty,"reason":format!("{reason} team {}",row["team"])}),
    )?;
    if returning {
        let i = pos(d, LOANS, key)?;
        rows(d, LOANS)[i] = row.clone()
    } else {
        rows(d, LOANS).push(row.clone())
    }
    Ok(json!({"item":row}))
}
