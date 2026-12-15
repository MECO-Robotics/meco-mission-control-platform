use super::*;

pub(super) fn run(
    d: &mut Collections,
    a: &Identity,
    id: &str,
    key: &str,
    v: Option<Value>,
) -> Result<Value> {
    let c = scouting::context(d, a, id)?;
    if key == "selection" {
        if let Some(cmd) = v {
            c.authorize(true)?;
            select(d, &c, id, &cmd)?;
        }
        let mut view = board(d, id);
        view["canManage"] = json!(c.manager);
        return Ok(view);
    }
    if let Some(cmd) = v {
        c.authorize(false)?;
        brief(d, &c, id, &cmd)?;
        return Ok(item(json!(true)));
    }
    let mut briefs = vec![];
    for r in d["matchBriefs"].iter().filter(|r| r["eventId"] == id) {
        let mut out = r.clone();
        merge(&mut out, state(r, None))?;
        let mut issues = vec![];
        for row in arr(&r["history"])
            .iter()
            .filter(|h| h["command"]["kind"] == "issue")
        {
            let key = &row["command"]["operationId"];
            let mut issue = state(r, Some(key));
            merge(
                &mut issue,
                json!({"id":key,"actorName":row["actorName"],"at":row["at"]}),
            )?;
            issues.push(issue);
        }
        out["issued"] = json!(issues);
        briefs.push(out);
    }
    Ok(json!({"actor":c.actor,"canManage":c.manager,"briefs":briefs}))
}

fn update(values: &mut Vec<Value>, key: &str, row: Value) {
    if let Some(prev) = values.iter_mut().find(|e| e[key] == row[key]) {
        *prev = row
    } else {
        values.push(row)
    }
}
fn board(d: &Collections, id: &str) -> Value {
    let entries: Vec<_> = d["allianceSelections"]
        .iter()
        .filter(|r| r["eventId"] == id)
        .collect();
    let undone: HashSet<_> = entries
        .iter()
        .filter(|e| e["command"]["kind"] == "undo")
        .map(|e| strval(&e["command"]["targetId"]))
        .collect();
    let mut roles: Vec<Value> = vec![];
    let mut invitations = vec![];
    let mut focus = String::new();
    for e in &entries {
        let cmd = &e["command"];
        let key = strval(&cmd["role"]).to_lowercase();
        match strval(&cmd["kind"]) {
            "rank" | "remove" => {
                let mut ranked: Vec<Value> = roles
                    .iter()
                    .find(|row| row["role"] == key)
                    .map(|row| arr(&row["ranked"]))
                    .unwrap_or_default()
                    .iter()
                    .filter(|r| r["team"] != cmd["team"])
                    .cloned()
                    .collect();
                if cmd["kind"] == "rank" {
                    let pos = cmd["position"].as_u64().unwrap_or(1).saturating_sub(1) as usize;
                    ranked.insert(
                        pos.min(ranked.len()),
                        json!({"team":cmd["team"],"reason":cmd["reason"]}),
                    );
                }
                if ranked.is_empty() {
                    roles.retain(|r| r["role"] != key);
                    if focus == key {
                        focus.clear()
                    }
                } else {
                    update(&mut roles, "role", json!({"role":key,"ranked":ranked}));
                }
            }
            "focus" => focus = key,
            "invitation" if !undone.contains(strval(&cmd["operationId"])) => {
                update(&mut invitations, "team", cmd.clone())
            }
            _ => {}
        }
    }
    json!({"history":entries,"roles":roles,"invitations":invitations,"focus":focus,"previousId":entries.last().map(|r|&r["command"]["operationId"])})
}
fn select(d: &mut Collections, c: &Crew, id: &str, cmd: &Value) -> Result<()> {
    if let Ok(old) = find(d, "allianceSelections", &cmd["operationId"]) {
        if old["eventId"] == id && old["actorId"] == c.actor["id"] && old["command"] == *cmd {
            return Ok(());
        }
        return Err(Conflict("Selection operation reused."));
    }
    let view = board(d, id);
    if view["previousId"] != cmd["previousId"] {
        return Err(Conflict("Selection changed."));
    }
    let ranked = arr(&view["roles"])
        .iter()
        .find(|r| r["role"] == strval(&cmd["role"]).to_lowercase())
        .map(|r| arr(&r["ranked"]))
        .unwrap_or_default();
    let invites = arr(&view["invitations"]);
    let allowed = match strval(&cmd["kind"]) {
        "rank" => cmd["position"].as_u64().is_some_and(|n| {
            n > 0 && n <= ranked.iter().filter(|r| r["team"] != cmd["team"]).count() as u64 + 1
        }),
        "remove" => ranked.iter().any(|r| r["team"] == cmd["team"]),
        "focus" => !ranked.is_empty(),
        "undo" => invites.iter().any(|r| r["operationId"] == cmd["targetId"]),
        "invitation" => {
            let valid = invites
                .iter()
                .find(|r| r["team"] == cmd["team"])
                .is_none_or(|r| {
                    r["outcome"] == "potentialCaptain"
                        || (matches!(strval(&r["outcome"]), "declinedUs" | "declinedOther")
                            && cmd["outcome"] == "captain")
                });
            valid
                && (!matches!(strval(&cmd["outcome"]), "joinedOther" | "declinedOther")
                    || !strval(&cmd["alliance"]).is_empty())
        }
        _ => false,
    };
    if !allowed {
        return Err(Conflict(
            "Decision conflicts with the current selection board.",
        ));
    }
    let mut entry = c.sign(cmd);
    entry["eventId"] = json!(id);
    entry["id"] = cmd["operationId"].clone();
    rows(d, "allianceSelections").push(entry);
    Ok(())
}

fn state(row: &Value, through: Option<&Value>) -> Value {
    let mut teams = vec![];
    let mut positions = vec![];
    let mut plans: Vec<Value> = vec![];
    let mut confirmed = vec![];
    let mut issued = Value::Null;
    let mut note = json!("");
    for r in arr(&row["history"]) {
        let cmd = &r["command"];
        match strval(&cmd["kind"]) {
            "start" => {
                teams = arr(&cmd["teams"]).to_vec();
                positions = arr(&cmd["positions"]).to_vec();
            }
            "propose" => {
                update(&mut plans, "team", cmd.clone());
                confirmed.clear();
            }
            "confirm" => update(
                &mut confirmed,
                "team",
                json!({"team":cmd["team"],"contact":cmd["contact"],"method":cmd["method"],"actorName":r["actorName"],"at":r["at"]}),
            ),
            "issue" => {
                issued = cmd["operationId"].clone();
                note = cmd["queueNote"].clone();
            }
            "replace" | "reopen" => {
                issued = Value::Null;
                note = json!("");
                confirmed.clear();
                if cmd["kind"] == "replace" {
                    for t in &mut teams {
                        if *t == cmd["team"] {
                            *t = cmd["replacement"].clone()
                        }
                    }
                    plans.retain(|p| p["team"] != cmd["team"]);
                }
            }
            _ => {}
        }
        if through == Some(&cmd["operationId"]) {
            break;
        }
    }
    let mut starts = vec![];
    let mut conflicts = vec![];
    for plan in &plans {
        if starts.contains(&plan["start"]) {
            continue;
        }
        starts.push(plan["start"].clone());
        let same: Vec<_> = plans
            .iter()
            .filter(|p| p["start"] == plan["start"])
            .map(|p| &p["team"])
            .collect();
        if same.len() > 1 {
            conflicts.push(same)
        }
    }
    json!({"teams":teams,"positions":positions,"plans":plans,"confirmations":confirmed,"conflicts":conflicts,"issuedId":issued,"queueNote":note})
}
fn brief(d: &mut Collections, c: &Crew, id: &str, cmd: &Value) -> Result<()> {
    if reviews::replayed(d, "matchBriefs", c, id, cmd)? {
        return Ok(());
    }
    let kind = strval(&cmd["kind"]);
    c.authorize(!matches!(kind, "propose" | "confirm"))?;
    let entry = c.sign(cmd);
    if kind == "start" {
        let positions: HashSet<_> = arr(&cmd["positions"])
            .iter()
            .map(|v| {
                strval(v)
                    .to_lowercase()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        if positions.len() != 3 || arr(&unique(&cmd["teams"])).len() != 3 {
            return Err(Conflict("Three distinct positions and teams required."));
        }
        if d["matchBriefs"].iter().any(|r| {
            r["eventId"] == id
                && r["alliance"] == cmd["alliance"]
                && scouting::match_key(&r["match"]) == scouting::match_key(&cmd["match"])
        }) {
            return Err(Conflict("Brief already exists."));
        }
        rows(d,"matchBriefs").push(json!({"id":cmd["operationId"],"eventId":id,"match":cmd["match"],"alliance":cmd["alliance"],"history":[entry]}));
        return Ok(());
    }
    let mut row = find(d, "matchBriefs", &cmd["briefId"])?.clone();
    if row["eventId"] != id {
        return Err(Missing);
    }
    if last(&row["history"])["command"]["operationId"] != cmd["previousId"] {
        return Err(Conflict("Brief changed."));
    }
    let view = state(&row, None);
    if !cmd["team"].is_null() && !contains(&view["teams"], &cmd["team"]) {
        return Err(Conflict("Team outside lineup."));
    }
    if !view["issuedId"].is_null() && !matches!(kind, "replace" | "reopen") {
        return Err(Conflict("Reopen the issued brief first."));
    }
    let allowed = match kind {
        "replace" => !contains(&view["teams"], &cmd["replacement"]),
        "reopen" => !view["issuedId"].is_null(),
        "confirm" => {
            arr(&view["plans"]).len() == 3
                && arr(&view["conflicts"]).is_empty()
                && !arr(&view["confirmations"])
                    .iter()
                    .any(|e| e["team"] == cmd["team"])
        }
        "issue" => arr(&view["confirmations"]).len() == 3 && arr(&view["conflicts"]).is_empty(),
        "propose" => true,
        _ => false,
    };
    if !allowed {
        return Err(Conflict(
            "Check lineup, distinct starting positions and confirmations.",
        ));
    }
    push(&mut row["history"], entry)?;
    replace(d, "matchBriefs", &row)
}
