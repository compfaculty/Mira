#![forbid(unsafe_code)]

use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, Path, RawQuery, State,
        rejection::{JsonRejection, PathRejection},
    },
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Serialize)]
struct Task {
    id: u64,
    title: String,
    description: String,
    completed: bool,
    created_at: u64,
    updated_at: u64,
}

#[derive(Default)]
struct Tasks {
    last_id: u64,
    rows: BTreeMap<u64, Task>,
}
type Store = Arc<Mutex<Tasks>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewTask {
    title: String,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Changes {
    title: Option<String>,
    description: Option<String>,
    completed: Option<bool>,
}

struct Error(StatusCode, &'static str);
const INVALID: Error = Error(StatusCode::UNPROCESSABLE_ENTITY, "invalid task");
const MISSING: Error = Error(StatusCode::NOT_FOUND, "task not found");
const BUSY: Error = Error(StatusCode::SERVICE_UNAVAILABLE, "store unavailable");

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(BTreeMap::from([("error", self.1)]))).into_response()
    }
}

fn lock(store: &Store) -> Result<MutexGuard<'_, Tasks>, Error> {
    store.lock().map_err(|_| BUSY)
}

fn timestamp() -> Result<u64, Error> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| BUSY)
}

fn validate(title: &str, description: &str) -> Result<(), Error> {
    if title.trim().is_empty() || title.len() > 120 || description.len() > 1024 {
        return Err(INVALID);
    }
    Ok(())
}

impl Tasks {
    fn insert(&mut self, input: NewTask) -> Result<Task, Error> {
        validate(&input.title, &input.description)?;
        if self.rows.len() >= 10_000 {
            return Err(BUSY);
        }
        let now = timestamp()?;
        let id = self.last_id.checked_add(1).ok_or(BUSY)?;
        let task = Task {
            id,
            title: input.title.trim().into(),
            description: input.description,
            completed: false,
            created_at: now,
            updated_at: now,
        };
        self.last_id = id;
        self.rows.insert(id, task.clone());
        Ok(task)
    }
}

type Id = Result<Path<u64>, PathRejection>;
fn id(path: Id) -> Result<u64, Error> {
    path.map(|Path(n)| n)
        .map_err(|_| Error(StatusCode::BAD_REQUEST, "invalid id"))
}

async fn list(
    State(store): State<Store>,
    RawQuery(query): RawQuery,
) -> Result<Json<Vec<Task>>, Error> {
    const BAD: Error = Error(
        StatusCode::BAD_REQUEST,
        "expected offset, limit (1-100) or completed",
    );
    let mut offset = None;
    let mut limit = None;
    let mut completed = None;
    for (key, value) in form_urlencoded::parse(query.as_deref().unwrap_or_default().as_bytes()) {
        match key.as_ref() {
            "offset" if offset.is_none() => offset = Some(value.parse::<usize>().map_err(|_| BAD)?),
            "limit" if limit.is_none() => limit = Some(value.parse::<usize>().map_err(|_| BAD)?),
            "completed" if completed.is_none() => {
                completed = Some(value.parse::<bool>().map_err(|_| BAD)?)
            }
            _ => return Err(BAD),
        }
    }
    let limit = limit.unwrap_or(20);
    if !(1..=100).contains(&limit) {
        return Err(BAD);
    }
    Ok(Json(
        lock(&store)?
            .rows
            .values()
            .filter(|t| completed.is_none_or(|b| t.completed == b))
            .skip(offset.unwrap_or(0))
            .take(limit)
            .cloned()
            .collect(),
    ))
}

async fn read(State(store): State<Store>, path: Id) -> Result<Json<Task>, Error> {
    lock(&store)?
        .rows
        .get(&id(path)?)
        .cloned()
        .map(Json)
        .ok_or(MISSING)
}
fn body<T>(input: Result<Json<T>, JsonRejection>) -> Result<T, Error> {
    input
        .map(|Json(v)| v)
        .map_err(|e| Error(e.status(), "invalid JSON request"))
}
async fn create(
    State(store): State<Store>,
    input: Result<Json<NewTask>, JsonRejection>,
) -> Result<impl IntoResponse, Error> {
    let task = lock(&store)?.insert(body(input)?)?;
    Ok((
        StatusCode::CREATED,
        [(header::LOCATION, format!("/api/v1/tasks/{}", task.id))],
        Json(task),
    ))
}
async fn update(
    State(store): State<Store>,
    path: Id,
    input: Result<Json<Changes>, JsonRejection>,
) -> Result<Json<Task>, Error> {
    let patch = body(input)?;
    if patch.title.is_none() && patch.description.is_none() && patch.completed.is_none() {
        return Err(INVALID);
    }
    let mut tasks = lock(&store)?;
    let task = tasks.rows.get_mut(&id(path)?).ok_or(MISSING)?;
    let title = patch.title.as_deref().unwrap_or(&task.title);
    let description = patch
        .description
        .unwrap_or_else(|| task.description.clone());
    validate(title, &description)?;
    task.updated_at = timestamp()?;
    task.title = title.trim().into();
    task.description = description;
    if let Some(value) = patch.completed {
        task.completed = value;
    }
    Ok(Json(task.clone()))
}
async fn remove(State(store): State<Store>, path: Id) -> Result<StatusCode, Error> {
    lock(&store)?
        .rows
        .remove(&id(path)?)
        .map(|_| StatusCode::NO_CONTENT)
        .ok_or(MISSING)
}

fn app(tasks: Tasks) -> Router {
    let api = Router::new()
        .route("/api/v1/tasks", get(list).post(create))
        .route("/api/v1/tasks/{id}", get(read).patch(update).delete(remove))
        .layer(DefaultBodyLimit::max(8192))
        .with_state(Arc::new(Mutex::new(tasks)));
    mira::router().merge(api)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    let server = mira::Server::from_env()?;
    if !server.is_loopback() {
        return Err(io::Error::other(
            "this unauthenticated demo requires loopback",
        ));
    }
    let mut tasks = Tasks::default();
    for title in ["Read the Mira guide", "Write a route test"] {
        tasks
            .insert(NewTask {
                title: title.into(),
                description: String::new(),
            })
            .map_err(|_| io::Error::other("cannot seed tasks"))?;
    }
    server.serve_with_graceful_shutdown(app(tasks)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;
    async fn call(app: &Router, method: &str, path: &str, input: &str, status: u16) -> Value {
        let req = Request::builder()
            .method(method)
            .uri(format!("/api/v1/tasks{path}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(input.to_owned()))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), status);
        let data = to_bytes(res.into_body(), 8192).await.unwrap();
        if data.is_empty() {
            return Value::Null;
        }
        let v: Value = serde_json::from_slice(&data).unwrap();
        if status >= 400 {
            assert!(v["error"].is_string())
        }
        v
    }
    #[tokio::test]
    async fn lifecycle() {
        let app = app(Tasks::default());
        for id in 1..=2 {
            assert_eq!(
                call(&app, "POST", "", r#"{"title":" Test "}"#, 201).await["id"],
                id
            )
        }
        assert_eq!(
            call(&app, "GET", "?offset=1&limit=1", "", 200).await[0]["id"],
            2
        );
        let (a, b) = (app.clone(), app.clone());
        let one =
            tokio::spawn(
                async move { call(&a, "PATCH", "/1", r#"{"completed":true}"#, 200).await },
            );
        let two =
            tokio::spawn(async move { call(&b, "PATCH", "/1", r#"{"title":"New"}"#, 200).await });
        one.await.unwrap();
        two.await.unwrap();
        let task = call(&app, "GET", "/1", "", 200).await;
        assert_eq!(task["title"], "New");
        assert_eq!(
            call(&app, "GET", "?completed=true", "", 200).await,
            json!([task])
        );
        call(&app, "DELETE", "/1", "", 204).await;
        call(&app, "GET", "/1", "", 404).await;
    }
    #[tokio::test]
    async fn rejects_bad_requests() {
        let app = app(Tasks::default());
        for q in [
            "?limit=0",
            "?limit=101",
            "?offset=-1",
            "?completed=1",
            "?limit=1&limit=2",
            "/bad",
        ] {
            call(&app, "GET", q, "", 400).await;
        }
        call(&app, "POST", "", "{", 400).await;
        call(&app, "POST", "", r#"{"title":" "}"#, 422).await;
        call(&app, "POST", "", r#"{"title":"x","id":4}"#, 422).await;
        call(&app, "PATCH", "/1", "{}", 422).await;
        assert_eq!(call(&app, "GET", "", "", 200).await, json!([]));
    }
}
