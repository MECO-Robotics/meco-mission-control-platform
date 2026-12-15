use crate::{
    ApiError::Internal,
    Result,
    auth::Identity,
    blocking,
    records::*,
    scope::{field, id},
    store::{Collections, Store, rows},
};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    routing::get,
};
use serde_json::{Value, json};
use std::sync::{Arc, LazyLock};
pub fn routes() -> Router<Arc<Store>> {
    Router::new().route("/api/reports/{id}/drive-evidence", get(read).post(sign))
}
static VALIDATOR: LazyLock<jsonschema::Validator> = LazyLock::new(|| {
    jsonschema::validator_for(
        &serde_json::from_str(include_str!("drive.json")).expect("drive schema"),
    )
    .expect("valid drive command")
});
fn source<'a>(
    d: &'a Collections,
    key: &str,
    user: &Identity,
) -> Result<(&'a Value, Option<&'a Value>)> {
    let report = find(d, "reports", &json!(key))?;
    let project = find(d, "projects", &report["projectId"])?;
    if report["status"] == "draft"
        || !matches!(field(report, "reportType"), "competition" | "practice")
        || project["projectType"] != "robot"
    {
        return Err(Missing);
    }
    let allowed = |s: &str| matches!(s, "student" | "lead" | "mentor" | "admin");
    let member = find(d, "members", &json!(user.member_id)).ok().filter(|m| {
        allowed(&user.role) && allowed(field(m, "role")) && active(m, &project["seasonId"])
    });
    Ok((report, member))
}
fn practice<'a>(d: &'a Collections, review: &'a Value) -> impl Iterator<Item = &'a Value> {
    d["reports"]
        .iter()
        .filter(|r| r["projectId"] == review["projectId"] && r["reportType"] == "practice")
}
fn trials(d: &Collections, review: &Value) -> Vec<Value> {
    let mut out = vec![];
    let Some(decision) = arr(&review["history"])
        .iter()
        .find(|v| v["command"]["kind"] == "decision" && v["priorPracticeIds"].is_array())
    else {
        return out;
    };
    let Ok(signed) = field(decision, "at").parse::<chrono::DateTime<chrono::Utc>>() else {
        return out;
    };
    let now = chrono::Utc::now();
    for r in practice(d, review).filter(|r| {
        r["id"] != review["sourceId"]
            && r["status"] != "draft"
            && !contains(&decision["priorPracticeIds"], &r["id"])
    }) {
        if !field(r, "createdAt")
            .parse::<chrono::DateTime<chrono::Utc>>()
            .is_ok_and(|t| t >= signed && t <= now)
        {
            continue;
        }
        let cmp = &r["practiceComparison"];
        for (i, t) in arr(&cmp["trials"])
            .iter()
            .enumerate()
            .filter(|(_, v)| v["status"] == "measured")
        {
            out.push(json!({"id":r["id"],"trialIndex":i,"reportTitle":r["summary"],"recordedAt":r["createdAt"],"drill":cmp["drill"],"setup":cmp[if t["setup"]=="A"{"setupA"}else{"setupB"}],"metric":cmp["metric"],"unit":cmp["unit"],"value":t["value"]}))
        }
    }
    out
}
fn view(d: &Collections, r: &Value) -> Value {
    let mut value = r.clone();
    value["trials"] = json!(trials(d, r));
    value
}
async fn read(
    State(store): State<Arc<Store>>,
    Path(key): Path<String>,
    Extension(user): Extension<Identity>,
) -> Result<Json<Value>> {
    let ws = store.read()?;
    let d = &ws.data;
    let (report, actor) = source(d, &key, &user)?;
    let reviews = d["driveEvidenceReviews"]
        .iter()
        .filter(|r| r["sourceId"] == key && r["projectId"] == report["projectId"])
        .map(|r| view(d, r))
        .collect::<Vec<_>>();
    Ok(Json(json!({"reviews":reviews,"canWrite":actor.is_some()})))
}
async fn sign(
    State(store): State<Arc<Store>>,
    Path(key): Path<String>,
    Extension(user): Extension<Identity>,
    Json(mut cmd): Json<Value>,
) -> Result<Json<Value>> {
    blocking(move||store.mutate(|d|{
 let (report,actor)=source(d,&key,&user)?;
 let actor=actor.ok_or(Forbidden("An active season member must sign."))?;
 for v in cmd.as_object_mut().ok_or(Bad("Invalid drive signature."))?.values_mut(){if let Some(s)=v.as_str(){*v=json!(s.trim())}}
 if !VALIDATOR.is_valid(&cmd){return Err(Bad("Invalid drive signature."))}
 let table="driveEvidenceReviews";
 for prior in d[table].iter(){
 if let Some(old)=arr(&prior["history"]).iter().find(|e|e["command"]["operationId"]==cmd["operationId"]){
 if prior["sourceId"]==key&&old["actorId"]==actor["id"]&&old["command"]==cmd{return Ok(item(view(d,prior)))}
 return Err(Conflict("Signature already used."))
 }
 }
 let mut entry=json!({"at":now(),"actorId":actor["id"],"actorName":actor["name"],"command":cmd});
 if cmd["kind"]=="align"{
 let review=json!({"id":cmd["operationId"],"projectId":report["projectId"],"sourceId":key,"sourceTitle":report["summary"],"history":[entry]});
 rows(d,table).push(review.clone());
 return Ok(item(view(d,&review)))
 }
 let mut review=find(d,table,&cmd["reviewId"]).map_err(|_|Conflict("Review changed."))?.clone();
 let history=arr(&review["history"]);
 if review["sourceId"]!=key||review["projectId"]!=report["projectId"]||!history.last().is_some_and(|v|v["command"]["operationId"]==cmd["previousId"]){return Err(Conflict("Review changed."))}
 let decided=history.iter().any(|v|v["command"]["kind"]=="decision");
 match field(&cmd,"kind"){
 "mark" if !decided=>{
 let anchor=&history[0]["command"];
 let mapped=cmd["videoMs"].as_i64().ok_or(Internal)?+anchor["logAnchorMs"].as_i64().ok_or(Internal)?-anchor["videoAnchorMs"].as_i64().ok_or(Internal)?;
 if !(0..=86400000).contains(&mapped){return Err(Conflict("Mapped moment outside timeline."))}
 }
 "decision" if !decided=>{
 if unique(&cmd["markerIds"])!=cmd["markerIds"]||arr(&cmd["markerIds"]).iter().any(|key|!history.iter().any(|v|v["command"]["kind"]=="mark"&&&v["command"]["operationId"]==key)){return Err(Conflict("Select distinct signed markers."))}
 entry["priorPracticeIds"]=json!(practice(d,&review).map(id).collect::<Vec<_>>());
 }
 "check" if decided=>{
 if history.iter().any(|v|v["command"]["trialReportId"]==cmd["trialReportId"]&&v["command"]["trialIndex"]==cmd["trialIndex"]){return Err(Conflict("Trial already signed."))}
 let mut trial=trials(d,&review).into_iter().find(|v|v["id"]==cmd["trialReportId"]&&v["trialIndex"]==cmd["trialIndex"]).ok_or(Conflict("Choose a subsequent measured run."))?;
 let fields=trial.as_object_mut().ok_or(Internal)?;
 fields.remove("id");fields.remove("trialIndex");
 trial["reportId"]=cmd["trialReportId"].clone();
 entry["trial"]=trial;
 }
 _=>return Err(Conflict("Invalid drive review transition."))
 }
 review["history"].as_array_mut().ok_or(Internal)?.push(entry);
 replace(d,table,&review)?;
 Ok(item(view(d,&review)))
 })).await.map(Json)
}
