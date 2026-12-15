use super::*;
pub(super) fn edit(
    d: &mut Collections,
    actor: &Identity,
    r: &mut Value,
    input: &mut Value,
    create: bool,
    delete: bool,
) -> Result<()> {
    if delete {
        if d["reports"].iter().any(|v| v["followUpRiskId"] == r["id"])
            || d["qaFindings"]
                .iter()
                .chain(d["testFindings"].iter())
                .any(|f| f["riskId"] == r["id"])
        {
            return Err(Conflict("Risk linked to a report or corrective finding."));
        }
        return detach(d, "risk", r);
    }
    if !create && input.get("createdByMemberId").is_some() {
        return Err(Bad("Risk author is immutable."));
    }
    let stamp = now();
    update(
        r,
        input,
        json!({"status":"open","blocksWork":false,"createdAt":stamp,"createdByMemberId":actor.member_id,"mitigationTaskId":null,"ownerMemberId":null,"ownerGroupId":null,"mitigationDueDate":null}),
        create,
    )?;
    if create {
        r["createdByMemberId"] = json!(actor.member_id)
    }
    let mut command = r.clone();
    for k in ["id", "createdAt", "updatedAt", "resolvedAt"] {
        command.as_object_mut().ok_or(Internal)?.remove(k);
    }
    validate_command("risk", &command)?;
    let mut targets = arr(&r["relatedTargets"]).to_vec();
    if r["source"]["kind"] != "manual" {
        targets.push(r["source"].clone())
    }
    crate::tasks::validate_targets(d, &json!({"projectId":r["projectId"],"targetRefs":targets}))?;
    let project = find(d, "projects", &r["projectId"])?;
    if !r["mitigationTaskId"].is_null()
        && find(d, "tasks", &r["mitigationTaskId"])?["projectId"] != project["id"]
    {
        return Err(Bad("Mitigation task outside project."));
    }
    if !r["ownerMemberId"].is_null()
        && !active(
            find(d, "members", &r["ownerMemberId"])?,
            &project["seasonId"],
        )
    {
        return Err(Bad("Owner outside season."));
    }
    if !r["ownerGroupId"].is_null() {
        let g = find(d, "responsibleGroups", &r["ownerGroupId"])?;
        if g["seasonId"] != project["seasonId"]
            || g["isArchived"] == true
            || !arr(&g["projectIds"]).is_empty() && !contains(&g["projectIds"], &project["id"])
        {
            return Err(Bad("Invalid risk team."));
        }
    }
    r["updatedAt"] = json!(stamp);
    if r["status"] != "resolved" {
        r["resolvedAt"] = Value::Null
    } else if r["resolvedAt"].is_null() {
        r["resolvedAt"] = json!(stamp)
    }
    Ok(())
}
