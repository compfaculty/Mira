use std::{future::Future, io, pin::Pin};

use axum::{
    body::Bytes,
    http::{Request, Uri, uri::Authority},
};
use http_body_util::Limited;
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use instant_acme::{Account, AccountBuilder, BodyWrapper, BytesResponse, Error, HttpClient};
use rustls::{ClientConfig, RootCertStore, crypto::aws_lc_rs};

use super::invalid;

struct AcmeHttp {
    authority: Authority,
    client: Client<HttpsConnector<HttpConnector>, BodyWrapper<Bytes>>,
}

pub(super) fn builder(directory: &str, roots: RootCertStore) -> io::Result<AccountBuilder> {
    let uri: Uri = directory
        .parse()
        .map_err(|_| invalid("invalid ACME directory"))?;
    let authority = uri
        .authority()
        .cloned()
        .filter(|_| uri.scheme_str() == Some("https"))
        .ok_or_else(|| invalid("ACME directory must use HTTPS"))?;
    let config = ClientConfig::builder_with_provider(aws_lc_rs::default_provider().into())
        .with_safe_default_protocol_versions()
        .map_err(|_| invalid("ACME HTTPS client is unavailable"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = HttpsConnectorBuilder::new()
        .with_tls_config(config)
        .https_only()
        .enable_http1()
        .build();
    let client = Client::builder(TokioExecutor::new()).build(connector);
    Ok(Account::builder_with_http(Box::new(AcmeHttp {
        authority,
        client,
    })))
}

impl HttpClient for AcmeHttp {
    fn request(
        &self,
        request: Request<BodyWrapper<Bytes>>,
    ) -> Pin<Box<dyn Future<Output = Result<BytesResponse, Error>> + Send>> {
        if request.uri().scheme_str() != Some("https")
            || request.uri().authority() != Some(&self.authority)
        {
            return Box::pin(async {
                Err(Error::Other(
                    invalid("ACME endpoint is outside its directory origin").into(),
                ))
            });
        }
        let response = self.client.request(request);
        Box::pin(async move {
            let response = response.await.map_err(|error| Error::Other(error.into()))?;
            Ok(BytesResponse::from(
                response.map(|body| Limited::new(body, 1024 * 1024)),
            ))
        })
    }
}
