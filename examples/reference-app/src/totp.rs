use std::{io, time::SystemTime};

use aws_lc_rs::aead::{AES_256_GCM, Aad, Nonce, RandomizedNonceKey};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use qrcode::{QrCode, render::svg};
use serde::{Deserialize, Serialize};
use surrealdb::types::{RecordId, ToSql};
use totp_rs::{Algorithm, Builder, Totp};
use zeroize::Zeroizing;

use crate::{
    database::{self, HttpError, UNAVAILABLE},
    sessions::{self, LoginState, UNAUTHORIZED},
};

const NO_ENROLLMENT: HttpError = (
    StatusCode::CONFLICT,
    "enrollment unavailable or attempts exhausted",
);
const INVALID_CODE: HttpError = (
    StatusCode::UNPROCESSABLE_ENTITY,
    "invalid authenticator code",
);
const MAX_ATTEMPTS: i64 = 5;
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
UPDATE $factor SET verified_at = time::now(), last_step = $step, session_hash = NONE, expires_at = NONE
WHERE verified_at = NONE AND enrollment_id = $enrollment_id AND session_hash = $token_hash
    AND expires_at > time::now()
    AND (SELECT VALUE token_hash FROM ONLY $session_id WHERE expires_at > time::now()) = $token_hash
RETURN VALUE id;";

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
        let token_hash = sessions::cookie_digest(headers)?.ok_or(UNAUTHORIZED)?;
        let owner = sessions::owner_for_token(&state.db, token_hash.clone()).await?;
        let factor = RecordId::new("mira_totp", owner.key.clone());
        let session = RecordId::new("mira_session", owner.key.clone());
        Ok(Self {
            owner,
            factor,
            session,
            token_hash,
        })
    }

    fn context(&self, enrollment_id: &str) -> String {
        format!(
            "mira-reference-totp-v1:{enrollment_id}:{}",
            self.owner.to_sql()
        )
    }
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

pub(super) async fn start(
    State(state): State<LoginState>,
    headers: HeaderMap,
    Json(input): Json<StartInput>,
) -> Result<(StatusCode, Json<Setup>), HttpError> {
    let enrollment = Enrollment::authenticate(&state, &headers).await?;
    if input.password.is_empty() || input.password.len() > 256 {
        return Err(UNAUTHORIZED);
    }
    state.limit_password_attempt()?;
    let mut response = database::request(
        state
            .db
            .query(
                "SELECT VALUE username FROM mira_user WHERE id = $owner
         AND crypto::argon2::compare(password_hash, $password) LIMIT 1",
            )
            .bind(("owner", enrollment.owner.clone()))
            .bind(("password", input.password)),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;
    let usernames: Vec<String> = response.take(0).map_err(|_| UNAVAILABLE)?;
    let username = usernames.into_iter().next().ok_or(UNAUTHORIZED)?;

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
        .seal(&secret, &enrollment.context(&enrollment_id))?;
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
        return Err(NO_ENROLLMENT);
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

pub(super) async fn confirm(
    State(state): State<LoginState>,
    headers: HeaderMap,
    Json(input): Json<ConfirmInput>,
) -> Result<StatusCode, HttpError> {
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
    if input.code.len() != 6 || !input.code.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(INVALID_CODE);
    }
    let decrypted = state
        .enrollment_key
        .open(&ciphertext, &enrollment.context(&input.enrollment_id))?;
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|_| UNAVAILABLE)?;
    let step = authenticator(decrypted.as_slice(), "")?
        .check(&input.code, now.as_secs())
        .ok_or(INVALID_CODE)?;
    let step = i64::try_from(step).map_err(|_| UNAVAILABLE)?;
    let mut response = database::request(
        state
            .db
            .query(ACTIVATE)
            .bind(("factor", enrollment.factor))
            .bind(("session_id", enrollment.session))
            .bind(("token_hash", enrollment.token_hash))
            .bind(("enrollment_id", input.enrollment_id))
            .bind(("step", step)),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;
    let updated: Vec<RecordId> = response.take(0).map_err(|_| UNAVAILABLE)?;
    if updated.is_empty() {
        return Err(NO_ENROLLMENT);
    }
    Ok(StatusCode::NO_CONTENT)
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
