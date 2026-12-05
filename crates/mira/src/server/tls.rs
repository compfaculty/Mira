use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{self, Read},
    path::Path,
    sync::Arc,
};

use rustls::{
    RootCertStore, ServerConfig,
    client::{verify_server_cert_signed_by_trust_anchor, verify_server_name},
    crypto::aws_lc_rs,
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime, pem::PemObject},
    server::ParsedCertificate,
    sign::{CertifiedKey, SingleCertAndKey},
};
use tokio_rustls::TlsAcceptor;
use zeroize::Zeroizing;

use super::invalid;

const MAX_PEM_BYTES: u64 = 1024 * 1024;

pub(super) fn from_env() -> io::Result<(TlsAcceptor, ServerName<'static>)> {
    let name = env::var("MIRA_TLS_SERVER_NAME")
        .ok()
        .and_then(|value| ServerName::try_from(value).ok())
        .ok_or_else(|| invalid("MIRA_TLS_SERVER_NAME must be a DNS name or IP address"))?;
    let chain = certificates(&required_file("MIRA_TLS_CERT")?, "MIRA_TLS_CERT")?;
    let roots = match env::var_os("MIRA_TLS_CA") {
        Some(path) => trust_roots(&path, "MIRA_TLS_CA")?,
        None => public_roots(),
    };
    let key_pem = read_pem(&required_file("MIRA_TLS_KEY")?, "MIRA_TLS_KEY")?;
    let acceptor = validated_acceptor(chain, &key_pem, &name, &roots)?;
    Ok((acceptor, name))
}

pub(super) fn public_roots() -> RootCertStore {
    RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    }
}

pub(super) fn trust_roots(path: &OsStr, setting: &str) -> io::Result<RootCertStore> {
    let mut roots = RootCertStore::empty();
    for cert in certificates(path, setting)? {
        roots
            .add(cert)
            .map_err(|_| invalid(&format!("invalid certificate in {setting}")))?;
    }
    Ok(roots)
}

pub(super) fn validated_acceptor(
    chain: Vec<CertificateDer<'static>>,
    key_pem: &[u8],
    name: &ServerName<'_>,
    roots: &RootCertStore,
) -> io::Result<TlsAcceptor> {
    let provider = Arc::new(aws_lc_rs::default_provider());
    let (leaf, intermediates) = chain
        .split_first()
        .ok_or_else(|| invalid("MIRA_TLS_CERT is empty"))?;
    let leaf = ParsedCertificate::try_from(leaf)
        .map_err(|_| invalid("invalid leaf certificate in MIRA_TLS_CERT"))?;
    verify_server_name(&leaf, name)
        .map_err(|_| invalid("certificate does not match MIRA_TLS_SERVER_NAME"))?;
    verify_server_cert_signed_by_trust_anchor(
        &leaf,
        roots,
        intermediates,
        UnixTime::now(),
        provider.signature_verification_algorithms.all,
    )
    .map_err(|_| invalid("MIRA_TLS_CERT has no valid server chain to a configured trust root"))?;

    let invalid_key = || invalid("MIRA_TLS_KEY must contain one supported PEM private key");
    if pem_block_count(
        key_pem,
        &[b"PRIVATE KEY", b"EC PRIVATE KEY", b"RSA PRIVATE KEY"],
    ) != Some(1)
    {
        return Err(invalid_key());
    }
    let key = PrivateKeyDer::from_pem_slice(key_pem).map_err(|_| invalid_key())?;
    let pair = provider
        .key_provider
        .load_private_key(key)
        .map(|key| CertifiedKey::new(chain, key))
        .and_then(|pair| {
            pair.keys_match()?;
            Ok(pair)
        })
        .map_err(|_| invalid("MIRA_TLS_KEY is invalid or does not match MIRA_TLS_CERT"))?;
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| invalid("TLS protocol configuration is unavailable"))?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(SingleCertAndKey::from(pair)));
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(config)))
}

pub(super) fn required_file(name: &str) -> io::Result<OsString> {
    env::var_os(name)
        .filter(|path| !path.is_empty())
        .ok_or_else(|| invalid(&format!("{name} must name a PEM file")))
}

fn certificates(path: &OsStr, setting: &str) -> io::Result<Vec<CertificateDer<'static>>> {
    let pem = read_pem(path, setting)?;
    parse_certificates(&pem, setting)
}

pub(super) fn parse_certificates(
    pem: &[u8],
    setting: &str,
) -> io::Result<Vec<CertificateDer<'static>>> {
    let invalid_pem = || invalid(&format!("{setting} must contain valid PEM certificates"));
    let count = pem_block_count(pem, &[b"CERTIFICATE"]).ok_or_else(invalid_pem)?;
    let certificates = CertificateDer::pem_slice_iter(pem)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| invalid_pem())?;
    if count == 0
        || certificates.len() != count
        || certificates
            .iter()
            .any(|cert| ParsedCertificate::try_from(cert).is_err())
    {
        return Err(invalid_pem());
    }
    Ok(certificates)
}

// Rustls decodes the payloads. Its iterator skips unrelated sections and can
// resume at a nested opening marker, so check the envelopes first.
fn pem_block_count(pem: &[u8], allowed_labels: &[&[u8]]) -> Option<usize> {
    let mut open_label = None;
    let mut count = 0;
    for line in pem.split(|byte| matches!(byte, b'\r' | b'\n')) {
        let line = line.trim_ascii_end();
        if let Some(label) = line.strip_prefix(b"-----BEGIN ") {
            let label = label.strip_suffix(b"-----")?;
            if open_label.is_some() || !allowed_labels.contains(&label) {
                return None;
            }
            open_label = Some(label);
        } else if let Some(label) = line.strip_prefix(b"-----END ") {
            if Some(label.strip_suffix(b"-----")?) != open_label.take() {
                return None;
            }
            count += 1;
        } else if open_label.is_none() && !line.is_empty() {
            return None;
        }
    }
    open_label.is_none().then_some(count)
}

fn read_pem(path: &OsStr, setting: &str) -> io::Result<Zeroizing<Vec<u8>>> {
    let path = Path::new(path);
    let error = |error: io::Error| io::Error::new(error.kind(), format!("cannot read {setting}"));
    if !fs::metadata(path).map_err(error)?.is_file() {
        return Err(invalid(&format!("{setting} must be a regular file")));
    }
    let file = File::open(path).map_err(error)?;
    let mut pem = Zeroizing::new(Vec::new());
    file.take(MAX_PEM_BYTES + 1)
        .read_to_end(&mut pem)
        .map_err(error)?;
    if pem.len() as u64 > MAX_PEM_BYTES {
        return Err(invalid(&format!("{setting} exceeds the PEM size limit")));
    }
    Ok(pem)
}
