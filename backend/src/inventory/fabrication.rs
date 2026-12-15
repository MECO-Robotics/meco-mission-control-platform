use super::*;
use ring::digest::{SHA256, digest};
use serde::Serialize;

const TABLE: &str = "fabricationReleases";
pub(super) fn routes() -> Routes {
    Router::new().route(
        "/api/tasks/{id}/fabrication-releases",
        read(sheet).merge(post(change)),
    )
}

// Serialize the signed packet in the order used by the workspace signing contract.
#[derive(Serialize)]
struct File<'a> {
    id: &'a Value,
    title: &'a Value,
    uri: &'a Value,
    #[serde(rename = "updatedAt")]
    updated_at: &'a Value,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Packet<'a> {
    task_title: &'a Value,
    part_number: &'a str,
    revision: &'a str,
    quantity: &'a Value,
    material: &'a str,
    process: &'a str,
    files: Vec<File<'a>>,
    tolerances: &'a Value,
    requirements: &'a Value,
}
fn drawing(d: &Collections, task: &Value) -> Result<Value> {
    let details = &task["manufacturingDetails"];
    if details["fulfillmentSource"] != "outsourced" {
        return Ok(
            json!({"issue":"Choose a saved outsourced manufacturing task.","basis":"","packet":null}),
        );
    }
    let part = &details["part"];
    let def = if part["kind"] == "provisional" {
        part
    } else {
        find(d, "partDefinitions", &part["partDefinitionId"]).unwrap_or(&Value::Null)
    };
    let mut ids = HashSet::new();
    let files: Vec<_> = list(&details["fileArtifactIds"])
        .iter()
        .filter(|id| ids.insert(text(id)))
        .filter_map(|id| {
            let f = find(d, "artifacts", id).filter(|v| v["projectId"] == task["projectId"])?;
            Some(File {
                id,
                title: &f["title"],
                uri: &f["uri"],
                updated_at: &f["updatedAt"],
            })
        })
        .collect();
    let name = |table: &str, key: &Value| find(d, table, key).map_or("", |v| text(&v["name"]));
    let mat = &details["material"];
    let packet = Packet {
        task_title: &task["title"],
        part_number: text(&def["partNumber"]),
        revision: text(&def["revision"]),
        quantity: &details["quantity"],
        material: if mat["kind"] == "specified-material" {
            text(&mat["name"])
        } else {
            name("materials", &mat["materialId"])
        },
        process: name("manufacturingProcesses", &details["processId"]),
        files,
        tolerances: &details["tolerances"],
        requirements: &details["qaRequirements"],
    };
    let issue = if !packet
        .quantity
        .as_u64()
        .is_some_and(|n| (1..=1_000_000).contains(&n))
    {
        Some("Set a whole job quantity from 1 to 1,000,000.")
    } else if packet.part_number.trim().is_empty() || packet.revision.trim().is_empty() {
        Some("Save a part number and drawing revision first.")
    } else if packet.files.is_empty()
        || packet.files.len() != ids.len()
        || packet.files.iter().any(|f| {
            let uri = text(f.uri).to_lowercase();
            !uri.starts_with("https://") && !uri.starts_with("http://")
        })
    {
        Some("Link every drawing to a shareable project document.")
    } else {
        None
    };
    let hash = digest(&SHA256, &serde_json::to_vec(&packet)?);
    let basis: String = hash.as_ref().iter().map(|n| format!("{n:02x}")).collect();
    Ok(json!({"basis":basis,"packet":packet,"issue":issue}))
}
#[derive(Serialize)]
pub(super) struct Lot<'a> {
    pub id: &'a str,
    allocated: i64,
    accepted: i64,
    rejected: i64,
    acknowledged: bool,
}
impl Lot<'_> {
    pub fn remaining(&self) -> i64 {
        self.allocated - self.accepted - self.rejected
    }
}
fn count(v: &Value) -> i64 {
    v.as_i64().unwrap_or_default()
}
pub(super) fn lots<'a>(history: &[&'a Value]) -> Vec<Lot<'a>> {
    let mut lots: Vec<Lot> = vec![];
    for r in history {
        let c = &r["command"];
        if c["kind"] == "issue" {
            if let Some(p) = lots.last_mut() {
                p.allocated = p.accepted + p.rejected + count(&c["keepUnderPriorRevision"])
            }
            lots.push(Lot {
                id: text(&r["id"]),
                allocated: count(&r["allocated"]),
                accepted: 0,
                rejected: 0,
                acknowledged: false,
            });
        } else if let Some(p) = lots.iter_mut().find(|p| c["releaseId"] == p.id) {
            if c["kind"] == "acknowledge" {
                p.acknowledged = true
            } else {
                p.accepted += count(&c["accepted"]);
                p.rejected += count(&c["rejected"])
            }
        }
    }
    lots
}
fn sheet(d: &Collections, user: &Identity, key: &str) -> Result<Value> {
    let task = record(d, "tasks", key)?;
    let project = find(d, "projects", &task["projectId"]);
    let staff =
        linked(d, user, SHOP).filter(|m| project.is_some_and(|p| active(m, &p["seasonId"])));
    let issue = staff.is_some() && linked(d, user, LEADS).is_some();
    let sign = issue
        || staff.is_some_and(|m| {
            task["ownerId"] == m["id"]
                || task["mentorId"] == m["id"]
                || list(&task["assigneeIds"]).contains(&m["id"])
        });
    let mut data = drawing(d, task)?;
    let history: Vec<_> = records(d, TABLE)
        .iter()
        .filter(|v| v["taskId"] == key)
        .collect();
    let lots = lots(&history);
    let max = count(&data["packet"]["quantity"])
        - lots.iter().map(|l| l.accepted).sum::<i64>()
        - lots.iter().rev().skip(1).map(Lot::remaining).sum::<i64>();
    let mut receipts = Vec::new();
    let mut needs = false;
    for p in records(d, "purchaseItems")
        .iter()
        .filter(|p| p["taskId"] == key && p["kind"] == "manufacturing-service")
    {
        needs |= p["orderStatus"] != "cancelled" || !list(&p["receipts"]).is_empty();
        for r in list(&p["receipts"]) {
            let inspected: i64 = history
                .iter()
                .map(|h| &h["command"])
                .filter(|c| {
                    c["kind"] == "inspect"
                        && c["receipt"]["receiptId"] == r["id"]
                        && c["receipt"]["purchaseId"] == p["id"]
                })
                .map(|c| count(&c["accepted"]) + count(&c["rejected"]))
                .sum();
            receipts.push(json!({"purchaseId":p["id"],"receiptId":r["id"],"label":p["title"],"receivedAt":r["receivedAt"],"available":number(&r["quantity"])?-inspected as f64}));
        }
    }
    apply(
        &mut data,
        json!({"history":history,"lots":lots,"maximumNew":max,"needsReceipt":needs,"receipts":receipts,"canIssue":issue,"canRecord":sign}),
    )?;
    Ok(data)
}
fn check_command(v: &mut Value) -> Result<()> {
    let (extra, notes, counts): (&[&str], &[&str], &[&str]) = match text(&v["kind"]) {
        "issue" => (
            &[
                "recipient",
                "instructions",
                "basis",
                "fileHashes",
                "keepUnderPriorRevision",
            ],
            &["recipient", "instructions"],
            &["keepUnderPriorRevision"],
        ),
        "acknowledge" => (
            &["releaseId", "contact", "communication"],
            &["contact", "communication"],
            &[],
        ),
        "inspect" => (
            &["releaseId", "accepted", "rejected", "evidence", "receipt"],
            &["evidence"],
            &["accepted", "rejected"],
        ),
        _ => return Err(Bad("Invalid release operation.")),
    };
    let keys = [&["kind", "previousId", "operationId"][..], extra].concat();
    fields(v, &keys)?;
    if keys.iter().any(|k| v.get(*k).is_none()) {
        return Err(Bad("Missing release command fields."));
    }
    for k in ["operationId", "previousId", "releaseId"] {
        if k == "previousId" && v[k].is_null() || k == "releaseId" && v["kind"] == "issue" {
            continue;
        }
        check(text(&v[k]), 1, 160)?
    }
    for &k in notes {
        check(text(&v[k]), 1, 500)?
    }
    if counts
        .iter()
        .any(|k| !v[*k].as_u64().is_some_and(|n| n <= 1_000_000))
    {
        return Err(Bad("Invalid release quantity."));
    }
    if v["kind"] == "issue" {
        let hash = |s: &str| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        };
        if !hash(text(&v["basis"]))
            || v["fileHashes"]
                .as_object()
                .is_none_or(|m| m.values().any(|v| !hash(text(v))))
        {
            return Err(Bad("Invalid file hashes."));
        }
    }
    if v["kind"] == "inspect" {
        if count(&v["accepted"]) + count(&v["rejected"]) == 0 {
            return Err(Bad("Inspect at least one piece."));
        }
        if !v["receipt"].is_null() {
            fields(&mut v["receipt"], &["purchaseId", "receiptId"])?;
            for k in ["purchaseId", "receiptId"] {
                check(text(&v["receipt"][k]), 1, 160)?
            }
        }
    }
    Ok(())
}
fn change(d: &mut Collections, user: &Identity, key: &str, mut v: Value) -> Result<Value> {
    check_command(&mut v)?;
    let staff = actor(d, user, SHOP)?;
    let s = sheet(d, user, key)?;
    let issue = v["kind"] == "issue";
    if s[if issue { "canIssue" } else { "canRecord" }] != true {
        return Err(Forbidden(
            "Assigned crew or fabrication lead access required.",
        ));
    }
    if let Some(prior) = find(d, TABLE, &v["operationId"]) {
        if prior["taskId"] == key && prior["actorId"] == staff["id"] && prior["command"] == v {
            return Ok(json!({"item":prior}));
        }
        return Err(Conflict("Release operation ID already used."));
    }
    if list(&s["history"])
        .last()
        .map_or(&Value::Null, |r| &r["id"])
        != &v["previousId"]
    {
        return Err(Conflict("Release history changed."));
    }
    let mut row = json!({"id":v["operationId"],"taskId":key,"command":v,"actorId":staff["id"],"actorName":staff["name"],"at":now(),"packet":null,"allocated":null});
    let remaining =
        |l: &Value| count(&l["allocated"]) - count(&l["accepted"]) - count(&l["rejected"]);
    if issue {
        if !s["issue"].is_null() || v["basis"] != s["basis"] {
            return Err(Conflict("Refresh the drawing basis."));
        }
        let files = list(&s["packet"]["files"]);
        if v["fileHashes"].as_object().unwrap().len() != files.len()
            || files
                .iter()
                .any(|f| v["fileHashes"].get(text(&f["id"])).is_none())
        {
            return Err(Conflict("Supply one hash per drawing."));
        }
        let keep = count(&v["keepUnderPriorRevision"]);
        let prior = list(&s["lots"]).last();
        if keep > 0 && prior.is_none_or(|l| remaining(l) < keep || l["acknowledged"] != true) {
            return Err(Conflict("Prior allocation must be acknowledged."));
        }
        let n = count(&s["maximumNew"]) - keep;
        if n <= 0 {
            return Err(Conflict("Requested quantity is already covered."));
        }
        row["allocated"] = json!(n);
        row["packet"] = s["packet"].clone();
    } else {
        let lot = list(&s["lots"])
            .iter()
            .find(|l| l["id"] == v["releaseId"] && remaining(l) > 0)
            .ok_or(Conflict("No outstanding pieces."))?;
        if v["kind"] == "acknowledge" {
            if lot["acknowledged"] == true {
                return Err(Conflict("Already acknowledged."));
            }
        } else {
            let qty = count(&v["accepted"]) + count(&v["rejected"]);
            if lot["acknowledged"] != true || qty > remaining(lot) {
                return Err(Conflict("Inspect acknowledged outstanding pieces only."));
            }
            if (s["needsReceipt"] == true || !v["receipt"].is_null())
                && !list(&s["receipts"]).iter().any(|r| {
                    r["receiptId"] == v["receipt"]["receiptId"]
                        && r["purchaseId"] == v["receipt"]["purchaseId"]
                        && r["available"].as_f64().is_some_and(|n| n >= qty as f64)
                })
            {
                return Err(Conflict(
                    "Select a receipt with sufficient outstanding pieces.",
                ));
            }
        }
    }
    rows(d, TABLE).push(row.clone());
    Ok(json!({"item":row}))
}
