use super::*;
use crate::inventory::provenance;
fn remove_component(d: &mut Collections, kind: Resource, r: &Value) -> Result<()> {
    let subsystem = kind == Subsystem;
    let (key, intended, installed) = if subsystem {
        ("subsystemIds", "intendedSubsystemId", "subsystemId")
    } else {
        ("mechanismIds", "intendedMechanismId", "mechanismId")
    };
    if subsystem
        && ["robotConfigurations", "robotFaults"]
            .iter()
            .any(|table| d[*table].iter().any(|v| v["subsystemId"] == r["id"]))
    {
        return Err(Conflict("Archive subsystems with recorded robot history."));
    }
    if r["isCore"] == true
        || d["tasks"].iter().any(|t| contains(&t[key], &r["id"]))
        || d["partInstances"].iter().any(|p| {
            p[intended] == r["id"]
                || p["location"]["kind"] == "installed" && p["location"][installed] == r["id"]
        })
        || subsystem
            && (d["subsystems"]
                .iter()
                .any(|s| s["parentSubsystemId"] == r["id"])
                || d["mechanisms"].iter().any(|m| m["subsystemId"] == r["id"]))
    {
        return Err(Conflict("Cannot delete core or linked components."));
    }
    detach(d, kind.spec().2, r)
}
fn move_placements(d: &mut Collections, mechanism: &Value) -> Result<()> {
    let key = &mechanism["id"];
    let installed = |part: &Value| {
        part["location"]["kind"] == "installed" && part["location"]["mechanismId"] == *key
    };
    let affected = d["partInstances"]
        .iter()
        .filter(|p| p["intendedMechanismId"] == *key || installed(p))
        .map(id)
        .collect::<HashSet<_>>();
    if d["tasks"].iter().any(|t| {
        contains(&t["mechanismIds"], key)
            || arr(&t["partInstanceIds"])
                .iter()
                .filter_map(Value::as_str)
                .any(|v| affected.contains(v))
    }) {
        return Err(Conflict(
            "Reassign linked tasks before moving the mechanism.",
        ));
    }
    if !affected.is_empty() {
        // Planned and installed locations can refer to different assemblies.
        for part in rows(d, "partInstances").iter_mut() {
            if part["intendedMechanismId"] == *key {
                part["intendedSubsystemId"] = mechanism["subsystemId"].clone()
            }
            if installed(part) {
                part["location"]["subsystemId"] = mechanism["subsystemId"].clone()
            }
        }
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
        return remove_component(d, kind, r);
    }
    let defaults = json!({"photoUrl":"","isArchived":false,"iteration":1});
    if kind == Subsystem {
        validate_command(
            if create {
                "subsystem"
            } else {
                "subsystemPatch"
            },
            input,
        )?;
        if !create && input.get("projectId").is_some_and(|v| v != &r["projectId"]) {
            return Err(Bad("Subsystem project cannot change."));
        }
        if create {
            let project = d["projects"]
                .iter()
                .find(|p| p["projectType"] == "robot")
                .map(|p| &p["id"]);
            merge(
                r,
                json!({"isCore":false,"parentSubsystemId":null,"projectId":project,"mentorIds":[],"layoutX":null,"layoutY":null,"layoutZone":"unplaced","layoutView":"top","sortOrder":null}),
            )?
        }
        update(r, input, defaults, create)?;
        let p = find(d, "projects", &r["projectId"]).map_err(|_| Bad("Unknown project."))?;
        let mut parent = &r["parentSubsystemId"];
        let mut seen = HashSet::from([id(r)]);
        while !parent.is_null() {
            let s = find(d, "subsystems", parent).map_err(|_| Bad("Unknown parent."))?;
            if !seen.insert(id(s)) || s["projectId"] != p["id"] {
                return Err(Bad("Invalid subsystem hierarchy."));
            }
            parent = &s["parentSubsystemId"];
        }
        for key in arr(&r["mentorIds"])
            .iter()
            .chain([&r["responsibleEngineerId"]])
            .filter(|key| !key.is_null())
        {
            let m = find(d, "members", key)?;
            if !active(m, &p["seasonId"]) || contains(&r["mentorIds"], key) && m["role"] != "mentor"
            {
                return Err(Bad("Invalid subsystem assignment."));
            }
        }
    } else {
        if create {
            r["googleSheetsUrl"] = json!("")
        }
        let previous = r["subsystemId"].clone();
        update(r, input, defaults, create)?;
        let target =
            find(d, "subsystems", &r["subsystemId"]).map_err(|_| Bad("Unknown subsystem."))?;
        if !create && previous != r["subsystemId"] {
            if find(d, "subsystems", &previous)?["projectId"] != target["projectId"] {
                return Err(Conflict("Mechanisms cannot move between projects."));
            }
            move_placements(d, r)?;
        }
        if field(r, "name").chars().count() < 2
            || field(r, "description").chars().count() < 3
            || r["iteration"].as_u64().unwrap_or(0) == 0
            || !r["isArchived"].is_boolean()
        {
            return Err(Bad("Invalid mechanism."));
        }
    }
    provenance(r, input, create);
    Ok(())
}
pub(super) fn generate(
    d: &mut Collections,
    actor: &Identity,
    kind: Resource,
    r: &Value,
) -> Result<()> {
    let (key, code, verb, details) = match kind {
        Mechanism => (
            &r["subsystemId"],
            "electrical-wiring",
            "Wire",
            "wiring and harness verification",
        ),
        Subsystem if !r["parentSubsystemId"].is_null() => (
            &r["parentSubsystemId"],
            "testing",
            "Integrate",
            "integration and interface verification",
        ),
        _ => return Ok(()),
    };
    let s = find(d, "subsystems", key)?;
    let project = find(d, "projects", &s["projectId"])?;
    let eligible = |v: &Value, roles: &[&str]| {
        find(d, "members", v)
            .is_ok_and(|m| active(m, &project["seasonId"]) && roles.contains(&field(m, "role")))
    };
    let mut owner = eligible(&s["responsibleEngineerId"], &["student", "lead"])
        .then_some(&s["responsibleEngineerId"]);
    let mut mentor = arr(&s["mentorIds"])
        .iter()
        .find(|v| eligible(v, &["mentor"]));
    let fallback = json!(actor.member_id);
    if owner.is_none() && mentor.is_none() {
        owner = eligible(&fallback, &["student", "lead"]).then_some(&fallback);
        mentor = eligible(&fallback, &["mentor"]).then_some(&fallback);
        if owner.is_none() && mentor.is_none() {
            return Err(Bad("Assign an engineer or mentor first."));
        }
    }
    let name = field(r, "name");
    let today = chrono::Utc::now().date_naive().to_string();
    let task = json!({"projectId":project["id"],"workTypeId":format!("{}:{code}",field(project,"projectType")),
 "title":format!("{verb} {name}"),"summary":format!("Complete {details} for {name}."),
 "subsystemIds":[key],"mechanismIds":if kind==Mechanism{json!([r["id"]])}else{json!([])},
 "workstreamIds":[],"partInstanceIds":[],"ownerId":owner,"mentorId":mentor,"assigneeIds":owner.into_iter().collect::<Vec<_>>(),
 "dueDate":today,"startDate":today,"priority":"medium","status":"not-started","estimatedHours":4,"requiresDocumentation":true});
    crate::tasks::generated_task(d, actor, task)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> Store {
        let s = Store::tutorial().unwrap();
        s.mutate(|d| {
            let mut sub = d["subsystems"][0].clone();
            sub["id"] = json!("fixture");
            sub["isCore"] = json!(false);
            rows(d, "subsystems").push(sub);
            let mut mechanism = d["mechanisms"][0].clone();
            mechanism["id"] = json!("transfer");
            mechanism["subsystemId"] = json!("fixture");
            rows(d, "mechanisms").push(mechanism);
            let mut part = d["partInstances"][0].clone();
            part["id"] = json!("physical");
            part["location"] =
                json!({"kind":"installed","subsystemId":"fixture","mechanismId":"transfer"});
            rows(d, "partInstances").push(part.clone());
            part["id"] = json!("planned");
            part["location"] = d["partInstances"][0]["location"].clone();
            part["intendedMechanismId"] = json!("transfer");
            part["intendedSubsystemId"] = json!("fixture");
            rows(d, "partInstances").push(part);
            Ok(Value::Null)
        })
        .unwrap();
        s
    }
    #[test]
    fn moves_each_placement_independently() {
        let store = setup();
        let user = Identity::test("mentor", None);
        let old = store.read().unwrap();
        let change = |sub: &str| {
            store.mutate(|d| {
                Mechanism.change(
                    d,
                    &user,
                    "transfer",
                    Method::PATCH,
                    json!({"subsystemId":sub}),
                )
            })
        };
        assert!(change("absent").is_err());
        assert!(Arc::ptr_eq(&old, &store.read().unwrap()));
        change("controls").unwrap();
        let new = store.read().unwrap();
        let physical = find(&new.data, "partInstances", &json!("physical")).unwrap();
        let planned = find(&new.data, "partInstances", &json!("planned")).unwrap();
        assert_eq!(physical["location"]["subsystemId"], "controls");
        assert_eq!(
            physical["intendedSubsystemId"],
            old.data["partInstances"][0]["intendedSubsystemId"]
        );
        assert_eq!(planned["intendedSubsystemId"], "controls");
        assert_eq!(
            planned["location"],
            old.data["partInstances"][0]["location"]
        );
    }
    #[test]
    fn installed_parts_and_robot_history_independently_prevent_deletion() {
        let store = setup();
        let user = Identity::test("mentor", None);
        let delete = |kind: Resource, key: &str| {
            store.mutate(|d| kind.change(d, &user, key, Method::DELETE, json!({})))
        };
        store
            .mutate(|d| {
                rows(d, "partInstances").retain(|v| v["id"] != "planned");
                Ok(Value::Null)
            })
            .unwrap();
        assert!(matches!(delete(Mechanism, "transfer"), Err(Conflict(_))));
        store
            .mutate(|d| {
                let part = rows(d, "partInstances").last_mut().unwrap();
                part["location"]["mechanismId"] = Value::Null;
                Ok(Value::Null)
            })
            .unwrap();
        delete(Mechanism, "transfer").unwrap();
        assert!(matches!(delete(Subsystem, "fixture"), Err(Conflict(_))));
        for table in ["robotFaults", "robotConfigurations"] {
            store
                .mutate(|d| {
                    rows(d, "partInstances").retain(|v| v["id"] != "physical");
                    rows(d, table).push(json!({"id":"test","subsystemId":"fixture"}));
                    Ok(Value::Null)
                })
                .unwrap();
            assert!(matches!(delete(Subsystem, "fixture"), Err(Conflict(_))));
            store
                .mutate(|d| {
                    rows(d, table).pop();
                    Ok(Value::Null)
                })
                .unwrap();
        }
        delete(Subsystem, "fixture").unwrap();
    }
}
