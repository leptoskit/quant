//! The relay server: WebSocket routes over any [`RelayStore`].
//!
//! This is the relay that `crates/quant_relay_server` serves, with storage left
//! open: a [`RelayStore`] holds registrations, invites, and usage counts, and
//! [`MemoryStore`] is an in-memory one for tests. Nothing here looks at a
//! client's bytes, logs an address, or stores one; what the relay knows is
//! the rendezvous id, the public key, when it was last seen, and how many
//! bytes flowed.
//!
//! The routes:
//!
//! - `GET /v1/listen` — the daemon's control socket. The relay challenges; the
//!   daemon answers with its rendezvous key and a signature. A verified answer
//!   registers the socket for the derived rendezvous id, replacing an older
//!   verified listener; an unverified answer registers nothing.
//! - `GET /v1/standby/{rid}` — pre-warmed daemon data sockets kept ready so
//!   incoming clients can splice immediately without waiting for a daemon
//!   control notice and outbound dial round trip.
//! - `GET /v1/connect/{rid}` — a client. Claims a pre-warmed standby socket
//!   when available, or otherwise issues a connection id with a pre-generated
//!   challenge and waits up to the accept timeout.
//! - `GET /v1/accept/{conn}` — the daemon's fallback data socket, authenticated
//!   in 0-RTT via [`proto::ACCEPT_SIGNATURE_HEADER`] or via legacy JSON
//!   challenge-response.
//!
//! Once both are there the relay copies binary frames full-duplex each way
//! until either side closes, the idle timeout passes, or the day's byte budget
//! runs out.

use std::collections::HashMap;
use std::collections::VecDeque;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::task::Poll;
use std::time::Duration;
use std::time::Instant;

use axum::Router;
use axum::extract::Path;
use axum::extract::State;
use axum::extract::WebSocketUpgrade;
use axum::extract::ws::CloseFrame;
use axum::extract::ws::Message;
use axum::extract::ws::WebSocket;
use axum::extract::ws::close_code;
use axum::http::HeaderMap;
use axum::routing::any;
use axum::serve::ListenerExt;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures_util::SinkExt;
use futures_util::StreamExt;
use jiff::Timestamp;
use quant_access::auth::PublicKey;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::Notify;
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::Limits;
use crate::key;
use crate::limits::day;
use crate::proto;
pub use crate::store::RelayStore;
pub use crate::store::StoreError;

/// The connect path's one answer, so a probing client learns nothing about
/// which rendezvous ids exist or which daemons answered.
pub const NO_DAEMON: &str = "daemon unreachable";
/// Over a per-id connection or pending-connect limit.
pub const BUSY: &str = "too many connections";
/// The day's byte budget for this rendezvous id is spent.
pub const DAILY: &str = "daily byte limit reached";
/// A spliced connection carried no traffic for the idle timeout.
pub const IDLE: &str = "idle";
/// The listen or accept handshake did not verify.
pub const HANDSHAKE: &str = "relay handshake failed";

/// Maximum pre-warmed standby data sockets held per active listener.
const MAX_STANDBY_PER_RID: usize = 2;
/// How often the relay updates `last_seen` in the backing store per `rid`.
const TOUCH_DEBOUNCE: Duration = Duration::from_secs(30);
/// Keepalive ping interval on the daemon control socket.
const CONTROL_PING_INTERVAL: Duration = Duration::from_secs(30);
/// Maximum wait for a Pong reply on the control socket before dropping a dead
/// listener.
const CONTROL_PONG_TIMEOUT: Duration = Duration::from_secs(15);
/// Maximum frames drained per direction per poll cycle in [`splice`] before
/// yielding.
const SPLICE_MAX_BATCH: usize = 32;

/// An in-memory store, for tests and for embedding the relay in a process.
#[derive(Clone)]
pub struct MemoryStore {
	inner: Arc<Mutex<MemoryInner>>,
	invite_only: bool,
}

#[derive(Default)]
struct MemoryInner {
	registrations: HashMap<String, (String, Option<String>)>,
	invites: HashMap<String, bool>,
	usage: HashMap<(String, String), u64>,
	last_seen: HashMap<String, Timestamp>,
}

impl MemoryStore {
	/// A store that registers any verified daemon.
	pub fn open() -> Self {
		Self {
			inner: Arc::new(Mutex::new(MemoryInner::default())),
			invite_only: false,
		}
	}

	/// A store that registers a `rid` only after it presents one of the
	/// invites added with [`MemoryStore::add_invite`].
	pub fn invite_only() -> Self {
		Self {
			inner: Arc::new(Mutex::new(MemoryInner::default())),
			invite_only: true,
		}
	}

	/// Accept this invite code, once.
	#[allow(clippy::unused_async)]
	pub async fn add_invite(&self, code: &str) {
		self.inner
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner)
			.invites
			.insert(code.to_owned(), false);
	}
}

#[allow(clippy::unused_async_trait_impl)]
impl RelayStore for MemoryStore {
	async fn register(
		&self,
		rid: &str,
		public_key: &str,
		invite: Option<&str>,
	) -> Result<(), StoreError> {
		let mut inner = self
			.inner
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		if let Some((existing, _)) = inner.registrations.get(rid) {
			return if existing == public_key {
				Ok(())
			} else {
				Err(StoreError::KeyMismatch)
			};
		}
		let invite = if self.invite_only {
			let code = invite.ok_or(StoreError::InviteRequired)?;
			let used = inner.invites.get_mut(code).ok_or(StoreError::InviteUsed)?;
			if *used {
				return Err(StoreError::InviteUsed);
			}
			*used = true;
			Some(code.to_owned())
		} else {
			invite.map(ToOwned::to_owned)
		};
		inner
			.registrations
			.insert(rid.to_owned(), (public_key.to_owned(), invite));
		Ok(())
	}

	async fn touch(&self, rid: &str) {
		self.inner
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner)
			.last_seen
			.insert(rid.to_owned(), Timestamp::now());
	}

	async fn add_usage(&self, rid: &str, day: &str, bytes: u64) {
		*self
			.inner
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner)
			.usage
			.entry((rid.to_owned(), day.to_owned()))
			.or_insert(0) += bytes;
	}

	async fn usage(&self, rid: &str, day: &str) -> Result<u64, StoreError> {
		Ok(self
			.inner
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner)
			.usage
			.get(&(rid.to_owned(), day.to_owned()))
			.copied()
			.unwrap_or(0))
	}
}

/// A hook the splice offers to tests: every frame a client sends may be
/// rewritten before the relay forwards it. The relay itself never sets one;
/// a production [`RelayOptions`] leaves it `None`.
pub type FrameHook = Arc<dyn Fn(&mut [u8]) + Send + Sync>;

/// How to serve the relay.
#[derive(Clone)]
pub struct RelayOptions<S> {
	/// The store registrations and usage live in.
	pub store: S,
	/// The limits to enforce.
	pub limits: Limits,
	/// A test hook on client frames; `None` in production.
	pub frame_hook: Option<FrameHook>,
}

/// Cached per-`(rid, day)` byte accounting to keep `connect` off the database.
#[derive(Default)]
struct UsageState {
	/// Bytes already persisted in `store`, if loaded for today.
	persisted: Option<u64>,
	/// Bytes counted in memory not yet flushed to `store`.
	unflushed: u64,
}

#[derive(Default)]
struct PendingTable {
	by_conn: HashMap<String, PendingConnect>,
	per_rid: HashMap<String, usize>,
}

impl PendingTable {
	fn count_for(&self, rid: &str) -> usize {
		self.per_rid.get(rid).copied().unwrap_or(0)
	}

	fn insert(&mut self, conn: String, pending: PendingConnect) {
		*self.per_rid.entry(pending.rid.clone()).or_insert(0) += 1;
		self.by_conn.insert(conn, pending);
	}

	fn remove(&mut self, conn: &str) -> Option<PendingConnect> {
		let removed = self.by_conn.remove(conn)?;
		if let Some(count) = self.per_rid.get_mut(&removed.rid) {
			*count = count.saturating_sub(1);
			if *count == 0 {
				self.per_rid.remove(&removed.rid);
			}
		}
		Some(removed)
	}
}

/// A pre-warmed standby socket held by a lightweight task awaiting claim.
struct StandbySlot {
	id: u64,
	claim: oneshot::Sender<oneshot::Sender<WebSocket>>,
}

/// The relay's live state over a store.
pub struct Relay<S: RelayStore> {
	options: RelayOptions<S>,
	listeners: Mutex<HashMap<String, Listener>>,
	pending: Mutex<PendingTable>,
	connections: Mutex<HashMap<String, usize>>,
	usage: Mutex<HashMap<(String, String), UsageState>>,
	last_touched: Mutex<HashMap<String, Instant>>,
	next_standby_id: AtomicU64,
}

/// A daemon's verified control socket.
struct Listener {
	key: PublicKey,
	generation: u64,
	opens: tokio::sync::mpsc::Sender<proto::OpenNotice>,
	replaced: Arc<Notify>,
	standby: VecDeque<StandbySlot>,
}

/// A client waiting for its daemon.
struct PendingConnect {
	rid: String,
	key: PublicKey,
	challenge: [u8; 32],
	accepted: oneshot::Sender<WebSocket>,
}

/// The relay routes over `options`, ready to serve or merge.
pub fn router<S: RelayStore>(options: RelayOptions<S>) -> Router {
	Router::new()
		.route("/v1/listen", any(listen))
		.route("/v1/standby/{rid}", any(standby))
		.route("/v1/connect/{rid}", any(connect))
		.route("/v1/accept/{conn}", any(accept))
		.with_state(Arc::new(Relay::new(options)))
}

/// Serve an in-memory relay on a local port, for tests. Returns the address
/// it listens on and the store it keeps, to seed invites and read usage.
pub async fn spawn_memory(limits: Limits) -> std::io::Result<(SocketAddr, MemoryStore)> {
	let store = MemoryStore::open();
	let app = router(RelayOptions {
		store: store.clone(),
		limits,
		frame_hook: None,
	});
	let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
	let address = listener.local_addr()?;
	let listener = listener.tap_io(|tcp| {
		let _ = tcp.set_nodelay(true);
	});
	tokio::spawn(async move {
		axum::serve(listener, app).await.expect("the relay serves");
	});
	Ok((address, store))
}

impl<S: RelayStore> Relay<S> {
	fn new(options: RelayOptions<S>) -> Self {
		Self {
			options,
			listeners: Mutex::new(HashMap::new()),
			pending: Mutex::new(PendingTable::default()),
			connections: Mutex::new(HashMap::new()),
			usage: Mutex::new(HashMap::new()),
			last_touched: Mutex::new(HashMap::new()),
			next_standby_id: AtomicU64::new(1),
		}
	}

	/// Total bytes recorded for `rid` today (persisted + in-memory), hitting
	/// the backing store at most once per `(rid, day)`.
	async fn used_today(&self, rid: &str, today: &str) -> u64 {
		let cached = {
			let usage = self
				.usage
				.lock()
				.unwrap_or_else(std::sync::PoisonError::into_inner);
			usage
				.get(&(rid.to_owned(), today.to_owned()))
				.and_then(|entry| entry.persisted.map(|p| p.saturating_add(entry.unflushed)))
		};
		if let Some(total) = cached {
			return total;
		}
		let base = self
			.options
			.store
			.usage(rid, today)
			.await
			.unwrap_or_default();
		let mut usage = self
			.usage
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		let entry = usage.entry((rid.to_owned(), today.to_owned())).or_default();
		let persisted = *entry.persisted.get_or_insert(base);
		persisted.saturating_add(entry.unflushed)
	}

	/// Count `bytes` against `rid`'s day: at once in memory, in the store
	/// when the connection ends.
	fn count(&self, rid: &str, today: &str, bytes: u64) {
		if bytes == 0 {
			return;
		}
		let mut usage = self
			.usage
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		let entry = usage.entry((rid.to_owned(), today.to_owned())).or_default();
		entry.unflushed = entry.unflushed.saturating_add(bytes);
	}

	/// Move the day's counted bytes into the store and keep the cached total
	/// warm without another read.
	async fn flush(&self, rid: &str, today: &str) {
		let bytes = {
			let mut usage = self
				.usage
				.lock()
				.unwrap_or_else(std::sync::PoisonError::into_inner);
			let Some(entry) = usage.get_mut(&(rid.to_owned(), today.to_owned())) else {
				return;
			};
			let delta = entry.unflushed;
			entry.unflushed = 0;
			if let Some(persisted) = entry.persisted.as_mut() {
				*persisted = persisted.saturating_add(delta);
			}
			delta
		};
		if bytes > 0 {
			self.options.store.add_usage(rid, today, bytes).await;
		}
	}

	/// Debounce `store.touch(rid)` off the hot connect path.
	fn touch_debounced(self: &Arc<Self>, rid: &str) {
		let now = Instant::now();
		let should_touch = {
			let mut touched = self
				.last_touched
				.lock()
				.unwrap_or_else(std::sync::PoisonError::into_inner);
			match touched.get_mut(rid) {
				Some(last) if now.duration_since(*last) < TOUCH_DEBOUNCE => false,
				Some(last) => {
					*last = now;
					true
				}
				None => {
					touched.insert(rid.to_owned(), now);
					true
				}
			}
		};
		if should_touch {
			let relay = Arc::clone(self);
			let rid = rid.to_owned();
			tokio::spawn(async move {
				relay.options.store.touch(&rid).await;
			});
		}
	}

	/// Pop the next pre-warmed standby slot for `rid`, if any.
	fn pop_standby(&self, rid: &str) -> Option<StandbySlot> {
		let mut listeners = self
			.listeners
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		listeners
			.get_mut(rid)
			.and_then(|listener| listener.standby.pop_front())
	}

	/// Remove a specific standby slot when its backing socket closes before
	/// being claimed.
	fn remove_standby(&self, rid: &str, generation: u64, slot_id: u64) {
		let mut listeners = self
			.listeners
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		if let Some(listener) = listeners.get_mut(rid)
			&& listener.generation == generation
			&& let Some(pos) = listener.standby.iter().position(|slot| slot.id == slot_id)
		{
			listener.standby.remove(pos);
		}
	}
}

/// The host the client dialed, as the handshake signatures see it. Missing
/// means a broken proxy; verification then fails, which is the safe side.
fn authority(headers: &HeaderMap) -> String {
	headers
		.get(axum::http::header::HOST)
		.and_then(|value| value.to_str().ok())
		.unwrap_or_default()
		.to_owned()
}

fn configure_data_ws<S: RelayStore>(relay: &Relay<S>, ws: WebSocketUpgrade) -> WebSocketUpgrade {
	ws.read_buffer_size(64 * 1024)
		.write_buffer_size(0)
		.max_write_buffer_size(2 * 1024 * 1024)
		.max_message_size(relay.options.limits.max_frame)
		.max_frame_size(relay.options.limits.max_frame)
}

/// `GET /v1/listen`: the daemon's control socket.
async fn listen<S: RelayStore>(
	State(relay): State<Arc<Relay<S>>>,
	headers: HeaderMap,
	ws: WebSocketUpgrade,
) -> axum::response::Response {
	let host = authority(&headers);
	ws.read_buffer_size(4 * 1024)
		.write_buffer_size(0)
		.max_write_buffer_size(64 * 1024)
		.max_message_size(relay.options.limits.max_frame)
		.max_frame_size(relay.options.limits.max_frame)
		.on_upgrade(move |socket| control_socket(relay, host, socket))
}

async fn control_socket<S: RelayStore>(relay: Arc<Relay<S>>, host: String, mut socket: WebSocket) {
	let challenge = fresh_challenge();
	if send_json(
		&mut socket,
		&proto::Challenge {
			challenge: URL_SAFE_NO_PAD.encode(challenge),
		},
	)
	.await
	.is_err()
	{
		return;
	}
	let Ok(Some(answer)) = recv_json::<proto::ListenAnswer>(&mut socket).await else {
		close_socket(&mut socket, HANDSHAKE).await;
		return;
	};
	// Only a signature by the rendezvous key itself registers anything.
	let Some(key) = proto::verify_listen(&host, &challenge, &answer) else {
		close_socket(&mut socket, HANDSHAKE).await;
		return;
	};
	let rid = key::rid(key.as_bytes());
	if let Err(error) = relay
		.options
		.store
		.register(&rid, &answer.public_key, answer.invite.as_deref())
		.await
	{
		tracing::warn!(rid = %rid, %error, "relay refused a registration");
		close_socket(&mut socket, HANDSHAKE).await;
		return;
	}
	relay.options.store.touch(&rid).await;
	{
		relay
			.last_touched
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner)
			.insert(rid.clone(), Instant::now());
	}

	// A newer verified listener replaces an older one; the older one leaves
	// without unregistering its replacement.
	let (opens, mut opens_rx) = tokio::sync::mpsc::channel::<proto::OpenNotice>(64);
	let replaced = Arc::new(Notify::new());
	let generation = {
		let mut listeners = relay
			.listeners
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		let generation = listeners.get(&rid).map_or(0, |old| old.generation + 1);
		if let Some(old) = listeners.get(&rid) {
			old.replaced.notify_waiters();
		}
		listeners.insert(
			rid.clone(),
			Listener {
				key,
				generation,
				opens,
				replaced: Arc::clone(&replaced),
				standby: VecDeque::with_capacity(MAX_STANDBY_PER_RID),
			},
		);
		generation
	};
	tracing::info!(rid = %rid, generation, "relay listener registered");

	let mut awaiting_pong = false;
	let timer = tokio::time::sleep(CONTROL_PING_INTERVAL);
	tokio::pin!(timer);
	loop {
		tokio::select! {
			notice = opens_rx.recv() => match notice {
				Some(notice) => {
					if send_json(&mut socket, &notice).await.is_err() {
						break;
					}
					if !awaiting_pong {
						timer.as_mut().reset(tokio::time::Instant::now() + CONTROL_PING_INTERVAL);
					}
				}
				None => break,
			},
			message = socket.next() => match message {
				Some(Ok(Message::Ping(_))) => {
					awaiting_pong = false;
					timer.as_mut().reset(tokio::time::Instant::now() + CONTROL_PING_INTERVAL);
					if socket.flush().await.is_err() {
						break;
					}
				}
				Some(Ok(Message::Pong(_))) => {
					awaiting_pong = false;
					timer.as_mut().reset(tokio::time::Instant::now() + CONTROL_PING_INTERVAL);
				}
				_ => break,
			},
			() = &mut timer => {
				if awaiting_pong {
					tracing::debug!(rid = %rid, "relay control socket missed pong; dropping listener");
					break;
				}
				if socket.send(Message::Ping(Vec::new().into())).await.is_err() {
					break;
				}
				awaiting_pong = true;
				timer.as_mut().reset(tokio::time::Instant::now() + CONTROL_PONG_TIMEOUT);
			},
			() = replaced.notified() => break,
		}
	}
	// Notify any standby sockets tied to this listener generation to exit.
	replaced.notify_waiters();
	// Unregister only if no newer listener took the rid over.
	let mut listeners = relay
		.listeners
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	if listeners
		.get(&rid)
		.is_some_and(|current| current.generation == generation)
	{
		listeners.remove(&rid);
	}
}

/// `GET /v1/standby/{rid}`: a pre-warmed daemon data socket waiting for the
/// next client so connection setup costs 0 daemon-dial RTTs.
async fn standby<S: RelayStore>(
	State(relay): State<Arc<Relay<S>>>,
	headers: HeaderMap,
	Path(rid): Path<String>,
	ws: WebSocketUpgrade,
) -> axum::response::Response {
	let host = authority(&headers);
	configure_data_ws(&relay, ws).on_upgrade(move |socket| standby_socket(relay, host, rid, socket))
}

async fn standby_socket<S: RelayStore>(
	relay: Arc<Relay<S>>,
	host: String,
	rid: String,
	mut socket: WebSocket,
) {
	if !key::valid_rid(&rid) {
		close_socket(&mut socket, HANDSHAKE).await;
		return;
	}
	let Some((expected_key, generation, replaced)) = ({
		let listeners = relay
			.listeners
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		listeners.get(&rid).map(|listener| {
			(
				listener.key,
				listener.generation,
				Arc::clone(&listener.replaced),
			)
		})
	}) else {
		close_socket(&mut socket, HANDSHAKE).await;
		return;
	};

	let challenge = fresh_challenge();
	if send_json(
		&mut socket,
		&proto::Challenge {
			challenge: URL_SAFE_NO_PAD.encode(challenge),
		},
	)
	.await
	.is_err()
	{
		return;
	}
	let Ok(Some(answer)) = recv_json::<proto::AcceptAnswer>(&mut socket).await else {
		close_socket(&mut socket, HANDSHAKE).await;
		return;
	};
	if !proto::verify_standby(&host, &rid, &challenge, &expected_key, &answer) {
		close_socket(&mut socket, HANDSHAKE).await;
		return;
	}

	let slot_id = relay.next_standby_id.fetch_add(1, Ordering::Relaxed);
	let (claim_tx, mut claim_rx) = oneshot::channel::<oneshot::Sender<WebSocket>>();
	let registered = {
		let mut listeners = relay
			.listeners
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		if let Some(listener) = listeners.get_mut(&rid)
			&& listener.generation == generation
			&& listener.standby.len() < MAX_STANDBY_PER_RID
		{
			listener.standby.push_back(StandbySlot {
				id: slot_id,
				claim: claim_tx,
			});
			true
		} else {
			false
		}
	};
	if !registered {
		close_socket(&mut socket, IDLE).await;
		return;
	}

	loop {
		tokio::select! {
			biased;
			reply = &mut claim_rx => {
				if let Ok(reply) = reply {
					let _ = reply.send(socket);
				}
				return;
			}
			frame = socket.next() => match frame {
				Some(Ok(Message::Ping(_))) => {
					if socket.flush().await.is_err() {
						break;
					}
				}
				Some(Ok(Message::Pong(_))) => {}
				_ => break,
			},
			() = replaced.notified() => {
				close_socket(&mut socket, IDLE).await;
				break;
			}
		}
	}
	relay.remove_standby(&rid, generation, slot_id);
}

/// `GET /v1/connect/{rid}`: a client, waiting to be joined to its daemon.
async fn connect<S: RelayStore>(
	State(relay): State<Arc<Relay<S>>>,
	Path(rid): Path<String>,
	ws: WebSocketUpgrade,
) -> axum::response::Response {
	configure_data_ws(&relay, ws).on_upgrade(move |socket| connect_socket(relay, rid, socket))
}

async fn connect_socket<S: RelayStore>(relay: Arc<Relay<S>>, rid: String, mut socket: WebSocket) {
	if !key::valid_rid(&rid) {
		close_socket(&mut socket, HANDSHAKE).await;
		return;
	}
	// This client connection counts against the rid's limit from the moment it
	// arrives, waiting or spliced. Release the lock BEFORE any `.await`!
	let admitted = {
		let mut connections = relay
			.connections
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		let live = connections.entry(rid.clone()).or_insert(0);
		if *live >= relay.options.limits.connections {
			false
		} else {
			*live += 1;
			true
		}
	};
	if !admitted {
		close_socket(&mut socket, BUSY).await;
		return;
	}
	let flush_day = connect_wait(Arc::clone(&relay), &rid, socket).await;
	// Free the connection slot immediately before persisting usage delta.
	{
		let mut connections = relay
			.connections
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		if let Some(live) = connections.get_mut(&rid) {
			*live = live.saturating_sub(1);
			if *live == 0 {
				connections.remove(&rid);
			}
		}
	}
	if let Some(today) = flush_day {
		relay.flush(&rid, &today).await;
	}
}

/// Returns `Some(today)` when bytes may need flushing to the backing store.
async fn connect_wait<S: RelayStore>(
	relay: Arc<Relay<S>>,
	rid: &str,
	mut socket: WebSocket,
) -> Option<String> {
	let Some((opens, key)) = ({
		let listeners = relay
			.listeners
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		listeners
			.get(rid)
			.map(|listener| (listener.opens.clone(), listener.key))
	}) else {
		close_socket(&mut socket, NO_DAEMON).await;
		return None;
	};
	let today = day(Timestamp::now());
	let used = relay.used_today(rid, &today).await;
	if used >= relay.options.limits.bytes_per_day {
		close_socket(&mut socket, DAILY).await;
		return None;
	}

	// Fast path: claim an already-authenticated standby socket (0 daemon-dial
	// RTTs).
	let mut daemon_socket = None;
	while let Some(slot) = relay.pop_standby(rid) {
		let (reply_tx, reply_rx) = oneshot::channel();
		if slot.claim.send(reply_tx).is_ok()
			&& let Ok(ws) = reply_rx.await
		{
			// Ask the daemon asynchronously to replenish its standby pool.
			let _ = opens.try_send(proto::OpenNotice {
				open: proto::STANDBY_OPEN.to_owned(),
				challenge: None,
			});
			daemon_socket = Some(ws);
			break;
		}
	}

	let daemon_socket = if let Some(ws) = daemon_socket {
		ws
	} else {
		// Fallback path: issue a fresh connection id + pre-generated challenge
		// for 0-RTT accept auth (or legacy JSON handshake for older daemons).
		let conn = Uuid::now_v7().to_string();
		let challenge = fresh_challenge();
		let (accepted, accepted_rx) = oneshot::channel::<WebSocket>();
		let admitted = {
			let mut pending = relay
				.pending
				.lock()
				.unwrap_or_else(std::sync::PoisonError::into_inner);
			if pending.count_for(rid) >= relay.options.limits.pending_connects {
				false
			} else {
				pending.insert(
					conn.clone(),
					PendingConnect {
						rid: rid.to_owned(),
						key,
						challenge,
						accepted,
					},
				);
				true
			}
		};
		if !admitted {
			close_socket(&mut socket, BUSY).await;
			return None;
		}
		let notice = proto::OpenNotice {
			open: conn.clone(),
			challenge: Some(URL_SAFE_NO_PAD.encode(challenge)),
		};
		if opens.send(notice).await.is_err() {
			relay
				.pending
				.lock()
				.unwrap_or_else(std::sync::PoisonError::into_inner)
				.remove(&conn);
			close_socket(&mut socket, NO_DAEMON).await;
			return None;
		}
		let Ok(Ok(ws)) =
			tokio::time::timeout(relay.options.limits.accept_timeout, accepted_rx).await
		else {
			relay
				.pending
				.lock()
				.unwrap_or_else(std::sync::PoisonError::into_inner)
				.remove(&conn);
			close_socket(&mut socket, NO_DAEMON).await;
			return None;
		};
		ws
	};

	relay.touch_debounced(rid);
	splice(
		Arc::clone(&relay),
		rid,
		&today,
		relay.options.limits.bytes_per_day - used,
		socket,
		daemon_socket,
	)
	.await;
	Some(today)
}

/// `GET /v1/accept/{conn}`: the daemon's side of a spliced connection.
async fn accept<S: RelayStore>(
	State(relay): State<Arc<Relay<S>>>,
	headers: HeaderMap,
	Path(conn): Path<String>,
	ws: WebSocketUpgrade,
) -> axum::response::Response {
	let host = authority(&headers);
	let sig_header = headers
		.get(proto::ACCEPT_SIGNATURE_HEADER)
		.and_then(|value| value.to_str().ok())
		.map(ToOwned::to_owned);
	configure_data_ws(&relay, ws)
		.on_upgrade(move |socket| accept_socket(relay, host, conn, sig_header, socket))
}

async fn accept_socket<S: RelayStore>(
	relay: Arc<Relay<S>>,
	host: String,
	conn: String,
	sig_header: Option<String>,
	mut socket: WebSocket,
) {
	if let Some(sig) = sig_header {
		// 0-RTT accept path: verify signature from HTTP upgrade header against
		// the pre-issued challenge delivered in `OpenNotice`.
		let pending = relay
			.pending
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner)
			.remove(&conn);
		let Some(pending) = pending else {
			close_socket(&mut socket, HANDSHAKE).await;
			return;
		};
		if !proto::verify_accept_signature(&host, &conn, &pending.challenge, &pending.key, &sig) {
			close_socket(&mut socket, HANDSHAKE).await;
			return;
		}
		let _ = pending.accepted.send(socket);
		return;
	}

	// Legacy 1-RTT JSON challenge/answer path for older daemons.
	let challenge = fresh_challenge();
	if send_json(
		&mut socket,
		&proto::Challenge {
			challenge: URL_SAFE_NO_PAD.encode(challenge),
		},
	)
	.await
	.is_err()
	{
		return;
	}
	let Ok(Some(answer)) = recv_json::<proto::AcceptAnswer>(&mut socket).await else {
		close_socket(&mut socket, HANDSHAKE).await;
		return;
	};
	// Whether or not the answer verifies, this connection id is spent.
	let pending = relay
		.pending
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner)
		.remove(&conn);
	let Some(pending) = pending else {
		close_socket(&mut socket, HANDSHAKE).await;
		return;
	};
	if !proto::verify_accept(&host, &conn, &challenge, &pending.key, &answer) {
		close_socket(&mut socket, HANDSHAKE).await;
		return;
	}
	let _ = pending.accepted.send(socket);
}

/// Full-duplex, zero-`BiLock`, batched frame splice between client and daemon.
///
/// Both sockets are driven unsplit in a single state machine: all immediately
/// available frames in either direction are queued via `start_send_unpin` and
/// flushed together, and a single pinned idle timer is re-armed only when its
/// previous deadline actually fires.
async fn splice<S: RelayStore>(
	relay: Arc<Relay<S>>,
	rid: &str,
	today: &str,
	budget: u64,
	mut client: WebSocket,
	mut daemon: WebSocket,
) {
	let idle_timeout = relay.options.limits.idle_timeout;
	let mut last = Instant::now();
	let mut moved = 0_u64;
	let mut reason = "";
	let mut c2d_pending: Option<Message> = None;
	let mut d2c_pending: Option<Message> = None;
	let mut daemon_dirty = false;
	let mut client_dirty = false;

	let idle_sleep = tokio::time::sleep_until(tokio::time::Instant::from_std(last + idle_timeout));
	tokio::pin!(idle_sleep);

	std::future::poll_fn(|cx| {
		let mut c2d_steps = 0usize;
		let mut d2c_steps = 0usize;

		// 1. Drain client -> daemon up to SPLICE_MAX_BATCH frames.
		while c2d_steps < SPLICE_MAX_BATCH {
			if let Some(msg) = c2d_pending.take() {
				match daemon.poll_ready_unpin(cx) {
					Poll::Ready(Ok(())) => {
						if daemon.start_send_unpin(msg).is_err() {
							return Poll::Ready(());
						}
						daemon_dirty = true;
						c2d_steps += 1;
					}
					Poll::Ready(Err(_)) => return Poll::Ready(()),
					Poll::Pending => {
						c2d_pending = Some(msg);
						break;
					}
				}
			}
			match client.poll_next_unpin(cx) {
				Poll::Ready(Some(Ok(Message::Binary(bytes)))) => {
					last = Instant::now();
					let frame = if let Some(hook) = relay.options.frame_hook.as_ref() {
						let mut buf = bytes.to_vec();
						hook(&mut buf);
						buf.into()
					} else {
						bytes
					};
					moved = moved.saturating_add(u64::try_from(frame.len()).unwrap_or(u64::MAX));
					if moved > budget {
						reason = DAILY;
						return Poll::Ready(());
					}
					c2d_pending = Some(Message::Binary(frame));
				}
				Poll::Ready(Some(Ok(Message::Ping(_)))) => {
					last = Instant::now();
					client_dirty = true;
					c2d_steps += 1;
				}
				Poll::Ready(Some(Ok(Message::Pong(_)))) => {
					last = Instant::now();
					c2d_steps += 1;
				}
				Poll::Ready(Some(Ok(_) | Err(_)) | None) => return Poll::Ready(()),
				Poll::Pending => break,
			}
		}

		// 2. Drain daemon -> client up to SPLICE_MAX_BATCH frames.
		while d2c_steps < SPLICE_MAX_BATCH {
			if let Some(msg) = d2c_pending.take() {
				match client.poll_ready_unpin(cx) {
					Poll::Ready(Ok(())) => {
						if client.start_send_unpin(msg).is_err() {
							return Poll::Ready(());
						}
						client_dirty = true;
						d2c_steps += 1;
					}
					Poll::Ready(Err(_)) => return Poll::Ready(()),
					Poll::Pending => {
						d2c_pending = Some(msg);
						break;
					}
				}
			}
			match daemon.poll_next_unpin(cx) {
				Poll::Ready(Some(Ok(Message::Binary(bytes)))) => {
					last = Instant::now();
					moved = moved.saturating_add(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
					if moved > budget {
						reason = DAILY;
						return Poll::Ready(());
					}
					d2c_pending = Some(Message::Binary(bytes));
				}
				Poll::Ready(Some(Ok(Message::Ping(_)))) => {
					last = Instant::now();
					daemon_dirty = true;
					d2c_steps += 1;
				}
				Poll::Ready(Some(Ok(Message::Pong(_)))) => {
					last = Instant::now();
					d2c_steps += 1;
				}
				Poll::Ready(Some(Ok(_) | Err(_)) | None) => return Poll::Ready(()),
				Poll::Pending => break,
			}
		}

		// 3. Flush both sinks once after coalescing the batch.
		if daemon_dirty {
			match daemon.poll_flush_unpin(cx) {
				Poll::Ready(Ok(())) => daemon_dirty = false,
				Poll::Ready(Err(_)) => return Poll::Ready(()),
				Poll::Pending => {}
			}
		}
		if client_dirty {
			match client.poll_flush_unpin(cx) {
				Poll::Ready(Ok(())) => client_dirty = false,
				Poll::Ready(Err(_)) => return Poll::Ready(()),
				Poll::Pending => {}
			}
		}

		// If either direction hit the cooperative batch cap, yield so other
		// connections stay responsive while guaranteeing immediate re-poll.
		if c2d_steps >= SPLICE_MAX_BATCH || d2c_steps >= SPLICE_MAX_BATCH {
			cx.waker().wake_by_ref();
			return Poll::Pending;
		}

		// 4. Re-arm idle timer only when the previous deadline actually fires.
		while idle_sleep.as_mut().poll(cx).is_ready() {
			let deadline = last + idle_timeout;
			if Instant::now() >= deadline {
				reason = IDLE;
				return Poll::Ready(());
			}
			idle_sleep
				.as_mut()
				.reset(tokio::time::Instant::from_std(deadline));
		}

		Poll::Pending
	})
	.await;

	// Flush any already-queued frames before closing so final TLS records are
	// not dropped on peer close.
	if reason.is_empty() {
		if daemon_dirty {
			let _ = daemon.flush().await;
		}
		if client_dirty {
			let _ = client.flush().await;
		}
	} else {
		let _ = client.send(close(reason)).await;
		let _ = daemon.send(close(reason)).await;
	}
	relay.count(rid, today, moved);
}

fn fresh_challenge() -> [u8; 32] {
	let mut challenge = [0u8; 32];
	getrandom::fill(&mut challenge).expect("the OS random source is available");
	challenge
}

fn close(reason: &str) -> Message {
	Message::Close(Some(CloseFrame {
		code: close_code::NORMAL,
		reason: reason.to_owned().into(),
	}))
}

async fn close_socket(socket: &mut WebSocket, reason: &str) {
	let _ = socket.send(close(reason)).await;
}

async fn send_json<T: Serialize>(socket: &mut WebSocket, value: &T) -> Result<(), ()> {
	let text = serde_json::to_string(value).map_err(|_| ())?;
	socket
		.send(Message::Text(text.into()))
		.await
		.map_err(|_| ())
}

async fn recv_json<T: DeserializeOwned>(socket: &mut WebSocket) -> Result<Option<T>, ()> {
	loop {
		match socket.next().await {
			Some(Ok(Message::Text(text))) => {
				return serde_json::from_str(&text).map(Some).map_err(|_| ());
			}
			Some(Ok(Message::Ping(_))) => {
				let _ = socket.flush().await;
			}
			Some(Ok(Message::Pong(_))) => {}
			Some(Ok(Message::Close(_))) | None => return Ok(None),
			Some(Ok(Message::Binary(_)) | Err(_)) => return Err(()),
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[tokio::test]
	async fn memory_stores_track_registrations_invites_and_usage() {
		let store = MemoryStore::invite_only();
		store.add_invite("welcome").await;
		let key = key::RelayKey::generate();
		let rid = key.rid();
		assert!(matches!(
			store.register(&rid, &key.public().to_string(), None).await,
			Err(StoreError::InviteRequired)
		));
		assert!(matches!(
			store
				.register(&rid, &key.public().to_string(), Some("wrong"))
				.await,
			Err(StoreError::InviteUsed)
		));
		// The invite opens the door once…
		store
			.register(&rid, &key.public().to_string(), Some("welcome"))
			.await
			.unwrap();
		// …and a registered daemon may re-listen without a fresh invite.
		store
			.register(&rid, &key.public().to_string(), None)
			.await
			.unwrap();
		// The invite is spent: a different daemon cannot use it.
		let other = key::RelayKey::generate();
		assert!(matches!(
			store
				.register(&other.rid(), &other.public().to_string(), Some("welcome"))
				.await,
			Err(StoreError::InviteUsed)
		));
		assert!(matches!(
			store
				.register(&rid, &other.public().to_string(), None)
				.await,
			Err(StoreError::KeyMismatch)
		));
	}
}
