use std::{
    collections::HashSet,
    env, io,
    net::{IpAddr, SocketAddr},
    sync::Arc,
};

use axum::{
    Router,
    extract::{ConnectInfo, OriginalUri, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header, uri::Authority},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use rustls::pki_types::ServerName;
use tokio::net::TcpListener;

use super::invalid;

pub(super) struct Config {
    pub(super) public_authority: Authority,
    public_host: HeaderValue,
    trusted_proxies: HashSet<IpAddr>,
}

/// Request extension attached after the proxy listener accepts HTTPS forwarding metadata.
#[derive(Clone, Copy)]
pub struct VerifiedProxyHttps(());

impl Config {
    pub(super) fn from_env() -> io::Result<Self> {
        let origin = env::var("MIRA_PUBLIC_ORIGIN")
            .map_err(|_| invalid("MIRA_PUBLIC_ORIGIN must be an HTTPS origin"))?;
        let proxies = env::var("MIRA_TRUSTED_PROXIES")
            .map_err(|_| invalid("MIRA_TRUSTED_PROXIES must contain IP addresses"))?;
        Self::parse(&origin, &proxies)
    }

    fn parse(origin: &str, proxies: &str) -> io::Result<Self> {
        let origin_error = || invalid("MIRA_PUBLIC_ORIGIN must be an HTTPS origin");
        let authority = origin.strip_prefix("https://").ok_or_else(origin_error)?;
        let authority = authority.strip_suffix('/').unwrap_or(authority);
        let public_authority = parse_authority(authority).ok_or_else(origin_error)?;
        let public_host =
            HeaderValue::from_str(public_authority.as_str()).map_err(|_| origin_error())?;
        let trusted_proxies = proxies
            .split(',')
            .map(|ip| {
                ip.trim()
                    .parse::<IpAddr>()
                    .map(|ip| ip.to_canonical())
                    .map_err(|_| invalid("MIRA_TRUSTED_PROXIES must contain exact IP addresses"))
            })
            .collect::<io::Result<_>>()?;
        Ok(Self {
            public_authority,
            public_host,
            trusted_proxies,
        })
    }

    pub(super) async fn serve(self, listener: TcpListener, app: Router) -> io::Result<()> {
        axum::serve(
            listener,
            self.wrap(app)
                .into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
    }

    pub(super) fn wrap(self, app: Router) -> Router {
        Router::new()
            .fallback_service(app)
            .layer(middleware::from_fn_with_state(
                Arc::new(self),
                proxy_request,
            ))
    }
}

async fn proxy_request(
    State(config): State<Arc<Config>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(path) = request
        .uri()
        .path_and_query()
        .filter(|path| path.as_str().starts_with('/'))
    else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(public_uri) = Uri::builder()
        .scheme("https")
        .authority(config.public_authority.clone())
        .path_and_query(path.clone())
        .build()
    else {
        return StatusCode::BAD_REQUEST.into_response();
    };

    // Short-circuit on the actual TCP peer before consulting any forwarded header.
    let headers = request.headers();
    let proxied_https = config.trusted_proxies.contains(&peer.ip().to_canonical())
        && single_header(headers, "x-forwarded-proto")
            .is_some_and(|proto| proto.eq_ignore_ascii_case("https"))
        && single_header(headers, "x-forwarded-host")
            .and_then(parse_authority)
            .is_some_and(|host| {
                host.host()
                    .eq_ignore_ascii_case(config.public_authority.host())
                    && host.port_u16().unwrap_or(443)
                        == config.public_authority.port_u16().unwrap_or(443)
            });
    if !proxied_https {
        let Ok(location) = HeaderValue::from_str(&public_uri.to_string()) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        return (
            StatusCode::PERMANENT_REDIRECT,
            [
                (header::LOCATION, location),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
        )
            .into_response();
    }

    let headers = request.headers_mut();
    headers.retain(|name, _| {
        let name = name.as_str();
        name != "forwarded" && name != "x-real-ip" && !name.starts_with("x-forwarded-")
    });
    headers.insert(header::HOST, config.public_host.clone());
    *request.uri_mut() = public_uri.clone();
    request.extensions_mut().insert(OriginalUri(public_uri));
    request.extensions_mut().insert(VerifiedProxyHttps(()));
    next.run(request).await
}

fn single_header<'a>(headers: &'a HeaderMap, name: &'static str) -> Option<&'a str> {
    let values = headers.get_all(name);
    let mut values = values.iter();
    let value = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(value)
}

fn parse_authority(value: &str) -> Option<Authority> {
    // Authority accepts userinfo, and invalid ports can look absent via port_u16.
    if value
        .bytes()
        .any(|byte| matches!(byte, b'@' | b'/' | b'?' | b'#'))
    {
        return None;
    }
    let authority: Authority = value.parse().ok()?;
    let host = authority.host();
    let name = if let Some(ipv6) = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
    {
        ipv6.parse::<std::net::Ipv6Addr>().ok()?;
        ipv6
    } else {
        host
    };
    ServerName::try_from(name).ok()?;
    let port = value.strip_prefix(host)?;
    if !port.is_empty() {
        let port = port.strip_prefix(':')?;
        if !port.bytes().all(|byte| byte.is_ascii_digit()) || authority.port_u16().unwrap_or(0) == 0
        {
            return None;
        }
    }
    Some(authority)
}

#[cfg(test)]
mod tests {
    use axum::{body::Body, extract::connect_info::MockConnectInfo, routing::get};
    use tower::ServiceExt;

    use super::*;

    #[tokio::test]
    async fn router_receives_canonical_metadata_without_forwarded_headers() {
        async fn inspect(request: Request) -> StatusCode {
            let public_uri = "https://app.example:8443/api/check?q=1";
            assert!(request.extensions().get::<VerifiedProxyHttps>().is_some());
            assert_eq!(request.uri(), public_uri);
            assert_eq!(
                request.extensions().get::<OriginalUri>().unwrap().0,
                public_uri
            );
            assert_eq!(request.headers()[header::HOST], "app.example:8443");
            assert!(request.headers().keys().all(|name| {
                let name = name.as_str();
                name != "forwarded" && name != "x-real-ip" && !name.starts_with("x-forwarded-")
            }));
            StatusCode::NO_CONTENT
        }

        let app = Router::new().route("/api/check", get(inspect));
        let app = Config::parse("https://app.example:8443/", "127.0.0.1, ::1")
            .unwrap()
            .wrap(app)
            .layer(MockConnectInfo(
                "[::ffff:127.0.0.1]:43210".parse::<SocketAddr>().unwrap(),
            ));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("http://backend.example/api/check?q=1")
                    .header(header::HOST, "backend.example")
                    .header("x-forwarded-proto", "https")
                    .header("x-forwarded-host", "APP.EXAMPLE:8443")
                    .header("x-forwarded-for", "192.0.2.12")
                    .header("x-forwarded-port", "80")
                    .header("x-real-ip", "192.0.2.12")
                    .header("forwarded", "proto=http;host=elsewhere.example")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }

    #[test]
    fn validates_https_authorities_and_exact_proxy_addresses() {
        for origin in [
            "http://example.com",
            "https://",
            "https://example.com/path",
            "https://example.com//",
            "https://example.com?",
            "https://example.com#",
            "https://user@example.com",
            "https://example.com:",
            "https://example.com:wrong",
            "https://example.com:+443",
            "https://example.com:0",
            "https://[127.0.0.1]",
            "https://[::1%eth0]",
            "https://[::1]extra:8443",
            "https://[::1],extra:8443",
        ] {
            assert!(Config::parse(origin, "127.0.0.1").is_err(), "{origin}");
        }
        for proxies in [
            "",
            "127.0.0.1,",
            "localhost",
            "127.0.0.1/32",
            "127.0.0.1:1234",
        ] {
            assert!(
                Config::parse("https://example.com", proxies).is_err(),
                "{proxies}"
            );
        }
        assert!(Config::parse("https://[::1]:443", "127.0.0.1, ::1").is_ok());
    }
}
