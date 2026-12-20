use super::*;
const DEFINITIONS: &str = "partDefinitions";
const INSTANCES: &str = "partInstances";
pub(super) fn routes() -> Routes {
    Router::new()
        .route("/api/part-definitions", create(definition))
        .route(
            "/api/part-definitions/{id}",
            patch(definition).merge(delete(drop_definition)),
        )
        .route("/api/part-instances", create(instance))
        .route(
            "/api/part-instances/{id}",
            patch(instance).merge(delete(drop_instance)),
        )
}
pub(crate) fn provenance(row: &mut Value, patch: &Value, creating: bool) {
    let source = row["cadImportSource"]
        .as_str()
        .unwrap_or(match text(&row["cadSource"]) {
            "step" => "STEP_UPLOAD",
            "onshape" => "ONSHAPE_API",
            _ => "MANUAL",
        });
    let (cad, label) = match source {
        "STEP_UPLOAD" => ("step", "STEP"),
        "ONSHAPE_API" | "ONSHAPE_BOM_CSV" => ("onshape", "Onshape"),
        _ => ("manual", "Manual"),
    };
    let edited = patch["cadEditedAfterImport"]
        .as_bool()
        .unwrap_or(!creating && (cad != "manual" || row["cadEditedAfterImport"] == true));
    row["cadImportSource"] = json!(source);
    row["cadSource"] = json!(cad);
    row["cadSourceLabel"] = json!(label);
    row["cadEditedAfterImport"] = json!(edited);
    if row.get("cadUpdatedAt").is_none() {
        row["cadUpdatedAt"] = Value::Null
    }
}
pub(super) fn stock_part(def: &Value, sub: &Value, location: &str) -> Value {
    let mut part = json!({"id":uid(),"partDefinitionId":def,"intendedSubsystemId":sub,"intendedMechanismId":null,
        "photoUrl":"","location":{"kind":"stock","location":location}});
    provenance(&mut part, &Value::Null, true);
    part
}
fn next_number(d: &Collections, item: &Value) -> String {
    let requested = text(&item["partNumber"]);
    let prefix = if requested.is_empty() {
        if item["isHardware"] == true { "H" } else { "P" }
    } else {
        let p = requested.strip_suffix('-').unwrap_or(requested);
        if !(2..=10).contains(&p.len()) || !p.bytes().all(|b| b.is_ascii_alphabetic()) {
            return requested.to_owned();
        }
        p
    }
    .to_ascii_uppercase()
        + "-";
    let n = records(d, DEFINITIONS)
        .iter()
        .filter_map(|v| {
            text(&v["partNumber"])
                .trim()
                .to_ascii_uppercase()
                .strip_prefix(&prefix)?
                .parse::<u64>()
                .ok()
        })
        .max()
        .unwrap_or(0);
    format!("{prefix}{:03}", n.saturating_add(1))
}

fn definition(d: &mut Collections, user: &Identity, key: &str, mut body: Value) -> Result<Value> {
    if !user.is_mentor() {
        return Err(Forbidden("Lead or mentor access required."));
    }
    let basis = body.as_object_mut().and_then(|b| b.remove("revisionBasis"));
    let mut acquisition = body
        .as_object_mut()
        .ok_or(Bad("Expected part definition."))?
        .remove("acquisition");
    if !key.is_empty() && acquisition.is_some() {
        return Err(Bad("Only new definitions can start acquisition."));
    }
    fields(
        &mut body,
        &[
            "name",
            "seasonId",
            "activeSeasonIds",
            "partNumber",
            "revision",
            "vendorPartNumbers",
            "isHardware",
            "iteration",
            "isArchived",
            "type",
            "description",
            "defaultAcquisitionMethod",
            "materialId",
            "photoUrl",
            "cadSource",
            "cadImportSource",
            "cadEditedAfterImport",
            "cadUpdatedAt",
            "cadSourceLabel",
        ],
    )?;
    let at = if key.is_empty() {
        None
    } else {
        Some(pos(d, DEFINITIONS, key)?)
    };
    let mut item = if let Some(i) = at {
        d[DEFINITIONS][i].clone()
    } else {
        json!({"id":uid(),"partNumber":"","vendorPartNumbers":{},"iteration":1,"isArchived":false,"isHardware":false,"photoUrl":"","description":"","materialId":null})
    };
    if let Some(n) = body["iteration"].as_str() {
        body["iteration"] = json!(
            n.parse::<u64>()
                .map_err(|_| Bad("Invalid part iteration."))?
        );
    }
    if let Some(map) = body
        .get_mut("vendorPartNumbers")
        .and_then(Value::as_object_mut)
    {
        for value in map.values_mut() {
            let part = value
                .as_str()
                .ok_or(Bad("Expected a vendor part number."))?;
            *value = json!(part.trim());
        }
    }
    if let Some(ids) = body
        .get_mut("activeSeasonIds")
        .and_then(Value::as_array_mut)
    {
        for value in ids {
            check(text(value), 1, usize::MAX)?;
            *value = json!(text(value).trim());
        }
    }
    apply(&mut item, body.clone())?;
    check(text(&item["name"]), 2, usize::MAX)?;
    check(text(&item["type"]), 1, usize::MAX)?;
    if at.is_some() && body.get("partNumber").is_some() {
        check(text(&item["partNumber"]), 1, usize::MAX)?;
    }
    if item["iteration"]
        .as_u64()
        .is_none_or(|n| n == 0 || n > 9_007_199_254_740_991)
    {
        return Err(Bad("Invalid part iteration."));
    }
    provenance(&mut item, &body, at.is_none());
    if !item["materialId"].is_null() && find(d, "materials", &item["materialId"]).is_none() {
        return Err(Bad("Missing inventory material."));
    }
    let mut project = Value::Null;
    if let Some(a) = &mut acquisition {
        match text(&a["method"]) {
            "stock" => fields(a, &["method"])?,
            "manufacture" | "purchase-cots" => {
                fields(
                    a,
                    &[
                        "method",
                        "ownerId",
                        "mentorId",
                        "workTypeId",
                        "dueDate",
                        "subsystemId",
                        "fulfillmentSource",
                    ],
                )?;
                if a["method"] == "manufacture" && a.get("fulfillmentSource").is_none() {
                    a["fulfillmentSource"] = json!("in-house")
                }
                if a["method"] == "purchase-cots" && a.get("fulfillmentSource").is_some() {
                    return Err(Bad("Unexpected fulfillment source."));
                }
                let sub = find(d, "subsystems", &a["subsystemId"])
                    .filter(|s| s["isArchived"] != true)
                    .ok_or(Bad("Missing active subsystem."))?;
                project = find(d, "projects", &sub["projectId"])
                    .ok_or(Bad("Missing project."))?
                    .clone();
                if item.get("seasonId").is_none() {
                    item["seasonId"] = project["seasonId"].clone()
                }
                if item["seasonId"] != project["seasonId"] || item["isArchived"] == true {
                    return Err(Bad("Acquisition requires a current season part."));
                }
                for (k, roles) in [
                    ("ownerId", &["student", "lead"][..]),
                    ("mentorId", &["mentor"][..]),
                ] {
                    if !find(d, "members", &a[k]).is_some_and(|m| {
                        roles.contains(&text(&m["role"])) && active(m, &project["seasonId"])
                    }) {
                        return Err(Bad("Invalid acquisition owner or mentor."));
                    }
                }
            }
            _ => return Err(Bad("Invalid acquisition method.")),
        }
    }
    if item.get("seasonId").is_none() {
        item["seasonId"] = records(d, "seasons")
            .first()
            .map(|s| s["id"].clone())
            .unwrap_or(json!("default-season"))
    }
    let season = item["seasonId"].clone();
    if item.get("activeSeasonIds").is_none() {
        item["activeSeasonIds"] = json!([])
    }
    let seasons = item["activeSeasonIds"]
        .as_array_mut()
        .ok_or(Bad("Invalid active seasons."))?;
    seasons.push(season);
    let mut seen = HashSet::new();
    seasons.retain(|s| seen.insert(s.clone()));
    if !project.is_null() && seasons.iter().any(|s| find(d, "seasons", s).is_none()) {
        return Err(Bad("Unknown acquisition season."));
    }
    if let Some(i) = at {
        let old = &d[DEFINITIONS][i];
        if old["revision"] != item["revision"] {
            let affected = instance_ids(d, key);
            revisions::capture(d, &old.clone(), &item["revision"], basis)?;
            mark_scope(d, &affected, false)?;
        }
        return save(d, user, DEFINITIONS, "part-definition", at, item);
    }
    item["partNumber"] = json!(next_number(d, &item));
    let mut out = save(d, user, DEFINITIONS, "part-definition", None, item.clone())?;
    out["task"] = Value::Null;
    out["purchaseItem"] = Value::Null;
    if let Some(a) = acquisition.filter(|a| a["method"] != "stock") {
        let name = text(&item["name"]);
        let manufacture = a["method"] == "manufacture";
        let details = if manufacture {
            let material = if item["materialId"].is_null() {
                json!({"kind":"specified-material","name":item["type"]})
            } else {
                json!({"kind":"inventory-material","materialId":item["materialId"]})
            };
            json!({"part":{"kind":"part-definition","partDefinitionId":item["id"]},"quantity":1,"processId":"cnc","fulfillmentSource":a["fulfillmentSource"],"material":material,"fileArtifactIds":[],"tolerances":[],"qaRequirements":[]})
        } else {
            Value::Null
        };
        let summary = if manufacture {
            format!("Manufacture {name} and move it through QA.")
        } else {
            format!("Purchase {name} and confirm it is ready for installation.")
        };
        let task = json!({"projectId":project["id"],"title":format!("Acquire {name}"),"summary":summary,"workTypeId":a["workTypeId"],
        "subsystemIds":[a["subsystemId"]],"workstreamIds":[],"partInstanceIds":[],"mechanismIds":[],"responsibleGroupId":null,"requestedById":user.member_id,
        "scheduleRefs":[],"manufacturingDetails":details,"ownerId":a["ownerId"],"mentorId":a["mentorId"],"assigneeIds":[],"startDate":a["dueDate"],"dueDate":a["dueDate"],"priority":"medium","status":"not-started","estimatedHours":0,"requiresDocumentation":false});
        out["task"] = crate::tasks::create(d, user, task)?["item"].take();
        if !manufacture || a["fulfillmentSource"] == "outsourced" {
            let purchase = json!({"taskId":out["task"]["id"],"kind":if manufacture{"manufacturing-service"}else{"cots-goods"},
                "partDefinitionId":item["id"],"materialId":item["materialId"],"title":if manufacture{format!("{name} outsourced fabrication")}else{name.to_owned()},
                "quantity":1,"quotes":[],"selectedQuoteId":null,"approvalStatus":"pending","approvedById":null,"approvedAt":null,"purchaseOrderNumber":null,"orderStatus":"not-ordered",
                "finalCost":null,"expectedDeliveryDate":null,"trackingNumber":null,"trackingUrl":null,"orderedAt":null,"deliveredAt":null});
            out["purchaseItem"] = purchases::add(d, user, "", purchase)?["item"].take();
        }
    }
    Ok(out)
}
fn placement(item: &Value) -> (&Value, &Value) {
    let loc = &item["location"];
    if loc["kind"] == "installed" {
        (&loc["subsystemId"], &loc["mechanismId"])
    } else {
        (&item["intendedSubsystemId"], &item["intendedMechanismId"])
    }
}
fn instance(d: &mut Collections, user: &Identity, key: &str, mut input: Value) -> Result<Value> {
    if !user.is_mentor() {
        return Err(Forbidden("Lead or mentor access required."));
    }
    fields(
        &mut input,
        &[
            "partDefinitionId",
            "intendedSubsystemId",
            "intendedMechanismId",
            "location",
            "photoUrl",
            "cadSource",
            "cadImportSource",
            "cadEditedAfterImport",
            "cadUpdatedAt",
            "cadSourceLabel",
        ],
    )?;
    let at = if key.is_empty() {
        None
    } else {
        Some(pos(d, INSTANCES, key)?)
    };
    let mut item = if let Some(i) = at {
        d[INSTANCES][i].clone()
    } else {
        json!({"id":uid(),"photoUrl":""})
    };
    if let Some(loc) = input.get_mut("location") {
        match text(&loc["kind"]) {
            "stock" | "repair" => {
                fields(loc, &["kind", "location"])?;
                check(text(&loc["location"]), 1, usize::MAX)?;
            }
            "installed" => {
                fields(loc, &["kind", "subsystemId", "mechanismId"])?;
                check(text(&loc["subsystemId"]), 1, usize::MAX)?;
                if loc.get("mechanismId").is_none() {
                    return Err(Bad("Specify a mechanism or null."));
                }
            }
            "lost" | "unlocated" => fields(loc, &["kind"])?,
            "retired" => fields(loc, &["kind", "location"])?,
            _ => return Err(Bad("Invalid part location.")),
        }
    }
    apply(&mut item, input.clone())?;
    provenance(&mut item, &input, at.is_none());
    if find(d, DEFINITIONS, &item["partDefinitionId"]).is_none() {
        return Err(Bad("Missing part definition."));
    }
    let next = placement(&item);
    for (sub, mech) in [
        (&item["intendedSubsystemId"], &item["intendedMechanismId"]),
        next,
    ] {
        if !sub.is_null() && find(d, "subsystems", sub).is_none()
            || !mech.is_null()
                && !find(d, "mechanisms", mech).is_some_and(|m| m["subsystemId"] == *sub)
        {
            return Err(Bad("Invalid part placement."));
        }
    }
    if let Some(i) = at {
        let old = &d[INSTANCES][i];
        if placement(old) != next
            && records(d, "tasks").iter().any(|t| {
                list(&t["partInstanceIds"]).contains(&item["id"])
                    && (!list(&t["subsystemIds"]).contains(next.0)
                        || !next.1.is_null() && !list(&t["mechanismIds"]).contains(next.1))
            })
        {
            return Err(Conflict("Retarget linked tasks before moving the part."));
        }
        if old["partDefinitionId"] != item["partDefinitionId"] {
            let affected = HashSet::from([key.to_owned()]);
            protect_receipts(d, &affected)?;
            mark_scope(d, &affected, false)?;
        }
    }
    let mut out = save(d, user, INSTANCES, "part-instance", at, item)?;
    out["item"]
        .as_object_mut()
        .unwrap()
        .remove("readinessStatus");
    Ok(out)
}
fn instance_ids(d: &Collections, key: &str) -> HashSet<String> {
    records(d, INSTANCES)
        .iter()
        .filter(|r| r["partDefinitionId"] == key)
        .map(|r| text(&r["id"]).to_owned())
        .collect()
}
fn protect_receipts(d: &Collections, ids: &HashSet<String>) -> Result<()> {
    if records(d, "purchaseItems")
        .iter()
        .flat_map(|r| list(&r["receipts"]))
        .flat_map(|r| list(&r["partInstanceIds"]))
        .any(|k| ids.contains(text(k)))
    {
        return Err(Conflict("Receipt history references this instance."));
    }
    Ok(())
}
fn mark_scope(d: &mut Collections, ids: &HashSet<String>, remove: bool) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let order = crate::tasks::current_order(d);
    for i in 0..d["tasks"].len() {
        let task = &d["tasks"][i];
        if !list(&task["partInstanceIds"])
            .iter()
            .any(|v| ids.contains(text(v)))
        {
            continue;
        }
        if task["status"] == "complete" {
            return Err(Conflict(
                "Reopen the completed task before changing its evidence scope.",
            ));
        }
        let task = &mut rows(d, "tasks")[i];
        if remove {
            task["partInstanceIds"]
                .as_array_mut()
                .unwrap()
                .retain(|v| !ids.contains(text(v)))
        }
        task["completionScopeReviewOrder"] = json!(order)
    }
    Ok(())
}
fn detach(d: &mut Collections, ids: &HashSet<String>, def: Option<&str>) -> Result<()> {
    protect_receipts(d, ids)?;
    if records(d, "taskDependencies")
        .iter()
        .any(|e| e["kind"] == "part-instance" && ids.contains(text(&e["refId"])))
    {
        return Err(Conflict("Remove the dependent tasks' links first."));
    }
    let defs = def.into_iter().map(str::to_owned).collect();
    detach_targets(d, &[("part-definition", &defs), ("part-instance", ids)])?;
    mark_scope(d, ids, true)
}
pub(crate) fn detach_targets(
    d: &mut Collections,
    removed: &[(&str, &HashSet<String>)],
) -> Result<()> {
    let affected = |v: &Value| {
        removed
            .iter()
            .any(|(kind, ids)| v["kind"] == *kind && ids.contains(text(&v["id"])))
    };
    if records(d, "risks").iter().any(|r| affected(&r["source"])) {
        return Err(Conflict("Retarget the risk source before deleting."));
    }
    for table in [
        "testResults",
        "qaFindings",
        "testFindings",
        "designIterations",
        "reports",
        "artifacts",
        "milestoneRequirements",
        "qaRequests",
        "risks",
    ] {
        let key = if table == "risks" {
            "relatedTargets"
        } else {
            "targetRefs"
        };
        let mut linked = false;
        for row in records(d, table).iter() {
            let evidence = matches!(
                table,
                "testResults" | "qaFindings" | "testFindings" | "designIterations"
            ) || table == "reports" && row["status"] == "reviewed";
            for target in list(&row[key]).iter().filter(|r| affected(r)) {
                // Team attribution can change without removing the subject of a review.
                if evidence && target["kind"] != "responsible-group" {
                    return Err(Conflict("Record is linked to evidence."));
                }
                linked = true;
            }
        }
        if linked {
            for row in rows(d, table).iter_mut() {
                if let Some(items) = row[key].as_array_mut() {
                    items.retain(|r| !affected(r))
                }
            }
        }
    }
    Ok(())
}
fn drop_definition(d: &mut Collections, user: &Identity, key: &str, _: Value) -> Result<Value> {
    if !user.is_mentor() {
        return Err(Forbidden("Lead or mentor access required."));
    }
    if records(d, "revisionChanges")
        .iter()
        .any(|r| r["partId"] == key)
        || records(d, "tasks")
            .iter()
            .any(|t| t["manufacturingDetails"]["part"]["partDefinitionId"] == key)
        || records(d, "purchaseItems")
            .iter()
            .any(|r| r["partDefinitionId"] == key)
    {
        return Err(Conflict(
            "Part has linked work, purchasing or revision history.",
        ));
    }
    let ids = instance_ids(d, key);
    detach(d, &ids, Some(key))?;
    if !ids.is_empty() {
        rows(d, INSTANCES).retain(|r| r["partDefinitionId"] != key)
    }
    remove(d, user, DEFINITIONS, "part-definition", key)
}
fn drop_instance(d: &mut Collections, user: &Identity, key: &str, _: Value) -> Result<Value> {
    if !user.is_mentor() {
        return Err(Forbidden("Lead or mentor access required."));
    }
    detach(d, &HashSet::from([key.to_owned()]), None)?;
    remove(d, user, INSTANCES, "part-instance", key)
}
