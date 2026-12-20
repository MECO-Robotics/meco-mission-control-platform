use super::*;
pub(super) use crate::records::*;
pub(super) fn replay(
    d: &Collections,
    kind: &str,
    actor: &str,
    key: &Value,
    body: &Value,
) -> Result<Option<Value>> {
    if key.is_null() {
        return Ok(None);
    }
    let receipt = d["taskOperations"]
        .iter()
        .find(|r| r["kind"] == kind && r["actor"] == actor && r["key"] == *key);
    match receipt {
        Some(r) if r["body"] != *body => Err(Conflict("Operation ID reused with different input.")),
        Some(r) => Ok(Some(r["record"].clone())),
        None => Ok(None),
    }
}
pub(super) fn receipt(
    d: &mut Collections,
    kind: &str,
    actor: &str,
    key: &Value,
    body: &Value,
    id: &Value,
) {
    if !key.is_null() {
        rows(d, "taskOperations")
            .push(json!({"id":uuid(),"kind":kind,"key":key,"actor":actor,"body":body,"record":id}));
    }
}
pub(crate) fn current_order(d: &Collections) -> u64 {
    let mut n = d["reviewClock"]
        .first()
        .and_then(|v| v["order"].as_u64())
        .unwrap_or_default();
    for (table, k) in [
        ("reports", "reviewOrder"),
        ("tasks", "completionScopeReviewOrder"),
        ("testResults", "verificationOrder"),
    ] {
        for r in d[table].iter() {
            n = n.max(r[k].as_u64().unwrap_or_default());
        }
    }
    for table in ["testFindings", "qaFindings"] {
        for v in d[table].iter().flat_map(|v| arr(&v["retests"])) {
            n = n.max(v["verificationOrder"].as_u64().unwrap_or_default())
        }
    }
    n
}
pub(super) fn next_order(d: &mut Collections) -> Result<Value> {
    let n = current_order(d)
        .checked_add(1)
        .filter(|n| *n <= 9_007_199_254_740_991)
        .ok_or(Conflict("No more review orders."))?;
    *rows(d, "reviewClock") = vec![json!({"id":"clock","order":n})].into();
    Ok(json!(n))
}

pub(super) fn validate_extra(name: &str, v: &mut Value) -> Result<()> {
    use std::sync::LazyLock;
    static COMMANDS: LazyLock<Contracts> =
        LazyLock::new(|| contracts(include_str!("commands.json")));
    trim_fields(v);
    if matches!(name, "workLog" | "workLogPatch")
        && let Some(hours) = v["hours"].as_str()
    {
        v["hours"] = json!(
            hours
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or(Bad("Invalid hours."))?
        );
    }
    if !COMMANDS[name].is_valid(v) {
        return Err(Bad("Invalid command payload."));
    }
    Ok(())
}

pub(super) fn approval_member<'a>(d: &Collections, a: &'a Identity) -> Result<&'a str> {
    reviewer(a)?;
    let actor = linked(a)?;
    let member =
        find(d, "members", &json!(actor)).map_err(|_| Forbidden("Linked mentor required."))?;
    if !matches!(member["role"].as_str(), Some("mentor" | "admin")) {
        return Err(Forbidden("Linked mentor required."));
    }
    Ok(actor)
}
