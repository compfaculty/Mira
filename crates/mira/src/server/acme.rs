mod client;
mod storage;
#[cfg(test)]
mod tests;

use futures_util::FutureExt;
use std::{
    env,
    future::Future,
    io,
    net::{Ipv4Addr, SocketAddr},
    panic::AssertUnwindSafe,
    pin::pin,
    sync::Arc,
    time::{Duration, SystemTime},
};

use axum::{
    Router,
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode, header, uri::Authority},
    response::{IntoResponse, Response},
};
use instant_acme::{
    Account, AccountCredentials, AuthorizationStatus, ChallengeType, Identifier, LetsEncrypt,
    NewAccount, NewOrder, OrderStatus, RetryPolicy,
};
use rustls::{RootCertStore, pki_types::ServerName};
use serde::{Deserialize, Serialize};
use storage::Storage;
use tokio::{
    net::TcpListener,
    sync::watch,
    time::{Instant, sleep_until, timeout},
};
use tokio_rustls::TlsAcceptor;
use x509_parser::parse_x509_certificate;
use zeroize::{Zeroize, Zeroizing};

use super::{
    MAX_CONNECTIONS, bind_address, invalid, serve_connections, serve_http1, serve_https, tls,
};

const CHALLENGE_PREFIX: &str = "/.well-known/acme-challenge/";
const ACCOUNT_FILE: &str = "account.json";
const CERTIFICATE_FILE: &str = "certificate.json";
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_BACKOFF: Duration = Duration::from_secs(15 * 60);

pub(super) struct Config {
    name: String,
    server_name: ServerName<'static>,
    http_bind: SocketAddr,
    directory: String,
    api_roots: RootCertStore,
    certificate_roots: RootCertStore,
    storage: Storage,
    initial_backoff: Duration,
    attempt_timeout: Duration,
    max_backoff: Duration,
}

impl Config {
    pub(super) fn from_env() -> io::Result<Self> {
        if env::var_os("MIRA_TLS_CERT").is_some() || env::var_os("MIRA_TLS_KEY").is_some() {
            return Err(invalid("ACME mode manages the certificate and key itself"));
        }
        if env::var("MIRA_ACME_ACCEPT_TOS").as_deref() != Ok("1") {
            return Err(invalid(
                "set MIRA_ACME_ACCEPT_TOS=1 after accepting the Let's Encrypt terms",
            ));
        }
        let name = env::var("MIRA_TLS_SERVER_NAME")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let server_name = ServerName::try_from(name.clone())
            .ok()
            .filter(|name| matches!(name, ServerName::DnsName(_)))
            .filter(|_| {
                name.contains('.')
                    && name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
            })
            .ok_or_else(|| {
                invalid("MIRA_TLS_SERVER_NAME must be a public DNS hostname for ACME")
            })?;
        Ok(Self {
            name,
            server_name,
            http_bind: bind_address("MIRA_ACME_HTTP_BIND", (Ipv4Addr::UNSPECIFIED, 80).into())?,
            directory: LetsEncrypt::Staging.url().to_owned(),
            api_roots: tls::public_roots(),
            certificate_roots: tls::trust_roots(
                &tls::required_file("MIRA_TLS_CA")?,
                "MIRA_TLS_CA",
            )?,
            storage: Storage::open(tls::required_file("MIRA_ACME_STATE_DIR")?.into())?,
            initial_backoff: Duration::from_secs(30),
            attempt_timeout: ATTEMPT_TIMEOUT,
            max_backoff: MAX_BACKOFF,
        })
    }

    pub(super) fn public_hostname(&self) -> &str {
        &self.name
    }

    pub(super) async fn serve(
        self,
        https: TcpListener,
        app: Router,
        signal: impl Future<Output = io::Result<()>>,
    ) -> io::Result<()> {
        let http = TcpListener::bind(self.http_bind).await?;
        let cached = self.storage.read(CERTIFICATE_FILE)?.and_then(|bytes| {
            let cached = serde_json::from_slice::<Material>(&bytes)
                .ok()
                .and_then(|material| self.validate(&material).ok());
            if cached.is_none() {
                eprintln!("Mira ACME cached certificate is invalid or expired");
            }
            cached.map(Arc::new)
        });
        let state = Arc::new(Shared {
            name: self.name.clone(),
            certificate: watch::Sender::new(cached),
            challenge: watch::Sender::new(None),
        });
        let challenge_app = Router::new()
            .fallback(challenge_http)
            .with_state(state.clone());
        let (shutdown, _) = watch::channel(());
        let serve_http = serve_connections(
            http,
            MAX_CONNECTIONS,
            wait_for_shutdown(shutdown.subscribe()),
            |socket, _, drain| serve_http1(socket, challenge_app.clone(), None, drain),
        );
        let serve_tls = serve_https(
            https,
            || {
                state
                    .active()
                    .map(|current| (current.acceptor.clone(), Some(current.expires)))
            },
            app,
            wait_for_shutdown(shutdown.subscribe()),
        );
        let mut listeners = pin!(async { tokio::try_join!(serve_http, serve_tls).map(|_| ()) });
        let result = tokio::select! {
            biased;
            result = signal => result,
            result = self.maintain(&state) => result,
            result = listeners.as_mut() => return result,
        };
        // Issuance and renewal are dropped before either listener starts draining.
        state.challenge.send_replace(None);
        shutdown.send_replace(());
        listeners.await?;
        result
    }

    fn validate(&self, material: &Material) -> io::Result<Certificate> {
        let chain = tls::parse_certificates(material.chain.as_bytes(), "ACME certificate")?;
        let dates = chain
            .iter()
            .map(|certificate| {
                let (_, certificate) = parse_x509_certificate(certificate.as_ref())
                    .map_err(|_| invalid("ACME certificate dates are invalid"))?;
                let validity = certificate.validity();
                Ok((
                    certificate_time(validity.not_before.timestamp())?,
                    certificate_time(validity.not_after.timestamp())?,
                ))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let issued = dates[0].0;
        let expires = dates
            .iter()
            .map(|(_, end)| *end)
            .min()
            .ok_or_else(|| invalid("ACME certificate chain is empty"))?;
        let now = SystemTime::now();
        if dates
            .iter()
            .any(|(start, end)| !(*start <= now && now < *end))
        {
            return Err(invalid(
                "ACME certificate chain is outside its validity period",
            ));
        }
        let lifetime = expires
            .duration_since(issued)
            .map_err(|_| invalid("ACME certificate has no valid lifetime"))?;
        let renew_at = issued + lifetime / 3 * 2;
        let acceptor = tls::validated_acceptor(
            chain,
            material.key.as_bytes(),
            &self.server_name,
            &self.certificate_roots,
        )?;
        Ok(Certificate {
            acceptor,
            expires,
            renew_at,
        })
    }

    async fn maintain(&self, state: &Shared) -> io::Result<()> {
        let mut account = None;
        let mut backoff = self.initial_backoff;
        let mut next_attempt = Instant::now()
            + state.active().map_or(Duration::ZERO, |certificate| {
                certificate
                    .renew_at
                    .duration_since(SystemTime::now())
                    .unwrap_or_default()
            });
        loop {
            let expires = state.certificate.borrow().as_ref().map(|cert| cert.expires);
            if expires.is_some_and(|expires| expires <= SystemTime::now()) {
                state.certificate.send_replace(None);
                eprintln!("Mira ACME certificate expired; HTTPS is unavailable");
            }
            let until_expiry = state.active().map(|cert| {
                Instant::now()
                    + cert
                        .expires
                        .duration_since(SystemTime::now())
                        .unwrap_or_default()
            });
            sleep_until(until_expiry.map_or(next_attempt, |expiry| expiry.min(next_attempt))).await;
            if Instant::now() < next_attempt {
                continue;
            }
            if let Some(certificate) = state.active() {
                let seconds = certificate
                    .expires
                    .duration_since(SystemTime::now())
                    .unwrap_or_default()
                    .as_secs();
                eprintln!(
                    "Mira ACME renewal attempt with {seconds}s of certificate validity remaining"
                );
            }
            // A malformed ACME response must not take down the listeners if an
            // upstream client assertion panics while processing it.
            let attempt = AssertUnwindSafe(self.issue(&mut account, state)).catch_unwind();
            let result = timeout(self.attempt_timeout, attempt).await;
            state.challenge.send_replace(None);
            if matches!(result, Ok(Err(_))) {
                account = None;
            }
            match result {
                Ok(Ok(Ok(certificate))) => {
                    let wait = certificate
                        .renew_at
                        .duration_since(SystemTime::now())
                        .unwrap_or_default();
                    state.certificate.send_replace(Some(Arc::new(certificate)));
                    next_attempt = Instant::now() + wait.max(self.initial_backoff);
                    backoff = self.initial_backoff;
                    eprintln!("Mira ACME installed a verified certificate");
                }
                _ => {
                    eprintln!(
                        "Mira ACME issuance or renewal failed; retrying in {}s",
                        backoff.as_secs()
                    );
                    next_attempt = Instant::now() + backoff;
                    backoff = (backoff * 2).min(self.max_backoff);
                }
            }
        }
    }

    async fn issue(
        &self,
        account: &mut Option<Account>,
        state: &Shared,
    ) -> Result<Certificate, IssueError> {
        if account.is_none() {
            *account = Some(self.account().await?);
        }
        let account = account.as_ref().ok_or(IssueError)?;
        let mut order = account
            .new_order(&NewOrder::new(&[Identifier::Dns(self.name.clone())]))
            .await?;
        let mut authorizations = order.authorizations();
        let auth = authorizations.next().await.ok_or(IssueError)??;
        let mut auth = auth;
        if !matches!(auth.identifier(), instant_acme::AuthorizedIdentifier { identifier: Identifier::Dns(name), wildcard: false, .. } if name == &self.name)
        {
            return Err(IssueError);
        }
        match auth.status {
            AuthorizationStatus::Valid => {}
            AuthorizationStatus::Pending => {
                let mut challenge = auth.challenge(ChallengeType::Http01).ok_or(IssueError)?;
                let token = &challenge.token;
                if !(22..=256).contains(&token.len())
                    || !token
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                {
                    return Err(IssueError);
                }
                state.challenge.send_replace(Some(Challenge {
                    token: token.clone(),
                    authorization: challenge.key_authorization().as_str().to_owned(),
                }));
                challenge.set_ready().await?;
            }
            _ => return Err(IssueError),
        }
        if authorizations.next().await.is_some()
            || order.poll_ready(&RetryPolicy::default()).await? != OrderStatus::Ready
        {
            return Err(IssueError);
        }
        state.challenge.send_replace(None);
        let mut material = Material {
            chain: String::new(),
            key: order.finalize().await?,
        };
        material.chain = order.poll_certificate(&RetryPolicy::default()).await?;
        let certificate = self.validate(&material)?;
        if state
            .active()
            .is_some_and(|current| current.expires >= certificate.expires)
        {
            return Err(IssueError);
        }
        let encoded = Zeroizing::new(serde_json::to_vec(&material).map_err(|_| IssueError)?);
        self.storage.replace(CERTIFICATE_FILE, &encoded)?;
        Ok(certificate)
    }

    async fn account(&self) -> Result<Account, IssueError> {
        let builder = client::builder(&self.directory, self.api_roots.clone())?;
        if let Some(encoded) = self.storage.read(ACCOUNT_FILE)? {
            #[derive(Deserialize)]
            struct Directory<'a> {
                directory: &'a str,
            }
            let saved: Directory<'_> = serde_json::from_slice(&encoded).map_err(|_| IssueError)?;
            if saved.directory != self.directory {
                return Err(IssueError);
            }
            let credentials: AccountCredentials =
                serde_json::from_slice(&encoded).map_err(|_| IssueError)?;
            return Ok(builder.from_credentials(credentials).await?);
        }
        let (account, credentials) = builder
            .create(
                &NewAccount {
                    contact: &[],
                    terms_of_service_agreed: true,
                    only_return_existing: false,
                },
                self.directory.clone(),
                None,
            )
            .await?;
        let encoded = Zeroizing::new(serde_json::to_vec(&credentials).map_err(|_| IssueError)?);
        self.storage.replace(ACCOUNT_FILE, &encoded)?;
        Ok(account)
    }
}

async fn wait_for_shutdown(mut shutdown: watch::Receiver<()>) -> io::Result<()> {
    let _ = shutdown.changed().await;
    Ok(())
}

#[derive(Deserialize, Serialize)]
struct Material {
    chain: String,
    key: String,
}

impl Drop for Material {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

fn certificate_time(seconds: i64) -> io::Result<SystemTime> {
    u64::try_from(seconds)
        .ok()
        .and_then(|seconds| SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds)))
        .ok_or_else(|| invalid("ACME certificate date is out of range"))
}

struct Certificate {
    acceptor: TlsAcceptor,
    expires: SystemTime,
    renew_at: SystemTime,
}

struct Challenge {
    token: String,
    authorization: String,
}

struct Shared {
    name: String,
    certificate: watch::Sender<Option<Arc<Certificate>>>,
    challenge: watch::Sender<Option<Challenge>>,
}

impl Shared {
    fn active(&self) -> Option<Arc<Certificate>> {
        self.certificate
            .borrow()
            .as_ref()
            .filter(|cert| SystemTime::now() < cert.expires)
            .cloned()
    }
}

async fn challenge_http(State(state): State<Arc<Shared>>, request: Request) -> Response {
    if let Some(token) = request.uri().path().strip_prefix(CHALLENGE_PREFIX) {
        let matches_host = request
            .headers()
            .get(header::HOST)
            .and_then(|host| host.to_str().ok())
            .and_then(|host| host.parse::<Authority>().ok())
            .is_some_and(|host| host.host().eq_ignore_ascii_case(&state.name));
        if request.method() == Method::GET
            && request.uri().query().is_none()
            && matches_host
            && let Some(challenge) = state
                .challenge
                .borrow()
                .as_ref()
                .filter(|value| value.token == token)
        {
            return (
                [(header::CACHE_CONTROL, "no-store")],
                challenge.authorization.clone(),
            )
                .into_response();
        }
        return StatusCode::NOT_FOUND.into_response();
    }
    if state.active().is_some()
        && let Some(path) = request.uri().path_and_query()
        && path.as_str().starts_with('/')
        && let Ok(location) = HeaderValue::from_str(&format!("https://{}{path}", state.name))
    {
        return (
            StatusCode::PERMANENT_REDIRECT,
            [(header::LOCATION, location)],
        )
            .into_response();
    }
    StatusCode::NOT_FOUND.into_response()
}

struct IssueError;

impl From<instant_acme::Error> for IssueError {
    fn from(_: instant_acme::Error) -> Self {
        Self
    }
}

impl From<io::Error> for IssueError {
    fn from(_: io::Error) -> Self {
        Self
    }
}
