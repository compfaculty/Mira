use super::*;

// The external fixture provides a disposable CA and drives the listeners.
// Only the test binary can point the ACME client at that CA.
#[tokio::test]
#[ignore = "run through python3 -B -m python.mira_tools.integration.server.acme with Pebble"]
async fn fixture_server() {
    let get = |name| env::var(name).expect("fixture setting");
    let name = get("MIRA_FIXTURE_NAME");
    let https = TcpListener::bind(get("MIRA_FIXTURE_HTTPS")).await.unwrap();
    let config = Config {
        server_name: ServerName::try_from(name.clone()).unwrap(),
        name,
        http_bind: get("MIRA_FIXTURE_HTTP").parse().unwrap(),
        directory: get("MIRA_FIXTURE_DIRECTORY"),
        api_roots: tls::trust_roots(get("MIRA_FIXTURE_API_CA").as_ref(), "fixture API CA").unwrap(),
        certificate_roots: tls::trust_roots(get("MIRA_FIXTURE_ISSUER").as_ref(), "fixture issuer")
            .unwrap(),
        storage: Storage::open(get("MIRA_FIXTURE_STATE").into()).unwrap(),
        initial_backoff: Duration::from_secs(1),
        attempt_timeout: Duration::from_secs(4),
        max_backoff: Duration::from_secs(4),
    };
    config
        .serve(https, crate::router(), crate::server::shutdown_signal())
        .await
        .unwrap();
}
