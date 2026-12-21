use super::*;
pub(super) async fn meetings(State(s): State<Arc<Store>>) -> Result<Json<Value>> {
    let ws = s.read()?;
    let d = &ws.data;
    Ok(Json(
        json!({"meetings":d["meetings"],"attendance":d["attendanceRecords"],"workLogs":d["workLogs"]}),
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
fn protect_event(d: &Collections, previous: &Value, next: Option<&Value>) -> Result<()> {
    let event = &previous["id"];
    let has_matches = d["matchTurnarounds"].iter().any(|v| {
        &v["id"] == event
            && (!arr(&v["rounds"]).is_empty() || !arr(&v["schedule"]["matches"]).is_empty())
    });
    let competition_history = has_matches
        || [
            "pitAssistance",
            "pitInterviews",
            "allianceSelections",
            "matchBriefs",
            "scoutingForms",
            "observationReviews",
        ]
        .iter()
        .any(|table| d[*table].iter().any(|v| &v["eventId"] == event))
        || d["scoutingSheets"]
            .iter()
            .any(|s| &s["eventId"] == event && !arr(&s["entries"]).is_empty());
    if competition_history {
        let previous_project = crate::events::competition_projects(d, previous).next();
        let next_project =
            next.and_then(|event| crate::events::competition_projects(d, event).next());
        if next_project.is_none() || next_project != previous_project {
            return Err(Conflict(
                "Signed records must remain with their original robot competition.",
            ));
        }
    }
    if next.is_none_or(|m| !matches!(field(m, "type"), "competition" | "practice" | "demo"))
        && (d["packingManifests"]
            .iter()
            .any(|v| &v["id"] == event && !arr(&v["lines"]).is_empty())
            || crate::inventory::has_reservations(d, event))
    {
        return Err(Conflict(
            "Clear packing lines and release reserved spares first.",
        ));
    }
    if d["outreachEvidence"].iter().any(|r| {
        &r["id"] == event && next.is_none_or(|m| !contains(&m["projectIds"], &r["projectId"]))
    }) {
        return Err(Conflict(
            "Keep the project linked to its outreach evidence.",
        ));
    }
    Ok(())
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
            || ["attendanceRecords", "workLogs"]
                .iter()
                .any(|table| d[*table].iter().any(|v| v[k] == r["id"]))
        {
            return Err(Conflict("Calendar record is in use."));
        }
        if kind == Milestone {
            protect_event(d, r, None)?;
            // Discard only empty shells and unsigned scouting assignments.
            for table in ["matchTurnarounds", "packingManifests"] {
                rows(d, table).retain(|v| v["id"] != r["id"]);
            }
            for table in ["scoutingSheets", "scoutCoverage"] {
                rows(d, table).retain(|v| v["eventId"] != r["id"]);
            }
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
    if kind == Meeting
        && !create
        && input.get("date").is_none()
        && r["startAt"] != find(d, "meetings", &r["id"])?["startAt"]
    {
        r["date"] = Value::Null;
    }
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
        if !create {
            protect_event(d, find(d, "milestones", &r["id"])?, Some(r))?;
        }
        let prefix = format!("{}:scope:project:", id(r));
        let requirements = rows(d, "milestoneRequirements");
        requirements.retain(|v| !id(v).starts_with(&prefix));
        for (i, key) in arr(&r["projectIds"]).iter().enumerate() {
            requirements.push(json!({"id":format!("{}{}",prefix,key.as_str().ok_or(Internal)?),"milestoneId":r["id"],"targetRefs":[{"kind":"project","id":key}],"conditionType":"custom","conditionValue":"in_scope","required":true,"sortOrder":i+1,"notes":""}))
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_event_records_survive_deletion_and_scope_changes() {
        let store = Store::tutorial().unwrap();
        let actor = Identity::test("mentor", None);
        let key = "competition-42";
        store.mutate(|d|{
 rows(d,"milestones").push(json!({"id":key,"seasonId":"default-season","projectIds":["project-robot-2026"],"type":"competition","title":"Regional","status":"active","startAt":null,"endAt":null,"description":"","readinessStatus":"not-ready","isExternal":false}));
 Ok(Value::Null)
 }).unwrap();
        let edit = |method, body| store.mutate(|d| Milestone.change(d, &actor, key, method, body));
        for (table, row) in [
            (
                "matchTurnarounds",
                json!({"id":key,"rounds":[{"id":"round-1"}]}),
            ),
            ("pitInterviews", json!({"id":"visit","eventId":key})),
            (
                "scoutingSheets",
                json!({"id":"sheet","eventId":key,"entries":[{"id":"match"}]}),
            ),
            (
                "packingManifests",
                json!({"id":key,"revision":1,"lines":[{"item":"charger"}]}),
            ),
            (
                "eventSpares",
                json!({"eventId":key,"expiresOn":"2099-12-31","history":[{"command":{"kind":"reserve","quantity":2}}]}),
            ),
        ] {
            store
                .mutate(|d| {
                    rows(d, table).push(row);
                    Ok(Value::Null)
                })
                .unwrap();
            let before = store.read().unwrap();
            assert!(
                matches!(edit(Method::DELETE, json!({})), Err(Conflict(_))),
                "{table}"
            );
            assert!(
                matches!(
                    edit(Method::PATCH, json!({"type":"deadline"})),
                    Err(Conflict(_))
                ),
                "{table}"
            );
            assert!(Arc::ptr_eq(&before, &store.read().unwrap()));
            edit(Method::PATCH, json!({"title":"Updated event"})).unwrap();
            store
                .mutate(|d| {
                    rows(d, table).pop();
                    Ok(Value::Null)
                })
                .unwrap();
        }
        store
            .mutate(|d| {
                rows(d, "matchTurnarounds").push(json!({"id":key,"rounds":[]}));
                Ok(Value::Null)
            })
            .unwrap();
        edit(Method::DELETE, json!({})).unwrap();
        assert!(store.read().unwrap().data["matchTurnarounds"].is_empty());
    }
}
