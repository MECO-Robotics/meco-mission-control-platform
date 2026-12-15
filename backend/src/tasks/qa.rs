use super::*;
use crate::store::validate_command;

fn single(v: &Value, kind: &str) -> Result<Option<Value>> {
    let mut id = None;
    for r in arr(&v["targetRefs"]).iter().filter(|r| r["kind"] == kind) {
        if id.as_ref().is_some_and(|i| i != &r["id"]) {
            return Err(Bad("Select only one task or QA request."));
        }
        id = Some(r["id"].clone());
    }
    Ok(id)
}
fn pending(v: &Value) -> bool {
    v["status"] == "requested" || v["status"] == "in-review"
}

pub(super) fn request(d: &mut Collections, a: &Identity, _: &str, mut v: Value) -> Result<Value> {
    validate_extra("qaRequest", &mut v)?;
    fields(
        &mut v,
        &[
            "projectId",
            "targetRefs",
            "subject",
            "mentorId",
            "requestedById",
        ],
    )?;
    if text(&v, "subject")?.chars().count() < 2 {
        return Err(Bad("Provide a subject."));
    }
    let mut task = Value::Null;
    if let Some(id) = single(&v, "task")? {
        let t = find(d, "tasks", &id)?.clone();
        if !v["projectId"].is_null() && v["projectId"] != t["projectId"] {
            return Err(Bad("Request project does not match."));
        }
        v["projectId"] = t["projectId"].clone();
        v["requestedById"] = json!(linked(a)?);
        if v["mentorId"].is_null() {
            v["mentorId"] = t["mentorId"].clone();
        }
        let p = find(d, "projects", &v["projectId"])?;
        let m = find(d, "members", &v["mentorId"]).map_err(|_| Bad("Select a mentor."))?;
        if m["role"] != "mentor" || !active(m, &p["seasonId"]) {
            return Err(Bad("An active mentor is required."));
        }
        let actor = find(d, "members", &v["requestedById"])?;
        if !active(actor, &p["seasonId"])
            || !(matches!(actor["role"].as_str(), Some("lead" | "mentor" | "admin"))
                || actor["role"] == "student" && assigned(&t, linked(a)?))
        {
            return Err(Forbidden("Assigned students or team leaders only."));
        }
        if let Some(existing) = d["qaRequests"]
            .iter()
            .find(|r| pending(r) && targets(r, &t))
        {
            if t["status"] == "waiting-for-qa" && existing["mentorId"] == v["mentorId"] {
                return Ok(json!({"item":existing,"task":t}));
            }
            return Err(Conflict("Task already has a pending QA request."));
        }
        if t["status"] != "in-progress" || t["isBlocked"] == true || dependencies::waiting(d, &t) {
            return Err(Conflict("Task must be in progress with no blockers."));
        }
        task = t.clone();
        task["status"] = json!("waiting-for-qa");
        task["mentorId"] = v["mentorId"].clone();
        task = edit::save(d, a, &t, task)?;
    }
    evidence::validate(d, &v)?;
    for k in ["requestedById", "mentorId"] {
        if !v[k].is_null() {
            find(d, "members", &v[k])?;
        }
    }
    merge(
        &mut v,
        json!({"id":uuid(),"createdAt":now(),"status":"requested"}),
    )?;
    rows(d, "qaRequests").insert(0, v.clone());
    audit(d, a, "create", "qa_request", &v);
    Ok(json!({"item":v,"task":task}))
}

pub(super) fn test_result(
    d: &mut Collections,
    a: &Identity,
    _: &str,
    mut v: Value,
) -> Result<Value> {
    validate_extra("testResult", &mut v)?;
    fields(
        &mut v,
        &[
            "projectId",
            "targetRefs",
            "title",
            "status",
            "createdAt",
            "observedAt",
            "targetRevisions",
            "inspectedPartInstanceIds",
        ],
    )?;
    if text(&v, "title")?.chars().count() < 2 {
        return Err(Bad("Provide a title."));
    }
    evidence::validate(d, &v)?;
    evidence::capture(d, &mut v, true)?;
    merge(
        &mut v,
        json!({"id":uuid(),"createdAt":now(),"verificationOrder":next_order(d)?}),
    )?;
    rows(d, "testResults").push(v.clone());
    audit(d, a, "create", "test-result", &v);
    Ok(item(v))
}

pub(super) fn report(d: &mut Collections, a: &Identity, _: &str, mut v: Value) -> Result<Value> {
    trim_fields(&mut v);
    validate_command("report", &v)?;
    if v["reportType"] == "qa" {
        return write_qa(d, a, v, false);
    }
    evidence::validate(d, &v)?;
    if !v["practiceComparison"].is_null() {
        let p = find(d, "projects", &v["projectId"])?;
        if v["reportType"] != "practice"
            || !arr(&v["targetRefs"]).iter().any(|r| {
                r["kind"] == "milestone"
                    && find(d, "milestones", &r["id"]).is_ok_and(|m| {
                        m["type"] == "practice"
                            && (contains(&m["projectIds"], &p["id"])
                                || (arr(&m["projectIds"]).is_empty()
                                    && m["seasonId"] == p["seasonId"]))
                    })
            })
        {
            return Err(Bad("A practice comparison requires a practice milestone."));
        }
    }
    v["id"] = uuid();
    rows(d, "reports").push(v.clone());
    audit(d, a, "create", "report", &v);
    Ok(item(v))
}
pub(super) fn qa_report(d: &mut Collections, a: &Identity, _: &str, mut v: Value) -> Result<Value> {
    trim_fields(&mut v);
    validate_command("qaReport", &v)?;
    write_qa(d, a, v, false)
}
pub(super) fn submit(d: &mut Collections, a: &Identity, _: &str, mut v: Value) -> Result<Value> {
    mentor(a)?;
    trim_fields(&mut v);
    validate_command("qaSubmit", &v)?;
    write_qa(d, a, v, true)
}

fn write_qa(d: &mut Collections, a: &Identity, mut v: Value, submit: bool) -> Result<Value> {
    let approved = v["status"] == "reviewed";
    if approved {
        reviewer(a)?;
        if !submit {
            return Err(Bad("Review through POST /api/qa-reports/submit."));
        }
        approval_member(d, a)?;
    }
    evidence::validate(d, &v)?;
    let fields = v.as_object_mut().ok_or(Bad("Expected report."))?;
    let title = fields.remove("followUpTaskTitle");
    for k in [
        "targetRevisions",
        "inspectedPartInstanceIds",
        "reviewOrder",
        "followUpTaskId",
        "followUpRiskId",
        "needsReverification",
    ] {
        fields.remove(k);
    }
    let mut task = None;
    let mut active_request = None;
    if submit {
        let task_id = single(&v, "task")?;
        let request_id = single(&v, "qa-request")?;
        task = task_id
            .as_ref()
            .map(|id| find(d, "tasks", id).cloned())
            .transpose()?;
        active_request = d["qaRequests"]
            .iter()
            .find(|request| {
                if !pending(request)
                    || request_id.as_ref().is_some_and(|id| request["id"] != *id)
                    || request["projectId"] != v["projectId"]
                {
                    return false;
                }
                let requested = arr(&request["targetRefs"])
                    .iter()
                    .find(|r| r["kind"] == "task");
                if requested.is_some() || task_id.is_some() {
                    requested.map(|r| &r["id"]) == task_id.as_ref()
                } else {
                    request_id.is_some()
                        && arr(&request["targetRefs"])
                            .iter()
                            .all(|r| contains(&v["targetRefs"], r))
                }
            })
            .cloned();
        if request_id.is_some() && active_request.is_none() {
            return Err(Conflict("The QA request is no longer active."));
        }
        if let Some(t) = &task {
            if approved
                && v["result"] == "pass"
                && (t["status"] != "waiting-for-qa"
                    || t["isBlocked"] == true
                    || dependencies::waiting(d, t))
            {
                return Err(Conflict("Pass requires a waiting task without blockers."));
            }
            if !t["mentorId"].is_null() {
                v["mentorId"] = t["mentorId"].clone();
            }
        }
        v["requestedById"] = Value::Null;
        if let Some(r) = &active_request {
            v["requestedById"] = r["requestedById"].clone();
            if !r["mentorId"].is_null() {
                v["mentorId"] = r["mentorId"].clone();
            }
        }
    }
    v["participantIds"] = unique(&v["participantIds"]);
    if v["summary"].as_str().is_none_or(|s| s.trim().is_empty()) {
        v["summary"] = v["notes"].clone();
    }
    if v["createdByMemberId"].is_null() {
        v["createdByMemberId"] = v["requestedById"].clone();
    }
    v["id"] = uuid();
    v["reviewedAt"] = Value::Null;
    v["reviewedById"] = Value::Null;
    evidence::capture(d, &mut v, approved)?;
    if approved {
        merge(
            &mut v,
            json!({"reviewedById":linked(a)?,"reviewedAt":now(),"reviewOrder":next_order(d)?}),
        )?;
    }
    rows(d, "reports").push(v.clone());
    audit(d, a, "create", "report", &v);
    if approved {
        if let Some(t) = task {
            if t["status"] == "waiting-for-qa" {
                let mut next = t.clone();
                next["status"] = json!(if v["result"] == "pass"
                    && completion(&t, d)["canFinalize"] == true
                {
                    "complete"
                } else {
                    "in-progress"
                });
                edit::save(d, a, &t, next)?;
            }
            if v["result"] != "pass" {
                followup(d, a, t, &mut v, title)?;
            }
        }
        if let Some(r) = active_request {
            rows(d, "qaRequests").retain(|q| q["id"] != r["id"]);
        }
    }
    Ok(item(v))
}
fn followup(
    d: &mut Collections,
    a: &Identity,
    t: Value,
    v: &mut Value,
    title: Option<Value>,
) -> Result<()> {
    let iteration = v["result"] == "iteration-worthy";
    let mut next = t.clone();
    let date = &text(v, "reviewedAt")?[..10];
    let action = if iteration {
        "Iterate after QA"
    } else {
        "Fix QA finding"
    };
    let label = title
        .as_ref()
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{action}: {}", t["title"].as_str().unwrap_or_default()));
    merge(
        &mut next,
        json!({"title":label,"summary":format!("Created from QA on {}.\nResult: {}.\n{}",t["title"],v["result"],v["notes"].as_str().unwrap_or_default()),"startDate":date,"dueDate":date,
 "status":"not-started","priority":if iteration{"high"}else{"medium"},"checklistItems":[],"estimatedHours":0}),
    )?;
    let corrective = edit::insert(d, a, next)?;
    v["followUpTaskId"] = corrective["id"].clone();
    v["followUpRiskId"] = Value::Null;
    if iteration {
        let risk = json!({"id":uuid(),"projectId":t["projectId"],"title":format!("QA iteration: {}",text(&t,"title")?),
 "detail":"QA identified iteration-worthy follow-up.","severity":"medium","category":"qa","status":"open","blocksWork":true,
 "source":{"kind":"report","id":v["id"]},"relatedTargets":[{"kind":"task","id":t["id"]}],"mitigationTaskId":corrective["id"],"ownerGroupId":t["responsibleGroupId"],"createdAt":now(),"updatedAt":now(),"resolvedAt":null});
        v["followUpRiskId"] = risk["id"].clone();
        rows(d, "risks").push(risk.clone());
        audit(d, a, "create", "risk", &risk);
    }
    replace(d, "reports", v)?;
    let refs: Vec<_> = arr(&v["targetRefs"])
        .iter()
        .filter(|r| r["kind"] != "qa-request")
        .collect();
    findings::create(
        d,
        a,
        "",
        json!({"reportId":v["id"],"targetRefs":refs,"issueType":if iteration{"QA iteration required"}else{"QA corrective action required"},
 "severity":if iteration{"medium"}else{"low"},"notes":v["notes"],"spawnedTaskId":v["followUpTaskId"],"spawnedIterationId":null,"spawnedRiskId":v["followUpRiskId"]}),
    )?;
    Ok(())
}
