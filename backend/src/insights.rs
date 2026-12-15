mod audit;
mod home;
mod roster;
use crate::{
    ApiError, Result,
    auth::Identity,
    blocking,
    records::{active, arr},
    scope::{field, id},
    store::{Collections, Store},
};
use axum::{
    Extension, Json, Router,
    extract::{Query, State},
    routing::get,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
pub fn routes() -> Router<Arc<Store>> {
    Router::new()
        .route("/api/roster/insights", get(roster::read))
        .route("/api/home", get(home::read))
        .route("/api/metrics", get(read::<false>))
        .route("/api/dashboard", get(read::<true>))
        .route("/api/audit/export", get(audit::export))
}
async fn read<const DASH: bool>(State(store): State<Arc<Store>>) -> Result<Json<Value>> {
    let ws = store.read()?;
    blocking(move || Ok(Json(report(&ws.data, DASH)))).await
}
fn num(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or_default()
}
fn rounded(v: f64) -> f64 {
    (v * 10.).round() / 10.
}
fn ratio(n: f64, count: usize) -> f64 {
    (n * 100. / count.max(1) as f64).round() / 100.
}
#[derive(Default)]
struct Stats<'a> {
    total: usize,
    done: usize,
    qa: usize,
    blocked: usize,
    planned: f64,
    logged: f64,
    passes: HashSet<&'a str>,
}
impl<'a> Stats<'a> {
    fn add(&mut self, t: &Value, hours: f64, passes: &[&'a str]) {
        self.total += 1;
        self.done += usize::from(t["status"] == "complete");
        self.qa += usize::from(t["status"] == "waiting-for-qa");
        self.blocked += usize::from(t["isBlocked"] == true);
        self.planned += num(t, "estimatedHours");
        self.logged += hours;
        self.passes.extend(passes);
    }
    fn metric(&self, row: &Value) -> Value {
        json!({"id":row["id"],"name":row["name"],"taskCount":self.total,"activeTaskCount":self.total-self.done,
 "completeTaskCount":self.done,"waitingForQaCount":self.qa,"blockerCount":self.blocked,
 "plannedHours":rounded(self.planned),"loggedHours":rounded(self.logged),"qaPassCount":self.passes.len(),
 "completionRate":ratio(self.done as f64,self.total)})
    }
}
fn report(d: &Collections, dash: bool) -> Value {
    let mut hours = HashMap::new();
    let mut total = 0.;
    for l in d["workLogs"]
        .iter()
        .filter(|l| l["recordType"] != "reconstructed")
    {
        let h = num(l, "hours");
        total += h;
        *hours.entry(field(l, "taskId")).or_insert(0.) += h;
    }
    let mut passed: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut qa = 0;
    for p in d["reports"].iter().filter(|p| {
        p["reportType"] == "qa"
            && p["result"] == "pass"
            && p["status"] == "reviewed"
            && !p["reviewedById"].is_null()
    }) {
        qa += 1;
        for r in arr(&p["targetRefs"]).iter().filter(|v| v["kind"] == "task") {
            passed.entry(id(r)).or_default().push(id(p))
        }
    }
    let mut all = Stats::default();
    let mut grouped: HashMap<(&str, &str), Stats> = HashMap::new();
    let mut next = Vec::new();
    for t in d["tasks"].iter() {
        let h = hours.get(id(t)).copied().unwrap_or_default();
        let pass = passed.get(id(t)).map_or(&[][..], Vec::as_slice);
        all.add(t, h, &[]);
        for k in ["subsystemIds", "mechanismIds"] {
            for key in arr(&t[k]).iter().filter_map(Value::as_str) {
                grouped.entry((k, key)).or_default().add(t, h, pass)
            }
        }
        if dash
            && t["status"] != "complete"
            && t["isBlocked"] != true
            && t["isWaitingOnDependency"] != true
        {
            next.push(json!({"id":t["id"],"title":t["title"],"status":t["status"],"priority":t["priority"]}))
        }
    }
    let empty = Stats::default();
    if dash {
        let mut summary = json!({"openTasks":all.total-all.done,"waitingForQa":all.qa,"blocked":all.blocked,"trackedHours":total});
        if let Some(m) = d["meetings"].first() {
            summary["nextMeeting"] = m.clone()
        }
        let cards=d["subsystems"].iter().map(|s|{
 let g=grouped.get(&("subsystemIds",id(s))).unwrap_or(&empty);
 let risks=d["risks"].iter().filter(|r|arr(&r["relatedTargets"]).iter().any(|t|t["kind"]=="subsystem"&&id(t)==id(s))).map(|r|&r["title"]).collect::<Vec<_>>();
 json!({"id":s["id"],"name":s["name"],"risks":risks,"completionRate":ratio(g.done as f64,g.total),"activeTasks":g.total-g.done})
 }).collect::<Vec<_>>();
        return json!({"summary":summary,"subsystemCards":cards,"nextTasks":next,"escalations":[]});
    }
    let names = d["subsystems"]
        .iter()
        .map(|s| (id(s), field(s, "name")))
        .collect::<HashMap<_, _>>();
    let metrics = |mechanism: bool| {
        let (table, key, count_key) = if mechanism {
            ("mechanisms", "mechanismIds", "partInstanceCount")
        } else {
            ("subsystems", "subsystemIds", "mechanismCount")
        };
        let mut counts = HashMap::new();
        for r in d[if mechanism {
            "partInstances"
        } else {
            "mechanisms"
        }]
        .iter()
        {
            let parent = if !mechanism {
                field(r, "subsystemId")
            } else if r["location"]["kind"] == "installed" {
                field(&r["location"], "mechanismId")
            } else {
                field(r, "intendedMechanismId")
            };
            *counts.entry(parent).or_insert(0) += 1
        }
        let mut list = d[table]
            .iter()
            .map(|r| {
                let mut v = grouped.get(&(key, id(r))).unwrap_or(&empty).metric(r);
                v[count_key] = json!(counts.get(id(r)).copied().unwrap_or_default());
                if mechanism {
                    v["subsystemId"] = r["subsystemId"].clone();
                    v["subsystemName"] = json!(
                        names
                            .get(field(r, "subsystemId"))
                            .unwrap_or(&"Unknown subsystem")
                    )
                } else {
                    v["projectId"] = r["projectId"].clone()
                }
                v
            })
            .collect::<Vec<_>>();
        list.sort_by(|a, b| {
            num(b, "activeTaskCount")
                .total_cmp(&num(a, "activeTaskCount"))
                .then_with(|| num(b, "blockerCount").total_cmp(&num(a, "blockerCount")))
                .then_with(|| num(a, "completionRate").total_cmp(&num(b, "completionRate")))
                .then_with(|| {
                    field(a, "name")
                        .to_lowercase()
                        .cmp(&field(b, "name").to_lowercase())
                })
        });
        list
    };
    json!({"completionRate":ratio(all.done as f64,all.total),"averageTrackedHoursPerTask":ratio(total,all.total),
 "qaPasses":qa,"deliveredPurchases":d["purchaseItems"].iter().filter(|v|v["orderStatus"]=="delivered").count(),
 "lowStockMaterials":d["materials"].iter().filter(|v|v["onHandQuantity"].is_null()||!v["reorderPoint"].is_null()&&num(v,"onHandQuantity")<=num(v,"reorderPoint")).count(),
 "trackedMaterials":d["materials"].len(),"waitingForQa":all.qa,"blockerCount":all.blocked,"attendanceHours":d["attendanceRecords"].iter().map(|v|num(v,"totalHours")).sum::<f64>(),
 "subsystemMetrics":metrics(false),"mechanismMetrics":metrics(true)})
}
