use super::*;

pub(super) fn run(
    d: &mut Collections,
    a: &Identity,
    id: &str,
    key: &str,
    v: Option<Value>,
) -> Result<Value> {
    let c = Crew::event(d, a, id)?;
    if v.is_some() {
        c.authorize(key == "schedule")?;
    }
    if key == "assistance" {
        if let Some(cmd) = v {
            return assistance(d, &c, id, cmd);
        }
        let requests: Vec<_> = d["pitAssistance"]
            .iter()
            .filter(|r| r["eventId"] == id)
            .map(state)
            .collect();
        return Ok(json!({"actorId":c.actor["id"],"coordinator":c.manager,"requests":requests}));
    }
    let mut record = find(d, "matchTurnarounds", &json!(id))
        .cloned()
        .unwrap_or_else(|_| json!({"id":id,"rounds":[]}));
    if let Some(cmd) = v {
        if key == "schedule" {
            let mut seen = HashSet::new();
            let matches = arr(&cmd["matches"]);
            if matches.iter().any(|row| !seen.insert(&row["match"])) {
                return Err(Bad("Each qualification match must be unique."));
            }
            if !cmd["team"].is_null()
                && !matches
                    .iter()
                    .any(|row| contains(&row["teams"], &cmd["team"]))
            {
                return Err(Bad("The chosen team is absent from this schedule."));
            }
            let schedule = &record["schedule"];
            if schedule["matches"] == cmd["matches"] && schedule["team"] == cmd["team"] {
                return Ok(schedule.clone());
            }
            if cmd["revision"] != schedule["revision"] {
                return Err(Conflict(
                    "Schedule changed. Reopen scouting before replacing it.",
                ));
            }
            record["schedule"] =
                json!({"revision":uuid(),"team":cmd["team"],"matches":cmd["matches"]});
            upsert(d, "matchTurnarounds", &record);
            return Ok(record["schedule"].clone());
        }
        inspect(&mut record, &c, cmd)?;
        upsert(d, "matchTurnarounds", &record);
        return Ok(item(record));
    }
    Ok(json!({"item":record,"crew":c.members,"actorId":c.actor["id"]}))
}

fn state(row: &Value) -> Value {
    let mut offers = Vec::<Value>::new();
    let mut accepted = Value::Null;
    let mut status = "open";
    for h in arr(&row["history"]) {
        let v = &h["command"];
        match strval(&v["kind"]){
 "offer"=>offers.push(json!({"id":v["operationId"],"team":v["team"],"supply":v["supply"],"pickup":v["pickup"],"actorId":h["actorId"],"actorName":h["actorName"],"withdrawn":false})),
 "accept"=>{accepted=v["offerId"].clone();status="arranged";}
 "withdraw"=>{
 if let Some(offer)=offers.iter_mut().find(|o|o["id"]==v["offerId"]){offer["withdrawn"]=json!(true);}
 if accepted==v["offerId"]{accepted=Value::Null;status="open";}}
 "fulfill"=>status="fulfilled","cancel"=>status="cancelled",_=>{}
 }
    }
    let mut out = row.clone();
    out["offers"] = json!(offers);
    out["status"] = json!(status);
    out["acceptedId"] = accepted;
    out
}
fn assistance(d: &mut Collections, c: &Crew, id: &str, v: Value) -> Result<Value> {
    let kind = strval(&v["kind"]);
    let key = if kind == "request" {
        &v["operationId"]
    } else {
        &v["requestId"]
    };
    for r in d["pitAssistance"].iter() {
        if duplicate(&r["history"], c, &v)? {
            if r["eventId"] != id || r["id"] != *key {
                return Err(Conflict("Operation belongs to another event."));
            }
            return Ok(item(state(r)));
        }
    }
    let mut r = if kind == "request" {
        json!({"id":key,"eventId":id,"history":[]})
    } else {
        let r = find(d, "pitAssistance", key)?;
        if r["eventId"] != id {
            return Err(Missing);
        }
        if last(&r["history"])["command"]["operationId"] != v["previousId"] {
            return Err(Conflict("Pit request changed."));
        }
        let view = state(r);
        let manager = c.manager || r["history"][0]["actorId"] == c.actor["id"];
        if matches!(strval(&view["status"]), "fulfilled" | "cancelled") {
            return Err(Conflict("Closed request."));
        }
        if matches!(kind, "accept" | "fulfill" | "cancel") && !manager {
            return Err(Forbidden("Requires a coordinator or request owner."));
        }
        if matches!(kind, "accept" | "withdraw") {
            let offer = arr(&view["offers"])
                .iter()
                .find(|o| o["id"] == v["offerId"] && o["withdrawn"] == false)
                .ok_or(Conflict("Unavailable offer."))?;
            if kind == "accept"
                && (offer["id"] == view["acceptedId"] || v["replacesOfferId"] != view["acceptedId"])
            {
                return Err(Conflict("Check the currently accepted offer."));
            }
            if kind == "withdraw" && !c.manager && offer["actorId"] != c.actor["id"] {
                return Err(Forbidden(
                    "Only the offer owner or a coordinator can withdraw.",
                ));
            }
        }
        if kind == "fulfill" && view["acceptedId"].is_null() {
            return Err(Conflict("Accept an offer first."));
        }
        r.clone()
    };
    push(&mut r["history"], c.sign(&v))?;
    upsert(d, "pitAssistance", &r);
    Ok(item(state(&r)))
}

fn previous(round: &Value, index: u64) -> &Value {
    arr(&round["history"])
        .iter()
        .rev()
        .find(|r| r["check"] == index)
        .unwrap_or(&Value::Null)
}
fn inspect(row: &mut Value, c: &Crew, mut v: Value) -> Result<()> {
    let rounds = arr(&row["rounds"]);
    let kind = strval(&v["kind"]).to_owned();
    for round in rounds {
        if let Some(old) = std::iter::once(round)
            .chain(arr(&round["history"]))
            .find(|x| x["operationId"] == v["operationId"])
        {
            if old["actorId"] == c.actor["id"]
                && v.as_object()
                    .is_some_and(|o| o.iter().all(|(k, val)| old[k] == *val))
                && old["note"] == v["note"]
                && old["assigneeId"] == v["assigneeId"]
            {
                return Ok(());
            }
            return Err(Conflict("Inspection operation already used."));
        }
    }
    merge(
        &mut v,
        json!({"actorId":c.actor["id"],"actorName":c.actor["name"],"recordedAt":now()}),
    )?;
    if kind == "start" {
        let checks = arr(&v["checks"]);
        if checks
            .iter()
            .map(|x| strval(x).to_lowercase())
            .collect::<HashSet<_>>()
            .len()
            != checks.len()
        {
            return Err(Bad("Use distinct checks."));
        }
        if rounds
            .iter()
            .any(|r| strval(&r["match"]).to_lowercase() == strval(&v["match"]).to_lowercase())
        {
            return Err(Conflict("Match already started."));
        }
        v["history"] = json!([]);
        return push(&mut row["rounds"], v);
    }
    let pos = rounds
        .iter()
        .position(|r| r["operationId"] == v["matchId"])
        .ok_or(Conflict("Unknown match."))?;
    let round = &rounds[pos];
    let index = v["check"].as_u64().ok_or(Bad("Invalid check."))?;
    let name = text(&json!({"name":round["checks"][index as usize]}), "name")?.to_lowercase();
    if kind == "pass"
        && rounds.iter().enumerate().any(|(i, r)| {
            i != pos
                && arr(&r["checks"])
                    .iter()
                    .position(|label| strval(label).to_lowercase() == name)
                    .is_some_and(|j| {
                        !matches!(
                            strval(&previous(r, j as u64)["kind"]),
                            "" | "pass" | "verify"
                        )
                    })
        })
    {
        return Err(Conflict("Resolve the previous defect first."));
    }
    let prior = previous(round, index);
    if v["previousId"] != prior["operationId"] {
        return Err(Conflict("Inspection changed."));
    }
    let old = strval(&prior["kind"]);
    let allowed = match kind.as_str() {
        "pass" => prior.is_null(),
        "fail" => matches!(old, "" | "pass" | "verify"),
        "reassign" | "repair" => matches!(old, "fail" | "reassign" | "reject"),
        "verify" | "reject" => old == "repair",
        _ => false,
    };
    if !allowed
        || kind == "repair" && prior["assigneeId"] != c.actor["id"]
        || matches!(kind.as_str(), "verify" | "reject") && prior["actorId"] == c.actor["id"]
    {
        return Err(Conflict(
            "Inspection state or signer does not permit this action.",
        ));
    }
    if matches!(kind.as_str(), "fail" | "reject" | "reassign") {
        v["assigneeName"] = c.member(&v["assigneeId"])?["name"].clone();
    } else if !v["assigneeId"].is_null() {
        return Err(Conflict("Only defects can be assigned."));
    }
    if kind != "pass" && v["note"].is_null() {
        return Err(Conflict("Enter a note."));
    }
    push(&mut row["rounds"][pos]["history"], v)
}
