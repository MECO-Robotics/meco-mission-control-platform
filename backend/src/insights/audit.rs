use super::*;
use axum::{
    http::header,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, FixedOffset};
const COLUMNS: &str = "id,timestamp,operation,entityType,entityId,entityLabel,message,changedFields,projectId,projectIds,taskId,subsystemId,actorMemberId,memberIds,requestId";
fn cell(v: &Value) -> String {
    let mut s = if v.is_array() {
        arr(v)
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(";")
    } else {
        v.as_str().unwrap_or_default().to_owned()
    };
    if s.starts_with(['=', '+', '-', '@', '\t', '\r', '\n']) {
        s.insert(0, '\'')
    }
    if s.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}
fn instant(s: &str) -> Result<DateTime<FixedOffset>> {
    DateTime::parse_from_rfc3339(s).map_err(|_| ApiError::Bad("Invalid timestamp."))
}
pub(super) async fn export(
    State(store): State<Arc<Store>>,
    Extension(actor): Extension<Identity>,
    Query(mut filters): Query<HashMap<String, String>>,
) -> Result<Response> {
    if !actor.is_admin() {
        return Err(ApiError::Forbidden("Administrator access required."));
    }
    let format = filters.remove("format").unwrap_or_else(|| "json".into());
    if !matches!(format.as_str(), "json" | "csv")
        || filters.iter().any(|(k, v)| {
            v.trim().is_empty()
                || !matches!(
                    k.as_str(),
                    "seasonId" | "projectId" | "entityType" | "from" | "to"
                )
        })
    {
        return Err(ApiError::Bad("Invalid export filters."));
    }
    let from = filters.get("from").map(|s| instant(s)).transpose()?;
    let to = filters.get("to").map(|s| instant(s)).transpose()?;
    if to.is_some_and(|t| from.is_some_and(|f| f > t)) {
        return Err(ApiError::Bad("Invalid date range."));
    }
    let ws = store.read()?;
    blocking(move || {
        let d = &ws.data;
        let mut projects = HashMap::new();
        for (kind, table) in [
            ("task", "tasks"),
            ("subsystem", "subsystems"),
            ("risk", "risks"),
        ] {
            for r in d[table].iter() {
                projects.insert((kind, id(r)), field(r, "projectId"));
            }
        }
        let season = json!(filters.get("seasonId"));
        let mut entities = HashSet::new();
        for (kind, table) in [
            ("member", "members"),
            ("project", "projects"),
            ("meeting", "meetings"),
            ("milestone", "milestones"),
            ("part-definition", "partDefinitions"),
        ] {
            for r in d[table].iter().filter(|v| active(v, &season)) {
                entities.insert((kind, id(r)));
            }
        }
        let mut actions = d["actions"]
            .iter()
            .filter(|a| {
                let kind = field(a, "entityType");
                let key = field(a, "entityId");
                if filters.get("entityType").is_some_and(|k| k != kind) {
                    return false;
                }
                if (from.is_some() || to.is_some())
                    && !instant(field(a, "timestamp"))
                        .is_ok_and(|t| from.is_none_or(|f| t >= f) && to.is_none_or(|end| t <= end))
                {
                    return false;
                }
                let links = arr(&a["projectIds"])
                    .iter()
                    .filter_map(Value::as_str)
                    .chain([
                        field(a, "projectId"),
                        if kind == "project" { key } else { "" },
                    ])
                    .chain(
                        [
                            ("task", field(a, "taskId")),
                            ("subsystem", field(a, "subsystemId")),
                            (kind, key),
                        ]
                        .into_iter()
                        .filter_map(|k| projects.get(&k).copied()),
                    );
                if filters
                    .get("projectId")
                    .is_some_and(|p| !links.clone().any(|v| v == p))
                {
                    return false;
                }
                season.is_null()
                    || entities.contains(&(kind, key))
                    || kind == "season" && a["entityId"] == season
                    || active(&a["detailsJson"], &season)
                    || links
                        .into_iter()
                        .any(|p| entities.contains(&("project", p)))
                    || kind == "member"
                        && arr(&a["memberIds"])
                            .iter()
                            .filter_map(Value::as_str)
                            .any(|m| entities.contains(&("member", m)))
            })
            .collect::<Vec<_>>();
        actions.sort_by_key(|a| std::cmp::Reverse((field(a, "timestamp"), id(a))));
        if format == "json" {
            return Ok(
                Json(json!({"items":actions,"count":actions.len(),"filters":filters}))
                    .into_response(),
            );
        }
        let mut csv = COLUMNS.to_owned();
        for row in actions {
            csv.push_str("\r\n");
            csv.push_str(
                &COLUMNS
                    .split(',')
                    .map(|k| cell(&row[k]))
                    .collect::<Vec<_>>()
                    .join(","),
            )
        }
        Ok((
            [
                (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"meco-audit-actions.csv\"",
                ),
            ],
            csv,
        )
            .into_response())
    })
    .await
}
