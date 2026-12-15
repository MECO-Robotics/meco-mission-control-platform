mod commands;
mod scope;
mod store;
mod tasks;
#[cfg(test)]
mod tests;

use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, patch},
};
use commands::Command;
use scope::{Scope, Selection};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env,
    path::PathBuf,
    sync::{Arc, PoisonError},
};
use store::Store;
use subtle::ConstantTimeEq;

type Result<T> = std::result::Result<T, ApiError>;

#[derive(Debug)]
enum ApiError {
    Bad(&'static str),
    Conflict(&'static str),
    Missing,
    Internal,
}
impl ApiError {
    fn bad(msg: &'static str) -> Self {
        Self::Bad(msg)
    }
}
impl<T> From<PoisonError<T>> for ApiError {
    fn from(_: PoisonError<T>) -> Self {
        Self::Internal
    }
}
impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        eprintln!("SQLite error: {e}");
        Self::Internal
    }
}
impl From<std::io::Error> for ApiError {
    fn from(e: std::io::Error) -> Self {
        eprintln!("Storage error: {e}");
        Self::Internal
    }
}
impl From<serde_json::Error> for ApiError {
    fn from(e: serde_json::Error) -> Self {
        eprintln!("JSON error: {e}");
        Self::Internal
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::Bad(s) => (StatusCode::BAD_REQUEST, s),
            Self::Conflict(s) => (StatusCode::CONFLICT, s),
            Self::Missing => (StatusCode::NOT_FOUND, "Record not found."),
            Self::Internal => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Workspace operation failed.",
            ),
        };
        (status, Json(json!({"message":message}))).into_response()
    }
}

struct Keys {
    mentor: String,
    reader: Option<String>,
}
impl Keys {
    fn load() -> std::result::Result<Self, &'static str> {
        let mentor = env::var("MC_MENTOR_TOKEN").map_err(|_| "Set MC_MENTOR_TOKEN")?;
        let reader = env::var("MC_READER_TOKEN").ok();
        if reader.as_ref() == Some(&mentor)
            || std::iter::once(&mentor)
                .chain(reader.iter())
                .any(|k| k.len() < 32 || !k.bytes().all(|b| b.is_ascii_graphic()))
        {
            return Err("Set distinct tokens of at least 32 visible ASCII characters.");
        }
        Ok(Self { mentor, reader })
    }
}

async fn authorize(State(keys): State<Arc<Keys>>, request: Request, next: Next) -> Response {
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let matches = |key: &str| bool::from(key.as_bytes().ct_eq(token.as_bytes()));
    if !matches(&keys.mentor) {
        if !keys.reader.as_deref().is_some_and(matches) {
            return (
                StatusCode::UNAUTHORIZED,
                [(header::WWW_AUTHENTICATE, "Bearer")],
                Json(json!({"message":"Authentication required."})),
            )
                .into_response();
        }
        if !matches!(*request.method(), Method::GET | Method::HEAD) {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({"message":"Mentor access required."})),
            )
                .into_response();
        }
    }
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("private, no-store"),
    );
    response
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| ApiError::Internal)?
}

async fn bootstrap(
    State(store): State<Arc<Store>>,
    Query(selection): Query<Selection>,
) -> Result<Response> {
    let ws = store.read()?;
    let body = blocking(move || ws.bootstrap(selection)).await?;
    Ok((
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        Body::from(body),
    )
        .into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    page: Option<usize>,
    page_size: Option<usize>,
}
impl Page {
    fn response(&self, records: Vec<&Value>) -> Value {
        let size = self
            .page_size
            .filter(|s| matches!(s, 15 | 30 | 60))
            .unwrap_or(15);
        let total = records.len();
        let pages = total.div_ceil(size).max(1);
        let page = self.page.unwrap_or(1).clamp(1, pages);
        json!({"items":records[(page-1)*size..total.min(page*size)],"pagination":{
            "page":page,"pageSize":size,"totalItems":total,"totalPages":pages,
            "hasNextPage":page<pages,"hasPreviousPage":page>1}})
    }
}

fn list(name: &'static str) -> axum::routing::MethodRouter<Arc<Store>> {
    get(
        move |State(store): State<Arc<Store>>,
              Query(page): Query<Page>,
              Query(q): Query<Selection>| async move {
            let ws = store.read()?;
            let records = &ws.data[name];
            let result = match name {
                "tasks" => tasks::list(&ws, &q, &page)?,
                "milestones" | "partInstances" => {
                    // Bootstrap adds derived readiness. The collection routes return stored fields.
                    let mut value = page.response(records.iter().collect());
                    for row in value["items"].as_array_mut().ok_or(ApiError::Internal)? {
                        row.as_object_mut()
                            .ok_or(ApiError::Internal)?
                            .remove("readinessStatus");
                    }
                    value
                }
                "manufacturingProcesses" => json!({"items":records.as_ref()}),
                "reports" | "taskDependencies" => {
                    let scope = Scope::new(&ws, &q);
                    page.response(
                        records
                            .iter()
                            .filter(|r| {
                                if name == "reports" {
                                    scope.in_project(r)
                                } else {
                                    scope.dependency(r)
                                }
                            })
                            .collect(),
                    )
                }
                _ => page.response(records.iter().collect()),
            };
            Ok::<_, ApiError>(Json(result))
        },
    )
}

async fn write(
    store: Arc<Store>,
    command: Command,
    status: StatusCode,
) -> Result<impl IntoResponse> {
    let item = blocking(move || store.execute(command)).await?;
    Ok((status, Json(json!({"item":item}))))
}

fn app(store: Arc<Store>, keys: Keys) -> Router {
    let mut api = Router::new().route("/api/bootstrap", get(bootstrap)).route(
        "/api/seasons",
        list("seasons")
            .post(|State(store), Json(v)| write(store, Command::Season(v), StatusCode::CREATED)),
    );
    for (path, name, command) in [
        (
            "/api/projects",
            "projects",
            Command::Project as fn(Option<String>, Value) -> Command,
        ),
        ("/api/workstreams", "workstreams", Command::Workstream),
        (
            "/api/manufacturing/processes",
            "manufacturingProcesses",
            Command::Process,
        ),
    ] {
        api = api
            .route(
                path,
                list(name).post(move |State(store), Json(v)| {
                    write(store, command(None, v), StatusCode::CREATED)
                }),
            )
            .route(
                &format!("{path}/{{id}}"),
                patch(move |State(store), Path(key): Path<String>, Json(v)| {
                    write(store, command(Some(key), v), StatusCode::OK)
                }),
            );
    }
    for (path, name) in [
        ("tasks", "tasks"),
        ("reports", "reports"),
        ("task-dependencies", "taskDependencies"),
        ("members", "members"),
        ("responsible-groups", "responsibleGroups"),
        ("risks", "risks"),
        ("iterations", "designIterations"),
        ("artifacts", "artifacts"),
        ("milestones", "milestones"),
        ("materials", "materials"),
        ("part-definitions", "partDefinitions"),
        ("part-instances", "partInstances"),
    ] {
        api = api.route(&format!("/api/{path}"), list(name));
    }
    api.route_layer(middleware::from_fn_with_state(Arc::new(keys),authorize))
        .layer(DefaultBodyLimit::max(2*1024*1024))
        .route("/health",get(||async{Json(json!({"service":"meco-platform","status":"ok","timestamp":chrono::Utc::now().to_rfc3339()}))}))
        .with_state(store)
}

#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let keys = Keys::load()?;
    let path = env::var_os("MC_DATABASE")
        .map(PathBuf::from)
        .unwrap_or_else(|| "workspace.sqlite".into());
    let seed = env::var_os("MC_BOOTSTRAP_SEED").map(PathBuf::from);
    let store = Store::open(&path, seed.as_deref())
        .map_err(|e| format!("Unable to initialize workspace: {e:?}"))?;
    let port = env::var("MC_PORT")
        .unwrap_or_else(|_| "8090".into())
        .parse::<u16>()?;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    eprintln!("Rust workspace API listening on {}", listener.local_addr()?);
    axum::serve(listener, app(Arc::new(store), keys))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
