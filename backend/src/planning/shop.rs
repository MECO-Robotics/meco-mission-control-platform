use super::*;
use chrono::{DateTime, Utc};
fn instant(r: &Value, k: &str) -> Result<DateTime<Utc>> {
    text(r, k)?.parse().map_err(|_| Bad("Invalid time."))
}
fn pairing<'a>(d: &'a Collections, t: &Value) -> (&'a Value, Option<&'static str>) {
    let Some(p) = d["machinePairings"]
        .iter()
        .rev()
        .find(|v| v["taskId"] == t["id"])
    else {
        return (&Value::Null, Some("Record an operator pairing first."));
    };
    let issue = if t["status"] == "complete" {
        Some("Task is complete.")
    } else {
        crate::inventory::pairing_issue(d, p).or_else(|| {
            (!find(d, "members", &p["supervisorId"])
                .is_ok_and(|m| matches!(field(m, "role"), "mentor" | "admin")))
            .then_some("An independently qualified mentor is required.")
        })
    };
    (p, issue)
}
fn shares(slot: &Value, p: &Value) -> bool {
    !p.is_null()
        && (slot["machineId"] == p["machineId"]
            || ["operatorId", "mentorId"]
                .iter()
                .any(|k| slot[*k] == p["operatorId"] || slot[*k] == p["supervisorId"]))
}
fn participant(r: &Value, who: &Value, keys: &[&str]) -> bool {
    !who.is_null() && keys.iter().any(|k| r[*k] == who["id"])
}
fn eligible(d: &Collections, task: &Value, who: &Value) -> bool {
    find(d, "projects", &task["projectId"]).is_ok_and(|p| active(who, &p["seasonId"]))
}
fn actor<'a>(d: &'a Collections, t: &Value, user: &Identity) -> (&'a Value, bool) {
    let internal = |s: &str| matches!(s, "student" | "lead" | "mentor" | "admin");
    let elevated = |s: &str| matches!(s, "mentor" | "admin");
    if internal(&user.role)
        && let Ok(m) = find(d, "members", &json!(user.member_id))
        && internal(field(m, "role"))
        && eligible(d, t, m)
    {
        return (m, elevated(&user.role) && elevated(field(m, "role")));
    }
    (&Value::Null, false)
}
fn occupied(r: &Value) -> bool {
    r["withdrawal"].is_null() && instant(&r["booked"], "end").is_ok_and(|end| end > Utc::now())
}
pub(super) async fn read(
    State(s): State<Arc<Store>>,
    Path(key): Path<String>,
    Extension(user): Extension<Identity>,
) -> Result<Json<Value>> {
    let ws = s.read()?;
    let d = &ws.data;
    let task = find(d, "tasks", &json!(key))?;
    let (p, issue) = pairing(d, task);
    let (who, elevated) = actor(d, task, &user);
    let book =
        issue.is_none() && (elevated || participant(p, who, &["operatorId", "supervisorId"]));
    let mut slots = Vec::new();
    for slot in d["shopAppointments"]
        .iter()
        .filter(|r| r["taskId"] == key || occupied(r) && shares(r, p))
    {
        let owner = find(d, "tasks", &slot["taskId"]).ok();
        let valid = owner.is_some_and(|t| {
            let (cur, issue) = pairing(d, t);
            issue.is_none() && cur["id"] == slot["booked"]["pairingId"]
        });
        let mut row = slot.clone();
        row["issue"] = json!(
            (occupied(slot) && !valid)
                .then_some("Pairing changed. Withdraw and rebook before use.")
        );
        row["canWithdraw"] = json!(
            occupied(slot)
                && owner.is_some_and(|t| eligible(d, t, who))
                && (elevated || participant(slot, who, &["actorId", "operatorId", "mentorId"]))
        );
        slots.push(row);
    }
    Ok(Json(
        json!({"canBook":book,"issue":issue,"pairing":p,"slots":slots}),
    ))
}
pub(super) async fn post(
    State(s): State<Arc<Store>>,
    Path(key): Path<String>,
    Extension(user): Extension<Identity>,
    Json(mut cmd): Json<Value>,
) -> Result<Json<Value>> {
    let book = cmd["kind"] == "book";
    if book {
        fields(
            &mut cmd,
            &["kind", "operationId", "pairingId", "start", "end"],
        )?;
        text(&cmd, "pairingId")?;
    } else if cmd["kind"] == "withdraw" {
        fields(
            &mut cmd,
            &["kind", "operationId", "appointmentId", "reason"],
        )?;
        text(&cmd, "appointmentId")?;
        if text(&cmd, "reason")?.chars().count() > 300 {
            return Err(Bad("Reason too long."));
        }
    } else {
        return Err(Bad("Invalid shop command."));
    }
    if text(&cmd, "operationId")?.len() > 150 {
        return Err(Bad("Invalid operation ID."));
    }
    blocking(move||s.mutate(|d|{
 let task=find(d,"tasks",&json!(key))?;
 let (who,elevated)=actor(d,task,&user);
 if who.is_null(){return Err(Forbidden("Active roster membership required."))}
 let saved=item(json!({"saved":true}));
 let op=&cmd["operationId"];
 let existing=&d["shopAppointments"];
 if let Some(prior)=existing.iter().find(|v|&v["id"]==op||&v["withdrawal"]["operationId"]==op){
 let w=&prior["withdrawal"];
 if prior["taskId"]==key&&((book&&prior["actorId"]==who["id"]&&prior["booked"]==cmd)||(!book&&w["actorId"]==who["id"]&&["operationId","appointmentId","reason"].iter().all(|k|w[*k]==cmd[*k]))){return Ok(saved)}
 return Err(Conflict("Operation ID already used."))
 }
 let signature=json!({"actorId":who["id"],"actorName":who["name"],"at":now()});
 if !book{
 let i=existing.iter().position(|r|r["taskId"]==key&&r["id"]==cmd["appointmentId"]).ok_or(Missing)?;
 let row=&existing[i];
 if !elevated&&!participant(row,who,&["operatorId","mentorId","actorId"]){return Err(Forbidden("Only participants or mentors may withdraw."))}
 if !occupied(row){return Err(Conflict("Appointment already withdrawn or finished."))}
 merge(&mut cmd,signature)?;
 rows(d,"shopAppointments")[i]["withdrawal"]=cmd;
 }else{
 let (p,issue)=pairing(d,task);
 if issue.is_some()||p["id"]!=cmd["pairingId"]{return Err(Conflict("Invalid or outdated machine pairing."))}
 if !elevated&&!participant(p,who,&["operatorId","supervisorId"]){return Err(Forbidden("Only participants or mentors may book."))}
 let start=instant(&cmd,"start")?;
 let end=instant(&cmd,"end")?;
 if start<=Utc::now()||end<=start{return Err(Conflict("Choose a future appointment."))}
 for r in existing.iter().filter(|v|v["withdrawal"].is_null()&&shares(v,p)){
 if instant(&r["booked"],"start")?<end&&instant(&r["booked"],"end")?>start{return Err(Conflict("Machine or participant is already booked."))}
 }
 let mut row=json!({"id":op,"taskId":key,"taskTitle":task["title"],"machineId":p["machineId"],"machineName":p["machineName"],"operatorId":p["operatorId"],"operatorName":p["operatorName"],"mentorId":p["supervisorId"],"mentorName":p["supervisorName"],"booked":cmd,"withdrawal":null});
 merge(&mut row,signature)?;
 rows(d,"shopAppointments").push(row);
 }
 Ok(saved)
 })).await.map(Json)
}
