use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Batch {
    date: String,
    start_offset_minutes: i32,
    current_offset_minutes: i32,
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Entry {
    member_id: String,
    previous_hours: Option<f64>,
    total_hours: f64,
}

pub(super) async fn confirm(
    State(s): State<Arc<Store>>,
    Extension(actor): Extension<Identity>,
    Path(key): Path<String>,
    Json(batch): Json<Batch>,
) -> Result<Json<Value>> {
    blocking(move || s.mutate(|d| apply(d, &actor, &key, batch)))
        .await
        .map(Json)
}

fn apply(d: &mut Collections, actor: &Identity, key: &str, batch: Batch) -> Result<Value> {
    reviewer(actor)?;
    let mut meeting = find(d, "meetings", &json!(key))?.clone();
    let date = batch.date.as_str();
    check_date(&json!(date))?;
    let start = meeting["startAt"]
        .as_str()
        .unwrap_or_else(|| field(&meeting, "date"));
    let season = find(d, "seasons", &meeting["seasonId"])?;
    let offset = |minutes: i32| {
        if !(-720..=840).contains(&minutes) {
            return Err(Bad("Invalid calendar offset."));
        }
        chrono::FixedOffset::east_opt(minutes * 60).ok_or(Bad("Invalid calendar offset."))
    };
    let zone = offset(batch.start_offset_minutes)?;
    let today = chrono::Utc::now()
        .with_timezone(&offset(batch.current_offset_minutes)?)
        .date_naive();
    // Floating wall times already describe the day shown in Schedule.
    let day = match chrono::DateTime::parse_from_rfc3339(start) {
        Ok(instant) => instant.with_timezone(&zone).date_naive().to_string(),
        Err(_) => start.get(..10).unwrap_or_default().to_owned(),
    };
    if day != date
        || date < field(season, "startDate")
        || date > field(season, "endDate")
        || date
            .parse::<chrono::NaiveDate>()
            .map_err(|_| Bad("Invalid attendance date."))?
            > today
    {
        return Err(Bad(
            "Attendance requires a current or past meeting date in its season.",
        ));
    }
    if meeting["date"].as_str().is_some_and(|day| day != date) {
        return Err(Conflict(
            "This meeting has a different calendar day. Check the meeting time zone.",
        ));
    }
    if batch.entries.is_empty() || batch.entries.len() > 500 {
        return Err(Bad("Select 1 to 500 members."));
    }
    // Attendance represents one daily total, even when several meetings share a date.
    let mut daily = HashMap::new();
    for (index, row) in d["attendanceRecords"]
        .iter()
        .enumerate()
        .filter(|(_, row)| row["date"] == date)
    {
        daily
            .entry(field(row, "memberId").to_owned())
            .and_modify(|v| *v = None)
            .or_insert(Some(index));
    }
    let mut seen = HashSet::new();
    let mut changed = vec![];
    for e in batch.entries {
        if !seen.insert(e.member_id.clone())
            || !(0.0..=24.0).contains(&e.total_hours)
            || !active(
                find(d, "members", &json!(e.member_id))?,
                &meeting["seasonId"],
            )
        {
            return Err(Bad("Check attendance hours and season membership."));
        }
        let current = match daily.remove(&e.member_id) {
            Some(None) => return Err(Conflict("Multiple attendance totals exist for that day.")),
            Some(index) => index,
            None => None,
        };
        let hours = current.and_then(|i| d["attendanceRecords"][i]["totalHours"].as_f64());
        if hours == Some(e.total_hours) {
            continue;
        }
        if hours != e.previous_hours {
            return Err(Conflict(
                "Attendance changed. Reload the day before saving.",
            ));
        }
        if let Some(i) = current {
            rows(d, "attendanceRecords")[i]["totalHours"] = json!(e.total_hours);
        } else if e.total_hours > 0.0 {
            rows(d, "attendanceRecords").push(
                json!({"id":uuid(),"memberId":e.member_id,"date":date,"totalHours":e.total_hours}),
            );
        } else {
            return Err(Bad("Enter hours for each new attendee."));
        }
        changed.push(e.member_id);
    }
    if !changed.is_empty() {
        // The first confirmation establishes the calendar date for reviewers in other zones.
        if meeting["date"].is_null() {
            let index = d["meetings"].position(key).ok_or(Missing)?;
            rows(d, "meetings")[index]["date"] = json!(date);
        }
        meeting["memberIds"] = json!(changed);
        audit(d, actor, "update", "meeting", &meeting);
    }
    Ok(json!({"updated":changed.len()}))
}

#[test]
fn daily_totals_are_reviewed_atomic_and_replayable() {
    let store = Store::tutorial().unwrap();
    let ws = store.read().unwrap();
    let mut data = ws.data.clone();
    drop(ws);
    rows(&mut data, "seasons")
        .push(json!({"id":"s","startDate":"2020-01-01","endDate":"2020-12-31"}));
    rows(&mut data, "meetings").push(json!({"id":"m","startAt":"2020-02-02T13:00","seasonId":"s"}));
    for key in ["a", "b"] {
        rows(&mut data, "members").push(json!({"id":key,"seasonId":"s"}));
    }
    let record = |data: &mut Collections, role: &str, entries: Value| {
        let batch = serde_json::from_value(json!({"date":"2020-02-02","startOffsetMinutes":-300,"currentOffsetMinutes":-240,"entries":entries})).unwrap();
        apply(data, &Identity::test(role, None), "m", batch)
    };
    rows(&mut data, "meetings").last_mut().unwrap()["startAt"] = json!("2020-02-03T05:00:00Z");
    let entry = json!([{"memberId":"a","totalHours":2}]);
    assert!(matches!(record(&mut data, "mentor", entry), Err(Bad(_))));
    rows(&mut data, "meetings").last_mut().unwrap()["startAt"] = json!("2020-02-03T00:30:00Z");
    let both = json!([{"memberId":"a","totalHours":2},{"memberId":"b","totalHours":1}]);
    assert!(matches!(
        record(&mut data, "student", both.clone()),
        Err(Forbidden(_))
    ));
    assert_eq!(
        record(&mut data, "mentor", both.clone()).unwrap()["updated"],
        2
    );
    assert_eq!(record(&mut data, "mentor", both).unwrap()["updated"], 0);
    let other_zone = serde_json::from_value(json!({"date":"2020-02-03","startOffsetMinutes":0,"currentOffsetMinutes":0,"entries":[{"memberId":"a","totalHours":2}]})).unwrap();
    assert!(matches!(
        apply(&mut data, &Identity::test("mentor", None), "m", other_zone),
        Err(Conflict(_))
    ));
    let edit = json!([{"memberId":"a","previousHours":2,"totalHours":1.5}]);
    assert!(matches!(
        record(
            &mut data,
            "mentor",
            json!([{"memberId":"b","totalHours":4}])
        ),
        Err(Conflict(_))
    ));
    assert_eq!(record(&mut data, "mentor", edit).unwrap()["updated"], 1);
}
