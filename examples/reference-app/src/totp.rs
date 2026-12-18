use std::{io, time::SystemTime};

use aws_lc_rs::aead::{AES_256_GCM, Aad, Nonce, RandomizedNonceKey};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use qrcode::{QrCode, render::svg};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use surrealdb::types::{RecordId, SurrealValue, ToSql};
use totp_rs::{Algorithm, Builder, Totp};
use zeroize::{Zeroize, Zeroizing};

use crate::{
    database::{self, HttpError, UNAVAILABLE},
    sessions::{
        self, LoginState, PasswordAttemptError, SessionAccess, SessionResponse, UNAUTHORIZED,
    },
};

const NO_ENROLLMENT: HttpError = (
    StatusCode::CONFLICT,
    "enrollment unavailable or attempts exhausted",
);
const INVALID_CODE: HttpError = (
    StatusCode::UNPROCESSABLE_ENTITY,
    "invalid authenticator code",
);
const INVALID_RECOVERY_CODE: HttpError =
    (StatusCode::UNPROCESSABLE_ENTITY, "invalid recovery code");
const MAX_ATTEMPTS: i64 = 5;
const RECOVERY_COUNT: usize = 8;
const RECOVERY_BYTES: usize = 16;
const SECRET_BYTES: usize = 20;
const NONCE_BYTES: usize = 12;
const SEALED_BYTES: usize = NONCE_BYTES + SECRET_BYTES + 16;

const START: &str = "
BEGIN;
LET $verified = SELECT VALUE verified_at FROM ONLY $factor;
LET $live = SELECT VALUE token_hash FROM ONLY $session_id WHERE expires_at > time::now();
IF $verified = NONE AND $live = $token_hash {
    UPSERT ONLY $factor SET ciphertext = $ciphertext, enrollment_id = $enrollment_id,
        session_hash = $token_hash, expires_at = time::now() + 5m, attempts = 0;
    true
} ELSE { false };
COMMIT;";
const START_DECISION: usize = 3;

const RESERVE_ATTEMPT: &str = "
UPDATE $factor SET attempts += 1
WHERE verified_at = NONE AND enrollment_id = $enrollment_id AND session_hash = $token_hash
    AND expires_at > time::now() AND attempts < $max_attempts
    AND (SELECT VALUE token_hash FROM ONLY $session_id WHERE expires_at > time::now()) = $token_hash
RETURN VALUE ciphertext;";

const ACTIVATE: &str = "
UPDATE $factor SET verified_at = time::now(), last_step = $step,
    session_hash = NONE, expires_at = NONE, recovery_hashes = $recovery_hashes
WHERE verified_at = NONE AND enrollment_id = $enrollment_id AND session_hash = $token_hash
    AND expires_at > time::now()
    AND (SELECT VALUE token_hash FROM ONLY $session_id WHERE expires_at > time::now()) = $token_hash
RETURN VALUE id;";

const RESERVE_LOGIN_ATTEMPT: &str = "
UPDATE mira_session SET pending_attempts += 1
WHERE token_hash = $token_hash AND expires_at > time::now() AND owner.id != NONE
    AND pending_attempts != NONE AND pending_attempts < $max_attempts
RETURN owner, totp_enrollment_id;";

// Credential consumption and session rotation must commit together. Concurrent
// verification, logout, or replacement login can conflict with these writes.
const COMPLETE_LOGIN: &str = "
BEGIN;
LET $pending_hash = SELECT VALUE token_hash FROM ONLY $session_id
    WHERE expires_at > time::now() AND pending_attempts != NONE
        AND totp_enrollment_id = $enrollment_id AND owner.id != NONE;
IF $pending_hash = $token_hash {
    LET $consumed = IF $recovery_hash != NONE {
        UPDATE ONLY $factor SET recovery_hashes = array::complement(recovery_hashes, [$recovery_hash])
            WHERE verified_at != NONE AND enrollment_id = $enrollment_id
                AND recovery_hashes CONTAINS $recovery_hash
            RETURN VALUE id
    } ELSE {
        UPDATE ONLY $factor SET last_step = $step
            WHERE verified_at != NONE AND enrollment_id = $enrollment_id AND last_step < $step
            RETURN VALUE id
    };
    IF $consumed != NONE {
        UPDATE ONLY $session_id SET token_hash = $new_hash, pending_attempts = NONE,
            expires_at = time::now() + 30m;
        IF $recovery_hash != NONE {
            CREATE mira_recovery_event SET owner = $owner, occurred_at = time::now() RETURN NONE;
        };
        true
    } ELSE { false }
} ELSE { false };
COMMIT;";
const COMPLETE_DECISION: usize = 2;

// Deletion uses the same factor and session records as sign-in completion.
// A concurrent sign-in or replacement of the cookie cannot commit both writes.
const RESET: &str = "
BEGIN;
LET $live_hash = SELECT VALUE token_hash FROM ONLY $session_id
    WHERE expires_at > time::now() AND totp_enrollment_id = $enrollment_id AND owner = $owner;
IF $live_hash = $token_hash {
    LET $removed_factor = DELETE ONLY $factor
        WHERE verified_at != NONE AND enrollment_id = $enrollment_id
            AND (IF $recovery_hash != NONE { recovery_hashes CONTAINS $recovery_hash }
                 ELSE { last_step < $step })
        RETURN BEFORE;
    IF $removed_factor != NONE {
        LET $removed_session = DELETE ONLY $session_id RETURN BEFORE;
        IF $removed_session = NONE { THROW 'factor reset could not revoke the session'; };
        CREATE mira_factor_reset_event SET owner = $owner, occurred_at = time::now() RETURN NONE;
        true
    } ELSE { false }
} ELSE { false };
COMMIT;";
const RESET_DECISION: usize = 2;

pub(super) struct EnrollmentKey(RandomizedNonceKey);

impl EnrollmentKey {
    pub(super) fn from_env() -> io::Result<Self> {
        let value = Zeroizing::new(database::required_env("MIRA_REFERENCE_TOTP_KEY")?);
        let mut key = Zeroizing::new([0u8; 32]);
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "MIRA_REFERENCE_TOTP_KEY must encode a 32-byte key in hex",
            )
        };
        hex::decode_to_slice(value.as_bytes(), key.as_mut()).map_err(|_| invalid())?;
        RandomizedNonceKey::new(&AES_256_GCM, key.as_ref())
            .map(Self)
            .map_err(|_| invalid())
    }

    fn seal(&self, secret: &[u8; SECRET_BYTES], context: &str) -> Result<String, HttpError> {
        let mut ciphertext = Zeroizing::new(Vec::with_capacity(SECRET_BYTES + 16));
        ciphertext.extend_from_slice(secret);
        let nonce = self
            .0
            .seal_in_place_append_tag(Aad::from(context), &mut *ciphertext)
            .map_err(|_| UNAVAILABLE)?;
        let mut sealed = [0u8; SEALED_BYTES];
        sealed[..NONCE_BYTES].copy_from_slice(nonce.as_ref());
        sealed[NONCE_BYTES..].copy_from_slice(&ciphertext);
        Ok(hex::encode(sealed))
    }

    fn open(
        &self,
        encoded: &str,
        context: &str,
    ) -> Result<Zeroizing<[u8; SECRET_BYTES]>, HttpError> {
        let mut sealed = Zeroizing::new([0u8; SEALED_BYTES]);
        hex::decode_to_slice(encoded, sealed.as_mut()).map_err(|_| UNAVAILABLE)?;
        let (nonce, secret) = sealed.split_at_mut(NONCE_BYTES);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| UNAVAILABLE)?;
        let plaintext = self
            .0
            .open_in_place(nonce, Aad::from(context), secret)
            .map_err(|_| UNAVAILABLE)?;
        let mut decrypted = Zeroizing::new([0u8; SECRET_BYTES]);
        decrypted.copy_from_slice(plaintext);
        Ok(decrypted)
    }
}

struct Enrollment {
    owner: RecordId,
    factor: RecordId,
    session: RecordId,
    token_hash: String,
}

impl Enrollment {
    async fn authenticate(state: &LoginState, headers: &HeaderMap) -> Result<Self, HttpError> {
        let token_hash = state
            .cookies
            .digest_from_headers(headers)?
            .ok_or(UNAUTHORIZED)?;
        let owner =
            sessions::owner_for_token(&state.db, token_hash.clone(), SessionAccess::Application)
                .await?;
        let factor = RecordId::new("mira_totp", owner.key.clone());
        let session = RecordId::new("mira_session", owner.key.clone());
        Ok(Self {
            owner,
            factor,
            session,
            token_hash,
        })
    }
}

fn context(owner: &RecordId, enrollment_id: &str) -> String {
    format!("mira-reference-totp-v1:{enrollment_id}:{}", owner.to_sql())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StartInput {
    password: String,
}

#[derive(Serialize)]
pub(super) struct Setup {
    enrollment_id: String,
    setup_key: String,
    qr_svg: String,
}

async fn verify_account_password(
    state: &LoginState,
    owner: &RecordId,
    password: String,
) -> Result<String, PasswordAttemptError> {
    let mut identity = database::request(
        state
            .db
            .query("SELECT VALUE username FROM ONLY $owner")
            .bind(("owner", owner.clone())),
    )
    .await?;
    // Use the stored username so all password routes charge the same bucket.
    let username: String = identity
        .take::<Option<String>>(0)
        .map_err(|_| UNAVAILABLE)?
        .ok_or(UNAUTHORIZED)?;
    let _permit = state.limit_password_attempt(&username).await?;
    let mut response = database::request(
        state
            .db
            .query(
                "SELECT VALUE crypto::argon2::compare(password_hash, $password)
                 FROM ONLY $owner WHERE username = $username",
            )
            .bind(("owner", owner.clone()))
            .bind(("username", username.clone()))
            .bind(("password", password)),
    )
    .await?;
    if response.take::<Option<bool>>(0).map_err(|_| UNAVAILABLE)? != Some(true) {
        return Err(UNAUTHORIZED.into());
    }
    Ok(username)
}

pub(super) async fn start(
    State(state): State<LoginState>,
    headers: HeaderMap,
    Json(input): Json<StartInput>,
) -> Result<(StatusCode, Json<Setup>), PasswordAttemptError> {
    let enrollment = Enrollment::authenticate(&state, &headers).await?;
    if input.password.is_empty() || input.password.len() > 256 {
        return Err(UNAUTHORIZED.into());
    }
    let username = verify_account_password(&state, &enrollment.owner, input.password).await?;

    let mut secret = Zeroizing::new([0u8; SECRET_BYTES]);
    aws_lc_rs::rand::fill(secret.as_mut()).map_err(|_| UNAVAILABLE)?;
    let code = authenticator(secret.as_slice(), &username)?;
    let uri = Zeroizing::new(code.to_url().map_err(|_| UNAVAILABLE)?);
    let qr_svg = QrCode::new(uri.as_bytes())
        .map_err(|_| UNAVAILABLE)?
        .render::<svg::Color<'_>>()
        .min_dimensions(240, 240)
        .build();
    let mut id = [0u8; 16];
    aws_lc_rs::rand::fill(&mut id).map_err(|_| UNAVAILABLE)?;
    let enrollment_id = hex::encode(id);
    let ciphertext = state
        .enrollment_key
        .as_deref()
        .ok_or(UNAVAILABLE)?
        .seal(&secret, &context(&enrollment.owner, &enrollment_id))?;
    let mut response = database::request(
        state
            .db
            .query(START)
            .bind(("factor", enrollment.factor))
            .bind(("session_id", enrollment.session))
            .bind(("token_hash", enrollment.token_hash))
            .bind(("ciphertext", ciphertext))
            .bind(("enrollment_id", enrollment_id.clone())),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;
    if response
        .take::<Option<bool>>(START_DECISION)
        .map_err(|_| UNAVAILABLE)?
        != Some(true)
    {
        return Err(NO_ENROLLMENT.into());
    }
    Ok((
        StatusCode::CREATED,
        Json(Setup {
            enrollment_id,
            setup_key: code.secret().to_base32(),
            qr_svg,
        }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ConfirmInput {
    enrollment_id: String,
    code: String,
}

#[derive(Serialize)]
pub(super) struct RecoveryCodes {
    recovery_codes: Vec<String>,
}

impl Drop for RecoveryCodes {
    fn drop(&mut self) {
        self.recovery_codes.zeroize();
    }
}

impl RecoveryCodes {
    fn issue() -> Result<(Self, Vec<String>), HttpError> {
        let mut codes = Self {
            recovery_codes: Vec::with_capacity(RECOVERY_COUNT),
        };
        let mut hashes = Vec::with_capacity(RECOVERY_COUNT);
        for _ in 0..RECOVERY_COUNT {
            let mut bytes = Zeroizing::new([0u8; RECOVERY_BYTES]);
            aws_lc_rs::rand::fill(bytes.as_mut()).map_err(|_| UNAVAILABLE)?;
            let code = hex::encode(bytes.as_ref());
            let hash = recovery_digest(&code);
            codes.recovery_codes.push(code);
            if hashes.contains(&hash) {
                return Err(UNAVAILABLE);
            }
            hashes.push(hash);
        }
        Ok((codes, hashes))
    }
}

fn recovery_digest(code: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(b"mira-reference-recovery-v1:");
    digest.update(code.as_bytes());
    hex::encode(digest.finalize())
}

pub(super) async fn confirm(
    State(state): State<LoginState>,
    headers: HeaderMap,
    Json(input): Json<ConfirmInput>,
) -> Result<Json<RecoveryCodes>, HttpError> {
    let enrollment = Enrollment::authenticate(&state, &headers).await?;
    if input.enrollment_id.len() != 32
        || !input
            .enrollment_id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(NO_ENROLLMENT);
    }
    let mut response = database::request(
        state
            .db
            .query(RESERVE_ATTEMPT)
            .bind(("factor", enrollment.factor.clone()))
            .bind(("session_id", enrollment.session.clone()))
            .bind(("token_hash", enrollment.token_hash.clone()))
            .bind(("enrollment_id", input.enrollment_id.clone()))
            .bind(("max_attempts", MAX_ATTEMPTS)),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;
    let ciphertexts: Vec<String> = response.take(0).map_err(|_| UNAVAILABLE)?;
    let ciphertext = ciphertexts.into_iter().next().ok_or(NO_ENROLLMENT)?;
    let step = accepted_step(
        state.enrollment_key.as_deref().ok_or(UNAVAILABLE)?,
        &ciphertext,
        &enrollment.owner,
        &input.enrollment_id,
        &input.code,
    )?;
    let (codes, hashes) = RecoveryCodes::issue()?;
    let mut response = database::request(
        state
            .db
            .query(ACTIVATE)
            .bind(("factor", enrollment.factor))
            .bind(("session_id", enrollment.session))
            .bind(("token_hash", enrollment.token_hash))
            .bind(("enrollment_id", input.enrollment_id))
            .bind(("recovery_hashes", hashes))
            .bind(("step", step)),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;
    let updated: Vec<RecordId> = response.take(0).map_err(|_| UNAVAILABLE)?;
    if updated.is_empty() {
        return Err(NO_ENROLLMENT);
    }
    Ok(Json(codes))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LoginInput {
    code: String,
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct PendingSession {
    owner: RecordId,
    totp_enrollment_id: String,
}

pub(super) async fn verify_login(
    State(state): State<LoginState>,
    headers: HeaderMap,
    Json(input): Json<LoginInput>,
) -> Result<SessionResponse, HttpError> {
    let token_hash = state
        .cookies
        .digest_from_headers(&headers)?
        .ok_or(UNAUTHORIZED)?;
    let pending = reserve_login_attempt(&state, &token_hash).await?;
    let step = load_step(
        &state,
        &pending.owner,
        &pending.totp_enrollment_id,
        &input.code,
    )
    .await?;
    complete_login(&state, pending, token_hash, SecondFactor::Totp(step)).await
}

async fn load_step(
    state: &LoginState,
    owner: &RecordId,
    enrollment_id: &str,
    code: &str,
) -> Result<i64, HttpError> {
    let factor = RecordId::new("mira_totp", owner.key.clone());
    let mut response = database::request(
        state
            .db
            .query(
                "SELECT VALUE ciphertext FROM ONLY $factor
                 WHERE verified_at != NONE AND enrollment_id = $enrollment_id",
            )
            .bind(("factor", factor))
            .bind(("enrollment_id", enrollment_id.to_owned())),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;
    let ciphertext: Option<String> = response.take(0).map_err(|_| UNAVAILABLE)?;
    accepted_step(
        state.enrollment_key.as_deref().ok_or(UNAVAILABLE)?,
        &ciphertext.ok_or(UNAUTHORIZED)?,
        owner,
        enrollment_id,
        code,
    )
}

pub(super) async fn recover_login(
    State(state): State<LoginState>,
    headers: HeaderMap,
    Json(input): Json<LoginInput>,
) -> Result<SessionResponse, HttpError> {
    let code = Zeroizing::new(input.code);
    let token_hash = state
        .cookies
        .digest_from_headers(&headers)?
        .ok_or(UNAUTHORIZED)?;
    let pending = reserve_login_attempt(&state, &token_hash).await?;
    complete_login(&state, pending, token_hash, recovery_proof(&code)?).await
}

fn recovery_proof(code: &str) -> Result<SecondFactor, HttpError> {
    if code.len() != RECOVERY_BYTES * 2
        || !code
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(INVALID_RECOVERY_CODE);
    }
    Ok(SecondFactor::Recovery(recovery_digest(code)))
}

async fn reserve_login_attempt(
    state: &LoginState,
    token_hash: &str,
) -> Result<PendingSession, HttpError> {
    let mut response = database::request(
        state
            .db
            .query(RESERVE_LOGIN_ATTEMPT)
            .bind(("token_hash", token_hash.to_owned()))
            .bind(("max_attempts", MAX_ATTEMPTS)),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;
    let pending: Vec<PendingSession> = response.take(0).map_err(|_| UNAVAILABLE)?;
    pending.into_iter().next().ok_or(UNAUTHORIZED)
}

enum SecondFactor {
    Totp(i64),
    Recovery(String),
}

impl SecondFactor {
    fn into_parts(self) -> (Option<i64>, Option<String>, HttpError) {
        match self {
            Self::Totp(step) => (Some(step), None, INVALID_CODE),
            Self::Recovery(hash) => (None, Some(hash), INVALID_RECOVERY_CODE),
        }
    }
}

async fn complete_login(
    state: &LoginState,
    pending: PendingSession,
    token_hash: String,
    proof: SecondFactor,
) -> Result<SessionResponse, HttpError> {
    let (step, recovery_hash, invalid) = proof.into_parts();
    let factor = RecordId::new("mira_totp", pending.owner.key.clone());
    let session = RecordId::new("mira_session", pending.owner.key.clone());
    let (token, new_hash) = state.cookies.new_token();
    let mut response = database::request(
        state
            .db
            .query(COMPLETE_LOGIN)
            .bind(("factor", factor))
            .bind(("session_id", session))
            .bind(("owner", pending.owner))
            .bind(("enrollment_id", pending.totp_enrollment_id))
            .bind(("token_hash", token_hash))
            .bind(("new_hash", new_hash))
            .bind(("step", step))
            .bind(("recovery_hash", recovery_hash)),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;
    if response
        .take::<Option<bool>>(COMPLETE_DECISION)
        .map_err(|_| UNAVAILABLE)?
        != Some(true)
    {
        return Err(invalid);
    }
    state.cookies.issue(StatusCode::NO_CONTENT, &token, 1800)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ResetInput {
    password: String,
    totp_code: Option<String>,
    recovery_code: Option<String>,
}

enum ResetCode {
    Totp(String),
    Recovery(Zeroizing<String>),
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct ResetSession {
    owner: RecordId,
    totp_enrollment_id: String,
    pending_attempts: Option<i64>,
}

pub(super) async fn reset(
    State(state): State<LoginState>,
    headers: HeaderMap,
    Json(input): Json<ResetInput>,
) -> Result<SessionResponse, PasswordAttemptError> {
    let recovery_code = input.recovery_code.map(Zeroizing::new);
    let token_hash = state
        .cookies
        .digest_from_headers(&headers)?
        .ok_or(UNAUTHORIZED)?;
    if input.password.is_empty() || input.password.len() > 256 {
        return Err(UNAUTHORIZED.into());
    }
    let code = match (input.totp_code, recovery_code) {
        (Some(code), None) => ResetCode::Totp(code),
        (None, Some(code)) => ResetCode::Recovery(code),
        _ => return Err((StatusCode::BAD_REQUEST, "provide one second-factor code").into()),
    };
    let mut response = database::request(
        state
            .db
            .query(
                "SELECT owner, totp_enrollment_id, pending_attempts FROM mira_session
                 WHERE token_hash = $token_hash AND expires_at > time::now()
                    AND totp_enrollment_id != NONE AND owner.id != NONE LIMIT 1",
            )
            .bind(("token_hash", token_hash.clone())),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;
    let sessions: Vec<ResetSession> = response.take(0).map_err(|_| UNAVAILABLE)?;
    let session = sessions.into_iter().next().ok_or(UNAUTHORIZED)?;
    verify_account_password(&state, &session.owner, input.password).await?;
    if session.pending_attempts.is_some() {
        reserve_login_attempt(&state, &token_hash).await?;
    }
    let proof = match code {
        ResetCode::Recovery(code) => recovery_proof(&code)?,
        ResetCode::Totp(code) => SecondFactor::Totp(
            load_step(&state, &session.owner, &session.totp_enrollment_id, &code).await?,
        ),
    };
    let (step, recovery_hash, invalid) = proof.into_parts();
    let factor = RecordId::new("mira_totp", session.owner.key.clone());
    let session_id = RecordId::new("mira_session", session.owner.key.clone());
    let mut response = database::request(
        state
            .db
            .query(RESET)
            .bind(("factor", factor))
            .bind(("session_id", session_id))
            .bind(("owner", session.owner))
            .bind(("enrollment_id", session.totp_enrollment_id))
            .bind(("token_hash", token_hash))
            .bind(("step", step))
            .bind(("recovery_hash", recovery_hash)),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;
    if response
        .take::<Option<bool>>(RESET_DECISION)
        .map_err(|_| UNAVAILABLE)?
        != Some(true)
    {
        return Err(invalid.into());
    }
    Ok(state.cookies.clear()?)
}

fn accepted_step(
    key: &EnrollmentKey,
    ciphertext: &str,
    owner: &RecordId,
    enrollment_id: &str,
    code: &str,
) -> Result<i64, HttpError> {
    if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(INVALID_CODE);
    }
    let decrypted = key.open(ciphertext, &context(owner, enrollment_id))?;
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|_| UNAVAILABLE)?;
    let step = authenticator(decrypted.as_slice(), "")?
        .check(code, now.as_secs())
        .ok_or(INVALID_CODE)?;
    i64::try_from(step).map_err(|_| UNAVAILABLE)
}

fn authenticator(secret: &[u8], account: &str) -> Result<Totp, HttpError> {
    Builder::new()
        .with_secret(secret)
        .with_algorithm(Algorithm::SHA1)
        .with_issuer(Some("Mira Reference"))
        .with_account_name(account)
        .with_digits(6)
        .with_step_duration(30)
        .with_skew(1)
        .build()
        .map_err(|_| UNAVAILABLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc_code_matches_only_within_the_configured_window() {
        let code = authenticator(b"12345678901234567890", "fixture").unwrap();
        // The SHA-1 RFC 6238 vector at second 59 ends in these six digits.
        assert_eq!(code.check("287082", 59), Some(1));
        assert_eq!(code.check("287082", 60), Some(1));
        assert_eq!(code.check("287082", 90), None);
        assert_eq!(code.check("28708x", 59), None);
    }

    #[test]
    fn encrypted_secret_is_bound_to_its_owner_and_enrollment() {
        let key = EnrollmentKey(RandomizedNonceKey::new(&AES_256_GCM, &[3; 32]).unwrap());
        let secret = [7; SECRET_BYTES];
        let sealed = key.seal(&secret, "enrollment:a:owner:a").unwrap();
        assert_eq!(*key.open(&sealed, "enrollment:a:owner:a").unwrap(), secret);
        assert!(key.open(&sealed, "enrollment:a:owner:b").is_err());
        assert!(key.open(&sealed, "enrollment:b:owner:a").is_err());
        assert_ne!(sealed, key.seal(&secret, "enrollment:a:owner:a").unwrap());
        let mut bytes = hex::decode(sealed).unwrap();
        bytes[NONCE_BYTES] ^= 1;
        assert!(
            key.open(&hex::encode(bytes), "enrollment:a:owner:a")
                .is_err()
        );
    }
}
