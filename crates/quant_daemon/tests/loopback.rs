//! Serving over loopback TLS, as the daemon does on Windows: the endpoint
//! file names the port and certificate, a client that pins it gets through,
//! and a second daemon for the same vault is refused its claim.

use std::sync::Arc;

use quant_client::Endpoint;
use quant_client::OwnerSession;
use quant_crypto::KdfParams;
use quant_daemon::State;
use quant_store::Vault;
use quant_store::VaultPaths;

const PASS: &str = "correct horse battery staple";

#[tokio::test]
async fn a_loopback_daemon_names_itself_and_serves_pinned_clients() {
	let dir = tempfile::tempdir().unwrap();
	let paths = VaultPaths::new(dir.path().join("v"));
	let vault = Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).unwrap();
	let state = Arc::new(State::new(vault).unwrap());
	let file = paths.root.join("quant.endpoint");
	let claim = quant_daemon::claim(&file).unwrap();
	let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
	let serving = Arc::clone(&state);
	let path = file.clone();
	let daemon = tokio::spawn(async move {
		quant_daemon::serve_loopback(serving, &path, async {
			let _ = stopped.await;
		})
		.await
	});
	for _ in 0..200 {
		if file.exists() {
			break;
		}
		tokio::time::sleep(std::time::Duration::from_millis(10)).await;
	}
	let named = quant_core::paths::read_loopback_endpoint(&file).unwrap();
	assert!(named.address.ip().is_loopback());
	assert_eq!(
		named.fingerprint,
		quant_daemon::tls::TlsIdentity::load_or_create(&state.vault.store)
			.unwrap()
			.fingerprint()
	);

	let endpoint = Endpoint::Tls {
		address: named.address.to_string(),
		fingerprint: quant_client::parse_fingerprint(&named.fingerprint).unwrap(),
	};
	OwnerSession::open(endpoint, PASS).await.unwrap();

	// Another certificate is refused, so nobody else can stand in for it.
	let impostor = Endpoint::Tls {
		address: named.address.to_string(),
		fingerprint: [7; 32],
	};
	assert!(OwnerSession::open(impostor, PASS).await.is_err());

	let second = quant_daemon::claim(&file).unwrap_err();
	assert_eq!(second.kind(), std::io::ErrorKind::AddrInUse);

	stop.send(()).unwrap();
	daemon.await.unwrap().unwrap();
	assert!(!file.exists(), "a stopped daemon takes its name down");
	drop(claim);
	drop(quant_daemon::claim(&file).unwrap());
}
