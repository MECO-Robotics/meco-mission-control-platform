use super::*;
const TABLE: &str = "revisionChanges";
pub(super) fn routes() -> Routes {
    Router::new().route(
        "/api/revision-dispositions/{id}",
        read(sheet).merge(post(sign)),
    )
}
fn evidence(d: &Collections, part: &Value, matches: impl Fn(&Value) -> bool) -> Vec<Value> {
    let mut out = vec![];
    for (table, kind) in [("reports", "QA"), ("testResults", "Test")] {
        for r in records(d, table)
            .iter()
            .filter(|r| r["targetRevisions"][text(&part["id"])] == part["revision"] && matches(r))
        {
            let title = if kind == "QA" {
                if text(&r["summary"]).is_empty() {
                    &r["id"]
                } else {
                    &r["summary"]
                }
            } else {
                &r["title"]
            };
            out.push(json!({"id":r["id"],"title":title,"kind":kind,"result":if kind=="QA"{&r["result"]}else{&r["status"]}}))
        }
    }
    out
}
fn preview(d: &Collections, part: &Value) -> Result<Value> {
    let mut targets = Vec::new();
    for p in records(d, "partInstances")
        .iter()
        .filter(|p| p["partDefinitionId"] == part["id"])
    {
        let loc = &p["location"];
        let kind = text(&loc["kind"]);
        if matches!(kind, "retired" | "lost") {
            continue;
        }
        let context = if kind == "installed" {
            let sub = find(d, "subsystems", &loc["subsystemId"])
                .map_or(text(&loc["subsystemId"]), |s| text(&s["name"]));
            let mech = find(d, "mechanisms", &loc["mechanismId"]).map_or("", |m| text(&m["name"]));
            [sub, mech]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" / ")
        } else {
            text(&loc["location"]).to_owned()
        };
        let id = format!("instance:{}", text(&p["id"]));
        let info = if context.is_empty() {
            kind.to_owned()
        } else {
            format!("{kind} · {context}")
        };
        let prior = evidence(d, part, |r| {
            list(&r["inspectedPartInstanceIds"]).contains(&p["id"])
        });
        targets.push(
            json!({"id":id,"kind":"instance","label":p["id"],"context":info,"priorEvidence":prior}),
        );
    }
    for task in records(d, "tasks")
        .iter()
        .filter(|r| r["manufacturingDetails"]["part"]["partDefinitionId"] == part["id"])
    {
        let releases: Vec<_> = records(d, "fabricationReleases")
            .iter()
            .filter(|r| r["taskId"] == task["id"])
            .collect();
        let mut context = vec![
            format!("{} pieces", task["manufacturingDetails"]["quantity"]),
            text(&task["status"]).to_owned(),
        ];
        let lots = fabrication::lots(&releases);
        for lot in &lots {
            if lot.remaining() > 0
                && let Some(row) = releases.iter().find(|r| r["id"] == lot.id)
            {
                context.push(format!(
                    "{} outstanding on released drawing {}",
                    lot.remaining(),
                    text(&row["packet"]["revision"])
                ));
            }
        }
        if !lots.iter().any(|lot| lot.remaining() > 0)
            && (task["status"] == "complete"
                || find(d, "taskTravelers", &task["id"]).is_none()
                    && !matches!(text(&task["status"]), "in-progress" | "waiting-for-qa")
                    && !records(d, "purchaseItems").iter().any(|r| {
                        r["taskId"] == task["id"]
                            && matches!(
                                text(&r["orderStatus"]),
                                "ordered" | "shipped" | "delivered"
                            )
                    }))
        {
            continue;
        }
        if let Some(last) = releases.last() {
            context.push(format!(
                "Latest release activity: {} ({})",
                text(&last["command"]["kind"]),
                text(&last["at"])
            ));
        }
        if let Some(traveler) = find(d, "taskTravelers", &task["id"]) {
            context.push(format!(
                "{} traveler movements",
                list(&traveler["history"]).len()
            ));
        }
        let prior = evidence(d, part, |r| {
            list(&r["targetRefs"])
                .iter()
                .any(|t| t["kind"] == "task" && t["id"] == task["id"])
        });
        targets.push(json!({"id":format!("job:{}",text(&task["id"])),"kind":"job","label":task["title"],"context":context.join(" · "),"priorEvidence":prior}));
    }
    let mut result = json!({"revision":part["revision"],"targets":targets});
    let hash = ring::digest::digest(&ring::digest::SHA256, &serde_json::to_vec(&result)?);
    result["basis"] = json!(
        hash.as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    Ok(result)
}

pub(super) fn capture(
    d: &mut Collections,
    part: &Value,
    next: &Value,
    basis: Option<Value>,
) -> Result<()> {
    let impact = preview(d, part)?;
    if basis.is_some_and(|b| b != impact["basis"]) {
        return Err(Conflict(
            "Revision impact changed. Refresh the preview before saving.",
        ));
    }
    let targets = &impact["targets"];
    if !list(targets).is_empty() {
        rows(d,TABLE).push(json!({"id":uid(),"partId":part["id"],"partNumber":part["partNumber"],"fromRevision":part["revision"],"toRevision":next,"at":now(),"targets":targets,"history":[]}));
    }
    Ok(())
}
fn state(history: &[Value], id: &Value) -> Value {
    let mut entries = history
        .iter()
        .rev()
        .map(|e| &e["command"])
        .filter(|c| c["targetId"] == *id);
    let last = entries.clone().next();
    let owner = entries
        .find(|c| c["kind"] == "decide")
        .map(|c| &c["ownerId"]);
    let status = match last {
        None => "decision needed",
        Some(v) if v["decision"] == "accept" || v["accepted"] == true => "closed",
        Some(v) if v["kind"] == "complete" => "verification due",
        _ => "work assigned",
    };
    json!({"status":status,"ownerId":owner,"previousId":last.map(|v|&v["operationId"])})
}
fn sheet(d: &Collections, user: &Identity, key: &str) -> Result<Value> {
    let part = record(d, "partDefinitions", key)?;
    let crew: Vec<_> = records(d, "members")
        .iter()
        .filter(|m| {
            SHOP.contains(&text(&m["role"]))
                && (active(m, &part["seasonId"])
                    || list(&part["activeSeasonIds"]).iter().any(|s| active(m, s)))
        })
        .map(|m| json!({"id":m["id"],"name":m["name"]}))
        .collect();
    let actor = linked(d, user, SHOP).filter(|a| crew.iter().any(|m| m["id"] == a["id"]));
    let mut changes = vec![];
    for change in records(d, TABLE).iter().filter(|r| r["partId"] == key) {
        let mut copy = change.clone();
        for target in copy["targets"].as_array_mut().ok_or(ApiError::Internal)? {
            apply(target, state(list(&change["history"]), &target["id"]))?
        }
        changes.push(copy)
    }
    let impact = if user.is_mentor() {
        preview(d, part)?
    } else {
        Value::Null
    };
    Ok(
        json!({"preview":impact,"actorId":actor.map(|a|&a["id"]),"canDecide":actor.is_some()&&linked(d,user,LEADS).is_some(),"crew":crew,"changes":changes}),
    )
}
fn sign(d: &mut Collections, user: &Identity, key: &str, mut v: Value) -> Result<Value> {
    let s = sheet(d, user, key)?;
    if s["actorId"].is_null() {
        return Err(Forbidden("Sign in as an active team member."));
    }
    let signer = actor(d, user, SHOP)?;
    let lead = s["canDecide"] == true;
    let extra: &[&str] = match text(&v["kind"]) {
        "decide" => &["decision", "ownerId", "rationale"],
        "complete" => &["evidence"],
        "verify" => &["accepted", "evidence"],
        _ => return Err(Bad("Invalid disposition.")),
    };
    let keys = [
        &["kind", "operationId", "previousId", "changeId", "targetId"][..],
        extra,
    ]
    .concat();
    fields(&mut v, &keys)?;
    if keys.iter().any(|k| v.get(*k).is_none()) {
        return Err(Bad("Missing disposition fields."));
    }
    if text(&v["targetId"]).is_empty()
        || v["kind"] == "decide" && !v["ownerId"].is_null() && text(&v["ownerId"]).is_empty()
    {
        return Err(Bad("Invalid target or owner."));
    }
    for k in ["operationId", "changeId", "previousId"] {
        if k != "previousId" || !v[k].is_null() {
            check(text(&v[k]), 1, 200)?
        }
    }
    check(
        text(
            &v[if v["kind"] == "decide" {
                "rationale"
            } else {
                "evidence"
            }],
        ),
        1,
        800,
    )?;
    let result = json!({"item":v["operationId"]});
    for r in records(d, TABLE).iter() {
        if let Some(entry) = list(&r["history"])
            .iter()
            .find(|e| e["command"]["operationId"] == v["operationId"])
        {
            if r["partId"] == key && entry["command"] == v && entry["actorId"] == signer["id"] {
                return Ok(result);
            }
            return Err(Conflict("Disposition operation ID already used."));
        }
    }
    let i = pos(d, TABLE, text(&v["changeId"]))?;
    let change = &d[TABLE][i];
    if change["partId"] != key
        || !list(&change["targets"])
            .iter()
            .any(|t| t["id"] == v["targetId"])
    {
        return Err(Missing);
    }
    let current = state(list(&change["history"]), &v["targetId"]);
    if v["previousId"] != current["previousId"] {
        return Err(Conflict("Disposition history changed."));
    }
    let mut owner = Value::Null;
    match text(&v["kind"]) {
        "decide" => {
            if !lead {
                return Err(Forbidden("Lead access required."));
            }
            if !matches!(
                text(&current["status"]),
                "decision needed" | "work assigned"
            ) {
                return Err(Conflict("Item cannot be reassigned."));
            }
            match text(&v["decision"]) {
                "accept" if v["ownerId"].is_null() => {}
                "rework" | "replace" => {
                    owner = list(&s["crew"])
                        .iter()
                        .find(|m| m["id"] == v["ownerId"])
                        .ok_or(Conflict("Assign an active team member."))?["name"]
                        .clone()
                }
                _ => return Err(Bad("Invalid decision or owner.")),
            }
        }
        "complete" => {
            if current["status"] != "work assigned" {
                return Err(Conflict("No assigned work."));
            }
            if current["ownerId"] != signer["id"] {
                return Err(Forbidden("Only the owner can submit."));
            }
        }
        _ => {
            if !v["accepted"].is_boolean() {
                return Err(Bad("Invalid verification decision."));
            }
            if current["status"] != "verification due" {
                return Err(Conflict("Await completion."));
            }
            if !lead || current["ownerId"] == signer["id"] {
                return Err(Forbidden("Another lead must verify."));
            }
        }
    }
    let entry = json!({"command":v,"actorId":signer["id"],"actorName":signer["name"],"at":now(),"ownerName":owner});
    rows(d, TABLE)[i]["history"]
        .as_array_mut()
        .ok_or(ApiError::Internal)?
        .push(entry);
    Ok(result)
}
