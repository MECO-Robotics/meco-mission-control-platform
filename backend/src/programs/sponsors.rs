use super::*;
const TABLE: &str = "sponsorAgreements";
fn summary(record: &Value) -> Value {
    let period = &record["period"];
    let mut out = record.clone();
    out["owner"] = period["lead"].clone();
    out["renewed"] = json!("");
    let mut commitments = arr(&period["commitments"]).to_vec();
    for row in arr(&record["history"]) {
        let c = &row["command"];
        match c["kind"].as_str() {
            Some("promise") => commitments.push(c["commitment"].clone()),
            Some("complete") => {
                if let Some(v) = commitments.iter_mut().find(|r| r["id"] == c["id"]) {
                    v["completed"] = c["completed"].clone();
                    v["evidence"] = c["evidence"].clone()
                }
            }
            Some("handoff") => out["incoming"] = row["incoming"].clone(),
            Some("accept") => {
                if let Some(v) = out.as_object_mut().unwrap().remove("incoming") {
                    out["owner"] = v
                }
            }
            Some("withdraw") => {
                out.as_object_mut().unwrap().remove("incoming");
            }
            Some("renew") => out["renewed"] = c["nextId"].clone(),
            _ => {}
        }
    }
    for c in &mut commitments {
        if c.get("completed").is_none() {
            c["completed"] = json!("");
            c["evidence"] = json!("")
        }
    }
    out["commitments"] = Value::Array(commitments);
    out
}
fn targets(d: &Collections, s: &Desk) -> Vec<Value> {
    let p = s.project;
    let start = |id: &Value| {
        find(d, "seasons", id)
            .ok()
            .and_then(|r| r["startDate"].as_str())
            .unwrap_or_default()
    };
    d["projects"]
        .iter()
        .filter(|t| {
            t["teamId"] == p["teamId"]
                && t["projectType"] != "robot"
                && (t["id"] == p["id"]
                    || active(s.actor, &t["seasonId"])
                        && start(&t["seasonId"]) > start(&p["seasonId"]))
        })
        .map(|t| {
            let leads: Vec<_> = d["members"]
                .iter()
                .filter(|m| internal(role(m)) && active(m, &t["seasonId"]))
                .map(party)
                .collect();
            json!({"id":t["id"],"name":t["name"],"leads":leads})
        })
        .collect()
}
pub(super) fn view(d: &Collections, user: &Identity, key: &Value) -> Result<Value> {
    let s = Desk::open(d, user, key)?;
    let records: Vec<_> = d[TABLE]
        .iter()
        .filter(|r| r["period"]["projectId"] == *key)
        .map(|r| {
            let mut row = summary(r);
            let prev = &r["period"]["previous"];
            if let Ok(prior) = find(d, TABLE, &prev["id"])
                && prior["period"]["projectId"] == prev["projectId"]
                && arr(&prior["history"])
                    .iter()
                    .any(|e| e["command"]["nextId"] == r["id"] && e["command"]["projectId"] == *key)
            {
                row["predecessor"] = summary(prior)
            }
            row
        })
        .collect();
    Ok(item(
        json!({"actor":s.actor["id"],"mentor":s.approver,"records":records,"targets":targets(d,&s)}),
    ))
}
fn validate(c: &mut Value) -> Result<()> {
    match text(c, "kind")? {
        "open" => {
            command(c, &["sponsor", "agreement", "renewal", "leadId"])?;
            required(c, "sponsor", 160)?;
        }
        "renew" => {
            command(
                c,
                &["nextId", "projectId", "agreement", "renewal", "leadId"],
            )?;
            local(c, "nextId")?;
            required(c, "projectId", 160)?;
        }
        "promise" => {
            command(c, &["commitment"])?;
            let r = &mut c["commitment"];
            fields(r, &["id", "title", "due", "party"])?;
            local(r, "id")?;
            required(r, "title", 160)?;
            date(r, "due")?;
            choice(r, "party", &["team", "sponsor"])?;
        }
        "complete" => {
            command(c, &["id", "completed", "evidence"])?;
            local(c, "id")?;
            date(c, "completed")?;
            required(c, "evidence", 600)?;
        }
        "handoff" => {
            command(c, &["leadId", "note"])?;
            required(c, "note", 600)?;
        }
        "accept" | "withdraw" => {
            command(c, &["note"])?;
            required(c, "note", 600)?;
        }
        _ => return Err(Bad("Unknown sponsorship command.")),
    }
    if c.get("leadId").is_some() {
        required(c, "leadId", 160)?;
    }
    if c.get("agreement").is_some() {
        required(c, "agreement", 160)?;
        date(c, "renewal")?;
    }
    Ok(())
}
pub(super) fn change(
    d: &mut Collections,
    user: &Identity,
    key: &Value,
    mut v: Value,
) -> Result<Value> {
    request(&mut v)?;
    validate(&mut v["command"])?;
    let s = Desk::open(d, user, key)?;
    let c = &v["command"];
    let id = &v["id"];
    let prior = find(d, TABLE, id).ok();
    if prior.is_some_and(|r| r["period"]["projectId"] != *key) {
        return Err(Conflict("Agreement belongs to another project."));
    }
    let history = prior.map_or(&[][..], |r| arr(&r["history"]));
    if replay(history, &v, &s.actor["id"])? {
        return view(d, user, key);
    }
    let signer = party(s.actor);
    let at = now();
    let mut entry = json!({"operationId":v["operationId"],"command":c,"at":at,"signer":signer});
    let lead = |dest: &Value| {
        targets(d, &s)
            .iter()
            .find(|t| t["id"] == *dest)
            .and_then(|t| {
                arr(&t["leads"])
                    .iter()
                    .find(|m| m["id"] == c["leadId"])
                    .cloned()
            })
            .ok_or(Conflict("Choose a lead active in the project season."))
    };
    if c["kind"] == "open" {
        if prior.is_some() {
            return Err(Conflict("Agreement already exists."));
        }
        let row = json!({"id":id,"period":{"projectId":key,"sponsor":c["sponsor"],"agreement":c["agreement"],"renewal":c["renewal"],"lead":lead(key)?,"commitments":[],"signedBy":signer,"signedAt":at},"history":[entry]});
        rows(d, TABLE).push(row);
        return view(d, user, key);
    }
    let mut row = prior.ok_or(Missing)?.clone();
    let state = summary(&row);
    if state["renewed"] != "" {
        return Err(Conflict("Use the renewed agreement."));
    }
    let incoming = &state["incoming"];
    if c["kind"] == "accept" {
        if incoming["id"] != s.actor["id"] {
            return Err(Forbidden("Only the incoming owner may accept."));
        }
    } else if state["owner"]["id"] != s.actor["id"] && !s.approver {
        return Err(Forbidden("Agreement lead or mentor required."));
    }
    let obligations = arr(&state["commitments"]);
    match text(c, "kind")? {
        "withdraw" if incoming.is_null() => return Err(Conflict("No pending handoff.")),
        "promise"
            if obligations.len() >= 80
                || obligations.iter().any(|r| r["id"] == c["commitment"]["id"]) =>
        {
            return Err(Conflict("Duplicate commitment or agreement full."));
        }
        "complete" => {
            if !obligations
                .iter()
                .any(|r| r["id"] == c["id"] && r["completed"] == "")
            {
                return Err(Conflict("Commitment is not outstanding."));
            }
            if text(c, "completed")? > &at[..10] {
                return Err(Bad("Completion cannot be in the future."));
            }
        }
        "handoff" => {
            if state["owner"]["id"] == c["leadId"] {
                return Err(Conflict("Select a different owner."));
            }
            entry["incoming"] = lead(key)?;
        }
        "renew" => {
            if !incoming.is_null()
                || text(c, "renewal")? <= text(&row["period"], "renewal")?
                || find(d, TABLE, &c["nextId"]).is_ok()
            {
                return Err(Conflict(
                    "Resolve handoff and choose a later renewal and a new agreement ID.",
                ));
            }
            let carried: Vec<_> = obligations
                .iter()
                .filter(|r| r["completed"] == "")
                .map(|r| json!({"id":r["id"],"title":r["title"],"due":r["due"],"party":r["party"]}))
                .collect();
            let next = json!({"id":c["nextId"],"period":{"projectId":c["projectId"],"sponsor":row["period"]["sponsor"],"agreement":c["agreement"],"renewal":c["renewal"],
                "lead":lead(&c["projectId"])?,"previous":{"id":id,"projectId":key,"agreement":row["period"]["agreement"]},"signedBy":signer,"signedAt":at,"commitments":carried},"history":[]});
            rows(d, TABLE).push(next)
        }
        _ => {}
    }
    row["history"]
        .as_array_mut()
        .ok_or(ApiError::Internal)?
        .push(entry);
    replace(d, TABLE, &row)?;
    view(d, user, key)
}
