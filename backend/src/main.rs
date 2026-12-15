mod auth;
mod cad;
mod commands;
mod drive;
mod events;
mod insights;
mod inventory;
mod planning;
mod programs;
mod readiness;
mod records;
mod scope;
mod store;
mod tasks;
#[cfg(test)]
mod tests;
mod tutorial;

#[cfg(test)]
use auth::Keys;
use auth::{Auth, Identity};
use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{Method, StatusCode, header},
    middleware,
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
use store::{Store, validate_command};

type Result<T> = std::result::Result<T, ApiError>;

#[derive(Debug)]
enum ApiError {
    Bad(&'static str),
    Forbidden(&'static str),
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
            Self::Forbidden(s) => (StatusCode::FORBIDDEN, s),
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
    who: Identity,
    store: Arc<Store>,
    command: Command,
    status: StatusCode,
) -> Result<impl IntoResponse> {
    if !who.is_mentor() {
        return Err(ApiError::Forbidden("Mentor access required."));
    }
    let item = blocking(move || store.mutate(|d| command.apply(d, &who))).await?;
    Ok((status, Json(json!({"item":item}))))
}

#[cfg(test)]
fn app(store: Arc<Store>, keys: Keys) -> Router {
    server(store.clone(), Auth::local(keys, store))
}
fn server(store: Arc<Store>, auth: Arc<Auth>) -> Router {
    use tower_http::cors::CorsLayer;
    let production = env::var("NODE_ENV").as_deref() == Ok("production");
    let cors = CorsLayer::new()
        .allow_credentials(true)
        .allow_origin(
            auth.origins()
                .iter()
                .filter_map(|v| v.parse::<header::HeaderValue>().ok())
                .collect::<Vec<_>>(),
        )
        .allow_methods([
            Method::GET,
            Method::HEAD,
            Method::POST,
            Method::PATCH,
            Method::PUT,
            Method::DELETE,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::HeaderName::from_static("x-csrf-token"),
            header::HeaderName::from_static("x-request-id"),
        ]);
    let mut api = Router::new().route("/api/bootstrap", get(bootstrap)).route(
        "/api/seasons",
        list("seasons").post(|Extension(who), State(store), Json(v)| {
            write(who, store, Command::Season(v), StatusCode::CREATED)
        }),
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
                list(name).post(move |Extension(who), State(store), Json(v)| {
                    write(who, store, command(None, v), StatusCode::CREATED)
                }),
            )
            .route(
                &format!("{path}/{{id}}"),
                patch(
                    move |Extension(who), State(store), Path(key): Path<String>, Json(v)| {
                        write(who, store, command(Some(key), v), StatusCode::OK)
                    },
                ),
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
    let api = api
        .merge(drive::routes())
        .merge(events::routes())
        .merge(insights::routes())
        .merge(cad::routes())
        .merge(programs::routes())
        .merge(planning::routes())
        .merge(tasks::routes())
        .merge(inventory::routes())
        .route("/api/users/me/profile", patch(auth::profile));
    tutorial::routes(api,store)
        .layer(middleware::from_fn_with_state(auth.clone(),auth::authorize))
        .merge(auth::routes(auth))
        .layer(DefaultBodyLimit::max(2*1024*1024))
        .route("/health",get(||async{Json(json!({"service":"meco-platform","status":"ok","timestamp":chrono::Utc::now().to_rfc3339()}))}))
        .layer(cors)
        .layer(middleware::map_response(move |mut response:Response|async move{
            let headers=response.headers_mut();
            for (key,value) in [("x-content-type-options","nosniff"),("x-frame-options","DENY"),("referrer-policy","no-referrer"),("permissions-policy","camera=(), microphone=(), geolocation=()"),("pragma","no-cache")]{
                headers.insert(key,header::HeaderValue::from_static(value));
            }
            if production{headers.insert(header::STRICT_TRANSPORT_SECURITY,header::HeaderValue::from_static("max-age=31536000; includeSubDomains"));}
            response
        }))
}

#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let path = env::var_os("MC_DATABASE")
        .map(PathBuf::from)
        .unwrap_or_else(|| "workspace.sqlite".into());
    let seed = env::var_os("MC_BOOTSTRAP_SEED").map(PathBuf::from);
    let store = Store::open(&path, seed.as_deref())
        .map_err(|e| format!("Unable to initialize workspace: {e:?}"))?;
    let store = Arc::new(store);
    let auth = Auth::open(&path, store.clone())
        .map_err(|e| format!("Unable to initialize authentication: {e:?}"))?;
    let port = env::var("MC_PORT")
        .unwrap_or_else(|_| "8090".into())
        .parse::<u16>()?;
    let host = env::var("MC_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await?;
    eprintln!("Rust workspace API listening on {}", listener.local_addr()?);
    axum::serve(
        listener,
        server(store, auth).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    Ok(())
}
