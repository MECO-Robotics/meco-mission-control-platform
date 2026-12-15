use super::*;
pub(super) async fn meetings(State(s): State<Arc<Store>>) -> Result<Json<Value>> {
    let ws = s.read()?;
    let d = &ws.data;
    Ok(Json(
        json!({"meetings":*d["meetings"],"attendance":*d["attendanceRecords"],"workLogs":*d["workLogs"]}),
    ))
}
fn timestamp(v: &Value) -> Result<Option<chrono::DateTime<chrono::FixedOffset>>> {
    if v.is_null() {
        return Ok(None);
    }
    let raw = v.as_str().unwrap_or_default();
    let local = |format| {
        chrono::NaiveDateTime::parse_from_str(raw, format).map(|dt| dt.and_utc().fixed_offset())
    };
    chrono::DateTime::parse_from_rfc3339(raw)
        .or_else(|_| local("%Y-%m-%dT%H:%M:%S%.f"))
        .or_else(|_| local("%Y-%m-%dT%H:%M"))
        .map(Some)
        .map_err(|_| Bad("Invalid calendar timestamp."))
}
pub(super) fn edit(
    d: &mut Collections,
    kind: Resource,
    r: &mut Value,
    input: &mut Value,
    create: bool,
    delete: bool,
) -> Result<()> {
    if delete {
        let k = if kind == Meeting {
            "meetingId"
        } else {
            "milestoneId"
        };
        if d["tasks"].iter().any(|t| {
            arr(&t["scheduleRefs"])
                .iter()
                .any(|v| v["kind"] == kind.spec().2 && v["id"] == r["id"])
        }) || d["taskDependencies"]
            .iter()
            .any(|e| e["kind"] == kind.spec().2 && e["refId"] == r["id"])
            || [
                "attendanceRecords",
                "workLogs",
                "packingManifests",
                "pitAssistance",
                "matchTurnarounds",
                "scoutingSheets",
            ]
            .iter()
            .any(|table| {
                d[*table]
                    .iter()
                    .any(|v| v[k] == r["id"] || v["eventId"] == r["id"])
            })
        {
            return Err(Conflict("Calendar record is in use."));
        }
        if kind == Milestone {
            rows(d, "milestoneRequirements").retain(|v| v[k] != r["id"])
        }
        return detach(d, kind.spec().2, r);
    }
    if kind == Meeting {
        if create {
            merge(
                r,
                json!({"meetingType":"general","location":"","rsvpsYes":0,"rsvpsMaybe":0,"openSignIns":0}),
            )?
        }
    } else {
        if create {
            merge(
                r,
                json!({"status":"planned","isExternal":false,"photoUrl":"","readinessStatus":"not-ready"}),
            )?
        }
    }
    update(
        r,
        input,
        json!({"description":"","projectIds":[],"startAt":null,"endAt":null,"date":null}),
        create,
    )?;
    if field(r, "title").chars().count() < 2 {
        return Err(Bad("Calendar title too short."));
    }
    if !r["date"].is_null() {
        check_date(&r["date"])?
    }
    let start = timestamp(&r["startAt"])?;
    if let Some(end) = timestamp(&r["endAt"])?
        && start.is_none_or(|s| s > end)
    {
        return Err(Bad("Calendar end must follow a valid start."));
    }
    links(d, r, "projectIds", "projects")?;
    let scope = arr(&r["projectIds"])
        .first()
        .map(|key| find(d, "projects", key).map(|p| p["seasonId"].clone()))
        .transpose()?;
    let season = if kind == Meeting && input.get("seasonId").is_some() {
        input["seasonId"].clone()
    } else {
        scope
            .or_else(|| r.get("seasonId").cloned())
            .unwrap_or_else(|| season(d))
    };
    find(d, "seasons", &season).map_err(|_| Bad("Unknown calendar season."))?;
    for key in arr(&r["projectIds"]) {
        if find(d, "projects", key)?["seasonId"] != season {
            return Err(Bad("Projects span multiple seasons."));
        }
    }
    r["seasonId"] = season;
    if kind == Milestone {
        let prefix = format!("{}:scope:project:", id(r));
        let requirements = rows(d, "milestoneRequirements");
        requirements.retain(|v| !id(v).starts_with(&prefix));
        for (i, key) in arr(&r["projectIds"]).iter().enumerate() {
            requirements.push(json!({"id":format!("{}{}",prefix,key.as_str().ok_or(Internal)?),"milestoneId":r["id"],"targetRefs":[{"kind":"project","id":key}],"conditionType":"custom","conditionValue":"in_scope","required":true,"sortOrder":i+1,"notes":""}))
        }
    }
    Ok(())
}
