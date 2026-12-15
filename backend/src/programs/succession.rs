use super::*;
use std::collections::HashMap;
const TABLE: &str = "studentHandoffs";

struct Context<'a> {
    actor: &'a Value,
    receiving: bool,
    manager: bool,
    season: &'a Value,
}
impl<'a> Context<'a> {
    fn open(d: &'a Collections, user: &Identity, key: &Value) -> Result<Self> {
        let season = find(d, "seasons", key)?;
        let actor = signer(d, user)?;
        let receiving = active(actor, key);
        if !receiving
            && !d[TABLE]
                .iter()
                .any(|r| r["seasonId"] == *key && r["outgoing"]["id"] == actor["id"])
        {
            return Err(Forbidden(
                "Only receiving crew or outgoing holders can access handoffs.",
            ));
        }
        let manager = receiving && user.role != "student" && role(actor) != "student";
        Ok(Self {
            actor,
            receiving,
            manager,
            season,
        })
    }
    fn previous(&self, row: &Value) -> bool {
        let start = |v: &Value| v["startDate"].as_str().is_some_and(|s| !s.is_empty());
        row["id"] == self.season["id"]
            || start(row)
                && start(self.season)
                && row["startDate"].as_str() <= self.season["startDate"].as_str()
    }
}
fn student(m: &Value, key: &Value) -> bool {
    matches!(role(m), "student" | "lead") && active(m, key)
}
fn state(row: &Value) -> Result<Value> {
    let history = arr(&row["history"]);
    let first = history.first().ok_or(ApiError::Internal)?;
    let last = &history.last().ok_or(ApiError::Internal)?["command"]["kind"];
    let successor = history
        .iter()
        .rev()
        .find_map(|r| r.get("successor"))
        .ok_or(ApiError::Internal)?;
    Ok(
        json!({"successor":successor,"transferred":history.iter().any(|r|r["command"]["outcome"]=="transfer"),"canceled":last=="cancel",
      "pendingException":first["command"]["exception"]!=""&&!history.iter().any(|r|r["command"]["kind"]=="resolve"),"awaitingAssessment":last=="demonstrate"}),
    )
}
fn proofs(d: &Collections, key: &Value, actor: &Value) -> Vec<Value> {
    let projects: HashSet<_> = d["projects"]
        .iter()
        .filter(|p| p["seasonId"] == *key)
        .map(|p| &p["id"])
        .collect();
    let tasks: HashMap<_, _> = d["tasks"]
        .iter()
        .filter(|t| projects.contains(&t["projectId"]))
        .map(|t| (&t["id"], &t["title"]))
        .collect();
    let mut proofs = vec![];
    for l in d["workLogs"]
        .iter()
        .filter(|l| l["recordType"] != "reconstructed" && contains(&l["participantIds"], actor))
    {
        if let (Some(title), Some(date)) = (
            tasks.get(&l["taskId"]).and_then(|t| t.as_str()),
            l["date"].as_str(),
        ) {
            let label = format!(
                "{title} · {date} · {}",
                l["notes"].as_str().unwrap_or_default()
            );
            proofs.push(json!({"kind":"work-log","id":l["id"],"date":date,"label":label}));
        }
    }
    for c in d["physicalCounts"]
        .iter()
        .filter(|c| !c["approval"].is_null() && c["counterId"] == *actor)
    {
        let name = find(d, "materials", &c["materialId"])
            .map(|m| &m["name"])
            .unwrap_or(&c["materialId"]);
        let o = &c["observation"];
        let label = format!(
            "{} · counted {} {} · {} · approved {}",
            name.as_str().unwrap_or_default(),
            o["countedQuantity"],
            o["unit"].as_str().unwrap_or_default(),
            o["location"].as_str().unwrap_or_default(),
            c["approval"]["at"].as_str().unwrap_or_default()
        );
        proofs
            .push(json!({"kind":"stock-count","id":c["id"],"date":c["observedAt"],"label":label}));
    }
    proofs
}
pub(super) fn view(d: &Collections, user: &Identity, key: &Value) -> Result<Value> {
    let ctx = Context::open(d, user, key)?;
    let id = &ctx.actor["id"];
    let mut handoffs = vec![];
    for r in d[TABLE]
        .iter()
        .filter(|r| r["seasonId"] == *key && (ctx.receiving || r["outgoing"]["id"] == *id))
    {
        let mut row = r.clone();
        merge(&mut row, state(r)?)?;
        handoffs.push(row)
    }
    let mut out = json!({"actorId":id,"manager":ctx.manager,"students":[],"former":[],"seasons":[],"proofs":[],"handoffs":handoffs});
    if ctx.receiving {
        let seasons: Vec<_> = d["seasons"]
            .iter()
            .filter(|s| ctx.previous(s))
            .map(party)
            .collect();
        out["former"] = Value::Array(
            d["members"]
                .iter()
                .filter(|m| internal(role(m)))
                .map(|m| {
                    let ids: Vec<_> = seasons
                        .iter()
                        .filter(|s| active(m, &s["id"]))
                        .map(|s| &s["id"])
                        .collect();
                    json!({"id":m["id"],"name":m["name"],"seasons":ids})
                })
                .collect(),
        );
        out["seasons"] = Value::Array(seasons);
        out["students"] = Value::Array(
            d["members"]
                .iter()
                .filter(|m| student(m, key))
                .map(party)
                .collect(),
        );
        out["proofs"] = Value::Array(proofs(d, key, id));
    }
    Ok(out)
}

fn validate(v: &mut Value) -> Result<()> {
    let extra: &[&str] = match text(v, "kind")? {
        "plan" => &[
            "fromSeasonId",
            "outgoingId",
            "successorId",
            "duty",
            "procedure",
            "criterion",
            "exception",
        ],
        "demonstrate" => &["proof", "sourceId", "evidence"],
        "assess" => &["outcome", "observation"],
        "replace" => &["successorId", "reason"],
        "cancel" => &["reason"],
        "resolve" => &["resolution"],
        _ => return Err(Bad("Unknown handoff command.")),
    };
    let mut keys = vec!["operationId"];
    if v["kind"] != "plan" {
        keys.extend(["handoffId", "previousId"])
    }
    keys.extend_from_slice(extra);
    command(v, &keys)?;
    for k in keys {
        match k {
            "exception" if v[k].as_str().is_some_and(|s| s.chars().count() <= 600) => {}
            "sourceId" if v[k].is_null() => {}
            "proof" => choice(v, k, &["observed", "stock-count", "work-log"])?,
            "outcome" => choice(v, k, &["practice", "transfer"])?,
            _ => {
                required(v, k, if k.ends_with("Id") { 150 } else { 600 })?;
            }
        }
    }
    Ok(())
}

fn plan(d: &Collections, ctx: &Context, v: &Value, mut signed: Value) -> Result<Value> {
    let key = &ctx.season["id"];
    let from = &v["fromSeasonId"];
    if !ctx.manager {
        return Err(Forbidden("A receiving lead or mentor must plan handoffs."));
    }
    let outgoing = find(d, "members", &v["outgoingId"])
        .ok()
        .filter(|m| {
            internal(role(m))
                && active(m, from)
                && find(d, "seasons", from).is_ok_and(|s| ctx.previous(s))
        })
        .ok_or(Conflict(
            "Select an outgoing holder from the source season.",
        ))?;
    let duty = |r: &Value| {
        r["duty"]
            .as_str()
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let name = duty(v);
    for previous in d[TABLE].iter().rev().filter(|r| {
        (r["seasonId"] == *key || r["seasonId"] == *from || r["fromSeasonId"] == *from)
            && duty(r) == name
    }) {
        let prev = state(previous)?;
        if prev["canceled"] == true {
            continue;
        }
        if prev["transferred"] != true
            || prev["successor"]["id"] != outgoing["id"]
            || previous["seasonId"] != *from
            || prev["pendingException"] == true
        {
            return Err(Conflict(
                "Finish the previous handoff and start from the current holder.",
            ));
        }
        break;
    }
    signed["successor"] = successor(d, key, v, &outgoing["id"])?;
    Ok(
        json!({"id":v["operationId"],"seasonId":key,"fromSeasonId":from,"outgoing":party(outgoing),"duty":v["duty"],"history":[signed]}),
    )
}
fn successor(d: &Collections, key: &Value, v: &Value, outgoing: &Value) -> Result<Value> {
    find(d, "members", &v["successorId"])
        .ok()
        .filter(|m| student(m, key) && m["id"] != *outgoing)
        .map(party)
        .ok_or(Conflict("Select a different active student."))
}
fn demonstration(d: &Collections, row: &Value, signed: &mut Value) -> Result<()> {
    let v = &signed["command"];
    if v["proof"] == "observed" {
        if !v["sourceId"].is_null() {
            return Err(Conflict("Observed demonstrations have no source."));
        }
        return Ok(());
    }
    let history = arr(&row["history"]);
    let error = || Conflict("Select new work from the current attempt by the nominated student.");
    let proof = proofs(d, &row["seasonId"], &signed["actor"]["id"])
        .into_iter()
        .find(|p| p["id"] == v["sourceId"] && p["kind"] == v["proof"])
        .ok_or_else(error)?;
    let start = history
        .iter()
        .rev()
        .find(|e| e.get("successor").is_some() || e["command"]["kind"] == "assess")
        .ok_or(ApiError::Internal)?;
    let time =
        |r: &Value, k: &str| chrono::DateTime::parse_from_rfc3339(text(r, k)?).map_err(|_| error());
    let start = time(start, "at")?;
    let end = time(signed, "at")?;
    let valid = if v["proof"] == "work-log" {
        (start.date_naive()..=end.date_naive())
            .contains(&text(&proof, "date")?.parse().map_err(|_| error())?)
    } else {
        (start..=end).contains(&time(&proof, "date")?)
    };
    if !valid
        || history.iter().any(|e| {
            e["command"]["proof"] == v["proof"] && e["command"]["sourceId"] == v["sourceId"]
        })
    {
        return Err(error());
    }
    signed["proofLabel"] = proof["label"].clone();
    Ok(())
}
pub(super) fn change(
    d: &mut Collections,
    user: &Identity,
    key: &Value,
    mut v: Value,
) -> Result<Value> {
    let ctx = Context::open(d, user, key)?;
    validate(&mut v)?;
    let actor = &ctx.actor["id"];
    for r in d[TABLE].iter() {
        if let Some(e) = arr(&r["history"])
            .iter()
            .find(|e| e["command"]["operationId"] == v["operationId"])
        {
            if r["seasonId"] == *key && e["actor"]["id"] == *actor && e["command"] == v {
                return Ok(item(r.clone()));
            }
            return Err(Conflict("Signature already used."));
        }
    }
    let mut signed = json!({"command":v,"actor":party(ctx.actor),"at":now()});
    if v["kind"] == "plan" {
        let row = plan(d, &ctx, &v, signed)?;
        rows(d, TABLE).push(row.clone());
        return Ok(item(row));
    }
    let row = find(d, TABLE, &v["handoffId"])
        .ok()
        .filter(|r| {
            r["seasonId"] == *key
                && arr(&r["history"])
                    .last()
                    .is_some_and(|e| e["command"]["operationId"] == v["previousId"])
        })
        .ok_or(Conflict("Duty changed. Refresh before signing."))?;
    let status = state(row)?;
    if status["canceled"] == true || status["transferred"] == true && v["kind"] != "resolve" {
        return Err(Conflict("This handoff is closed."));
    }
    let nominee = &status["successor"]["id"];
    match text(&v, "kind")? {
        "replace" | "cancel" => {
            if !ctx.manager {
                return Err(Forbidden("Receiving lead or mentor required."));
            }
            if v["kind"] == "replace" {
                if *nominee == v["successorId"] {
                    return Err(Conflict("Choose a new nominee."));
                }
                signed["successor"] = successor(d, key, &v, &row["outgoing"]["id"])?;
            }
        }
        "demonstrate" => {
            if actor != nominee || !student(ctx.actor, key) {
                return Err(Forbidden("Only the nominated student can demonstrate."));
            }
            if status["awaitingAssessment"] == true {
                return Err(Conflict("Awaiting assessment."));
            }
            demonstration(d, row, &mut signed)?;
        }
        "assess" => {
            if status["awaitingAssessment"] != true {
                return Err(Conflict("Demonstration required."));
            }
            if actor == nominee || !ctx.manager && row["outgoing"]["id"] != *actor {
                return Err(Forbidden("Separate witness required."));
            }
            if !find(d, "members", nominee).is_ok_and(|m| student(m, key)) {
                return Err(Conflict("Nominate an active student."));
            }
        }
        "resolve"
            if status["transferred"] == true
                && status["pendingException"] == true
                && (actor == nominee || ctx.manager) => {}
        _ => {
            return Err(Forbidden(
                "Only the new holder or a receiving lead may resolve a transferred exception.",
            ));
        }
    }
    let mut row = row.clone();
    row["history"]
        .as_array_mut()
        .ok_or(ApiError::Internal)?
        .push(signed);
    replace(d, TABLE, &row)?;
    Ok(item(row))
}
