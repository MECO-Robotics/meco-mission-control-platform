use super::*;
fn current(d: &Collections, key: &str) -> Result<Value> {
    let event = find(d, "milestones", &json!(key))?;
    if !matches!(field(event, "type"), "competition" | "practice" | "demo") {
        return Err(Bad("Packing requires a practice, competition or demo."));
    }
    Ok(d["packingManifests"]
        .iter()
        .find(|v| id(v) == key)
        .cloned()
        .unwrap_or_else(|| json!({"id":key,"revision":0,"lines":[]})))
}
pub(super) async fn read(
    State(s): State<Arc<Store>>,
    Path(key): Path<String>,
) -> Result<Json<Value>> {
    Ok(Json(item(current(&s.read()?.data, &key)?)))
}
pub(super) async fn put(
    State(s): State<Arc<Store>>,
    Path(key): Path<String>,
    Json(mut body): Json<Value>,
) -> Result<Json<Value>> {
    fields(&mut body, &["revision", "lines"])?;
    let expected = body["revision"].as_u64().ok_or(Bad("Invalid revision."))?;
    let lines = body["lines"]
        .as_array_mut()
        .filter(|v| v.len() <= 500)
        .ok_or(Bad("Invalid lines."))?;
    let mut ids = HashSet::new();
    for line in lines {
        fields(
            line,
            &[
                "id",
                "item",
                "container",
                "planned",
                "packed",
                "returned",
                "consumed",
            ],
        )?;
        if text(line, "id")?.len() > 100
            || text(line, "item")?.chars().count() > 160
            || text(line, "container")?.chars().count() > 120
            || !ids.insert(id(line).to_owned())
        {
            return Err(Bad("Invalid or duplicate packing line."));
        }
        let count = |k: &str| {
            line[k]
                .as_u64()
                .filter(|n| *n <= 100000)
                .ok_or(Bad("Invalid count."))
        };
        let planned = count("planned")?;
        let packed = count("packed")?;
        if planned == 0 || packed > planned || count("returned")? + count("consumed")? > packed {
            return Err(Bad("Unbalanced packing counts."));
        }
    }
    blocking(move || {
        s.mutate(|d| {
            let old = current(d, &key)?;
            let revision = old["revision"].as_u64().ok_or(Internal)?;
            if expected != revision {
                if expected.checked_add(1) == Some(revision) && old["lines"] == body["lines"] {
                    return Ok(item(old));
                }
                return Err(Conflict("Reload the latest packing list."));
            }
            for prev in arr(&old["lines"]).iter().filter(|v| v["packed"] != 0) {
                if !arr(&body["lines"]).iter().any(|v| {
                    id(v) == id(prev)
                        && v["item"] == prev["item"]
                        && v["container"] == prev["container"]
                }) {
                    return Err(Conflict("Unpack items before moving or renaming them."));
                }
            }
            body["revision"] = json!(revision.checked_add(1).ok_or(Internal)?);
            body["id"] = json!(key);
            let manifests = rows(d, "packingManifests");
            manifests.retain(|v| id(v) != key);
            manifests.push(body.clone());
            Ok(item(body))
        })
    })
    .await
    .map(Json)
}
