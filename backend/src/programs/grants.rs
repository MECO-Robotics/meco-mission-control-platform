use super::*;
const TABLE: &str = "grantApplications";
fn packets(d: &Collections, p: &Value) -> Vec<Value> {
    let ids: HashSet<_> = d["projects"]
        .iter()
        .filter(|r| r["teamId"] == p["teamId"] && r["seasonId"] == p["seasonId"])
        .map(|r| &r["id"])
        .collect();
    d["awardPackets"].iter().filter(|r|ids.contains(&r["projectId"])).map(|r|{
        let entries = arr(&r["evidence"]);
        // Missing observations must never count as zero in a signed application.
        let count = |key: &str| entries.iter().map(|e| e[key].as_u64()).sum::<Option<u64>>();
        let hours = |key: &str| entries.iter().map(|e| e[key].as_f64()).sum::<Option<f64>>();
        json!({
            "id":r["id"], "title":r["title"], "from":r["from"], "through":r["through"],
            "activities":entries.len(), "visits":count("visits"), "volunteers":count("volunteers"),
            "estimatedReach":count("estimatedReach"), "durationHours":hours("durationHours"),
            "volunteerHours":hours("volunteerHours")
        })
    }).collect()
}
pub(super) fn view(d: &Collections, user: &Identity, key: &Value) -> Result<Value> {
    let s = Desk::open(d, user, key)?;
    let members: Vec<_> = d["members"]
        .iter()
        .filter(|m| active(m, &s.project["seasonId"]))
        .map(party)
        .collect();
    let grants: Vec<_> = d[TABLE].iter().filter(|g| g["projectId"] == *key).collect();
    Ok(item(
        json!({"actor":s.actor["id"],"canDecide":s.approver,"grants":grants,"members":members,"packets":packets(d,s.project)}),
    ))
}
pub(super) fn change(
    d: &mut Collections,
    user: &Identity,
    key: &Value,
    mut v: Value,
) -> Result<Value> {
    request(&mut v)?;
    let s = Desk::open(d, user, key)?;
    let c = &mut v["command"];
    let kind = text(c, "kind")?.to_owned();
    match kind.as_str() {
        "open" => {
            command(
                c,
                &["title", "funder", "requestedCents", "deadline", "leadId"],
            )?;
            for k in ["title", "funder", "leadId"] {
                required(c, k, 160)?;
            }
            date(c, "deadline")?;
            count(c, "requestedCents", 1, 10_000_000_000)?;
        }
        "screen" => {
            command(c, &["eligible", "criteria"])?;
            if !c["eligible"].is_boolean() {
                return Err(Bad("Missing eligibility decision."));
            }
            required(c, "criteria", 600)?;
        }
        "submit" => {
            command(c, &["packetId", "reference", "submitted"])?;
            required(c, "packetId", 160)?;
            required(c, "reference", 600)?;
            date(c, "submitted")?;
        }
        "decision" => {
            if !s.approver {
                return Err(Forbidden("Only mentors and admins can decide funding."));
            }
            command(c, &["outcome", "awardedCents", "reference", "reports"])?;
            choice(c, "outcome", &["awarded", "declined"])?;
            count(c, "awardedCents", 0, 10_000_000_000)?;
            required(c, "reference", 600)?;
            let reports = c["reports"]
                .as_array_mut()
                .filter(|r| r.len() <= 30)
                .ok_or(Bad("Invalid reports."))?;
            for report in reports {
                fields(report, &["id", "title", "leadId", "due"])?;
                local(report, "id")?;
                required(report, "title", 160)?;
                text(report, "leadId")?;
                date(report, "due")?;
            }
        }
        "report" => {
            command(c, &["reportId", "reference", "submitted"])?;
            local(c, "reportId")?;
            required(c, "reference", 600)?;
            date(c, "submitted")?;
        }
        _ => return Err(Bad("Unknown grant command.")),
    }
    let c = &v["command"];
    let row = find(d, TABLE, &v["id"]).ok();
    if row.is_some_and(|g| g["projectId"] != *key) {
        return Err(Conflict("Grant belongs to another project."));
    }
    let entries = row.map_or(&[][..], |g| arr(&g["entries"]));
    if replay(entries, &v, &s.actor["id"])? {
        return view(d, user, key);
    }
    let mut signed = json!({"command":c,"operationId":v["operationId"],"at":now(),"actor":s.actor["id"],"actorName":s.actor["name"]});
    let existing = |kind: &str| {
        entries
            .iter()
            .map(|e| &e["command"])
            .find(|c| c["kind"] == kind)
    };
    let lead = |id: &Value| find(d, "members", id).is_ok_and(|m| active(m, &s.project["seasonId"]));
    let allowed = |id: &Value| {
        if s.approver || s.actor["id"] == *id {
            Ok(())
        } else {
            Err(Forbidden("Assigned lead or a mentor must sign."))
        }
    };
    let today = &text(&signed, "at")?[..10];
    match kind.as_str() {
        "open" => {
            if row.is_some() || !lead(&c["leadId"]) {
                return Err(Conflict("Select an active lead for a new grant."));
            }
        }
        "screen" => {
            let opened = existing("open").ok_or(Conflict("Open the grant first."))?;
            if existing("screen").is_some() {
                return Err(Conflict("Eligibility already recorded."));
            }
            allowed(&opened["leadId"])?;
        }
        "submit" => {
            if existing("screen").is_none_or(|r| r["eligible"] != true)
                || existing("submit").is_some()
            {
                return Err(Conflict("Only eligible drafts can be submitted."));
            }
            allowed(&existing("open").ok_or(Conflict("Missing grant."))?["leadId"])?;
            if text(c, "submitted")? > today {
                return Err(Bad("Submission cannot be in the future."));
            }
            signed["packet"] = packets(d, s.project)
                .into_iter()
                .find(|p| p["id"] == c["packetId"])
                .ok_or(Conflict("Select a frozen outreach snapshot."))?;
        }
        "decision" => {
            if existing("submit").is_none() || existing("decision").is_some() {
                return Err(Conflict("Only a submitted grant can receive a decision."));
            }
            let reports = arr(&c["reports"]);
            let mut ids = HashSet::new();
            if (c["outcome"] == "declined") != (c["awardedCents"] == 0)
                || c["outcome"] == "declined" && !reports.is_empty()
                || reports
                    .iter()
                    .any(|r| !ids.insert(&r["id"]) || !lead(&r["leadId"]))
            {
                return Err(Bad("Invalid award amount or reporting obligations."));
            }
        }
        _ => {
            let report = existing("decision")
                .and_then(|decision| {
                    arr(&decision["reports"])
                        .iter()
                        .find(|r| r["id"] == c["reportId"])
                })
                .ok_or(Conflict("No outstanding report."))?;
            if entries
                .iter()
                .any(|e| e["command"]["reportId"] == c["reportId"])
            {
                return Err(Conflict("Report already submitted."));
            }
            let submitted = text(c, "submitted")?;
            if submitted > today
                || submitted
                    < text(
                        existing("submit").ok_or(Conflict("Missing submission."))?,
                        "submitted",
                    )?
            {
                return Err(Bad("Invalid reporting date."));
            }
            allowed(&report["leadId"])?;
        }
    }
    let mut entries = entries.to_vec();
    entries.push(signed);
    let table = rows(d, TABLE);
    table.retain(|g| g["id"] != v["id"]);
    table.push(json!({"id":v["id"],"projectId":key,"entries":entries}));
    view(d, user, key)
}
