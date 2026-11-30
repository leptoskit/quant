//! Accept exactly one certificate: the daemon's, by SHA-256 fingerprint.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::Mutex;

use rustls::DigitallySignedStruct;
use rustls::SignatureScheme;
use rustls::client::danger::HandshakeSignatureValid;
use rustls::client::danger::ServerCertVerified;
use rustls::client::danger::ServerCertVerifier;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::ServerName;
use rustls::pki_types::UnixTime;
use sha2::Digest;

static CRYPTO_PROVIDER: LazyLock<Arc<CryptoProvider>> =
	LazyLock::new(|| Arc::new(rustls::crypto::ring::default_provider()));

/// Process-wide cache of pinned TLS connectors keyed by certificate SHA-256
/// fingerprint. Reusing the same `Arc<ClientConfig>` avoids rebuilding crypto
/// providers and keeps rustls's TLS 1.3 session ticket cache warm across
/// connections and short-lived clients.
static CONNECTOR_CACHE: LazyLock<Mutex<HashMap<[u8; 32], tokio_rustls::TlsConnector>>> =
	LazyLock::new(|| Mutex::new(HashMap::new()));

const MAX_CACHED_CONNECTORS: usize = 64;

#[derive(Debug)]
struct Pinned {
	fingerprint: [u8; 32],
	provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
	fn verify_server_cert(
		&self,
		end_entity: &CertificateDer<'_>,
		_intermediates: &[CertificateDer<'_>],
		_server_name: &ServerName<'_>,
		_ocsp: &[u8],
		_now: UnixTime,
	) -> Result<ServerCertVerified, rustls::Error> {
		let seen: [u8; 32] = sha2::Sha256::digest(end_entity.as_ref()).into();
		if seen == self.fingerprint {
			Ok(ServerCertVerified::assertion())
		} else {
			Err(rustls::Error::General(
				"the daemon's certificate does not match the paired fingerprint".into(),
			))
		}
	}

	fn verify_tls12_signature(
		&self,
		message: &[u8],
		cert: &CertificateDer<'_>,
		dss: &DigitallySignedStruct,
	) -> Result<HandshakeSignatureValid, rustls::Error> {
		rustls::crypto::verify_tls12_signature(
			message,
			cert,
			dss,
			&self.provider.signature_verification_algorithms,
		)
	}

	fn verify_tls13_signature(
		&self,
		message: &[u8],
		cert: &CertificateDer<'_>,
		dss: &DigitallySignedStruct,
	) -> Result<HandshakeSignatureValid, rustls::Error> {
		rustls::crypto::verify_tls13_signature(
			message,
			cert,
			dss,
			&self.provider.signature_verification_algorithms,
		)
	}

	fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
		self.provider
			.signature_verification_algorithms
			.supported_schemes()
	}
}

/// A cached TLS connector that trusts only the certificate with `fingerprint`
/// and advertises HTTP/2 (`h2`) with fallback to `http/1.1`.
pub(crate) fn connector(
	fingerprint: [u8; 32],
) -> Result<tokio_rustls::TlsConnector, rustls::Error> {
	{
		let cache = CONNECTOR_CACHE
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		if let Some(existing) = cache.get(&fingerprint) {
			return Ok(existing.clone());
		}
	}
	let provider = Arc::clone(&CRYPTO_PROVIDER);
	let mut config = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
		.with_safe_default_protocol_versions()?
		.dangerous()
		.with_custom_certificate_verifier(Arc::new(Pinned {
			fingerprint,
			provider,
		}))
		.with_no_client_auth();
	config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
	let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
	let mut cache = CONNECTOR_CACHE
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	if cache.len() >= MAX_CACHED_CONNECTORS {
		cache.clear();
	}
	cache.insert(fingerprint, connector.clone());
	Ok(connector)
}

/// Parse a hex fingerprint.
pub fn parse_fingerprint(hex: &str) -> Option<[u8; 32]> {
	let cleaned: String = hex.chars().filter(|c| *c != ':').collect();
	hex::decode(cleaned).ok()?.try_into().ok()
}
