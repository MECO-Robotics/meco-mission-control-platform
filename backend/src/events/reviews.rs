use super::*;
use scouting::{match_key, measures};

fn sources(d: &Collections, id: &str) -> Vec<Value> {
    let mut out = vec![];
    for s in d["scoutingSheets"].iter().filter(|r| r["eventId"] == id) {
        for row in arr(&s["entries"]) {
            let r = &row["data"];
            out.push(json!({"id":digest(&json!([s["id"],r["id"]])),"match":r["match"],"team":r["team"],"status":r["status"],"cycles":r["cycles"],"note":r["note"],"scoutId":s["scoutId"],"scoutName":s["scoutName"],"measures":measures(&s["form"]["metrics"],&r["metrics"])}));
        }
    }
    out
}
fn groups(d: &Collections, id: &str) -> Result<Vec<Value>> {
    let mut result = vec![];
    let mut indexes = HashMap::new();
    for mut r in sources(d, id) {
        let key = digest(&json!([id, match_key(&r["match"]), r["team"]]));
        let index = *indexes.entry(key.clone()).or_insert_with(|| {
            result.push(json!({"id":key,"match":r["match"],"team":r["team"],"sources":[]}));
            result.len() - 1
        });
        r.as_object_mut()
            .unwrap()
            .retain(|k, _| k != "team" && k != "match");
        push(&mut result[index]["sources"], r)?;
    }
    for group in &mut result {
        let history = find(d, "observationReviews", &group["id"])
            .map(|r| r["history"].clone())
            .unwrap_or(json!([]));
        let mut ids = vec![];
        let mut metrics = vec![];
        let mut values = HashMap::new();
        let mut differs = false;
        for r in arr(&group["sources"]) {
            ids.push(strval(&r["id"]));
            for k in ["status", "cycles"] {
                if !r[k].is_null() && values.insert(k, &r[k]).is_some_and(|old| old != &r[k]) {
                    differs = true;
                }
            }
            for m in arr(&r["measures"]) {
                match values.insert(strval(&m["id"]), &m["value"]) {
                    Some(prev) => differs |= prev != &m["value"],
                    None => {
                        let mut def = m.clone();
                        def.as_object_mut().unwrap().remove("value");
                        metrics.push(def);
                    }
                }
            }
        }
        ids.sort();
        let hash = digest(&json!(ids));
        let changed =
            !arr(&history).is_empty() && last(&history)["command"]["sourceDigest"] != hash;
        merge(
            group,
            json!({"history":history,"measures":metrics,"sourceDigest":hash,"changed":changed,"disagreement":differs}),
        )?;
    }
    Ok(result)
}

pub(super) fn sheet(d: &Collections, c: &Crew, id: &str) -> Result<Value> {
    let mut records = vec![];
    let mut decisions = vec![];
    for s in d["scoutingSheets"].iter().filter(|r| r["eventId"] == id) {
        for mut row in arr(&s["entries"]).iter().cloned() {
            row["measures"] = json!(measures(&s["form"]["metrics"], &row["data"]["metrics"]));
            row["scoutId"] = s["scoutId"].clone();
            row["scoutName"] = s["scoutName"].clone();
            records.push(row);
        }
    }
    for g in groups(d, id)? {
        let history = arr(&g["history"]);
        if let Some(i) = history
            .iter()
            .rposition(|e| e["command"]["kind"] == "accept")
            && i >= 1
            && history[i - 1]["command"]["kind"] == "review"
        {
            let v = &history[i - 1]["command"]["finding"];
            let signed = &history[i];
            decisions.push(json!({"match":g["match"],"team":g["team"],"finding":v,"measures":measures(&g["measures"],&v["metrics"]),"lead":signed["actorName"],"rationale":signed["command"]["note"],"needsReview":g["changed"]==true||i+1!=history.len()}));
        }
    }
    let schedule = scouting::schedule(d, id);
    Ok(
        json!({"actor":c.actor,"canManage":c.manager,"schedule":schedule,"records":records,"decisions":decisions}),
    )
}

pub(super) fn replayed(d: &Collections, k: &str, c: &Crew, id: &str, cmd: &Value) -> Result<bool> {
    for r in d[k].iter() {
        if duplicate(&r["history"], c, cmd)? {
            if r["eventId"] != id {
                return Err(Conflict("Operation used at another event."));
            }
            return Ok(true);
        }
    }
    Ok(false)
}
pub(super) fn run(
    d: &mut Collections,
    a: &Identity,
    id: &str,
    key: &str,
    v: Option<Value>,
) -> Result<Value> {
    let c = scouting::context(d, a, id)?;
    if let Some(cmd) = v {
        c.authorize(false)?;
        if key == "reviews" {
            review(d, &c, id, &cmd)?
        } else {
            visit(d, &c, id, &cmd)?
        }
    }
    if key == "reviews" {
        return Ok(
            json!({"actor":c.actor,"canManage":c.manager,"crew":c.members,"groups":groups(d,id)?}),
        );
    }
    let visits: Vec<_> = d["pitInterviews"]
        .iter()
        .filter(|r| r["eventId"] == id)
        .map(visit_state)
        .collect();
    Ok(
        json!({"actor":c.actor,"canManage":c.manager,"crew":c.members,"visits":visits,"sources":visit_sources(d,id)}),
    )
}
fn review(d: &mut Collections, c: &Crew, id: &str, cmd: &Value) -> Result<()> {
    if replayed(d, "observationReviews", c, id, cmd)? {
        return Ok(());
    }
    let g = groups(d, id)?
        .into_iter()
        .find(|r| r["id"] == cmd["groupId"])
        .ok_or(Missing)?;
    let prior = &last(&g["history"])["command"];
    if prior["operationId"] != cmd["previousId"] || g["sourceDigest"] != cmd["sourceDigest"] {
        return Err(Conflict("Scouting evidence changed."));
    }
    let mut entry = c.sign(cmd);
    match strval(&cmd["kind"]) {
        "review" => {
            if prior["kind"] != "assign" || prior["assigneeId"] != c.actor["id"] {
                return Err(Forbidden("Only the assigned scout can review."));
            }
            if g["changed"] == true {
                return Err(Conflict("Renew the assignment for new evidence."));
            }
            let finding = &cmd["finding"];
            let url = url::Url::parse(text(finding, "videoUrl")?)
                .map_err(|_| Bad("Invalid video URL."))?;
            if !matches!(url.scheme(), "http" | "https") {
                return Err(Bad("Use an HTTP or HTTPS video URL."));
            }
            scouting::validate(finding, &g["measures"])?;
        }
        "assign" => {
            c.authorize(true)?;
            entry["assignedName"] = c.member(&cmd["assigneeId"])?["name"].clone();
        }
        "accept" => {
            c.authorize(true)?;
            if prior["kind"] != "review" || g["changed"] == true {
                return Err(Conflict("A current review is required."));
            }
        }
        _ => return Err(Bad("Invalid review action.")),
    }
    entry["sourceIds"] = json!(
        arr(&g["sources"])
            .iter()
            .map(|r| &r["id"])
            .collect::<Vec<_>>()
    );
    let mut record = json!({"id":g["id"],"eventId":id,"history":g["history"]});
    push(&mut record["history"], entry)?;
    upsert(d, "observationReviews", &record);
    Ok(())
}
fn visit_sources(d: &Collections, id: &str) -> Vec<Value> {
    let mut items = sources(d, id);
    for r in &mut items {
        r.as_object_mut().unwrap().remove("scoutId");
    }
    items
}
fn visit_state(r: &Value) -> Value {
    let mut out = r.clone();
    let mut phase = "scheduled";
    let mut follow = false;
    for h in arr(&r["history"]) {
        let cmd = &h["command"];
        if !cmd["assigneeId"].is_null() {
            out["assignedId"] = cmd["assigneeId"].clone();
            out["assignedName"] = h["assignedName"].clone();
        }
        match strval(&cmd["kind"]) {
            "report" => phase = "reported",
            "followup" => {
                phase = "followup";
                follow = true
            }
            "finish" | "resolve" => phase = "closed",
            "unavailable" => phase = "unavailable",
            "reassign" if phase == "unavailable" => {
                phase = if follow { "followup" } else { "scheduled" }
            }
            _ => {}
        }
    }
    out["phase"] = json!(phase);
    out
}
fn visit(d: &mut Collections, c: &Crew, id: &str, cmd: &Value) -> Result<()> {
    if replayed(d, "pitInterviews", c, id, cmd)? {
        return Ok(());
    }
    let kind = strval(&cmd["kind"]);
    let reporting = matches!(kind, "report" | "unavailable");
    c.authorize(!reporting)?;
    let mut entry = c.sign(cmd);
    if !cmd["assigneeId"].is_null() {
        entry["assignedName"] = c.member(&cmd["assigneeId"])?["name"].clone();
    }
    let mut row = if kind == "schedule" {
        if d["pitInterviews"].iter().any(|r| {
            r["eventId"] == id && r["team"] == cmd["team"] && visit_state(r)["phase"] != "closed"
        }) {
            return Err(Conflict("Open visit exists."));
        }
        json!({"id":cmd["operationId"],"eventId":id,"team":cmd["team"],"history":[]})
    } else {
        let r = find(d, "pitInterviews", &cmd["visitId"])?;
        if r["eventId"] != id {
            return Err(Missing);
        }
        let view = visit_state(r);
        let phase = strval(&view["phase"]);
        if last(&r["history"])["command"]["operationId"] != cmd["previousId"] || phase == "closed" {
            return Err(Conflict("Visit closed or changed."));
        }
        if reporting
            && (view["assignedId"] != c.actor["id"] || !matches!(phase, "scheduled" | "followup"))
        {
            return Err(Forbidden("Assigned scout required."));
        }
        if kind == "reassign" && phase == "reported" {
            return Err(Conflict("Compare the reported claim first."));
        }
        if matches!(kind, "followup" | "resolve") {
            if phase != "reported" {
                return Err(Conflict("Record an answer first."));
            }
            let source = visit_sources(d, id)
                .into_iter()
                .find(|s| s["team"] == r["team"] && s["id"] == cmd["sourceId"])
                .ok_or(Conflict("Choose a matching observation."))?;
            if source["status"] == "missed" && cmd["comparison"] != "inconclusive" {
                return Err(Conflict("Missed observation is inconclusive."));
            }
            entry["source"] = source;
        }
        r.clone()
    };
    push(&mut row["history"], entry)?;
    upsert(d, "pitInterviews", &row);
    Ok(())
}
