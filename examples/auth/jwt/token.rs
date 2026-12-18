//! One deliberately narrow JWT profile. The header is fixed by the server.
use aws_lc_rs::hmac;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use mira_auth_cookbook::{HttpError, UNAUTHORIZED, valid_secret};
use mira_example_support::database::UNAVAILABLE;
use serde::{Deserialize, Serialize};

// Base64url of {"alg":"HS256","typ":"at+jwt"}.
const HEADER: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6ImF0K2p3dCJ9";
const ISSUER: &str = "mira-cookbook";
const AUDIENCE: &str = "mira-profile";
pub const LIFETIME: u64 = 300;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Claims {
    iss: String,
    aud: String,
    iat: u64,
    exp: u64,
    pub sub: String,
    pub sid: String,
}

pub fn issue(key: &hmac::Key, sub: String, sid: String, now: u64) -> Result<String, HttpError> {
    let claims = Claims {
        iss: ISSUER.into(),
        aud: AUDIENCE.into(),
        sub,
        sid,
        iat: now,
        exp: now.checked_add(LIFETIME).ok_or(UNAVAILABLE)?,
    };
    let payload = B64.encode(serde_json::to_vec(&claims).map_err(|_| UNAVAILABLE)?);
    let input = format!("{HEADER}.{payload}");
    let signature = hmac::sign(key, input.as_bytes());
    Ok(format!("{input}.{}", B64.encode(signature.as_ref())))
}

pub fn verify(key: &hmac::Key, token: &str, now: u64) -> Result<Claims, HttpError> {
    let (input, tag) = token.rsplit_once('.').ok_or(UNAUTHORIZED)?;
    let (header, payload) = input.split_once('.').ok_or(UNAUTHORIZED)?;
    if header != HEADER || tag.len() != 43 {
        return Err(UNAUTHORIZED);
    }
    let signature = B64.decode(tag).map_err(|_| UNAUTHORIZED)?;
    hmac::verify(key, input.as_bytes(), &signature).map_err(|_| UNAUTHORIZED)?;
    let bytes = B64.decode(payload).map_err(|_| UNAUTHORIZED)?;
    let claims: Claims = serde_json::from_slice(&bytes).map_err(|_| UNAUTHORIZED)?;
    if claims.iss != ISSUER
        || claims.aud != AUDIENCE
        || claims.iat > now
        || claims.exp <= now
        || claims.exp.checked_sub(claims.iat) != Some(LIFETIME)
        || claims.sub.is_empty()
        || !valid_secret(&claims.sid)
    {
        return Err(UNAUTHORIZED);
    }
    Ok(claims)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_signature_type_time_and_audience() {
        assert_eq!(
            B64.decode(HEADER).unwrap(),
            br#"{"alg":"HS256","typ":"at+jwt"}"#
        );
        let key = hmac::Key::new(hmac::HMAC_SHA256, &[9; 32]);
        let token = issue(&key, "user".into(), "a".repeat(64), 100).unwrap();
        assert!(verify(&key, &token, 399).is_ok());
        for now in [99, 400] {
            assert!(verify(&key, &token, now).is_err())
        }
        let other = hmac::Key::new(hmac::HMAC_SHA256, &[8; 32]);
        assert!(verify(&other, &token, 100).is_err());
        assert!(verify(&key, &token.replace(HEADER, "eyJhbGciOiJub25lIn0"), 100).is_err());
        let mut claims = verify(&key, &token, 100).unwrap();
        claims.aud = "other".into();
        let input = format!(
            "{HEADER}.{}",
            B64.encode(serde_json::to_vec(&claims).unwrap())
        );
        let tag = B64.encode(hmac::sign(&key, input.as_bytes()).as_ref());
        assert!(verify(&key, &format!("{input}.{tag}"), 100).is_err());
    }
}
