use super::*;
fn retain_history(d: &Collections, key: &Value) -> Result<()> {
    if d["workLogs"]
        .iter()
        .any(|log| &log["createdById"] == key || contains(&log["participantIds"], key))
    {
        return Err(Conflict(
            "Cannot remove a member referenced by work evidence.",
        ));
    }
    if d["physicalCounts"]
        .iter()
        .any(|r| &r["counterId"] == key || &r["approval"]["reviewerId"] == key)
        || d["materialTransactions"]
            .iter()
            .any(|r| &r["actorMemberId"] == key)
        || d["stockCuts"].iter().any(|r| &r["actorId"] == key)
    {
        return Err(Conflict(
            "Cannot remove a member referenced by inventory history.",
        ));
    }
    if d["reports"].iter().chain(d["qaRequests"].iter()).any(|r| {
        [
            "requestedById",
            "createdByMemberId",
            "mentorId",
            "reviewedById",
        ]
        .iter()
        .any(|k| &r[*k] == key)
            || contains(&r["participantIds"], key)
    }) || d["attendanceRecords"].iter().any(|r| &r["memberId"] == key)
        || d["purchaseItems"].iter().any(|r| &r["approvedById"] == key)
    {
        return Err(Conflict(
            "Cannot remove a member with retained attendance, reports, or approvals.",
        ));
    }
    Ok(())
}
pub(super) fn member(
    d: &mut Collections,
    actor: &Identity,
    r: &mut Value,
    input: &Value,
    create: bool,
    delete: bool,
) -> Result<()> {
    let protected = if create {
        matches!(field(input, "role"), "mentor" | "admin") || input["elevated"] == true
    } else {
        delete
            || ["email", "role", "elevated"]
                .iter()
                .any(|k| input.get(k).is_some())
    };
    if protected && !actor.is_admin() {
        return Err(Forbidden(
            "Administrator access required for identity changes.",
        ));
    }
    if r["role"] == "admin"
        && (delete || input.get("role").is_some_and(|v| v != "admin"))
        && !d["members"]
            .iter()
            .any(|m| m["role"] == "admin" && id(m) != id(r))
    {
        return Err(Conflict("Cannot remove the last administrator."));
    }
    let previous = r.clone();
    update(
        r,
        input,
        json!({"email":"","photoUrl":"","seasonId":season(d),"plannedWeeklyAttendanceHours":0,"plannedAttendanceDays":[],"plannedAttendanceNotes":""}),
        create,
    )?;
    if !delete {
        if field(r, "name").chars().count() < 2
            || !matches!(
                field(r, "role"),
                "student" | "lead" | "mentor" | "admin" | "unknown" | "external"
            )
        {
            return Err(Bad("Invalid name or role."));
        }
        let email = field(r, "email").to_lowercase();
        if !email.is_empty() {
            if email.parse::<lettre::Address>().is_err() {
                return Err(Bad("Invalid email address."));
            }
            if d["members"]
                .iter()
                .any(|m| id(m) != id(r) && field(m, "email").eq_ignore_ascii_case(&email))
            {
                return Err(Conflict("Email already in use."));
            }
        }
        r["email"] = json!(email);
        r["elevated"] = json!(matches!(field(r, "role"), "lead" | "admin"));
        if !r["plannedWeeklyAttendanceHours"]
            .as_f64()
            .is_some_and(|n| (0.0..=80.).contains(&n))
        {
            return Err(Bad("Invalid weekly hours."));
        }
        find(d, "seasons", &r["seasonId"]).map_err(|_| Bad("Unknown season."))?;
        if r.get("activeSeasonIds").is_none() {
            r["activeSeasonIds"] = json!([])
        }
        links(d, r, "activeSeasonIds", "seasons")?;
        if !arr(&r["activeSeasonIds"]).contains(&r["seasonId"]) {
            let season = r["seasonId"].clone();
            r["activeSeasonIds"]
                .as_array_mut()
                .ok_or(Internal)?
                .push(season)
        }
    }
    if create {
        return Ok(());
    }
    for t in d["tasks"].iter() {
        let assigned = crate::records::assigned(t, id(r)) || t["mentorId"] == r["id"];
        if assigned {
            let season = &find(d, "projects", &t["projectId"])?["seasonId"];
            if delete
                || crate::tasks::eligible(t, &previous, season)
                    && !crate::tasks::eligible(t, r, season)
            {
                return Err(Conflict("Reassign active task responsibilities first."));
            }
        }
    }
    if delete {
        retain_history(d, &r["id"])?;
        for s in rows(d, "subsystems").iter_mut() {
            if s["responsibleEngineerId"] == r["id"] {
                s["responsibleEngineerId"] = Value::Null
            }
            if let Some(v) = s["mentorIds"].as_array_mut() {
                v.retain(|v| v != &r["id"])
            }
        }
        for risk in rows(d, "risks").iter_mut() {
            if risk["createdByMemberId"] == r["id"] {
                risk["createdByMemberId"] = Value::Null
            }
            if risk["ownerMemberId"] == r["id"] {
                risk["ownerMemberId"] = Value::Null
            }
        }
    }
    for g in rows(d, "responsibleGroups").iter_mut() {
        if delete || !active(r, &g["seasonId"]) {
            if let Some(v) = g["memberIds"].as_array_mut() {
                v.retain(|v| v != &r["id"])
            }
        }
    }
    Ok(())
}
pub(super) fn team(
    d: &mut Collections,
    r: &mut Value,
    input: &Value,
    create: bool,
    delete: bool,
) -> Result<()> {
    if delete {
        if d["tasks"].iter().any(|t| {
            t["responsibleGroupId"] == r["id"] || arr(&t["responsibleGroupIds"]).contains(&r["id"])
        }) || d["risks"].iter().any(|v| v["ownerGroupId"] == r["id"])
        {
            return Err(Conflict("Reassign team responsibilities first."));
        }
        return detach(d, "responsible-group", r);
    }
    validate_command(
        if create {
            "responsibleGroup"
        } else {
            "responsibleGroupPatch"
        },
        input,
    )?;
    update(
        r,
        input,
        json!({"isArchived":false,"primaryMemberIds":[],"workTypeIds":[]}),
        create,
    )?;
    let season = r["seasonId"].clone();
    find(d, "seasons", &season).map_err(|_| Bad("Unknown season."))?;
    links(d, r, "projectIds", "projects")?;
    links(d, r, "memberIds", "members")?;
    for key in arr(&r["projectIds"]) {
        if find(d, "projects", key)?["seasonId"] != season {
            return Err(Bad("Project outside team season."));
        }
    }
    if !create
        && d["tasks"].iter().any(|t| {
            t["responsibleGroupId"] == r["id"]
                && (find(d, "projects", &t["projectId"]).is_ok_and(|p| p["seasonId"] != season)
                    || !arr(&r["projectIds"]).is_empty()
                        && !contains(&r["projectIds"], &t["projectId"]))
        })
    {
        return Err(Conflict(
            "Reassign tasks before removing their project from the team.",
        ));
    }
    for key in arr(&r["memberIds"]) {
        if !active(find(d, "members", key)?, &season) {
            return Err(Bad("Inactive team member."));
        }
    }
    for key in arr(&input["primaryMemberIds"]) {
        if !arr(&r["memberIds"]).contains(key)
            || !matches!(field(find(d, "members", key)?, "role"), "student" | "lead")
        {
            return Err(Bad("Invalid primary assignment."));
        }
    }
    Ok(())
}
pub(super) fn primaries(d: &mut Collections, preferred: &str, requested: &[Value]) {
    let mut choices = HashMap::new();
    for g in d["responsibleGroups"]
        .iter()
        .filter(|g| g["isArchived"] != true)
    {
        for key in arr(&g["memberIds"]) {
            let Ok(m) = find(d, "members", key) else {
                continue;
            };
            if !matches!(field(m, "role"), "student" | "lead") || !active(m, &g["seasonId"]) {
                continue;
            }
            let priority = if preferred == id(g) && requested.contains(key) {
                2
            } else if arr(&g["primaryMemberIds"]).contains(key) {
                1
            } else {
                0
            };
            let current = choices
                .entry((g["seasonId"].clone(), key.clone()))
                .or_insert((priority, g["id"].clone()));
            if priority > current.0 {
                *current = (priority, g["id"].clone())
            }
        }
    }
    for g in rows(d, "responsibleGroups").iter_mut() {
        g["primaryMemberIds"] = json!(
            arr(&g["memberIds"])
                .iter()
                .filter(|key| choices
                    .get(&(g["seasonId"].clone(), (*key).clone()))
                    .is_some_and(|(_, team)| team == &g["id"]))
                .collect::<Vec<_>>()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn removing_a_work_log_participant_would_break_future_log_edits() {
        let store = Store::tutorial().unwrap();
        let admin = Identity::test("admin", None);
        let created = store
            .mutate(|d| {
                Member.change(
                    d,
                    &admin,
                    "",
                    Method::POST,
                    json!({"name":"Guest contributor","role":"student"}),
                )
            })
            .unwrap();
        let key = id(&created["item"]);
        store
            .mutate(|d| {
                rows(d,"workLogs").push(json!({"id":"entry","taskId":"manufacture-sensor-bracket","participantIds":["demo-member-1",key],"date":"2026-11-02","hours":1,"notes":"Assembly"}));
                Ok(Value::Null)
            })
            .unwrap();
        let before = store.read().unwrap();
        let delete = || store.mutate(|d| Member.change(d, &admin, key, Method::DELETE, json!({})));
        assert!(matches!(delete(), Err(Conflict(_))));
        assert!(Arc::ptr_eq(&before, &store.read().unwrap()));
        store
            .mutate(|d| {
                rows(d, "workLogs").last_mut().unwrap()["participantIds"]
                    .as_array_mut()
                    .unwrap()
                    .pop();
                Ok(Value::Null)
            })
            .unwrap();
        delete().unwrap();
    }
}
