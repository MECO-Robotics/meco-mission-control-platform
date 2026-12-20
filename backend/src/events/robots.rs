use super::*;
use std::collections::BTreeMap;
pub(super) fn run(
    d: &mut Collections,
    a: &Identity,
    id: &str,
    key: &str,
    v: Option<Value>,
) -> Result<Value> {
    let subsystem = if key == "battery" {
        None
    } else {
        Some(find(d, "subsystems", &json!(id))?.clone())
    };
    let project_id = subsystem
        .as_ref()
        .map(|s| s["projectId"].clone())
        .unwrap_or_else(|| json!(id));
    let project = find(d, "projects", &project_id)?.clone();
    if project["projectType"] != "robot" {
        return Err(Missing);
    }
    let c = Crew::new(d, a, &project["seasonId"]);
    if v.is_some() {
        c.authorize(false)?;
    }
    match subsystem {
        None => battery(d, &c, &project, v),
        Some(s) if key == "configuration" => configuration(d, &c, &project, &s, v),
        Some(s) => fault(d, &c, &project, &s, v),
    }
}
fn pack_state(pack: &Value) -> Value {
    let mut out = pack.clone();
    out["charge"] = json!("unconfirmed");
    out["robot"] = Value::Null;
    out["hold"] = Value::Null;
    for h in arr(&pack["history"]) {
        let cmd = &h["command"];
        match strval(&cmd["kind"]) {
            "charging" | "charged" => out["charge"] = cmd["kind"].clone(),
            "checkout" => {
                out["robot"] = cmd["robot"].clone();
                out["charge"] = json!("unconfirmed");
            }
            "return" => out["robot"] = Value::Null,
            "hold" => out["hold"] = cmd["note"].clone(),
            "clear" => out["hold"] = Value::Null,
            _ => {}
        }
    }
    out
}
fn battery(d: &mut Collections, c: &Crew, p: &Value, v: Option<Value>) -> Result<Value> {
    let events: Vec<_> = d["milestones"]
        .iter()
        .filter(|m| {
            matches!(strval(&m["type"]), "competition" | "practice" | "demo") && relevant(m, p)
        })
        .map(|m| json!({"id":m["id"],"title":m["title"],"active":m["status"]=="active"}))
        .collect();
    let team = || {
        d["batteryPacks"]
            .iter()
            .filter(|r| r["teamId"] == p["teamId"])
    };
    let Some(cmd) = v else {
        return Ok(
            json!({"events":events,"packs":team().map(pack_state).collect::<Vec<_>>(),"canWrite":!c.actor.is_null(),"canClear":c.approver}),
        );
    };
    for pack in team() {
        if duplicate(&pack["history"], c, &cmd)? {
            if arr(&pack["history"])
                .iter()
                .any(|h| h["command"] == cmd && h["projectId"] == p["id"])
            {
                return Ok(json!({"saved":true}));
            }
            return Err(Conflict("Operation used by another project."));
        }
    }
    let mut entry = json!({"actorId":c.actor["id"],"actorName":c.actor["name"],"recordedAt":now(),"projectId":p["id"],"command":cmd});
    if !cmd["eventId"].is_null() {
        entry["eventTitle"] = events
            .iter()
            .find(|e| e["id"] == cmd["eventId"])
            .ok_or(Conflict("Select a project event."))?["title"]
            .clone();
    }
    if cmd["kind"] == "register" {
        if team()
            .any(|r| strval(&r["label"]).to_lowercase() == strval(&cmd["label"]).to_lowercase())
        {
            return Err(Conflict("Duplicate battery label."));
        }
        rows(d,"batteryPacks").push(json!({"id":cmd["operationId"],"teamId":p["teamId"],"label":cmd["label"],"history":[entry]}));
    } else {
        let index = d["batteryPacks"]
            .iter()
            .position(|r| r["teamId"] == p["teamId"] && r["id"] == cmd["packId"])
            .ok_or(Missing)?;
        let pack = pack_state(&d["batteryPacks"][index]);
        if last(&pack["history"])["command"]["operationId"] != cmd["previousId"] {
            return Err(Conflict("The pack changed."));
        }
        let available = pack["robot"].is_null();
        let held = !pack["hold"].is_null();
        let ok = match strval(&cmd["kind"]) {
            "checkout" => available && !held && pack["charge"] == "charged",
            "return" => !available,
            "charging" | "charged" => available && pack["charge"] != cmd["kind"],
            "hold" => !held,
            "clear" => {
                if !c.approver {
                    return Err(Forbidden("Mentor or administrator required."));
                }
                held
            }
            "observe" => true,
            _ => false,
        };
        if !ok {
            return Err(Conflict("Pack state does not allow this action."));
        }
        push(&mut rows(d, "batteryPacks")[index]["history"], entry)?;
    }
    Ok(json!({"saved":true}))
}

fn fault_state(row: &Value) -> Value {
    let mut out = row.clone();
    let cmd = &last(&row["entries"])["command"];
    out["state"] = json!(match strval(&cmd["kind"]) {
        "close" => "closed",
        "intervene" => "awaiting check",
        "check" => match strval(&cmd["outcome"]) {
            "symptom-returned" => "recurred",
            "not-reproduced" => "monitoring",
            _ => "inconclusive",
        },
        _ => "observed",
    });
    out
}
fn fault(d: &mut Collections, c: &Crew, p: &Value, s: &Value, v: Option<Value>) -> Result<Value> {
    let components: Vec<_> = d["partInstances"]
        .iter()
        .filter(|r| {
            let k = if r["location"]["kind"] == "installed" {
                &r["location"]["subsystemId"]
            } else {
                &r["intendedSubsystemId"]
            };
            *k == s["id"]
        })
        .map(|r| {
            let prefix = find(d, "partDefinitions", &r["partDefinitionId"])
                .map(|def| format!("{} {} · ", strval(&def["name"]), strval(&def["revision"])))
                .unwrap_or_default();
            json!({"id":r["id"],"label":format!("{}{}",prefix,strval(&r["id"]))})
        })
        .collect();
    let Some(cmd) = v else {
        let cases: Vec<_> = d["robotFaults"]
            .iter()
            .filter(|r| r["subsystemId"] == s["id"] && r["projectId"] == p["id"])
            .map(fault_state)
            .collect();
        return Ok(
            json!({"cases":cases,"components":components,"seasonId":p["seasonId"],"projectId":p["id"],"canWrite":!c.actor.is_null()}),
        );
    };
    let open = cmd["kind"] == "observe";
    let id = if open {
        &cmd["operationId"]
    } else {
        &cmd["caseId"]
    };
    let mut entry = c.sign(&cmd);
    entry["componentLabel"] = Value::Null;
    let mut row = if let Ok(existing) = find(d, "robotFaults", id) {
        if existing["subsystemId"] != s["id"] || existing["projectId"] != p["id"] {
            return Err(Conflict("Wrong subsystem."));
        }
        if duplicate(&existing["entries"], c, &cmd)? {
            return Ok(item(fault_state(existing)));
        }
        if open || last(&existing["entries"])["command"]["operationId"] != cmd["previousEntryId"] {
            return Err(Conflict("Investigation changed."));
        }
        let state = fault_state(existing);
        if state["state"] == "closed" && cmd["outcome"] != "symptom-returned"
            || cmd["kind"] == "close" && state["state"] != "monitoring"
        {
            return Err(Conflict("Check the current investigation state."));
        }
        existing.clone()
    } else {
        if !open {
            return Err(Missing);
        }
        if !cmd["componentId"].is_null() {
            entry["componentLabel"] = components
                .iter()
                .find(|r| r["id"] == cmd["componentId"])
                .ok_or(Conflict("Component no longer available."))?["label"]
                .clone();
        }
        json!({"id":id,"projectId":p["id"],"subsystemId":s["id"],"entries":[]})
    };
    push(&mut row["entries"], entry)?;
    upsert(d, "robotFaults", &row);
    Ok(item(fault_state(&row)))
}

fn configuration(
    d: &mut Collections,
    c: &Crew,
    p: &Value,
    s: &Value,
    v: Option<Value>,
) -> Result<Value> {
    let mut installed: Vec<_> = d["partInstances"]
        .iter()
        .filter(|r| r["location"]["kind"] == "installed" && r["location"]["subsystemId"] == s["id"])
        .filter_map(|r| {
            let def = find(d, "partDefinitions", &r["partDefinitionId"]).ok()?;
            Some(json!({
                "instanceId":r["id"],"definitionId":def["id"],"mechanismId":r["location"]["mechanismId"],
                "name":def["name"],"revision":def["revision"],"installed":true
            }))
        })
        .collect();
    installed.sort_by(|a, b| strval(&a["instanceId"]).cmp(strval(&b["instanceId"])));
    let basis = digest(&json!(installed));
    let history: Vec<_> = d["robotConfigurations"]
        .iter()
        .filter(|r| r["subsystemId"] == s["id"] && r["projectId"] == p["id"])
        .collect();
    let slots: BTreeMap<_, _> = history
        .iter()
        .flat_map(|r| arr(&r["parts"]))
        .chain(&installed)
        .map(|r| (strval(&r["instanceId"]), r))
        .collect();
    let mut results = Vec::new();
    for r in d["testResults"]
        .iter()
        .filter(|r| r["projectId"] == p["id"])
    {
        let refs = arr(&r["targetRefs"]);
        let wide = refs
            .iter()
            .any(|target| target["kind"] == "subsystem" && target["id"] == s["id"]);
        let instances: Vec<_> = slots
            .values()
            .filter(|part| {
                if r["inspectedPartInstanceIds"].is_array() {
                    return contains(&r["inspectedPartInstanceIds"], &part["instanceId"]);
                }
                refs.iter().any(|target| match strval(&target["kind"]) {
                    "part-instance" => target["id"] == part["instanceId"],
                    "part-definition" => target["id"] == part["definitionId"],
                    "mechanism" => target["id"] == part["mechanismId"],
                    _ => false,
                })
            })
            .map(|r| &r["instanceId"])
            .collect();
        if wide || !instances.is_empty() {
            results.push(json!({"id":r["id"],"title":r["title"],"status":r["status"],"basis":digest(&json!([r,wide,instances])),
 "targetRevisions":r.get("targetRevisions").cloned().unwrap_or(json!({})),
 "instanceIds":if arr(&r["inspectedPartInstanceIds"]).is_empty(){json!(instances)}else{r["inspectedPartInstanceIds"].clone()},"subsystemWide":wide}));
        }
    }
    let Some(cmd) = v else {
        return Ok(
            json!({"installed":installed,"basis":basis,"history":history,"results":results,"name":s["name"],"projectId":p["id"],"seasonId":p["seasonId"],"canCapture":!c.actor.is_null()}),
        );
    };
    if let Ok(row) = find(d, "robotConfigurations", &cmd["operationId"]) {
        if row["subsystemId"] == s["id"] && row["actorId"] == c.actor["id"] && row["request"] == cmd
        {
            return Ok(item(row.clone()));
        }
        return Err(Conflict("Capture ID reused."));
    }
    if cmd["basis"] != basis {
        return Err(Conflict("Installation changed."));
    }
    let mut parts = if cmd["sourceId"].is_null() {
        installed.clone()
    } else {
        arr(&history
            .iter()
            .find(|r| r["id"] == cmd["sourceId"])
            .ok_or(Conflict("Missing source configuration."))?["parts"])
        .to_vec()
    };
    for id in arr(&cmd["additions"]) {
        if cmd["sourceId"].is_null() || parts.iter().any(|p| p["instanceId"] == *id) {
            return Err(Conflict("Invalid additional component."));
        }
        parts.push(
            installed
                .iter()
                .find(|r| r["instanceId"] == *id)
                .ok_or(Conflict("Component no longer installed."))?
                .clone(),
        );
    }
    let mut seen = HashSet::new();
    for change in arr(&cmd["changes"]) {
        if !seen.insert(strval(&change["instanceId"])) {
            return Err(Conflict("Duplicate change."));
        }
        merge(
            parts
                .iter_mut()
                .find(|r| r["instanceId"] == change["instanceId"])
                .ok_or(Conflict("Invalid component."))?,
            change.clone(),
        )?;
    }
    let fitted: Vec<_> = parts.iter().filter(|p| p["installed"] == true).collect();
    if fitted.is_empty() {
        return Err(Conflict("A fitted component is required."));
    }
    let selected = arr(&cmd["evidence"]);
    results.retain(|r| {
        if !selected
            .iter()
            .any(|sel| sel["id"] == r["id"] && sel["basis"] == r["basis"])
        {
            return false;
        }
        let revisions = &r["targetRevisions"];
        if arr(&r["instanceIds"]).is_empty() {
            // Subsystem tests can record definition revisions without individual instance IDs.
            return r["subsystemWide"] == true
                && fitted.iter().all(|part| {
                    revisions
                        .get(strval(&part["definitionId"]))
                        .is_none_or(|rev| *rev == part["revision"])
                });
        }
        let mut targets = fitted
            .iter()
            .filter(|p| contains(&r["instanceIds"], &p["instanceId"]))
            .peekable();
        targets.peek().is_some()
            && targets.all(|part| {
                !strval(&part["revision"]).is_empty()
                    && revisions[strval(&part["definitionId"])] == part["revision"]
            })
    });
    if results.len() != selected.len() {
        return Err(Conflict(
            "Evidence changed or no longer covers fitted revisions.",
        ));
    }
    let row = json!({"id":cmd["operationId"],"request":cmd,"parts":parts,"results":results,"subsystemId":s["id"],"projectId":p["id"],"subsystemName":s["name"],"capturedAt":now(),"actorId":c.actor["id"],"actorName":c.actor["name"]});
    rows(d, "robotConfigurations").push(row.clone());
    Ok(item(row))
}
