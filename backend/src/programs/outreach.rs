use super::*;
use std::collections::HashMap;

fn project(d: &Collections, key: &Value) -> Result<()> {
    if find(d, "projects", key)?["projectType"] != "outreach" {
        return Err(Missing);
    }
    Ok(())
}
fn evidence<'a>(d: &'a Collections, key: &Value) -> Vec<&'a Value> {
    let ids: HashSet<_> = d["milestones"]
        .iter()
        .filter(|r| contains(&r["projectIds"], key))
        .map(|r| &r["id"])
        .collect();
    d["outreachEvidence"]
        .iter()
        .filter(|r| r["projectId"] == *key && ids.contains(&r["id"]))
        .collect()
}
fn register(d: &Collections, key: &Value) -> Result<Value> {
    project(d, key)?;
    let revisions: HashMap<_, _> = d["outreachEvidence"]
        .iter()
        .map(|r| (&r["id"], &r["revision"]))
        .collect();
    let events:Vec<_>=d["milestones"].iter().filter(|r|contains(&r["projectIds"],key)).map(|r|json!({"id":r["id"],"title":r["title"],"revision":revisions.get(&r["id"]).copied().unwrap_or(&json!(0))})).collect();
    let sources: Vec<_> = d["artifacts"]
        .iter()
        .filter(|r| r["projectId"] == *key)
        .map(|r| json!({"id":r["id"],"title":r["title"]}))
        .collect();
    let packets: Vec<_> = d["awardPackets"]
        .iter()
        .filter(|r| r["projectId"] == *key)
        .collect();
    Ok(item(
        json!({"events":events,"sources":sources,"packets":packets,"evidence":evidence(d,key)}),
    ))
}
pub(super) async fn view(
    State(store): State<Arc<Store>>,
    Path(key): Path<String>,
) -> Result<Json<Value>> {
    register(&store.read()?.data, &json!(key)).map(Json)
}
pub(super) async fn record(
    State(store): State<Arc<Store>>,
    Path((key, id)): Path<(String, String)>,
    Json(v): Json<Value>,
) -> Result<Json<Value>> {
    blocking(move || {
        store.mutate(move |d| {
            let key = json!(key);
            revise(d, &key, &json!(id), v)?;
            register(d, &key)
        })
    })
    .await
    .map(Json)
}
pub(super) async fn freeze(
    State(store): State<Arc<Store>>,
    Path(key): Path<String>,
    Json(v): Json<Value>,
) -> Result<Json<Value>> {
    blocking(move || {
        store.mutate(move |d| {
            let key = json!(key);
            packet(d, &key, v)?;
            register(d, &key)
        })
    })
    .await
    .map(Json)
}
pub(super) fn revise(d: &mut Collections, key: &Value, id: &Value, mut v: Value) -> Result<()> {
    fields(
        &mut v,
        &[
            "revision",
            "date",
            "visits",
            "volunteers",
            "sourceId",
            "durationHours",
            "volunteerHours",
            "estimatedReach",
        ],
    )?;
    let revision = count(&v, "revision", 0, 9_007_199_254_740_990)?;
    date(&v, "date")?;
    count(&v, "visits", 0, 1_000_000)?;
    count(&v, "volunteers", 0, 1_000_000)?;
    for key in ["durationHours", "volunteerHours"] {
        if v.get(key).is_some()
            && !v[key]
                .as_f64()
                .is_some_and(|n| (0.0..=1_000_000.0).contains(&n))
        {
            return Err(Bad("Enter valid activity and volunteer hours."));
        }
    }
    if v.get("estimatedReach").is_some() {
        count(&v, "estimatedReach", 0, 1_000_000)?;
    }
    text(&v, "sourceId")?;
    project(d, key)?;
    let invalid = || Bad("Choose an activity and source in this outreach project.");
    let event = find(d, "milestones", id).map_err(|_| invalid())?;
    let source = find(d, "artifacts", &v["sourceId"]).map_err(|_| invalid())?;
    if !contains(&event["projectIds"], key) || source["projectId"] != *key {
        return Err(invalid());
    }
    let prior = find(d, "outreachEvidence", id).ok();
    if prior
        .is_some_and(|r| r["projectId"] != *key && contains(&event["projectIds"], &r["projectId"]))
    {
        return Err(Conflict(
            "Activity is already recorded by another outreach project.",
        ));
    }
    merge(
        &mut v,
        json!({"id":id,"projectId":key,"revision":revision+1,"activity":event["title"],"source":source["title"],"sourceUri":source["uri"]}),
    )?;
    if prior == Some(&v) {
        return Ok(());
    }
    if prior
        .and_then(|r| r["revision"].as_u64())
        .unwrap_or_default()
        != revision
    {
        return Err(Conflict("Activity evidence changed."));
    }
    let data = rows(d, "outreachEvidence");
    data.retain(|r| r["id"] != *id);
    data.push(v);
    Ok(())
}
pub(super) fn packet(d: &mut Collections, key: &Value, mut v: Value) -> Result<()> {
    fields(&mut v, &["revisions", "id", "from", "through", "title"])?;
    local(&v, "id")?;
    required(&v, "title", 160)?;
    let from = date(&v, "from")?;
    let through = date(&v, "through")?;
    if from > through {
        return Err(Bad("Invalid reporting period."));
    }
    let versions = v["revisions"]
        .as_object()
        .ok_or(Bad("Expected revisions."))?;
    if versions
        .values()
        .any(|v| v.as_u64().unwrap_or_default() == 0)
    {
        return Err(Bad("Invalid revision."));
    }
    project(d, key)?;
    let matches = |data: &[Value]| {
        versions.len() == data.len()
            && data
                .iter()
                .all(|r| r["id"].as_str().and_then(|id| versions.get(id)) == Some(&r["revision"]))
    };
    if let Ok(old) = find(d, "awardPackets", &v["id"]) {
        if old["projectId"] == *key
            && ["from", "through", "title"].iter().all(|k| old[k] == v[k])
            && matches(arr(&old["evidence"]))
        {
            return Ok(());
        }
        return Err(Conflict("Snapshot ID already used."));
    }
    let mut data: Vec<_> = evidence(d, key)
        .into_iter()
        .filter(|r| {
            r["date"]
                .as_str()
                .is_some_and(|s| (from..=through).contains(&s))
        })
        .cloned()
        .collect();
    if data.is_empty() {
        return Err(Bad("No outreach evidence in this period."));
    }
    if !matches(&data) {
        return Err(Conflict("Evidence changed."));
    }
    data.sort_by(|a, b| {
        (a["date"].as_str(), a["id"].as_str()).cmp(&(b["date"].as_str(), b["id"].as_str()))
    });
    v.as_object_mut()
        .ok_or(ApiError::Internal)?
        .remove("revisions");
    merge(
        &mut v,
        json!({"createdAt":now(),"projectId":key,"evidence":data}),
    )?;
    rows(d, "awardPackets").push(v);
    Ok(())
}
