use super::*;

fn sheet(d: &Collections, p: &Value, c: &Crew) -> Value {
    let tasks: HashMap<_, _> = d["tasks"]
        .iter()
        .filter(|t| t["projectId"] == p["id"])
        .map(|t| (&t["id"], &t["title"]))
        .collect();
    let logs: Vec<_> = d["workLogs"]
        .iter()
        .filter(|l| l["recordType"] != "reconstructed")
        .filter_map(|l| {
            let title = tasks.get(&l["taskId"])?;
            Some(json!({"id":l["id"],"taskTitle":title,"date":l["date"],"notes":l["notes"]}))
        })
        .collect();
    let mut events:Vec<_>=d["milestones"].iter().filter(|m|relevant(m,p)&&matches!(strval(&m["type"]),"competition"|"practice"|"demo")).filter_map(|m|{
 let date=strval(&m["startAt"]).get(..10).unwrap_or(strval(&m["date"]));
 if date.len()!=10||date.parse::<chrono::NaiveDate>().is_err(){return None}
 let manifest=find(d,"packingManifests",&m["id"]).unwrap_or(&Value::Null);
 let lines:Vec<_>=arr(&manifest["lines"]).iter().map(|l|json!({"id":l["id"],"container":l["container"],"item":l["item"],"planned":l["planned"],"packed":l["packed"]})).collect();
 Some(json!({"id":m["id"],"title":m["title"],"date":date,"startAt":m["startAt"],"endDate":strval(&m["endAt"]).get(..10).unwrap_or(date),"revision":manifest["revision"].as_u64().unwrap_or(0),"lines":lines}))
 }).collect();
    events.sort_by(|a, b| strval(&a["date"]).cmp(strval(&b["date"])));
    let actions: Vec<_> = d["retrospectiveActions"]
        .iter()
        .filter(|r| r["projectId"] == p["id"])
        .collect();
    json!({"events":events,"workLogs":logs,"crew":c.members,"seasonId":p["seasonId"],"actions":actions,"lead":c.manager,"actorId":c.actor["id"]})
}

fn reference(e: &Value) -> Value {
    json!({"id":e["id"],"title":e["title"],"date":e["date"],"startAt":e["startAt"]})
}
fn start(e: &Value) -> Option<i64> {
    let t = e["startAt"].as_str()?;
    chrono::DateTime::parse_from_rfc3339(t)
        .ok()
        .map(|t| t.timestamp_millis())
        .or_else(|| {
            t.parse::<chrono::NaiveDateTime>()
                .ok()
                .map(|t| t.and_utc().timestamp_millis())
        })
}
fn started(e: &Value) -> bool {
    start(e).map_or_else(
        || strval(&e["date"]) <= &now()[..10],
        |t| t <= chrono::Utc::now().timestamp_millis(),
    )
}
fn later(e: &Value, after: &Value) -> bool {
    e["id"] != after["id"]
        && match (start(e), start(after)) {
            (Some(a), Some(b)) => a > b,
            _ => strval(&e["date"]) > strval(&after["date"]),
        }
}
fn lookup<'a>(list: &'a Value, id: &Value) -> Result<&'a Value> {
    arr(list)
        .iter()
        .find(|r| r["id"] == *id)
        .ok_or(Conflict("Choose a current event or work log."))
}
fn plan(sheet: &Value, c: &Crew, cmd: &Value, signed: &mut Value, after: &Value) -> Result<()> {
    let event = lookup(&sheet["events"], &cmd["nextEventId"])?;
    if !later(event, after) {
        return Err(Conflict("Choose a later project event."));
    }
    signed["ownerName"] = c.member(&cmd["ownerId"])?["name"].clone();
    signed["target"] = reference(event);
    Ok(())
}

pub(super) fn run(
    d: &mut Collections,
    a: &Identity,
    id: &str,
    _: &str,
    v: Option<Value>,
) -> Result<Value> {
    let p = find(d, "projects", &json!(id))?;
    let c = Crew::new(d, a, &p["seasonId"]);
    let s = sheet(d, p, &c);
    let Some(cmd) = v else { return Ok(s) };
    c.authorize(false)?;
    for r in d["retrospectiveActions"].iter() {
        if duplicate(&r["history"], &c, &cmd)? {
            if r["projectId"] != id {
                return Err(Conflict("Operation already used in another project."));
            }
            return Ok(item(r.clone()));
        }
    }
    let mut signed = json!({"command":cmd,"actorId":c.actor["id"],"actorName":c.actor["name"],"recordedAt":now()});
    let row = if cmd["kind"] == "open" {
        let e = lookup(&s["events"], &cmd["eventId"])?;
        let log = lookup(&s["workLogs"], &cmd["workLogId"])?;
        if !started(e) {
            return Err(Conflict("Choose an underway or past event."));
        }
        let date = strval(&log["date"]);
        if (date < strval(&e["date"]) || date > strval(&e["endDate"]))
            && strval(&cmd["logContext"]).is_empty()
        {
            return Err(Conflict("Explain the work log context."));
        }
        plan(&s, &c, &cmd, &mut signed, e)?;
        json!({"id":cmd["operationId"],"projectId":id,"source":reference(e),"workLog":log,"history":[signed]})
    } else {
        advance(&s, &c, &cmd, signed)?
    };
    upsert(d, "retrospectiveActions", &row);
    Ok(item(row))
}

fn is_plan(h: &Value) -> bool {
    matches!(
        strval(&h["command"]["kind"]),
        "open" | "revise" | "reschedule"
    )
}
fn advance(s: &Value, c: &Crew, cmd: &Value, mut signed: Value) -> Result<Value> {
    let mut prior = lookup(&s["actions"], &cmd["actionId"])
        .map_err(|_| Missing)?
        .clone();
    let history = arr(&prior["history"]);
    let last = history.last().ok_or(Missing)?;
    let prev = &last["command"];
    if prev["operationId"] != cmd["previousId"] {
        return Err(Conflict("The action changed. Refresh before signing."));
    }
    let current = history
        .iter()
        .rev()
        .find(|h| is_plan(h))
        .ok_or(Conflict("No verification plan."))?;
    let owner = &current["command"];
    let earliest = history
        .iter()
        .rev()
        .find(|h| h["command"]["kind"] == "verify")
        .map_or(&prior["source"], |h| &h["target"]);
    let kind = strval(&cmd["kind"]);
    if kind != "verify" && c.actor["id"] != owner["ownerId"] && !c.manager {
        return Err(Forbidden("Only the owner or lead may change this plan."));
    }
    match kind {
        "revise" => {
            if prev["kind"] != "verify" || prev["outcome"] == "effective" {
                return Err(Conflict("Revise a recurring or inconclusive result."));
            }
            plan(s, c, cmd, &mut signed, earliest)?;
        }
        "reschedule" => {
            if prev["kind"] == "verify"
                || ["nextEventId", "ownerId", "change", "check"]
                    .iter()
                    .all(|k| owner[*k] == cmd[*k])
            {
                return Err(Conflict(
                    "Change the owner, event or action on an unverified plan.",
                ));
            }
            plan(s, c, cmd, &mut signed, earliest)?;
        }
        "implement" | "verify" => {
            let target = lookup(&s["events"], &owner["nextEventId"])?;
            if !later(target, earliest) {
                return Err(Conflict("The verification event changed."));
            }
            if kind == "implement" {
                if !is_plan(last) {
                    return Err(Conflict("Implementation requires an open plan."));
                }
                if !cmd["lineId"].is_null() {
                    let mut line = lookup(&target["lines"], &cmd["lineId"])?.clone();
                    if target["revision"] != cmd["manifestRevision"] {
                        return Err(Conflict("Manifest changed."));
                    }
                    line["revision"] = target["revision"].clone();
                    signed["manifestLine"] = line;
                } else if !cmd["manifestRevision"].is_null() {
                    return Err(Conflict("Choose a manifest line."));
                }
            } else {
                if prev["kind"] != "implement" || !started(target) {
                    return Err(Conflict(
                        "Verify after implementation once the event has begun.",
                    ));
                }
                signed["target"] = reference(target);
                let source = &last["manifestLine"];
                if !source.is_null() {
                    let line = arr(&target["lines"]).iter().find(|l| {
                        ["id", "item", "container"]
                            .iter()
                            .all(|k| l[*k] == source[*k])
                    });
                    if cmd["outcome"] == "effective"
                        && line.is_none_or(|l| l["packed"].as_f64() < source["planned"].as_f64())
                    {
                        return Err(Conflict("Linked packing quantity has not been reached."));
                    }
                    signed["manifestLine"] = line.map_or(Value::Null, |l| {
                        let mut v = l.clone();
                        v["revision"] = target["revision"].clone();
                        v
                    });
                }
            }
        }
        _ => return Err(Bad("Unknown action.")),
    }
    push(&mut prior["history"], signed)?;
    Ok(prior)
}
