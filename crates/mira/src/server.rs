#[cfg(all(feature = "acme", unix))]
mod acme;
mod proxy;
#[cfg(all(test, unix))]
mod tests;
mod tls;

pub use proxy::VerifiedProxyHttps;

use std::{
    env,
    future::Future,
    io,
    net::{Ipv4Addr, SocketAddr},
    pin::{Pin, pin},
    time::{Duration, SystemTime},
};

use axum::{Router, extract::ConnectInfo, serve::Listener};
use hyper::{
    server::conn::http1,
    service::{Service, service_fn},
};
use hyper_util::{
    rt::{TokioExecutor, TokioIo, TokioTimer},
    server::conn::auto,
    service::TowerToHyperService,
};
use rustls::pki_types::ServerName;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpListener, TcpStream},
    sync::watch,
    task::JoinSet,
    time::{sleep, timeout},
};
use tokio_rustls::TlsAcceptor;

const HTTPS_SETTINGS: &[&str] = &[
    "MIRA_TLS_CERT",
    "MIRA_TLS_KEY",
    "MIRA_TLS_CA",
    "MIRA_TLS_SERVER_NAME",
    "MIRA_HTTPS_BIND",
];
const ACME_SETTINGS: &[&str] = &[
    "MIRA_ACME_STATE_DIR",
    "MIRA_ACME_HTTP_BIND",
    "MIRA_ACME_ACCEPT_TOS",
];
const PROXY_SETTINGS: &[&str] = &[
    "MIRA_PROXY_BIND",
    "MIRA_PUBLIC_ORIGIN",
    "MIRA_TRUSTED_PROXIES",
];
const MAX_CONNECTIONS: usize = 256;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(120);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);

/// A validated listener configuration for a Mira application.
pub struct Server {
    address: SocketAddr,
    transport: Transport,
}

enum Transport {
    Loopback,
    Supplied(TlsAcceptor, ServerName<'static>),
    Proxy(proxy::Config),
    #[cfg(all(feature = "acme", unix))]
    Acme(Box<acme::Config>),
}

impl Server {
    /// Loads the listener configuration before opening a socket.
    ///
    /// Set `MIRA_HTTP_MODE=https` and provide a PEM chain, a PEM key, and a DNS name or
    /// IP in `MIRA_TLS_CERT`, `MIRA_TLS_KEY`, and `MIRA_TLS_SERVER_NAME`.
    /// `MIRA_TLS_CA` can replace the bundled public roots with a private CA bundle.
    /// `MIRA_HTTPS_BIND` defaults to `127.0.0.1:3443`.
    /// Loopback mode binds to `127.0.0.1:3000` and rejects HTTPS settings.
    ///
    /// On Unix, the `acme` feature enables `MIRA_HTTP_MODE=acme` for Let's Encrypt
    /// staging with `MIRA_TLS_SERVER_NAME`, `MIRA_TLS_CA`, `MIRA_ACME_STATE_DIR`,
    /// and `MIRA_ACME_ACCEPT_TOS=1`.
    ///
    /// For TLS termination at a reverse proxy, set `MIRA_HTTP_MODE=proxy`,
    /// `MIRA_PUBLIC_ORIGIN`, and `MIRA_TRUSTED_PROXIES`. The backend binds to
    /// `127.0.0.1:3000` unless overridden by `MIRA_PROXY_BIND`.
    pub fn from_env() -> io::Result<Self> {
        let mode = env::var_os("MIRA_HTTP_MODE");
        let mode_str = mode.as_deref().and_then(|value| value.to_str());
        if mode_str != Some("proxy") && has_settings(PROXY_SETTINGS) {
            return Err(invalid("proxy settings require MIRA_HTTP_MODE=proxy"));
        }
        match mode_str {
            None if mode.is_none() => Self::loopback(),
            Some("loopback") => Self::loopback(),
            Some("https") => {
                if has_settings(ACME_SETTINGS) {
                    return Err(invalid("ACME settings require MIRA_HTTP_MODE=acme"));
                }
                let address = bind_address("MIRA_HTTPS_BIND", (Ipv4Addr::LOCALHOST, 3443).into())?;
                let (acceptor, name) = tls::from_env()?;
                Ok(Self {
                    address,
                    transport: Transport::Supplied(acceptor, name),
                })
            }
            Some("proxy") => {
                if has_settings(HTTPS_SETTINGS) || has_settings(ACME_SETTINGS) {
                    return Err(invalid(
                        "proxy mode requires TLS termination at the reverse proxy",
                    ));
                }
                Ok(Self {
                    address: bind_address("MIRA_PROXY_BIND", (Ipv4Addr::LOCALHOST, 3000).into())?,
                    transport: Transport::Proxy(proxy::Config::from_env()?),
                })
            }
            #[cfg(all(feature = "acme", unix))]
            Some("acme") => Ok(Self {
                address: bind_address("MIRA_HTTPS_BIND", (Ipv4Addr::UNSPECIFIED, 443).into())?,
                transport: Transport::Acme(Box::new(acme::Config::from_env()?)),
            }),
            #[cfg(not(all(feature = "acme", unix)))]
            Some("acme") => Err(invalid("ACME requires the acme feature on Unix")),
            _ => Err(invalid(
                "MIRA_HTTP_MODE must be loopback, https, acme, or proxy",
            )),
        }
    }

    fn loopback() -> io::Result<Self> {
        if has_settings(ACME_SETTINGS) {
            return Err(invalid("ACME settings require MIRA_HTTP_MODE=acme"));
        }
        if has_settings(HTTPS_SETTINGS) {
            return Err(invalid("HTTPS settings require MIRA_HTTP_MODE=https"));
        }
        Ok(Self {
            address: (Ipv4Addr::LOCALHOST, 3000).into(),
            transport: Transport::Loopback,
        })
    }

    /// Returns whether this server uses direct TLS.
    pub fn is_https(&self) -> bool {
        !matches!(self.transport, Transport::Loopback | Transport::Proxy(_))
    }

    /// Returns whether this server uses loopback development HTTP.
    pub fn is_loopback(&self) -> bool {
        matches!(self.transport, Transport::Loopback)
    }

    /// Returns the canonical HTTP authority for direct HTTPS requests.
    ///
    /// ACME uses the configured DNS hostname at public port 443, including
    /// when that port forwards to a different local port. Supplied TLS uses
    /// the certificate name and fixed listener port.
    pub fn direct_https_authority(&self) -> Option<String> {
        #[cfg(all(feature = "acme", unix))]
        if let Transport::Acme(config) = &self.transport {
            return Some(config.public_hostname().to_owned());
        }
        self.supplied_https_authority()
    }

    /// Returns the canonical HTTP authority for a supplied-certificate TLS listener.
    ///
    /// The host is the verified certificate name. The listener port is included
    /// unless it is 443. Returns `None` for other modes or a dynamic port.
    pub fn supplied_https_authority(&self) -> Option<String> {
        let Transport::Supplied(_, name) = &self.transport else {
            return None;
        };
        let port = self.address.port();
        if port == 0 {
            return None;
        }
        let mut host = name.to_str().to_ascii_lowercase();
        if host.contains(':') {
            host = format!("[{host}]");
        }
        if port != 443 {
            host = format!("{host}:{port}");
        }
        Some(host)
    }

    /// Returns the validated public HTTPS authority configured for the proxy listener.
    pub fn proxy_https_authority(&self) -> Option<&axum::http::uri::Authority> {
        match &self.transport {
            Transport::Proxy(config) => Some(&config.public_authority),
            _ => None,
        }
    }

    /// Opens the configured listener and serves the router.
    pub async fn serve(self, app: Router) -> io::Result<()> {
        self.serve_inner(app, false).await
    }

    /// Opens the configured listeners with signal-driven shutdown.
    ///
    /// This installs process-wide handlers for Ctrl-C and Unix SIGTERM. The
    /// handlers replace the default signal behavior for the life of the process.
    /// On shutdown all listeners stop accepting connections and give active
    /// HTTP requests and responses up to ten seconds to drain. ACME issuance
    /// and renewal stop when shutdown begins.
    pub async fn serve_with_graceful_shutdown(self, app: Router) -> io::Result<()> {
        self.serve_inner(app, true).await
    }

    async fn serve_inner(self, app: Router, graceful: bool) -> io::Result<()> {
        let listener = TcpListener::bind(self.address).await?;
        let shutdown = async move {
            if graceful {
                shutdown_signal().await
            } else {
                std::future::pending().await
            }
        };
        match self.transport {
            Transport::Loopback if graceful => {
                serve_plain_http(listener, app, shutdown, false).await
            }
            Transport::Loopback => axum::serve(listener, app).await,
            Transport::Proxy(config) if graceful => {
                serve_plain_http(listener, config.wrap(app), shutdown, true).await
            }
            Transport::Proxy(config) => config.serve(listener, app).await,
            Transport::Supplied(tls, _) => {
                serve_https(listener, || Some((tls.clone(), None)), app, shutdown).await
            }
            #[cfg(all(feature = "acme", unix))]
            Transport::Acme(config) => config.serve(listener, app, shutdown).await,
        }
    }
}

fn has_settings(settings: &[&str]) -> bool {
    settings.iter().any(|name| env::var_os(name).is_some())
}

#[cfg(unix)]
async fn shutdown_signal() -> io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};

    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    tokio::select! {
        _ = interrupt.recv() => {}
        _ = terminate.recv() => {}
    }
    Ok(())
}

#[cfg(not(unix))]
async fn shutdown_signal() -> io::Result<()> {
    tokio::signal::ctrl_c().await
}

async fn serve_plain_http(
    listener: TcpListener,
    app: Router,
    signal: impl Future<Output = io::Result<()>>,
    include_peer: bool,
) -> io::Result<()> {
    // Preserve Axum's upgrade support and connection policy.
    serve_connections(listener, usize::MAX, signal, |socket, peer, drain| {
        let service = TowerToHyperService::new(app.clone());
        let service = service_fn(move |mut request: hyper::Request<_>| {
            if include_peer {
                request.extensions_mut().insert(ConnectInfo(peer));
            }
            service.call(request)
        });
        async move {
            let builder = auto::Builder::new(TokioExecutor::new());
            let connection = builder.serve_connection_with_upgrades(TokioIo::new(socket), service);
            drain_connection(connection, drain, |connection| {
                connection.graceful_shutdown()
            })
            .await;
        }
    })
    .await
}

async fn serve_https(
    listener: TcpListener,
    identity: impl Fn() -> Option<(TlsAcceptor, Option<SystemTime>)>,
    app: Router,
    signal: impl Future<Output = io::Result<()>>,
) -> io::Result<()> {
    serve_connections(listener, MAX_CONNECTIONS, signal, |socket, _, mut drain| {
        let identity = identity();
        let app = app.clone();
        async move {
            let Some((acceptor, expires)) = identity else {
                return;
            };
            let budget = remaining(expires, HANDSHAKE_TIMEOUT);
            let stream = tokio::select! {
                biased;
                _ = drain.changed() => return,
                stream = within(budget, acceptor.accept(socket)) => stream,
            };
            if let Some(Ok(stream)) = stream {
                serve_http1(stream, app, expires, drain).await;
            }
        }
    })
    .await
}

fn remaining(expires: Option<SystemTime>, limit: Duration) -> Duration {
    expires.map_or(limit, |expires| {
        expires
            .duration_since(SystemTime::now())
            .unwrap_or_default()
            .min(limit)
    })
}

async fn serve_http1<IO>(
    io: IO,
    app: Router,
    expires: Option<SystemTime>,
    drain: watch::Receiver<()>,
) where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut http = http1::Builder::new();
    http.timer(TokioTimer::new())
        .header_read_timeout(HEADER_TIMEOUT);
    let service = TowerToHyperService::new(app);
    let guarded = service_fn(move |request| {
        let service = service.clone();
        async move {
            // Recheck wall time in case the clock moved after setting the monotonic deadline.
            if expires.is_some_and(|expires| SystemTime::now() >= expires) {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "TLS certificate expired",
                ));
            }
            Ok(service
                .call(request)
                .await
                .unwrap_or_else(|never| match never {}))
        }
    });
    let _ = within(
        remaining(expires, CONNECTION_TIMEOUT),
        drain_connection(
            http.serve_connection(TokioIo::new(io), guarded),
            drain,
            |connection| connection.graceful_shutdown(),
        ),
    )
    .await;
}

async fn drain_connection<F: Future>(
    connection: F,
    mut drain: watch::Receiver<()>,
    graceful_shutdown: impl FnOnce(Pin<&mut F>),
) {
    let mut connection = pin!(connection);
    tokio::select! {
        biased;
        _ = drain.changed() => {
            graceful_shutdown(connection.as_mut());
            let _ = connection.await;
        }
        _ = connection.as_mut() => {}
    }
}

async fn within<F: Future>(budget: Duration, future: F) -> Option<F::Output> {
    if budget.is_zero() {
        return None;
    }
    tokio::select! {
        biased;
        _ = sleep(budget) => None,
        result = future => Some(result),
    }
}

async fn serve_connections<F, Connection>(
    mut listener: TcpListener,
    limit: usize,
    signal: impl Future<Output = io::Result<()>>,
    handle: F,
) -> io::Result<()>
where
    F: Fn(TcpStream, SocketAddr, watch::Receiver<()>) -> Connection,
    Connection: Future<Output = ()> + Send + 'static,
{
    let mut connections = JoinSet::new();
    let (drain, drain_rx) = watch::channel(());
    let mut signal = pin!(signal);
    let result = loop {
        tokio::select! {
            biased;
            result = signal.as_mut() => break result,
            _ = connections.join_next(), if !connections.is_empty() => {}
            (socket, peer) = Listener::accept(&mut listener), if connections.len() < limit => {
                connections.spawn(handle(socket, peer, drain_rx.clone()));
            }
        }
    };
    drop(listener);
    drain.send_replace(());
    if timeout(SHUTDOWN_TIMEOUT, async {
        while connections.join_next().await.is_some() {}
    })
    .await
    .is_err()
    {
        connections.shutdown().await;
    }
    result
}

fn bind_address(setting: &str, default: SocketAddr) -> io::Result<SocketAddr> {
    match env::var(setting) {
        Ok(value) => value
            .parse()
            .map_err(|_| invalid(&format!("invalid {setting}"))),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(env::VarError::NotUnicode(_)) => Err(invalid(&format!("invalid {setting}"))),
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
