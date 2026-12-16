//! Run Playwright against the built guest, shipping gateway and a disposable
//! daemon. Chromium is the default. Set `QUANT_WEB_BROWSER=webkit` to opt in.

#![cfg(unix)]

use std::env;
use std::path::Path;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use quant_api::CaptureStatus;
use quant_crypto::KdfParams;
use quant_daemon::State;
use quant_store::Vault;
use quant_store::VaultPaths;
use tokio::io::AsyncBufReadExt;
use tokio::io::BufReader;
use tokio::net::UnixStream;
use tokio::process::Command;
use tokio::time::sleep;
use tokio::time::timeout;

const PASS: &str = "synthetic browser passphrase";
const RECORDS: u64 = 37;
const WAIT: Duration = Duration::from_secs(15);

#[tokio::test]
#[ignore = "requires the built web and landing targets and a Playwright browser"]
async fn owner_console_in_browser() {
	let root = Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../..")
		.canonicalize()
		.unwrap();
	let assets =
		env::var_os("QUANT_WEB_ASSETS").map_or_else(|| root.join("dist/web"), PathBuf::from);
	let landing =
		env::var("QUANT_LANDING_URL").expect("set QUANT_LANDING_URL to the local landing server");
	let fixture = tempfile::tempdir().unwrap();
	let paths = VaultPaths::new(fixture.path().join("vault"));
	let vault = Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).unwrap();
	let vault_id = vault.manifest.vault_id.clone();
	let state = Arc::new(State::new(vault).unwrap());
	state.capture.lock().unwrap().insert(
		"screen".into(),
		CaptureStatus {
			source: "screen".into(),
			running: true,
			detail: None,
			captured: RECORDS,
			last: None,
		},
	);

	let socket = paths.socket();
	paths.secure_socket_dir().unwrap();
	let daemon_socket = socket.clone();
	tokio::spawn(async move {
		quant_daemon::serve_socket(state, &daemon_socket, std::future::pending())
			.await
			.unwrap();
	});
	timeout(WAIT, async {
		while UnixStream::connect(&socket).await.is_err() {
			sleep(Duration::from_millis(10)).await;
		}
	})
	.await
	.expect("disposable daemon starts");

	let mut gateway = Command::new(env!("CARGO_BIN_EXE_quant-web"))
		.arg("--vault")
		.arg(&paths.root)
		.arg("--assets")
		.arg(&assets)
		.args(["--port", "0"])
		.stdout(Stdio::piped())
		.kill_on_drop(true)
		.spawn()
		.unwrap();
	let mut lines = BufReader::new(gateway.stdout.take().unwrap()).lines();
	let line = timeout(WAIT, lines.next_line())
		.await
		.unwrap()
		.unwrap()
		.expect("gateway starts with the product web build");
	let origin = line.strip_prefix("whelmo owner web listening on ").unwrap();

	let result = Command::new("node")
		.arg("tests/web/browser.cjs")
		.current_dir(root)
		.env("QUANT_WEB_URL", origin)
		.env("QUANT_LANDING_URL", landing)
		.env("QUANT_TEST_PASSPHRASE", PASS)
		.env("QUANT_TEST_VAULT_ID", vault_id)
		.env("QUANT_TEST_CAPTURED", RECORDS.to_string())
		.kill_on_drop(true)
		.status()
		.await
		.unwrap();
	assert!(result.success(), "owner console browser checks failed");
}
