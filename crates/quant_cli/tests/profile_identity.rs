//! Exercise profile pairing through the command line with a synthetic vault.

#![cfg(unix)]

use std::fs;
use std::process::Output;
use std::sync::Arc;
use std::time::Duration;

use quant_client::Identity;
use quant_crypto::KdfParams;
use quant_daemon::State;
use quant_store::ClientStatus;
use quant_store::Vault;
use quant_store::VaultPaths;
use tokio::process::Command;
use tokio::time::timeout;

const ENTRY_POINTS: &[&[&str]] = &[
	&["pair", "--name", "synthetic client"],
	&["mcp"],
	&[
		"import",
		"activitywatch",
		"--file",
		"export.json",
		"--dry-run",
	],
];

struct Profiles {
	dir: tempfile::TempDir,
	vault: VaultPaths,
}

impl Profiles {
	fn new() -> Self {
		let dir = tempfile::tempdir_in("/tmp").unwrap();
		let vault = VaultPaths::new(dir.path().join("vault"));
		fs::write(dir.path().join("export.json"), br#"{"buckets":{}}"#).unwrap();
		fs::write(
			dir.path().join("initialize.json"),
			br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"Fixture","version":"1.0.0"}}}"#,
		)
		.unwrap();
		Self { dir, vault }
	}

	async fn start_daemon(&self) -> Arc<State> {
		let vault = Vault::create(
			self.vault.clone(),
			"synthetic fixture passphrase",
			KdfParams::INSECURE_FAST,
		)
		.unwrap();
		let state = Arc::new(State::new(vault).unwrap());
		let serving = Arc::clone(&state);
		let socket = self.vault.socket();
		let path = socket.clone();
		tokio::spawn(async move {
			quant_daemon::serve_socket(serving, &path, std::future::pending())
				.await
				.unwrap();
		});
		timeout(Duration::from_secs(5), async {
			while !socket.exists() {
				tokio::time::sleep(Duration::from_millis(5)).await;
			}
		})
		.await
		.unwrap();
		state
	}

	async fn run(&self, args: &[&str]) -> Output {
		let mut command = Command::new(env!("CARGO_BIN_EXE_quant"));
		command
			.env_clear()
			.env("QUANT_CONFIG", self.dir.path())
			.env("QUANT_MCP_VENDOR", "synthetic vendor")
			.env("QUANT_MCP_MODEL", "synthetic model")
			.current_dir(self.dir.path())
			.arg("--vault")
			.arg(&self.vault.root)
			.args(["--profile", args[0]])
			.args(args)
			.kill_on_drop(true);

		if args[0] == "mcp" {
			command.stdin(fs::File::open(self.dir.path().join("initialize.json")).unwrap());
		}

		timeout(Duration::from_secs(10), command.output())
			.await
			.unwrap()
			.unwrap()
	}
}

#[tokio::test]
async fn corrupt_and_unreadable_identities_stop_pairing() {
	let profiles = Profiles::new();
	let state = profiles.start_daemon().await;
	let corrupt = br#"{"name":"fixture","client":null,"key":"broken"}"#;

	for args in ENTRY_POINTS {
		let path = Identity::path(profiles.dir.path(), args[0]);
		fs::write(&path, corrupt).unwrap();
		let output = profiles.run(args).await;
		assert!(!output.status.success(), "{args:?}: {output:?}");
		assert!(String::from_utf8_lossy(&output.stderr).contains("corrupt identity key"));
		assert_eq!(fs::read(&path).unwrap(), corrupt);

		fs::remove_file(&path).unwrap();
		// Reading a directory as an identity fails even when tests run as root.
		fs::create_dir(&path).unwrap();
		let marker = path.join("existing");
		fs::write(&marker, corrupt).unwrap();
		let output = profiles.run(args).await;
		assert!(!output.status.success(), "{args:?}: {output:?}");
		assert!(String::from_utf8_lossy(&output.stderr).contains("could not open identity"));
		assert_eq!(fs::read(&marker).unwrap(), corrupt);
	}

	assert!(state.vault.store.clients().unwrap().is_empty());
}

#[tokio::test]
async fn each_entry_point_pairs_the_same_seed_after_a_connection_failure() {
	let profiles = Profiles::new();
	let mut unpaired = Vec::new();
	for args in ENTRY_POINTS {
		let output = profiles.run(args).await;
		assert!(
			String::from_utf8_lossy(&output.stderr).contains("cannot reach quantd"),
			"{output:?}"
		);
		let path = Identity::path(profiles.dir.path(), args[0]);
		let identity = Identity::load(&path).unwrap();
		assert_eq!(identity.client, None);
		unpaired.push((path, identity.key().public()));
	}

	let state = profiles.start_daemon().await;
	for (args, (path, key)) in ENTRY_POINTS.iter().zip(unpaired) {
		let output = profiles.run(args).await;
		assert!(output.status.success(), "{args:?}: {output:?}");
		let identity = Identity::load(&path).unwrap();
		assert_eq!(identity.key().public(), key);
		let client = state.vault.store.client_by_key(&key).unwrap().unwrap();
		assert_eq!(identity.client, Some(client.id));
		assert_eq!(client.status, ClientStatus::Pending);
	}
	assert_eq!(
		state.vault.store.clients().unwrap().len(),
		ENTRY_POINTS.len()
	);
}

#[tokio::test]
async fn explicit_pair_retries_refused_requests_and_reuses_pending_and_revoked_clients() {
	let profiles = Profiles::new();
	let state = profiles.start_daemon().await;
	let path = Identity::path(profiles.dir.path(), "pair");
	let refused = profiles.run(&["pair", "--scope", "invalid-scope"]).await;
	assert!(!refused.status.success(), "{refused:?}");
	assert!(
		String::from_utf8_lossy(&refused.stderr).contains("(400)"),
		"{refused:?}"
	);
	assert!(state.vault.store.clients().unwrap().is_empty());
	let unpaired = Identity::load(&path).unwrap();
	assert_eq!(unpaired.client, None);

	let request = ENTRY_POINTS[0];
	let first = profiles.run(request).await;
	assert!(first.status.success(), "{first:?}");
	assert!(String::from_utf8_lossy(&first.stdout).contains("Status: Pending"));
	let pending = profiles.run(request).await;
	assert!(pending.status.success(), "{pending:?}");
	assert_eq!(first.stdout, pending.stdout);
	let client = Identity::load(&path).unwrap().client.unwrap();
	state
		.vault
		.store
		.set_client_status(client, ClientStatus::Revoked)
		.unwrap();

	let revoked = profiles.run(request).await;
	assert!(revoked.status.success(), "{revoked:?}");
	assert!(String::from_utf8_lossy(&revoked.stdout).contains("Status: Revoked"));
	let identity = Identity::load(&path).unwrap();
	assert_eq!(identity.client, Some(client));
	assert_eq!(identity.key().public(), unpaired.key().public());
	assert_eq!(state.vault.store.clients().unwrap().len(), 1);
}
