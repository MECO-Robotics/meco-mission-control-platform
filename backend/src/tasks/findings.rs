use super::*;

pub(super) fn view(v: &Value) -> Value {
    let test = !v["testResultId"].is_null();
    let mut out = v.clone();
    if let Some(obj) = out.as_object_mut() {
        for k in ["reportId", "testResultId", "correctiveTaskId", "riskId"] {
            obj.remove(k);
        }
    }
    out["sourceType"] = json!(if test { "test" } else { "qa" });
    out["sourceId"] = if test {
        v["testResultId"].clone()
    } else {
        v["reportId"].clone()
    };
    out
}
fn scoped(r: &Value, task: &Value, scope: &[Value]) -> bool {
    task["projectId"] == r["projectId"]
        && (targets(r, task)
            || evidence::refs(task)
                .iter()
                .any(|v| v["kind"] != "project" && scope.contains(v)))
}
fn risk_matches(d: &Collections, f: &Value, r: &Value) -> bool {
    let test = !f["testResultId"].is_null();
    r["category"] == "qa"
        && r["projectId"] == f["projectId"]
        && r["mitigationTaskId"] == f["correctiveTaskId"]
        && arr(&r["relatedTargets"])
            .iter()
            .any(|target| contains(&f["targetRefs"], target))
        && if test {
            r["source"]["kind"] == "test-result" && r["source"]["id"] == f["testResultId"]
        } else {
            r["source"]["kind"] == "report"
                && r["source"]["id"] == f["reportId"]
                && find(d, "reports", &f["reportId"])
                    .is_ok_and(|report| report["followUpRiskId"] == r["id"])
        }
}
pub(super) fn create(d: &mut Collections, a: &Identity, _: &str, mut v: Value) -> Result<Value> {
    validate_extra("reportFinding", &mut v)?;
    fields(
        &mut v,
        &[
            "reportId",
            "targetRefs",
            "issueType",
            "severity",
            "notes",
            "spawnedTaskId",
            "spawnedIterationId",
            "spawnedRiskId",
        ],
    )?;
    let r = find(d, "reports", &v["reportId"])?;
    if r["reportType"] != "qa" || r["status"] != "reviewed" {
        return Err(Conflict("Findings require a reviewed QA report."));
    }
    let mut scope = arr(&r["targetRefs"]).to_vec();
    for t in d["tasks"].iter().filter(|t| targets(r, t)) {
        scope.extend(
            evidence::refs(t)
                .into_iter()
                .filter(|r| r["kind"] != "project"),
        );
    }
    for target in v["targetRefs"]
        .as_array()
        .ok_or(Bad("Missing finding targets."))?
    {
        if !scope.contains(target)
            && !(target["kind"] == "task"
                && find(d, "tasks", &target["id"]).is_ok_and(|t| scoped(r, t, &scope)))
        {
            return Err(Bad("Finding outside reviewed scope."));
        }
    }
    if !v["spawnedTaskId"].is_null() {
        let t = find(d, "tasks", &v["spawnedTaskId"])?;
        if !scoped(r, t, &scope) && r["followUpTaskId"] != t["id"] {
            return Err(Bad("Invalid corrective task."));
        }
    }
    if !v["spawnedIterationId"].is_null()
        && find(d, "designIterations", &v["spawnedIterationId"])?["projectId"] != r["projectId"]
    {
        return Err(Bad("Iteration belongs to another project."));
    }
    let f = json!({"id":uuid(),"targetRefs":v["targetRefs"],"projectId":r["projectId"],"title":text(&v,"issueType")?,"detail":v["notes"].as_str().unwrap_or_default(),"severity":v["severity"],"status":"open","createdAt":now(),"updatedAt":now(),"reportId":r["id"],"correctiveTaskId":v["spawnedTaskId"],"riskId":v["spawnedRiskId"]});
    if !f["riskId"].is_null() && !risk_matches(d, &f, find(d, "risks", &f["riskId"])?) {
        return Err(Bad("Risk must be the linked QA follow-up."));
    }
    rows(d, "qaFindings").push(f.clone());
    audit(d, a, "create", "qa-finding", &f);
    Ok(item(legacy(&f)))
}

fn legacy(f: &Value) -> Value {
    json!({"id":f["id"],"reportId":f["reportId"],"targetRefs":f["targetRefs"],"issueType":f["title"],"severity":f["severity"],"notes":f["detail"],
 "spawnedTaskId":f["correctiveTaskId"],"spawnedIterationId":arr(&f["targetRefs"]).iter().find(|r|r["kind"]=="design-iteration").map(|r|&r["id"]),"spawnedRiskId":f["riskId"],"status":if f["status"]=="resolved"{"resolved"}else{"open"},"createdAt":f["createdAt"],"updatedAt":f["updatedAt"]})
}

fn output(f: &Value) -> Result<Value> {
    let mut v = view(f);
    if !f["reportId"].is_null() {
        merge(&mut v, legacy(f))?
    }
    Ok(item(v))
}

fn observed(v: &Value) -> Result<Option<chrono::DateTime<chrono::FixedOffset>>> {
    v.get("observedAt")
        .map(|s| {
            chrono::DateTime::parse_from_rfc3339(s.as_str().unwrap_or_default())
                .map_err(|_| Bad("Invalid observation time."))
        })
        .transpose()
}

pub(super) fn retest(d: &mut Collections, a: &Identity, id: &str, mut v: Value) -> Result<Value> {
    validate_extra("findingRetest", &mut v)?;
    let actor = approval_member(d, a)?;
    fields(
        &mut v,
        &[
            "sourceType",
            "operationId",
            "result",
            "notes",
            "evidenceNotes",
            "observedAt",
        ],
    )?;
    text(&v, "notes")?;
    if !matches!(v["result"].as_str(), Some("pass" | "fail")) {
        return Err(Bad("Expected pass or fail."));
    }
    let when = observed(&v)?;
    let key = json!(id);
    let qa = find(d, "qaFindings", &key).ok();
    let test = find(d, "testFindings", &key).ok();
    let (table, f) = match v["sourceType"].as_str() {
        None if qa.is_some() && test.is_some() => return Err(Conflict("Choose a finding source.")),
        Some("qa") => ("qaFindings", qa),
        Some("test") => ("testFindings", test),
        None if qa.is_some() => ("qaFindings", qa),
        None => ("testFindings", test),
        _ => return Err(Bad("Unknown finding type.")),
    };
    let mut f = f.ok_or(Missing)?.clone();
    let source = view(&f);
    if source["sourceId"].is_null() {
        return Err(Missing);
    }
    let mut history = arr(&f["retests"]).to_vec();
    if !v["operationId"].is_null() {
        text(&v, "operationId")?;
        if let Some(prior) = history
            .iter()
            .find(|r| r["reviewedById"] == actor && r["operationId"] == v["operationId"])
        {
            if prior["result"] != v["result"]
                || prior["notes"] != v["notes"]
                || prior["evidenceNotes"].as_str().unwrap_or_default()
                    != v["evidenceNotes"].as_str().unwrap_or_default()
                || observed(prior)? != when
            {
                return Err(Conflict("Retest operation changed."));
            }
            return output(&f);
        }
    }
    let order = history
        .iter()
        .filter_map(|r| r["order"].as_u64())
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(Conflict("Retest order exhausted."))?;
    let time = now();
    let pass = v["result"] == "pass";
    merge(
        &mut v,
        json!({"sourceType":source["sourceType"],"supersedesId":source["sourceId"],"order":order,"verificationOrder":next_order(d)?,"reviewedById":actor,"reviewedAt":time,"targetRefs":f["targetRefs"]}),
    )?;
    evidence::capture(d, &mut v, true)?;
    v.as_object_mut().unwrap().remove("targetRefs");
    history.push(v);
    f["retests"] = json!(history);
    f["updatedAt"] = json!(time);
    f["status"] = json!(if pass { "resolved" } else { "open" });
    replace(d, table, &f)?;
    if let Ok(risk) = find(d, "risks", &f["riskId"])
        && risk_matches(d, &f, risk)
        && !["qaFindings", "testFindings"].iter().any(|name| {
            d[*name]
                .iter()
                .any(|r| r["riskId"] == risk["id"] && (*name != table || r["id"] != id))
        })
        && pass != (risk["status"] == "resolved")
    {
        let mut next = risk.clone();
        next["status"] = json!(if pass { "resolved" } else { "open" });
        next["resolvedAt"] = if pass { json!(time) } else { Value::Null };
        next["updatedAt"] = json!(time);
        replace(d, "risks", &next)?;
        audit(d, a, "update", "risk", &next);
    }
    audit(
        d,
        a,
        "update",
        if table == "qaFindings" {
            "qa-finding-retest"
        } else {
            "test-finding-retest"
        },
        &f,
    );
    rows(d, "actions")[0]["detailsJson"] = f["retests"]
        .as_array()
        .and_then(|h| h.last())
        .cloned()
        .ok_or(ApiError::Internal)?;
    output(&f)
}
