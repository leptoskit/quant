//! The phone's worker against a live daemon: pairing from a pasted link over
//! pinned TLS, queueing plugin replies exactly as the plugins encode them,
//! and delivering them under the phone's write-only grant.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use jiff::SignedDuration;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use leptoskit_plugin_app_usage::EventKind;
use leptoskit_plugin_app_usage::UsageEvent;
use leptoskit_plugin_app_usage::UsageSession;
use leptoskit_plugin_battery as battery;
use leptoskit_plugin_location::Fix;
use leptoskit_plugin_location::Provider;
use leptoskit_plugin_thermal as thermal;
use quant_access::Scopes;
use quant_api::ApproveRequest;
use quant_client::Endpoint;
use quant_client::Identity;
use quant_client::OwnerSession;
use quant_core::SeriesBatch;
use quant_core::TimeRange;
use quant_crypto::KdfParams;
use quant_model::phone::Command;
use quant_model::phone::Link;
use quant_model::phone::PHONE_SCOPES;
use quant_model::phone::Reading;
use quant_model::phone::Reply;
use quant_model::phone::ReplyData;
use quant_model::phone::STATS_SCOPES;
use quant_model::phone::Snapshot;
use quant_model::phone::Source;
use quant_model::phone::StatsAccess;
use quant_model::phone::StatsWindow;
use quant_model::phone::Storage;
use quant_model::phone::WATCH_SCOPES;
use quant_phone::Config;
use quant_phone::Job;
use quant_phone::Request;
use quant_phone::Shared;
use quant_store::RecordQuery;
use quant_store::Selector;
use quant_store::Vault;
use quant_store::VaultPaths;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::net::TcpStream;
use tokio::sync::mpsc::UnboundedSender;

const PASS: &str = "correct horse battery staple";

struct Daemon {
	state: Arc<quant_daemon::State>,
	owner: Endpoint,
	address: SocketAddr,
	link: String,
	_dir: tempfile::TempDir,
}

/// A daemon on a local socket for its owner and on pinned TLS for phones.
async fn daemon() -> Daemon {
	let dir = tempfile::tempdir().unwrap();
	let paths = VaultPaths::new(dir.path().join("v"));
	let state = Arc::new(
		quant_daemon::State::new(
			Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).unwrap(),
		)
		.unwrap(),
	);
	let socket = paths.socket();
	let serving = Arc::clone(&state);
	let path = socket.clone();
	tokio::spawn(async move {
		quant_daemon::serve_socket(serving, &path, std::future::pending())
			.await
			.unwrap();
	});
	while !socket.exists() {
		tokio::time::sleep(Duration::from_millis(5)).await;
	}

	let identity = quant_daemon::tls::TlsIdentity::load_or_create(&state.vault.store).unwrap();
	let fingerprint = identity.fingerprint();
	let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
	let address = probe.local_addr().unwrap();
	drop(probe);
	let serving = Arc::clone(&state);
	tokio::spawn(async move {
		quant_daemon::serve_tls(serving, address, &identity, std::future::pending())
			.await
			.unwrap();
	});
	while tokio::net::TcpStream::connect(address).await.is_err() {
		tokio::time::sleep(Duration::from_millis(5)).await;
	}

	Daemon {
		state,
		owner: Endpoint::Unix(socket),
		address,
		link: format!("quant://link?addr={address}&fp={fingerprint}&vault=test"),
		_dir: dir,
	}
}

impl Daemon {
	async fn approve(&self, code: &str) {
		OwnerSession::open(self.owner.clone(), PASS)
			.await
			.unwrap()
			.approve(&ApproveRequest {
				client: code.to_owned(),
				scopes: Some(PHONE_SCOPES.iter().map(|s| (*s).to_owned()).collect()),
				label: None,
				lookback_hours: None,
				expires_in_hours: None,
				limits: None,
				unredacted: false,
				deny_classes: None,
			})
			.await
			.unwrap();
	}
}

/// The worker, driven the way the service drives it.
struct Phone {
	jobs: Option<UnboundedSender<Request>>,
	shared: Arc<Shared>,
	thread: Option<std::thread::JoinHandle<()>>,
	ticket: u64,
}

impl Phone {
	fn start(data: &Path) -> Self {
		Self::start_with(Config {
			data: data.to_path_buf(),
			name: "Seeker".into(),
			tz: TimeZone::UTC,
			is_watch: false,
		})
	}

	fn start_with(config: Config) -> Self {
		let shared = Arc::new(Shared::default());
		let (jobs, thread) = quant_phone::spawn(config, Arc::clone(&shared)).unwrap();
		Self {
			jobs: Some(jobs),
			shared,
			thread: Some(thread),
			ticket: 0,
		}
	}

	async fn ask(&mut self, job: Job) -> Reply {
		self.ticket += 1;
		let ticket = self.ticket;
		self.jobs
			.as_ref()
			.unwrap()
			.send(Request {
				job,
				ticket: Some(ticket),
			})
			.unwrap();
		for _ in 0..4000 {
			if let Some((_, reply)) = self
				.shared
				.take_replies()
				.into_iter()
				.find(|(answered, _)| *answered == ticket)
			{
				return reply;
			}
			tokio::time::sleep(Duration::from_millis(5)).await;
		}
		panic!("the worker never answered");
	}

	async fn command(&mut self, command: Command) -> Reply {
		self.ask(Job::Command(command)).await
	}

	async fn reading(&mut self, reading: Reading<'_>) -> Reply {
		self.ask(Job::Reading(reading.encode().unwrap())).await
	}

	fn snapshot(&self) -> Snapshot {
		self.shared.snapshot_since(u64::MAX).unwrap()
	}

	/// The snapshot once the worker has finished its first look at the vault.
	async fn settled(&self) -> Snapshot {
		for _ in 0..4000 {
			let snapshot = self.snapshot();
			if snapshot.version > 0 && snapshot.link != Link::Connecting {
				return snapshot;
			}
			tokio::time::sleep(Duration::from_millis(5)).await;
		}
		panic!("the worker never settled");
	}

	fn readings(&self, source: Source) -> u64 {
		self.snapshot()
			.sources
			.iter()
			.find(|row| row.source == source)
			.unwrap()
			.readings
	}

	/// Stop the worker the way closing the service does.
	fn stop(&mut self) {
		self.jobs = None;
		if let Some(thread) = self.thread.take() {
			thread.join().unwrap();
		}
	}
}

impl Drop for Phone {
	fn drop(&mut self) {
		self.stop();
	}
}

fn ms(at: Timestamp) -> i64 {
	at.as_millisecond()
}

#[allow(clippy::cast_precision_loss)]
fn fix(at: Timestamp, latitude: f64) -> Fix {
	Fix {
		timestamp_ms: ms(at) as f64,
		latitude,
		longitude: -0.1276,
		accuracy_m: 12.0,
		altitude_m: Some(30.0),
		altitude_accuracy_m: Some(4.0),
		heading_degrees: None,
		speed_mps: Some(1.2),
		provider: Provider::Fused,
		simulated: Some(false),
	}
}

/// A `next_updates` reply, as the location plugin's native side writes it.
fn updates(dropped: u32, fixes: &[Fix]) -> Vec<u8> {
	let mut bytes = dropped.to_le_bytes().to_vec();
	bytes.extend(u32::try_from(fixes.len()).unwrap().to_le_bytes());
	for fix in fixes {
		bytes.extend(fix.encode().unwrap());
	}
	bytes
}

/// A counted batch, as the app usage plugin's native side writes one.
fn batch(items: &[Vec<u8>]) -> Vec<u8> {
	let mut bytes = u32::try_from(items.len()).unwrap().to_le_bytes().to_vec();
	for item in items {
		bytes.extend(item);
	}
	bytes
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[allow(clippy::too_many_lines)]
async fn a_phone_pairs_from_a_link_spools_readings_and_delivers_them() {
	let daemon = daemon().await;
	let dir = tempfile::tempdir().unwrap();
	let mut phone = Phone::start(dir.path());
	let first = phone.settled().await;
	assert_eq!(first.link, Link::Unpaired);
	assert_eq!(first.storage, Storage::Locked);
	assert!(first.collecting);

	// Only a pairing link is accepted, and nothing is saved for a bad one.
	for refused in ["192.168.1.4:7717", "unix:/tmp/quant.sock", "quant://link"] {
		let reply = phone
			.command(Command::Pair {
				link: refused.into(),
			})
			.await;
		assert!(!reply.ok, "{refused}");
		assert_eq!(phone.snapshot().link, Link::Unpaired);
	}

	// Pairing asks the vault, which answers with a code the owner approves.
	let reply = phone
		.command(Command::Pair {
			link: format!("  {}\n", daemon.link),
		})
		.await;
	assert!(reply.ok, "{reply:?}");
	let pending = phone.snapshot();
	let Link::Pending { code } = &pending.link else {
		panic!("expected a pairing code, got {:?}", pending.link);
	};
	let approve = pending.approve.as_deref().unwrap();
	assert!(
		approve.starts_with(&format!("quant approve {code}")),
		"{approve}"
	);
	for scope in PHONE_SCOPES {
		assert!(approve.contains(&format!("--scope {scope}")), "{approve}");
	}
	assert!(pending.vault.is_some());
	daemon.approve(code).await;

	// Readings wait for storage: nothing is written before the key arrives.
	let now = Timestamp::from_millisecond(ms(Timestamp::now())).unwrap();
	let ago = |minutes: i64| now - SignedDuration::from_mins(minutes);
	let location = updates(1, &[fix(ago(30), 51.5010), fix(ago(20), 51.5020)]);
	assert!(phone.reading(Reading::Location(&location)).await.ok);
	assert_eq!(phone.readings(Source::Location), 0);
	assert_eq!(
		phone.command(Command::UsagePlan).await.data,
		None,
		"no app usage is read before storage opens"
	);

	// The screen fetches a key for the keystore, then opens storage with it.
	let reply = phone.command(Command::NewStorageKey).await;
	let Some(ReplyData::StorageKey { key }) = reply.data else {
		panic!("expected a storage key, got {reply:?}");
	};
	assert!(
		!phone
			.command(Command::OpenStorage {
				key: "not a key".into(),
				fresh: true,
			})
			.await
			.ok
	);
	let opened = phone
		.command(Command::OpenStorage {
			key: key.clone(),
			fresh: true,
		})
		.await;
	assert!(opened.ok, "{opened:?}");
	assert_eq!(phone.snapshot().storage, Storage::Open);

	// The first app usage read covers the last day.
	let reply = phone.command(Command::UsagePlan).await;
	let Some(ReplyData::UsageRange { since_ms, until_ms }) = reply.data else {
		panic!("expected a usage range, got {reply:?}");
	};
	assert!(until_ms >= ms(now) && until_ms - since_ms == 24 * 60 * 60 * 1000);

	// Location, with one fix the native buffer dropped.
	assert!(phone.reading(Reading::Location(&location)).await.ok);
	assert_eq!(phone.readings(Source::Location), 2);
	let row = phone.snapshot();
	let row = row
		.sources
		.iter()
		.find(|row| row.source == Source::Location)
		.unwrap();
	assert!(row.problem.as_deref().unwrap().contains("dropped 1"));
	assert!(row.last.is_some());

	// App usage: sessions, then the transitions in two pages.
	let sessions = batch(&[
		UsageSession {
			package: "com.android.chrome".into(),
			label: "Chrome".into(),
			start_ms: ms(ago(45)),
			end_ms: ms(ago(35)),
		}
		.encode()
		.unwrap(),
		UsageSession {
			package: "org.example.notes".into(),
			label: "Notes".into(),
			start_ms: ms(ago(35)),
			end_ms: ms(ago(25)),
		}
		.encode()
		.unwrap(),
	]);
	let unlocked = batch(&[UsageEvent {
		kind: EventKind::KeyguardHidden,
		timestamp_ms: ms(ago(46)),
		package: None,
	}
	.encode()
	.unwrap()]);
	let dark = batch(&[UsageEvent {
		kind: EventKind::ScreenNonInteractive,
		timestamp_ms: ms(ago(24)),
		package: None,
	}
	.encode()
	.unwrap()]);
	let usage = Reading::Usage {
		until_ms,
		sessions: &sessions,
		events: vec![&unlocked, &dark],
	};
	assert!(phone.reading(usage).await.ok);
	assert_eq!(phone.readings(Source::Usage), 4);
	// The stretch just read is not read again.
	assert_eq!(phone.command(Command::UsagePlan).await.data, None);

	// Power: the first reading stores a level and a state, a repeat nothing.
	let level = battery::Snapshot {
		present: Some(true),
		charge: Some(battery::Charge::new(812).unwrap()),
		state: battery::State::Charging,
		power_save: Some(false),
	}
	.encode();
	let cool = thermal::Snapshot::from_android(thermal::AndroidStatus::None).encode();
	let power = || {
		Reading::Power {
			battery: Some(&level),
			thermal: Some(&cool),
		}
	};
	assert!(phone.reading(power()).await.ok);
	assert_eq!(phone.readings(Source::Power), 2);
	assert!(phone.reading(power()).await.ok);
	assert_eq!(phone.readings(Source::Power), 2);
	// A reading nobody can decode marks its source and stops nothing.
	assert!(phone.reading(Reading::Location(&[1, 2, 3])).await.ok);
	let snapshot = phone.snapshot();
	assert!(
		snapshot.sources[0]
			.problem
			.as_deref()
			.unwrap()
			.contains("could not be read")
	);
	assert!(snapshot.waiting > 0);
	assert_eq!(snapshot.delivered, None);

	// A tick finds the approval and delivers everything.
	assert!(phone.command(Command::Upload).await.ok);
	let delivered = phone.snapshot();
	assert_eq!(delivered.link, Link::Ready, "{delivered:?}");
	assert_eq!(delivered.waiting, 0, "{delivered:?}");
	assert_eq!(delivered.upload_problem, None);
	assert!(delivered.delivered.is_some());
	assert_eq!(delivered.approve, None);

	let store = &daemon.state.vault.store;
	let range = TimeRange::new(ago(60), now + SignedDuration::from_mins(1)).unwrap();
	let fixes = store
		.series(&"location.fix".parse().unwrap(), range, 10_000)
		.unwrap();
	assert_eq!(fixes.iter().map(SeriesBatch::len).sum::<usize>(), 2);
	let focus = store
		.records(
			&RecordQuery::new(Selector::stream("apps.focus".parse().unwrap()), range)
				.oldest_first(),
		)
		.unwrap();
	let apps: Vec<_> = focus
		.iter()
		.map(|record| record.data["app"].as_str().unwrap())
		.collect();
	assert_eq!(apps, ["Chrome", "Notes"]);
	let states = store
		.records(
			&RecordQuery::new(Selector::stream("device.state".parse().unwrap()), range)
				.oldest_first(),
		)
		.unwrap();
	assert_eq!(states.len(), 2);
	let power = store
		.records(&RecordQuery::new(
			Selector::stream("device.power".parse().unwrap()),
			range,
		))
		.unwrap();
	assert_eq!(power.len(), 1);
	assert_eq!(power[0].data["charging"], "charging");

	// Everything the phone needs survives a restart, except the key, which
	// only the keystore holds.
	phone.stop();
	let mut phone = Phone::start(dir.path());
	let again = phone.settled().await;
	assert_eq!(again.link, Link::Ready);
	assert_eq!(again.storage, Storage::Locked);
	let wrong = phone.command(Command::NewStorageKey).await;
	let Some(ReplyData::StorageKey { key: wrong }) = wrong.data else {
		panic!("expected a storage key");
	};
	// The wrong key cannot open the spool the first key sealed.
	let refused = phone
		.command(Command::OpenStorage {
			key: wrong,
			fresh: false,
		})
		.await;
	assert!(!refused.ok);
	assert!(matches!(phone.snapshot().storage, Storage::Failed { .. }));
	assert!(
		phone
			.command(Command::OpenStorage { key, fresh: false })
			.await
			.ok
	);
	assert_eq!(phone.snapshot().storage, Storage::Open);
	assert_eq!(phone.command(Command::UsagePlan).await.data, None);

	// Switched off, the phone keeps nothing.
	assert!(phone.command(Command::Collect { enabled: false }).await.ok);
	let later = updates(0, &[fix(ago(5), 51.5030)]);
	assert!(phone.reading(Reading::Location(&later)).await.ok);
	assert_eq!(phone.snapshot().waiting, 0);
	assert!(!phone.snapshot().collecting);
	assert!(phone.command(Command::Collect { enabled: true }).await.ok);
	assert!(phone.reading(Reading::Location(&later)).await.ok);
	assert_eq!(phone.snapshot().waiting, 1);

	// Forgetting the vault keeps what is waiting and drops the identity.
	assert!(dir.path().join("phone.identity.json").exists());
	assert!(phone.command(Command::Forget).await.ok);
	let forgotten = phone.snapshot();
	assert_eq!(forgotten.link, Link::Unpaired);
	assert_eq!(forgotten.waiting, 1);
	assert!(!dir.path().join("phone.identity.json").exists());
	assert!(phone.command(Command::Upload).await.ok);
	assert_eq!(phone.snapshot().waiting, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_vault_that_is_out_of_reach_is_said_plainly_and_retried() {
	let dir = tempfile::tempdir().unwrap();
	let mut phone = Phone::start(dir.path());
	phone.settled().await;
	let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
	let address = probe.local_addr().unwrap();
	drop(probe);
	let link = format!("quant://link?addr={address}&fp={}", "ab".repeat(32));
	let reply = phone.command(Command::Pair { link }).await;
	assert!(!reply.ok);
	let snapshot = phone.snapshot();
	assert!(matches!(snapshot.link, Link::Unreachable { .. }));
	assert!(snapshot.notice.is_some_and(|notice| notice.error));
	// The link is kept, so the next tick tries again without another paste.
	assert!(snapshot.vault.is_some());
	assert!(phone.command(Command::Tick).await.ok);
	assert!(matches!(phone.snapshot().link, Link::Unreachable { .. }));
}

/// Relay the TLS connection until the daemon has processed pairing, then
/// close it without forwarding the response.
async fn drop_pairing_response(
	listener: &TcpListener,
	daemon: &Daemon,
	identity_path: &Path,
) -> std::io::Result<Identity> {
	let (mut phone, _) = listener.accept().await.unwrap();
	let before_contact = Identity::load(identity_path);
	let mut vault = TcpStream::connect(daemon.address).await.unwrap();
	let (mut from_phone, mut to_phone) = phone.split();
	let (mut from_vault, mut to_vault) = vault.split();
	let relay_reply = async {
		let mut bytes = [0; 8192];
		loop {
			let length = from_vault.read(&mut bytes).await.unwrap();
			assert_ne!(length, 0, "daemon closed before registering the key");
			if !daemon.state.vault.store.clients().unwrap().is_empty() {
				break;
			}
			to_phone.write_all(&bytes[..length]).await.unwrap();
		}
	};
	tokio::select! {
		() = relay_reply => {}
		result = tokio::io::copy(&mut from_phone, &mut to_vault) => {
			panic!("worker closed before the daemon registered its key: {result:?}");
		}
	}
	before_contact
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn collector_persists_its_key_before_contact_and_reuses_it_after_a_lost_reply() {
	let daemon = daemon().await;
	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let link = daemon.link.replace(
		&daemon.address.to_string(),
		&listener.local_addr().unwrap().to_string(),
	);
	let dir = tempfile::tempdir().unwrap();
	let data = dir.path().to_path_buf();
	let config = Config::for_app(data.clone());
	let identity_path = data.join("phone.identity.json");
	let mut phone = Phone::start_with(config.clone());
	assert_eq!(phone.settled().await.link, Link::Unpaired);
	assert!(phone.command(Command::Upload).await.ok);
	assert!(
		!phone
			.command(Command::Pair {
				link: "invalid".into()
			})
			.await
			.ok
	);
	assert!(!identity_path.exists());
	assert!(!data.join("phone.companion.identity.json").exists());

	let (listener, failed, before_contact) = tokio::time::timeout(Duration::from_secs(10), async {
		let (failed, before_contact) = tokio::join!(
			phone.command(Command::Pair { link: link.clone() }),
			drop_pairing_response(&listener, &daemon, &identity_path),
		);
		(listener, failed, before_contact)
	})
	.await
	.expect("the worker should pair through the loopback relay");
	assert!(!failed.ok, "the worker received no pairing reply");
	let before_contact = before_contact.expect("collector identity must exist before TCP contact");
	assert_eq!(before_contact.client, None);
	let public_key = before_contact.key().public();
	let store = &daemon.state.vault.store;
	let registered = store.client_by_key(&public_key).unwrap().unwrap();
	assert_eq!(Identity::load(&identity_path).unwrap().client, None);
	assert_eq!(phone.snapshot().storage, Storage::Locked);
	assert!(!data.join("spool").exists());
	phone.stop();

	let address = daemon.address;
	let forward = tokio::spawn(async move {
		while let Ok((mut phone, _)) = listener.accept().await {
			tokio::spawn(async move {
				let mut vault = TcpStream::connect(address).await.unwrap();
				let _ = tokio::io::copy_bidirectional(&mut phone, &mut vault).await;
			});
		}
	});
	let mut phone = Phone::start_with(config.clone());
	let pending = phone.settled().await;
	assert_eq!(
		pending.link,
		Link::Pending {
			code: registered.pairing_code()
		}
	);
	assert_eq!(pending.storage, Storage::Locked);
	assert!(phone.command(Command::Pair { link: link.clone() }).await.ok);
	let after_retry = Identity::load(&identity_path).unwrap();
	assert_eq!(after_retry.key().public(), public_key);
	assert_eq!(after_retry.client, Some(registered.id));
	assert_eq!(store.clients().unwrap().len(), 1);
	let scopes = if config.is_watch {
		&WATCH_SCOPES[..]
	} else {
		&PHONE_SCOPES[..]
	};
	assert_eq!(registered.requested, Scopes::parse(scopes).unwrap());
	phone.stop();

	let corrupt = b"damaged collector identity";
	std::fs::write(&identity_path, corrupt).unwrap();
	let mut phone = Phone::start_with(config);
	assert!(matches!(
		phone.settled().await.link,
		Link::Unreachable { .. }
	));
	assert!(!phone.command(Command::Pair { link }).await.ok);
	assert_eq!(std::fs::read(&identity_path).unwrap(), corrupt);
	assert_eq!(store.clients().unwrap().len(), 1);
	assert!(!data.join("spool").exists());
	assert!(!data.join("phone.companion.identity.json").exists());
	forward.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_explicit_companion_requests_share_a_key_across_restart() {
	let daemon = daemon().await;
	let dir = tempfile::tempdir().unwrap();
	let data = dir.path();
	let config = Config::for_app(data.to_path_buf());
	let collector_path = data.join("phone.identity.json");
	let companion_path = data.join("phone.companion.identity.json");
	let query = || {
		Command::VaultStats {
			window: StatsWindow::Day,
		}
	};
	let mut first = Phone::start_with(config.clone());
	assert_eq!(first.settled().await.link, Link::Unpaired);
	assert!(!first.command(Command::RequestStats).await.ok);
	assert!(
		first
			.command(Command::Pair {
				link: daemon.link.clone()
			})
			.await
			.ok
	);
	let collector = std::fs::read(&collector_path).unwrap();

	let mut second = Phone::start_with(config.clone());
	assert!(matches!(second.settled().await.link, Link::Pending { .. }));
	assert!(first.command(query()).await.ok);
	assert!(second.command(Command::RefreshCompanion).await.ok);
	assert!(!companion_path.exists());

	let (a, b) = tokio::join!(
		first.command(Command::RequestStats),
		second.command(Command::RequestStats),
	);
	assert!(a.ok || b.ok, "{a:?}, {b:?}");
	// Both requests must reach the vault. Its first registration can race
	// the unique index, but a retry must still use the winning key.
	for reply in [a, b] {
		assert!(
			reply.ok || reply.error.as_deref() == Some("internal error"),
			"{reply:?}"
		);
	}
	let key = Identity::load(&companion_path).unwrap().key().public();
	let store = &daemon.state.vault.store;
	let companion = store.client_by_key(&key).unwrap().unwrap();
	assert_eq!(companion.requested, Scopes::parse(STATS_SCOPES).unwrap());
	for phone in [&mut first, &mut second] {
		let reply = phone.command(Command::RequestStats).await;
		assert!(reply.ok, "{reply:?}");
		let identity = Identity::load(&companion_path).unwrap();
		assert_eq!(identity.key().public(), key);
		assert_eq!(identity.client, Some(companion.id));
		phone.stop();
	}
	assert_eq!(store.clients().unwrap().len(), 2);

	let mut phone = Phone::start_with(config.clone());
	let started = phone.settled().await;
	assert_eq!(started.storage, Storage::Locked);
	assert!(phone.command(Command::RequestStats).await.ok);
	assert_eq!(Identity::load(&companion_path).unwrap().key().public(), key);
	assert!(phone.command(Command::ForgetCompanion).await.ok);
	assert!(phone.command(query()).await.ok);
	assert_eq!(phone.snapshot().stats.access, StatsAccess::NotRequested);
	assert!(!companion_path.exists());
	phone.stop();

	let corrupt = b"damaged companion identity";
	std::fs::write(&companion_path, corrupt).unwrap();
	let mut phone = Phone::start_with(config);
	phone.settled().await;
	assert!(!phone.command(Command::RequestStats).await.ok);
	assert_eq!(std::fs::read(&companion_path).unwrap(), corrupt);
	assert_eq!(std::fs::read(&collector_path).unwrap(), collector);
	assert_eq!(store.clients().unwrap().len(), 2);
	assert!(!data.join("spool").exists());
}
