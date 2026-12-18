//! Each notebook is its own permission boundary.
#![forbid(unsafe_code)]
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use mira_auth_cookbook::{Db, HttpError, INVALID, MISSING, Mode, User, rows, run};
use serde::{Deserialize, Serialize};
use surrealdb::types::RecordId;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Title {
    title: String,
}

impl Title {
    fn validate(self) -> Result<String, HttpError> {
        if self.title.trim().is_empty() || self.title.len() > 120 {
            return Err(INVALID);
        }
        Ok(self.title)
    }
}

#[derive(Serialize)]
struct Notebook {
    id: String,
    title: String,
}

async fn create(
    State(db): State<Db>,
    User(owner): User,
    Json(input): Json<Title>,
) -> Result<(StatusCode, Json<Notebook>), HttpError> {
    let title = input.validate()?;
    let ids: Vec<String> = rows(
        db.query("CREATE notebook SET owner=$owner,title=$title RETURN VALUE record::id(id)")
            .bind(("owner", owner))
            .bind(("title", title.clone())),
        0,
    )
    .await?;
    let id = ids
        .into_iter()
        .next()
        .ok_or(mira_example_support::database::UNAVAILABLE)?;
    Ok((StatusCode::CREATED, Json(Notebook { id, title })))
}

async fn read(
    State(db): State<Db>,
    User(user): User,
    Path(id): Path<String>,
) -> Result<Json<Notebook>, HttpError> {
    const SQL: &str = "SELECT VALUE title FROM $book
        WHERE owner=$user OR $user IN editors OR $user IN viewers";
    let titles: Vec<String> = rows(
        db.query(SQL)
            .bind(("user", user))
            .bind(("book", RecordId::new("notebook", id.clone()))),
        0,
    )
    .await?;
    Ok(Json(Notebook {
        id,
        title: titles.into_iter().next().ok_or(MISSING)?,
    }))
}

async fn edit(
    State(db): State<Db>,
    User(user): User,
    Path(id): Path<String>,
    Json(input): Json<Title>,
) -> Result<StatusCode, HttpError> {
    let ids: Vec<RecordId> = rows(
        db.query(
            "UPDATE $book SET title=$title WHERE owner=$user OR $user IN editors RETURN VALUE id",
        )
        .bind(("book", RecordId::new("notebook", id)))
        .bind(("user", user))
        .bind(("title", input.validate()?)),
        0,
    )
    .await?;
    changed(ids)
}

fn changed(ids: Vec<RecordId>) -> Result<StatusCode, HttpError> {
    if ids.len() != 1 {
        return Err(MISSING);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Role {
    Viewer,
    Editor,
    Remove,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    username: String,
    role: Role,
}

async fn grant(
    State(db): State<Db>,
    User(owner): User,
    Path(id): Path<String>,
    Json(input): Json<Grant>,
) -> Result<StatusCode, HttpError> {
    // Both role lists change together. Only the immutable owner may grant.
    const SQL: &str = "LET $member=(SELECT VALUE id FROM mira_user
        WHERE username=$name LIMIT 1)[0];
        UPDATE $book SET
        viewers=IF $view { array::union(viewers,[$member]) } ELSE { array::complement(viewers,[$member]) },
        editors=IF $edit { array::union(editors,[$member]) } ELSE { array::complement(editors,[$member]) }
        WHERE owner=$owner AND $member!=NONE AND $member!=$owner
        RETURN VALUE id";
    let ids = rows(
        db.query(SQL)
            .bind(("name", input.username))
            .bind(("owner", owner))
            .bind(("book", RecordId::new("notebook", id)))
            .bind(("view", matches!(input.role, Role::Viewer)))
            .bind(("edit", matches!(input.role, Role::Editor))),
        1,
    )
    .await?;
    changed(ids)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    run(
        "mira_rbac",
        Mode::Password,
        &[("0012_notebooks", include_str!("schema.surql"))],
        |db, accounts| {
            Ok(Router::new()
                .route("/notebooks", post(create))
                .route("/notebooks/{id}", get(read).patch(edit))
                .route("/notebooks/{id}/members", post(grant))
                .with_state(db)
                .merge(accounts))
        },
    )
    .await
}
