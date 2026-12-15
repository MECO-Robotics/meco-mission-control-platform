use super::*;
use crate::{
    scope::{Scope, Selection},
    store::Workspace,
};
use chrono::{NaiveDate, Utc};
use std::collections::BTreeMap;
pub(super) async fn read(
    State(s): State<Arc<Store>>,
    Query(q): Query<Selection>,
) -> Result<Json<Value>> {
    let ws = s.read()?;
    blocking(move || Ok(Json(build(&ws, &q)))).await
}
fn date(v: &Value, k: &str) -> Option<NaiveDate> {
    let s = v[k].as_str()?;
    s.parse().ok().or_else(|| {
        chrono::DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|d| d.to_utc().date_naive())
    })
}
#[derive(Default)]
struct Load<'a> {
    total: usize,
    overdue: usize,
    blocked: usize,
    qa: usize,
    soon: usize,
    hours: f64,
    remaining: f64,
    preview: Vec<&'a Value>,
    week: f64,
    fortnight: f64,
    month: f64,
    sessions: usize,
}
const STATUSES: [&str; 4] = ["unavailable", "overloaded", "at-risk", "available"];
impl<'a> Load<'a> {
    fn add(&mut self, t: &'a Value, due: NaiveDate, today: NaiveDate) {
        self.total += 1;
        self.overdue += usize::from(due < today);
        self.blocked += usize::from(t["isBlocked"] == true);
        self.qa += usize::from(t["status"] == "waiting-for-qa");
        self.soon += usize::from((0..=7).contains(&(due - today).num_days()));
        self.hours += num(t, "estimatedHours");
        self.remaining += (num(t, "estimatedHours") - num(t, "actualHours")).max(0.);
        if self.preview.len() < 3 {
            self.preview.push(t)
        }
    }
    fn status(&self, planned: f64) -> usize {
        if self.total > 0 && planned <= 0.25 {
            0
        } else if self.overdue >= 3 || self.remaining >= 28. || self.blocked >= 3 && self.total >= 4
        {
            1
        } else if self.overdue >= 1 || self.blocked >= 1 || self.total >= 3 && planned < 4. {
            2
        } else {
            3
        }
    }
}
fn build(ws: &Workspace, q: &Selection) -> Value {
    let today = Utc::now().date_naive();
    let scope = Scope::new(ws, q);
    let d = &ws.data;
    let season = json!(q.season_id);
    let range = d["seasons"].iter().find(|s| s["id"] == season);
    let projects = d["projects"]
        .iter()
        .map(|p| (id(p), field(p, "name")))
        .collect::<HashMap<_, _>>();
    let mut loads = d["members"]
        .iter()
        .filter(|m| season.is_null() || active(m, &season))
        .map(|m| (id(m), (m, Load::default())))
        .collect::<HashMap<_, _>>();
    let mut timeline = BTreeMap::new();
    let mut recent = vec![];
    for a in d["attendanceRecords"].iter() {
        let Some((_, load)) = loads.get_mut(field(a, "memberId")) else {
            continue;
        };
        let Some(day) = date(a, "date") else { continue };
        if day > today
            || q.person_id
                .as_ref()
                .is_some_and(|p| field(a, "memberId") != p)
            || range.is_some_and(|s| {
                date(s, "startDate").is_none_or(|v| day < v)
                    || date(s, "endDate").is_none_or(|v| day > v)
            })
        {
            continue;
        }
        recent.push(a);
        let days = (today - day).num_days();
        if days >= 30 {
            continue;
        }
        let h = num(a, "totalHours");
        load.month += h;
        load.sessions += 1;
        if days < 14 {
            load.fortnight += h
        }
        if days < 7 {
            load.week += h
        }
        let (hours, ids) = timeline.entry(day).or_insert((0., HashSet::new()));
        *hours += h;
        ids.insert(field(a, "memberId"));
    }
    let mut tasks = d["tasks"]
        .iter()
        .filter(|t| t["status"] != "complete" && scope.task(id(t)).is_some())
        .map(|t| (date(t, "dueDate").unwrap_or(NaiveDate::MAX), t))
        .collect::<Vec<_>>();
    tasks.sort_by_cached_key(|(due, t)| {
        (
            *due,
            ["critical", "high", "medium", "low"]
                .iter()
                .position(|k| t["priority"] == *k),
            field(t, "title").to_lowercase(),
        )
    });
    let mut total = Load::default();
    let mut unassigned = 0;
    for (due, t) in tasks {
        total.add(t, due, today);
        let ids = arr(&t["assigneeIds"])
            .iter()
            .chain([&t["ownerId"]])
            .filter_map(Value::as_str)
            .collect::<HashSet<_>>();
        if ids.is_empty() {
            unassigned += 1
        }
        for key in ids {
            if let Some((_, load)) = loads.get_mut(key) {
                load.add(t, due, today)
            }
        }
    }
    let mut members = Vec::new();
    let mut no_plan = 0;
    let mut absent = 0;
    for (m, l) in loads.values() {
        let planned = rounded(num(m, "plannedWeeklyAttendanceHours").max(0.));
        let status = l.status(planned);
        if l.total > 0 && planned <= 0.25 {
            no_plan += 1
        }
        if l.total > 0 && rounded(l.fortnight) <= 0.25 {
            absent += 1
        }
        let top=l.preview.iter().map(|t|json!({"id":t["id"],"title":t["title"],"dueDate":t["dueDate"],"priority":t["priority"],"projectId":t["projectId"],"projectName":projects.get(field(t,"projectId")).unwrap_or(&"Unknown project"),"status":t["status"]})).collect::<Vec<_>>();
        let record = json!({"memberId":m["id"],"memberName":m["name"],"role":m["role"],"activeTaskCount":l.total,"overdueTaskCount":l.overdue,"blockedTaskCount":l.blocked,"waitingForQaTaskCount":l.qa,"dueSoonTaskCount":l.soon,
 "estimatedOpenHours":rounded(l.hours),"remainingOpenHours":rounded(l.remaining),"attendanceHoursLast7Days":rounded(l.week),"attendanceHoursLast14Days":rounded(l.fortnight),"attendanceHoursLast30Days":rounded(l.month),"attendanceSessionsLast30Days":l.sessions,
 "plannedWeeklyAttendanceHours":planned,"plannedAttendanceDays":arr(&m["plannedAttendanceDays"]),"plannedAttendanceNotes":field(m,"plannedAttendanceNotes"),"availabilityStatus":STATUSES[status],"topTasks":top});
        members.push((
            status,
            std::cmp::Reverse(l.overdue),
            std::cmp::Reverse(l.total),
            field(m, "name").to_lowercase(),
            record,
        ));
    }
    members.sort_by(|a, b| (a.0, a.1, a.2, &a.3).cmp(&(b.0, b.1, b.2, &b.3)));
    let members = members.into_iter().map(|v| v.4).collect::<Vec<_>>();
    let sum = |k: &str| rounded(members.iter().map(|m| num(m, k)).sum());
    let summary = json!({"memberCount":members.len(),"activeMemberCount":members.iter().filter(|m|m["activeTaskCount"]!=0).count(),"openTaskCount":total.total,"unassignedTaskCount":unassigned,
 "overdueTaskCount":total.overdue,"blockedTaskCount":total.blocked,"waitingForQaTaskCount":total.qa,"overloadedMemberCount":members.iter().filter(|m|m["availabilityStatus"]=="overloaded").count(),"unavailableMemberCount":members.iter().filter(|m|m["availabilityStatus"]=="unavailable").count(),
 "plannedWeeklyAttendanceHours":sum("plannedWeeklyAttendanceHours"),"attendanceHoursLast14Days":sum("attendanceHoursLast14Days"),"attendanceHoursLast30Days":sum("attendanceHoursLast30Days"),"noPlannedAttendanceWithTasksCount":no_plan,"noRecentAttendanceWithTasksCount":absent});
    recent.sort_by_key(|r| std::cmp::Reverse(field(r, "date")));
    let recent=recent.into_iter().take(30).map(|r|{
 let (m,l)=&loads[field(r,"memberId")];
 json!({"id":r["id"],"memberId":m["id"],"memberName":m["name"],"date":r["date"],"totalHours":r["totalHours"],"activeTaskCount":l.total,"availabilityStatus":STATUSES[l.status(rounded(num(m,"plannedWeeklyAttendanceHours")))]})
 }).collect::<Vec<_>>();
    let timeline=timeline.into_iter().rev().map(|(day,(hours,ids))|json!({"date":day.to_string(),"totalHours":rounded(hours),"memberCount":ids.len()})).collect::<Vec<_>>();
    json!({"summary":summary,"members":members,"attendanceTimeline":timeline,"recentAttendance":recent,"generatedAt":crate::records::now()})
}
