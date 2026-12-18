//! Local email fixture. A username maps to exactly one synthetic mailbox.
#![forbid(unsafe_code)]
use axum::{
    Extension, Json, Router,
    extract::{Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
};
use mira_auth_cookbook::{
    DENIED, Db, HttpError, INVALID, Mode, User, digest, rows, run, secret, valid_secret,
};
use mira_example_support::{
    database::{UNAVAILABLE, required_env},
    password_budget,
};
use serde::Deserialize;
use std::{io, path::PathBuf, sync::Arc};
use surrealdb::types::RecordId;
use tokio::{fs, io::AsyncWriteExt, sync::Semaphore};

#[derive(Clone)]
struct Mailbox(PathBuf);

impl Mailbox {
    fn open() -> io::Result<Self> {
        let dir = PathBuf::from(required_env("MIRA_OUTBOX")?);
        let metadata = dir.symlink_metadata()?;
        if !dir.is_absolute() || !metadata.is_dir() {
            return Err(io::Error::other(
                "MIRA_OUTBOX must be an absolute private directory",
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err(io::Error::other("MIRA_OUTBOX must be owner-only"));
            }
        }
        Ok(Self(dir))
    }

    async fn deliver(&self, user: &str, kind: &str, token: &str) -> io::Result<()> {
        if !username(user) {
            return Err(io::Error::other("invalid mailbox"));
        }
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        options.mode(0o600);
        let temporary = self.0.join(secret());
        let mut file = options.open(&temporary).await?;
        let message = format!("To: {user}@example.test\nSubject: {kind}\n\n{token}\n");
        let result = async {
            file.write_all(message.as_bytes()).await?;
            file.flush().await?;
            drop(file);
            fs::rename(&temporary, self.0.join(format!("{user}.{kind}.txt"))).await
        }
        .await;
        if result.is_err() {
            let _ = fs::remove_file(temporary).await;
        }
        result
    }
}

fn username(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-'))
}

async fn send(
    State(db): State<Db>,
    Extension(mail): Extension<Mailbox>,
    User(owner): User,
) -> Result<StatusCode, HttpError> {
    let names: Vec<String> = rows(
        db.query("SELECT VALUE username FROM $owner")
            .bind(("owner", owner.clone())),
        0,
    )
    .await?;
    let name = names.first().ok_or(UNAVAILABLE)?;
    let _permit = password_budget(&db, name).await?;
    let proof = secret();
    const SQL: &str = "UPSERT $delivery
        SET owner=$owner,proof=$hash,deadline=time::now()+15m
        RETURN VALUE id";
    let ids: Vec<RecordId> = rows(
        db.query(SQL)
            .bind(("delivery", RecordId::new("delivery", owner.key.clone())))
            .bind(("owner", owner))
            .bind(("hash", digest(&proof))),
        0,
    )
    .await?;
    if ids.len() != 1 {
        return Err(UNAVAILABLE);
    }
    mail.deliver(name, "verify", &proof)
        .await
        .map_err(|_| UNAVAILABLE)?;
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    token: String,
}

async fn confirm(
    State(db): State<Db>,
    User(owner): User,
    Json(input): Json<Proof>,
) -> Result<StatusCode, HttpError> {
    if !valid_secret(&input.token) {
        return Err(INVALID);
    }
    let ids: Vec<RecordId> = rows(
        db.query(
            "UPDATE delivery SET verified=true,proof=NONE,deadline=NONE
        WHERE owner=$owner AND proof=$hash AND deadline>time::now() RETURN VALUE id",
        )
        .bind(("owner", owner))
        .bind(("hash", digest(&input.token))),
        0,
    )
    .await?;
    if ids.len() != 1 {
        return Err(INVALID);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn verified(State(db): State<Db>, User(owner): User) -> Result<&'static str, HttpError> {
    let ids: Vec<RecordId> = rows(
        db.query("SELECT VALUE id FROM delivery WHERE owner=$owner AND verified")
            .bind(("owner", owner)),
        0,
    )
    .await?;
    if ids.len() != 1 {
        return Err(DENIED);
    }
    Ok("verified")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Address {
    email: String,
}

async fn forgot(
    State(db): State<Db>,
    Extension(mail): Extension<Mailbox>,
    Json(input): Json<Address>,
) -> Result<StatusCode, HttpError> {
    let name = input
        .email
        .strip_suffix("@example.test")
        .filter(|n| username(n))
        .ok_or(INVALID)?;
    let _permit = password_budget(&db, name).await?;
    let proof = secret();
    let ids: Vec<RecordId> = rows(
        db.query(
            "UPDATE delivery SET reset_hash=$hash,reset_until=time::now()+10m
        WHERE verified AND owner.username=$name RETURN VALUE id",
        )
        .bind(("name", name.to_owned()))
        .bind(("hash", digest(&proof))),
        0,
    )
    .await?;
    if ids.len() == 1 && mail.deliver(name, "reset", &proof).await.is_err() {
        // Keep the HTTP response independent of account existence.
        eprintln!("local reset delivery failed");
    }
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replacement {
    token: String,
    password: String,
}

async fn reset(
    State(db): State<Db>,
    Json(input): Json<Replacement>,
) -> Result<StatusCode, HttpError> {
    if !valid_secret(&input.token) || !(12..=256).contains(&input.password.len()) {
        return Err(INVALID);
    }
    let _permit = password_budget(&db, &input.token).await?;
    let ids: Vec<RecordId> = rows(
        db.query(include_str!("reset.surql"))
            .bind(("hash", digest(&input.token)))
            .bind(("password", input.password))
            .bind(("tombstone", digest(&secret()))),
        2,
    )
    .await?;
    if ids.len() != 1 {
        return Err(INVALID);
    }
    Ok(StatusCode::NO_CONTENT)
}

// Serialize outbox updates so a slow first delivery cannot replace a newer one.
async fn gate(
    State(gate): State<Arc<Semaphore>>,
    req: Request,
    next: Next,
) -> Result<Response, HttpError> {
    let _guard = if matches!(req.uri().path(), "/password/forgot" | "/email/send") {
        Some(
            gate.try_acquire()
                .map_err(|_| (StatusCode::TOO_MANY_REQUESTS, "try again shortly"))?,
        )
    } else {
        None
    };
    Ok(next.run(req).await)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    run(
        "mira_recovery",
        Mode::Password,
        &[("0012_delivery", include_str!("schema.surql"))],
        |db, accounts| {
            Ok(Router::new()
                .route("/email/send", post(send))
                .route("/email/verify", post(confirm))
                .route("/verified", get(verified))
                .route("/password/forgot", post(forgot))
                .route("/password/reset", post(reset))
                .layer(Extension(Mailbox::open()?))
                .with_state(db)
                .merge(accounts)
                .layer(middleware::from_fn_with_state(
                    Arc::new(Semaphore::new(1)),
                    gate,
                )))
        },
    )
    .await
}
