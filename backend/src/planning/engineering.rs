use super::*;
use crate::inventory::provenance;
fn remove_component(d: &mut Collections, kind: Resource, r: &Value) -> Result<()> {
    let subsystem = kind == Subsystem;
    let key = if subsystem {
        "subsystemIds"
    } else {
        "mechanismIds"
    };
    let intended = if subsystem {
        "intendedSubsystemId"
    } else {
        "intendedMechanismId"
    };
    if r["isCore"] == true
        || d["tasks"].iter().any(|t| contains(&t[key], &r["id"]))
        || d["partInstances"].iter().any(|p| p[intended] == r["id"])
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
        if !create
            && input
                .get("subsystemId")
                .is_some_and(|s| s != &r["subsystemId"])
            && d["tasks"]
                .iter()
                .any(|t| contains(&t["mechanismIds"], &r["id"]))
        {
            return Err(Conflict("Reassign mechanism tasks before moving."));
        }
        update(r, input, defaults, create)?;
        find(d, "subsystems", &r["subsystemId"]).map_err(|_| Bad("Unknown subsystem."))?;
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
