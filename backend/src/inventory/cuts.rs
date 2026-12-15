use super::*;
const TABLE: &str = "stockCuts";
pub(super) fn routes() -> Routes {
    Router::new()
        .route(
            "/api/materials/{id}/cutting",
            read(sheet).merge(post(change)),
        )
        .route(
            "/api/materials/{id}/cutting/layout",
            axum::routing::post(layout),
        )
}
fn ticks(n: f64) -> i64 {
    (n * 1e6).round() as i64
}
fn length(t: i64) -> f64 {
    t as f64 / 1e6
}
fn units(n: f64, positive: bool) -> Result<i64> {
    if !(0.0..=1e6).contains(&n) || positive && n == 0.0 || length(ticks(n)) != n {
        return Err(Bad("Invalid length."));
    }
    Ok(ticks(n))
}
pub(super) fn pieces(d: &Collections, key: &str) -> Vec<Value> {
    let mut pieces = Vec::new();
    let mut lengths = HashMap::new();
    for row in records(d, TABLE).iter().filter(|r| r["materialId"] == key) {
        let c = &row["command"];
        match text(&c["type"]) {
            "measure" => {
                pieces.push(json!({"id":row["id"],"mark":c["mark"],"length":c["length"]}));
                lengths.insert(text(&row["id"]), &c["length"]);
            }
            "untrack" => {
                lengths.remove(text(&c["pieceId"]));
            }
            _ => {
                for off in list(&c["offcuts"]) {
                    lengths.insert(text(&off["pieceId"]), &off["length"]);
                }
            }
        }
    }
    pieces.retain_mut(|piece| {
        let Some(n) = lengths.get(text(&piece["id"])) else {
            return false;
        };
        piece["length"] = (*n).clone();
        n.as_f64().is_some_and(|n| n > 0.0)
    });
    pieces
}
fn sheet(d: &Collections, user: &Identity, key: &str) -> Result<Value> {
    let item = record(d, "materials", key)?;
    if item["category"] == "tool"
        || !matches!(
            text(&item["unit"]).trim().to_lowercase().as_str(),
            "mm" | "millimeter"
                | "millimeters"
                | "millimetre"
                | "millimetres"
                | "cm"
                | "centimeter"
                | "centimeters"
                | "centimetre"
                | "centimetres"
                | "m"
                | "meter"
                | "meters"
                | "metre"
                | "metres"
                | "in"
                | "inch"
                | "inches"
                | "ft"
                | "foot"
                | "feet"
        )
    {
        return Err(Bad("Select stock inventoried by length."));
    }
    let history: Vec<_> = records(d, TABLE)
        .iter()
        .filter(|r| r["materialId"] == key)
        .collect();
    let available = item["onHandQuantity"]
        .as_f64()
        .map(|n| round((n - shop::held(d, key)).max(0.0)));
    Ok(
        json!({"material":item,"available":available,"pieces":pieces(d,key),"history":history,"canRecord":linked(d,user,SHOP).is_some(),
        "anchor":{"available":available,"unit":item["unit"],"location":item["location"],"movementId":materials::last_movement(d,key),"lastOperationId":history.last().map(|r|&r["id"])}}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CutList {
    job: String,
    kerf: f64,
    parts: Vec<Part>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    label: String,
    length: f64,
    quantity: usize,
}
#[derive(Clone)]
struct Bin {
    remaining: i64,
    cuts: Vec<usize>,
}
fn cost(bin: &Bin, length: i64, kerf: i64) -> i64 {
    if bin.remaining == length {
        length
    } else {
        length + kerf
    }
}
fn fits(bins: &[Bin], n: i64, kerf: i64) -> Vec<usize> {
    let mut order: Vec<_> = (0..bins.len())
        .filter(|&i| bins[i].remaining >= cost(&bins[i], n, kerf))
        .collect();
    order.sort_by_key(|&i| bins[i].remaining);
    order
}
// Limited backtracking covers small jobs where best-fit strands a later part.
fn place(
    bins: &mut [Bin],
    parts: &[(i64, &str)],
    at: usize,
    kerf: i64,
    budget: i64,
    nodes: &mut usize,
) -> bool {
    if at == parts.len() {
        return true;
    }
    *nodes -= 1;
    if *nodes == 0 {
        return false;
    }
    let n = parts[at].0;
    let mut tried = HashSet::new();
    for i in fits(bins, n, kerf) {
        let used = cost(&bins[i], n, kerf);
        if used > budget || !tried.insert(bins[i].remaining) {
            continue;
        }
        bins[i].remaining -= used;
        bins[i].cuts.push(at);
        if place(bins, parts, at + 1, kerf, budget - used, nodes) {
            return true;
        }
        bins[i].cuts.pop();
        bins[i].remaining += used;
        if *nodes == 0 {
            break;
        }
    }
    false
}
fn plan(s: &Value, v: &Value) -> Result<Value> {
    let job: CutList = parse(v.clone())?;
    check(&job.job, 1, 100)?;
    let kerf = units(job.kerf, false)?;
    if !(1..=30).contains(&job.parts.len()) {
        return Err(Bad("Expected 1–30 part lines."));
    }
    let mut parts = vec![];
    for p in &job.parts {
        check(&p.label, 1, 60)?;
        if !(1..=100).contains(&p.quantity) || parts.len() + p.quantity > 200 {
            return Err(Bad("Plan up to 200 parts."));
        }
        parts.extend(std::iter::repeat_n(
            (units(p.length, true)?, p.label.trim()),
            p.quantity,
        ));
    }
    parts.sort_by_key(|p| std::cmp::Reverse(p.0));
    let pieces = list(&s["pieces"]);
    let original: Vec<_> = pieces
        .iter()
        .map(|p| Bin {
            remaining: ticks(p["length"].as_f64().unwrap_or_default()),
            cuts: vec![],
        })
        .collect();
    let mut bins = original.clone();
    let mut unplaced = vec![];
    let mut used = 0;
    let part = |i: usize| json!({"length":length(parts[i].0),"label":parts[i].1});
    for (i, &(n, _)) in parts.iter().enumerate() {
        if let Some(best) = bins
            .iter_mut()
            .filter(|b| b.remaining >= cost(b, n, kerf))
            .min_by_key(|b| b.remaining)
        {
            let take = cost(best, n, kerf);
            used += take;
            best.remaining -= take;
            best.cuts.push(i)
        } else {
            unplaced.push(part(i))
        }
    }
    // A fractional remainder below one tick cannot fund the next cut.
    let available = s["available"].as_f64().unwrap_or_default().min(1e6);
    let mut budget = ticks(available);
    if length(budget) > available {
        budget -= 1;
    }
    let mut limited = false;
    if !unplaced.is_empty() || used > budget {
        let mut alternate = original;
        let small = parts.len() <= 32 && alternate.len() <= 24;
        let mut nodes = 25000;
        if small && place(&mut alternate, &parts, 0, kerf, budget, &mut nodes) {
            bins = alternate;
            unplaced.clear()
        } else if unplaced.is_empty() {
            return Err(Conflict(
                "Cut list exceeds unreserved stock or movement limit.",
            ));
        } else {
            limited = !small || nodes == 0
        }
    }
    let allocation:Vec<_>=bins.iter().enumerate().filter(|(_,bin)|!bin.cuts.is_empty()).map(|(i,b)|json!({
        "piece":pieces[i],"parts":b.cuts.iter().copied().map(part).collect::<Vec<_>>(),"predicted":length(b.remaining)
    })).collect();
    Ok(json!({"allocation":allocation,"unplaced":unplaced,"searchLimited":limited}))
}
fn verify(s: &Value, v: &Value) -> Result<(i64, f64)> {
    let anchor = &v["anchor"];
    let current = &s["anchor"];
    if !anchor.is_object()
        || anchor.as_object().unwrap().len() != 5
        || anchor["available"].as_f64() != current["available"].as_f64()
        || ["unit", "location", "lastOperationId", "movementId"]
            .iter()
            .any(|k| anchor.get(*k) != current.get(*k))
    {
        return Err(Conflict("Stock changed. Refresh the measured pieces."));
    }
    let total = list(&s["pieces"])
        .iter()
        .filter_map(|p| p["length"].as_f64())
        .map(ticks)
        .sum();
    let balance = s["material"]["onHandQuantity"].as_f64().unwrap_or(-1.0);
    if v["type"] != "untrack" && balance < length(total) {
        return Err(Conflict("Reconcile shelf balance and marks first."));
    }
    Ok((total, balance))
}
async fn layout(
    State(store): State<Arc<Store>>,
    Extension(user): Extension<Identity>,
    Path(key): Path<String>,
    Json(mut v): Json<Value>,
) -> Result<Json<Value>> {
    fields(&mut v, &["anchor", "list"])?;
    let ws = store.read()?;
    blocking(move || {
        let s = sheet(&ws.data, &user, &key)?;
        verify(&s, &v)?;
        plan(&s, &v["list"])
    })
    .await
    .map(Json)
}
fn change(d: &mut Collections, user: &Identity, key: &str, mut v: Value) -> Result<Value> {
    let signer = actor(d, user, SHOP)?;
    let s = sheet(d, user, key)?;
    match text(&v["type"]) {
        "measure" => fields(&mut v, &["operationId", "type", "anchor", "mark", "length"])?,
        "untrack" => fields(
            &mut v,
            &["operationId", "type", "anchor", "pieceId", "reason"],
        )?,
        "cut" => {
            fields(
                &mut v,
                &[
                    "operationId",
                    "type",
                    "anchor",
                    "list",
                    "measurementNote",
                    "offcuts",
                ],
            )?;
            if v.get("measurementNote").is_none() {
                v["measurementNote"] = json!("")
            }
            check(
                v["measurementNote"].as_str().ok_or(Bad("Invalid note."))?,
                0,
                250,
            )?;
        }
        _ => return Err(Bad("Invalid cutting operation.")),
    }
    let op = text(&v["operationId"]);
    if !valid_key(op) {
        return Err(Bad("Invalid cutting operation ID."));
    }
    if let Some(r) = find(d, TABLE, &v["operationId"]) {
        if r["materialId"] == key && r["command"] == v && r["actorId"] == signer["id"] {
            return Ok(json!({"item":r}));
        }
        return Err(Conflict("Operation ID already used."));
    }
    let (tracked, balance) = verify(&s, &v)?;
    let mut row = json!({"id":op,"materialId":key,"actorId":signer["id"],"at":now(),"command":v,"allocation":[]});
    match text(&v["type"]) {
        "measure" => {
            let mark = text(&v["mark"]);
            check(mark, 1, 60)?;
            if length(tracked + units(number(&v["length"])?, true)?) > balance
                || list(&s["pieces"])
                    .iter()
                    .any(|p| text(&p["mark"]).to_lowercase() == mark.to_lowercase())
            {
                return Err(Conflict("Invalid mark or insufficient shelf stock."));
            }
        }
        "untrack" => {
            check(text(&v["reason"]), 1, 200)?;
            if !valid_key(text(&v["pieceId"])) {
                return Err(Bad("Invalid marked piece ID."));
            }
            if !list(&s["pieces"]).iter().any(|p| p["id"] == v["pieceId"]) {
                return Err(Conflict("Marked piece unavailable."));
            }
        }
        _ => {
            let plan = plan(&s, &v["list"])?;
            let allocation = list(&plan["allocation"]);
            if !list(&plan["unplaced"]).is_empty() || allocation.len() != list(&v["offcuts"]).len()
            {
                return Err(Conflict(
                    "Every part must fit and each source requires a measured return.",
                ));
            }
            let mut measured = HashMap::new();
            for off in list(&v["offcuts"]) {
                if off.as_object().is_none_or(|o| o.len() != 2) || !valid_key(text(&off["pieceId"]))
                {
                    return Err(Bad("Invalid return."));
                }
                measured.insert(
                    text(&off["pieceId"]),
                    units(number(&off["length"])?, false)?,
                );
            }
            let mut consumed = 0;
            for cut in allocation {
                let actual = *measured
                    .get(text(&cut["piece"]["id"]))
                    .ok_or(Conflict("Missing return."))?;
                let original = ticks(number(&cut["piece"]["length"])?);
                let finished: i64 = list(&cut["parts"])
                    .iter()
                    .filter_map(|p| p["length"].as_f64())
                    .map(ticks)
                    .sum();
                if actual + finished > original
                    || actual > ticks(number(&cut["predicted"])?)
                        && text(&v["measurementNote"]).is_empty()
                {
                    return Err(Conflict("Check measured returns and explain extra stock."));
                }
                consumed += original - actual;
            }
            if length(consumed) > number(&s["available"])?.min(1e6) {
                return Err(Conflict("Measured consumption exceeds available stock."));
            }
            materials::withdraw(
                d,
                user,
                key,
                json!({"movementType":"consumption","operationId":op,"quantity":length(consumed),"reason":format!("Cut list: {}",text(&v["list"]["job"]))}),
            )?;
            row["allocation"] = plan["allocation"].clone()
        }
    }
    rows(d, TABLE).push(row.clone());
    Ok(json!({"item":row}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kerf_is_only_charged_for_separation() {
        let s = json!({"pieces":[{"length":10}],"available":10});
        let result=plan(&s,&json!({"job":"cut","kerf":1,"parts":[{"label":"plate","length":5,"quantity":1},{"label":"end","length":4,"quantity":1}]})).unwrap();
        assert_eq!(result["allocation"][0]["predicted"].as_f64(), Some(0.0));
        assert_eq!(result["unplaced"], json!([]));
        let partial = json!({"pieces":[{"length":1}],"available":0.9999999});
        let job = json!({"job":"cut","kerf":0,"parts":[{"label":"plate","length":1,"quantity":1}]});
        assert!(matches!(plan(&partial, &job), Err(Conflict(_))));
    }
}
