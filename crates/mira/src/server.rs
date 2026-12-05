mod tls;

use std::{
    env, io,
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};

use axum::{Router, serve::Listener};
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use tokio::{net::TcpListener, task::JoinSet, time::timeout};
use tokio_rustls::TlsAcceptor;

const HTTPS_SETTINGS: &[&str] = &[
    "MIRA_TLS_CERT",
    "MIRA_TLS_KEY",
    "MIRA_TLS_CA",
    "MIRA_TLS_SERVER_NAME",
    "MIRA_HTTPS_BIND",
];
const MAX_CONNECTIONS: usize = 256;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(120);

/// A validated listener configuration for a Mira application.
pub struct Server {
    address: SocketAddr,
    tls: Option<TlsAcceptor>,
}

impl Server {
    /// Loads the loopback HTTP or direct HTTPS configuration before opening a listener.
    ///
    /// Set `MIRA_HTTP_MODE=https` and provide a PEM chain, a PEM key, and a DNS name or
    /// IP in `MIRA_TLS_CERT`, `MIRA_TLS_KEY`, and `MIRA_TLS_SERVER_NAME`.
    /// `MIRA_TLS_CA` can replace the bundled public roots with a private CA bundle.
    /// `MIRA_HTTPS_BIND` defaults to `127.0.0.1:3443`.
    /// Loopback mode binds to `127.0.0.1:3000` and rejects HTTPS settings.
    pub fn from_env() -> io::Result<Self> {
        let mode = env::var_os("MIRA_HTTP_MODE");
        match mode.as_deref().and_then(|value| value.to_str()) {
            None if mode.is_none() => Self::loopback(),
            Some("loopback") => Self::loopback(),
            Some("https") => {
                let address = match env::var("MIRA_HTTPS_BIND") {
                    Ok(value) => value
                        .parse()
                        .map_err(|_| invalid("invalid MIRA_HTTPS_BIND"))?,
                    Err(env::VarError::NotPresent) => (Ipv4Addr::LOCALHOST, 3443).into(),
                    Err(env::VarError::NotUnicode(_)) => {
                        return Err(invalid("invalid MIRA_HTTPS_BIND"));
                    }
                };
                Ok(Self {
                    address,
                    tls: Some(tls::from_env()?),
                })
            }
            _ => Err(invalid("MIRA_HTTP_MODE must be loopback or https")),
        }
    }

    fn loopback() -> io::Result<Self> {
        if HTTPS_SETTINGS
            .iter()
            .any(|name| env::var_os(name).is_some())
        {
            return Err(invalid("HTTPS settings require MIRA_HTTP_MODE=https"));
        }
        Ok(Self {
            address: (Ipv4Addr::LOCALHOST, 3000).into(),
            tls: None,
        })
    }

    /// Returns whether this server uses direct TLS.
    pub fn is_https(&self) -> bool {
        self.tls.is_some()
    }

    /// Opens the configured listener and serves the router.
    pub async fn serve(self, app: Router) -> io::Result<()> {
        let listener = TcpListener::bind(self.address).await?;
        if let Some(tls) = self.tls {
            serve_https(listener, tls, app).await
        } else {
            axum::serve(listener, app).await
        }
    }
}

async fn serve_https(mut listener: TcpListener, acceptor: TlsAcceptor, app: Router) -> ! {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = connections.join_next(), if !connections.is_empty() => {}
            (socket, _) = Listener::accept(&mut listener), if connections.len() < MAX_CONNECTIONS => {
                let acceptor = acceptor.clone();
                let service = TowerToHyperService::new(app.clone());
                connections.spawn(async move {
                    if let Ok(Ok(stream)) = timeout(HANDSHAKE_TIMEOUT, acceptor.accept(socket)).await {
                        let mut http = http1::Builder::new();
                        http.timer(TokioTimer::new()).header_read_timeout(HEADER_TIMEOUT);
                        let _ = timeout(CONNECTION_TIMEOUT, http.serve_connection(TokioIo::new(stream), service)).await;
                    }
                });
            }
        }
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
