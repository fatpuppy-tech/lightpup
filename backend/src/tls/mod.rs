//! HTTPS: the listener, the certificates it serves, and getting them from an ACME authority such as
//! Let's Encrypt.
//!
//! Every domain has a directory with `cert.pem` and `key.pem`. A file named `automatic` marks
//! certificates that LightPup requested and therefore renews; uploaded ones are left alone.

mod acme;

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use axum::{
    extract::FromRequestParts,
    http::{request::Parts, Extensions, HeaderMap},
    Extension,
};
use chrono::{DateTime, Utc};
use rustls::crypto::ring;
use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer, ServerName};
use rustls::server::{ClientHello, ParsedCertificate, ResolvesServerCert, ServerConfig};
use rustls::sign::CertifiedKey;

use crate::config::Config;
use crate::{deploy, router, AppResult, AppState, Error};

const CHALLENGE_PATH: &str = "/.well-known/acme-challenge/";
const CHECK_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Debug)]
struct Certificate {
    key: Arc<CertifiedKey>,
    not_before: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    automatic: bool,
}

/// The last failed request for a domain. Authorities limit failures, so retries slow down.
#[derive(Debug, Clone)]
struct Failure {
    message: String,
    count: u32,
    retry_at: DateTime<Utc>,
}

#[derive(Debug, serde::Serialize)]
pub struct CertificateInfo {
    pub domain: String,
    /// Not set while there is no certificate.
    pub expires_at: Option<DateTime<Utc>>,
    /// Requested and renewed by LightPup.
    pub automatic: bool,
    /// Why the last request failed.
    pub error: Option<String>,
}

#[derive(Debug)]
pub struct TlsManager {
    dir: PathBuf,
    acme: acme::Settings,
    certificates: RwLock<HashMap<String, Certificate>>,
    failures: Mutex<HashMap<String, Failure>>,
    /// Token and answer of challenges in progress.
    challenges: RwLock<HashMap<String, String>>,
    /// One order at a time, so nobody requests the same certificate twice.
    ordering: tokio::sync::Mutex<()>,
}

impl TlsManager {
    pub fn new(config: &Config) -> AppResult<Self> {
        let dir = config.data_dir.join("certs");
        std::fs::create_dir_all(&dir)?;
        restrict_to_owner(&dir)?;
        let mut certificates = HashMap::new();
        for entry in std::fs::read_dir(&dir)?.flatten() {
            let (path, domain) = (entry.path(), entry.file_name());
            if !path.join("cert.pem").exists() {
                continue;
            }
            let domain = domain.to_string_lossy().into_owned();
            match load(&path, &domain) {
                Ok(certificate) => drop(certificates.insert(domain, certificate)),
                Err(e) => tracing::warn!("Ignoring the certificate for {domain}: {e}"),
            }
        }
        Ok(Self {
            acme: acme::Settings {
                directory: config.acme_directory.clone(),
                root: config.acme_root.clone(),
                account_file: dir.join("account.json"),
            },
            dir,
            certificates: RwLock::new(certificates),
            failures: Mutex::default(),
            challenges: RwLock::default(),
            ordering: tokio::sync::Mutex::default(),
        })
    }

    /// Whether HTTPS works for this domain right now.
    pub fn is_secured(&self, domain: &str) -> bool {
        read(&self.certificates)
            .get(domain)
            .is_some_and(|c| c.expires_at > Utc::now())
    }

    /// The answer to an authority that checks whether a domain leads here.
    pub fn challenge_answer(&self, path: &str) -> Option<String> {
        let token = path.strip_prefix(CHALLENGE_PATH)?;
        read(&self.challenges).get(token).cloned()
    }

    /// Existing certificates, and the state of `wanted` domains that have none.
    pub fn list(&self, wanted: Vec<String>) -> Vec<CertificateInfo> {
        let certificates = read(&self.certificates);
        let failures = lock(&self.failures);
        let mut list: BTreeMap<String, CertificateInfo> = BTreeMap::new();
        for domain in certificates.keys().cloned().chain(wanted) {
            let certificate = certificates.get(&domain);
            let info = CertificateInfo {
                expires_at: certificate.map(|c| c.expires_at),
                automatic: certificate.map_or(true, |c| c.automatic),
                error: failures.get(&domain).map(|f| f.message.clone()),
                domain: domain.clone(),
            };
            list.insert(domain, info);
        }
        list.into_values().collect()
    }

    /// Check and store a certificate the user supplies.
    pub fn upload(&self, domain: &str, cert_pem: &str, key_pem: &str) -> AppResult<()> {
        let certificate = parse(domain, cert_pem.as_bytes(), key_pem.as_bytes(), false)?;
        if certificate.expires_at <= Utc::now() {
            return Err(Error::InvalidInput("The certificate has expired".into()));
        }
        self.store(domain, cert_pem, key_pem, certificate)
    }

    pub fn delete(&self, domain: &str) -> AppResult<()> {
        if write(&self.certificates).remove(domain).is_none() {
            return Err(Error::NotFound(format!("No certificate for {domain}")));
        }
        std::fs::remove_dir_all(self.dir.join(domain))?;
        Ok(())
    }

    /// Get a certificate from the authority.
    pub async fn request(&self, domain: &str) -> AppResult<()> {
        let _guard = self.ordering.lock().await;
        tracing::info!("Requesting a certificate for {domain}");
        let result = match acme::order(&self.acme, domain, &self.challenges).await {
            Ok((cert_pem, key_pem)) => parse(domain, cert_pem.as_bytes(), key_pem.as_bytes(), true)
                .and_then(|certificate| self.store(domain, &cert_pem, &key_pem, certificate)),
            Err(e) => Err(e),
        };
        let mut failures = lock(&self.failures);
        match &result {
            Ok(()) => {
                tracing::info!("Got a certificate for {domain}");
                failures.remove(domain);
            }
            Err(e) => {
                tracing::warn!("No certificate for {domain}: {e}");
                let count = failures.get(domain).map_or(0, |f| f.count) + 1;
                let failure = Failure {
                    message: e.to_string(),
                    count,
                    retry_at: Utc::now() + retry_delay(count),
                };
                failures.insert(domain.to_string(), failure);
            }
        }
        result
    }

    fn is_due(&self, domain: &str) -> bool {
        let now = Utc::now();
        if lock(&self.failures)
            .get(domain)
            .is_some_and(|f| f.retry_at > now)
        {
            return false;
        }
        match read(&self.certificates).get(domain) {
            Some(c) => c.automatic && now >= renewal_time(c.not_before, c.expires_at),
            None => true,
        }
    }

    fn store(
        &self,
        domain: &str,
        cert_pem: &str,
        key_pem: &str,
        certificate: Certificate,
    ) -> AppResult<()> {
        let dir = self.dir.join(domain);
        std::fs::create_dir_all(&dir)?;
        let marker = dir.join("automatic");
        if certificate.automatic {
            write_private(&marker, "")?;
        } else if marker.exists() {
            std::fs::remove_file(marker)?;
        }
        write_private(&dir.join("key.pem"), key_pem)?;
        write_private(&dir.join("cert.pem"), cert_pem)?;
        write(&self.certificates).insert(domain.to_string(), certificate);
        Ok(())
    }
}

impl ResolvesServerCert for TlsManager {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let domain = hello.server_name()?.to_ascii_lowercase();
        let certificates = read(&self.certificates);
        certificates.get(&domain).map(|c| c.key.clone())
    }
}

/// Serve the application over HTTPS until `handle` is shut down.
pub async fn serve(
    state: AppState,
    listener: TcpListener,
    handle: axum_server::Handle,
) -> anyhow::Result<()> {
    let mut config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_cert_resolver(state.tls.clone());
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let config = axum_server::tls_rustls::RustlsConfig::from_config(Arc::new(config));
    let app = router(state).layer(Extension(OverTls));
    listener.set_nonblocking(true)?;
    axum_server::from_tcp_rustls(listener, config)
        .handle(handle)
        .serve(app.into_make_service_with_connect_info::<SocketAddr>())
        .await?;
    Ok(())
}

/// Get missing certificates and renew old ones, forever.
pub async fn keep_certificates(state: AppState) {
    loop {
        match wanted_domains(&state).await {
            Ok(domains) => {
                for domain in domains {
                    if state.tls.is_due(&domain) {
                        // Logged and remembered for the certificates page.
                        let _ = state.tls.request(&domain).await;
                    }
                }
            }
            Err(e) => tracing::warn!("Looking for domains without certificate: {e}"),
        }
        tokio::time::sleep(CHECK_INTERVAL).await;
    }
}

/// Domains that should have a certificate: the dashboard's and those of applications on this server.
/// Empty while HTTPS is off.
pub async fn wanted_domains(state: &AppState) -> AppResult<Vec<String>> {
    let mut domains = Vec::new();
    if state.config.https_listen.is_none() {
        return Ok(domains);
    }
    let app_url = state.config.app_url.parse::<axum::http::Uri>().ok();
    if let Some(host) = app_url.as_ref().and_then(|url| url.host()) {
        domains.push(host.to_ascii_lowercase());
    }
    for app in state.db.get_applications_with_domain().await? {
        if deploy::is_local(state, &app).await? {
            domains.extend(app.domain.map(|d| d.to_ascii_lowercase()));
        }
    }
    domains.retain(|d| is_public_name(d));
    domains.sort();
    domains.dedup();
    Ok(domains)
}

/// No authority issues certificates for addresses and names that only exist locally.
fn is_public_name(domain: &str) -> bool {
    let last = domain.rsplit('.').next().unwrap_or_default();
    let local = ["localhost", "local", "internal", "lan", "test", "arpa"];
    domain.contains('.') && domain.parse::<IpAddr>().is_err() && !local.contains(&last)
}

/// After two thirds of its life, which leaves weeks for retries.
fn renewal_time(not_before: DateTime<Utc>, expires_at: DateTime<Utc>) -> DateTime<Utc> {
    expires_at - (expires_at - not_before) / 3
}

/// 15 minutes, doubling up to a day.
fn retry_delay(failures: u32) -> chrono::Duration {
    let minutes = 15 * 2_i64.pow(failures.saturating_sub(1).min(7));
    chrono::Duration::minutes(minutes.min(24 * 60))
}

/// Marks requests that arrived through [`serve`].
#[derive(Clone, Copy)]
struct OverTls;

/// Whether the client uses HTTPS, with LightPup itself or with a proxy in front of it.
#[derive(Clone, Copy)]
pub struct IsHttps(pub bool);

impl IsHttps {
    pub fn of(extensions: &Extensions, headers: &HeaderMap) -> Self {
        let proto = headers.get("x-forwarded-proto");
        Self(Self::direct(extensions) || proto.is_some_and(|p| p.as_bytes() == b"https"))
    }

    pub fn direct(extensions: &Extensions) -> bool {
        extensions.get::<OverTls>().is_some()
    }
}

#[axum::async_trait]
impl<S: Send + Sync> FromRequestParts<S> for IsHttps {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(Self::of(&parts.extensions, &parts.headers))
    }
}

fn load(dir: &Path, domain: &str) -> AppResult<Certificate> {
    let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
    let automatic = dir.join("automatic").exists();
    parse(
        domain,
        &std::fs::read(cert)?,
        &std::fs::read(key)?,
        automatic,
    )
}

/// Read a certificate chain and its key, and check that they belong together and to `domain`.
fn parse(domain: &str, cert_pem: &[u8], key_pem: &[u8], automatic: bool) -> AppResult<Certificate> {
    let invalid = |message: String| Error::InvalidInput(message);
    let chain = CertificateDer::pem_slice_iter(cert_pem)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| invalid(format!("The certificate is not valid PEM: {e}")))?;
    let first = chain
        .first()
        .ok_or_else(|| invalid("No certificate found in the PEM text".into()))?;
    let unreadable = |_| invalid("The certificate cannot be read".into());

    let name = ServerName::try_from(domain).map_err(|e| invalid(e.to_string()))?;
    let parsed = ParsedCertificate::try_from(first).map_err(|e| invalid(e.to_string()))?;
    rustls::client::verify_server_name(&parsed, &name)
        .map_err(|_| invalid(format!("The certificate is not for {domain}")))?;
    let (_, x509) = x509_parser::parse_x509_certificate(first).map_err(unreadable)?;
    let time = |t: x509_parser::time::ASN1Time| {
        DateTime::from_timestamp(t.timestamp(), 0)
            .ok_or_else(|| invalid("The certificate has an invalid date".into()))
    };
    let not_before = time(x509.validity().not_before)?;
    let expires_at = time(x509.validity().not_after)?;

    let key = PrivateKeyDer::from_pem_slice(key_pem)
        .map_err(|_| invalid("No private key found in the PEM text".into()))?;
    let key = CertifiedKey::from_der(chain, key, &ring::default_provider())
        .map_err(|e| invalid(format!("The private key does not fit: {e}")))?;
    Ok(Certificate {
        key: Arc::new(key),
        not_before,
        expires_at,
        automatic,
    })
}

/// Replace a file in one step, readable by its owner only.
fn write_private(path: &Path, content: &str) -> AppResult<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(content.as_bytes())?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}

fn restrict_to_owner(dir: &Path) -> AppResult<()> {
    use std::os::unix::fs::PermissionsExt;
    Ok(std::fs::set_permissions(
        dir,
        std::fs::Permissions::from_mode(0o700),
    )?)
}

fn read<T>(lock: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|e| e.into_inner())
}

fn write<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(|e| e.into_inner())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_names_get_certificates() {
        for name in ["example.com", "app.example.co.uk"] {
            assert!(is_public_name(name), "{name}");
        }
        for name in ["localhost", "x.preview.localhost", "nas.local", "10.0.0.1"] {
            assert!(!is_public_name(name), "{name}");
        }
    }

    #[test]
    fn retries_slow_down() {
        let minutes: Vec<_> = [1, 2, 3, 7, 8, 100]
            .map(|n| retry_delay(n).num_minutes())
            .into();
        assert_eq!(minutes, [15, 30, 60, 960, 1440, 1440]);
    }

    #[test]
    fn renewal_after_two_thirds() {
        let day = |d| DateTime::from_timestamp(d * 86_400_i64, 0).unwrap();
        assert_eq!(renewal_time(day(0), day(90)), day(60));
    }

    #[test]
    fn certificates_are_checked() {
        let own = rcgen::generate_simple_self_signed(["a.example.com".to_string()]).unwrap();
        let other = rcgen::generate_simple_self_signed(["a.example.com".to_string()]).unwrap();
        let (cert, key) = (own.cert.pem(), own.key_pair.serialize_pem());
        let check = |domain: &str, cert: &str, key: &str| {
            parse(domain, cert.as_bytes(), key.as_bytes(), false)
                .map(drop)
                .map_err(|e| e.to_string())
        };
        assert_eq!(check("a.example.com", &cert, &key), Ok(()));
        let error = |r: Result<(), String>| r.unwrap_err();
        assert!(error(check("b.example.com", &cert, &key)).contains("not for b.example.com"));
        assert!(error(check("a.example.com", "x", &key)).contains("No certificate"));
        assert!(error(check("a.example.com", &cert, "x")).contains("No private key"));
        let other_key = other.key_pair.serialize_pem();
        assert!(error(check("a.example.com", &cert, &other_key)).contains("does not fit"));
    }
}
