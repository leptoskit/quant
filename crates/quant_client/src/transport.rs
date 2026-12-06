//! Pooled HTTP/2 + HTTP/1.1 keep-alive transport with `TCP_NODELAY`, Happy
//! Eyeballs relay failover, and transparent gzip decompression.

use std::io::Read;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use bytes::Bytes;
use http_body_util::BodyExt;
use http_body_util::Full;
use hyper::Method;
use hyper::Request;
use hyper::StatusCode;
use hyper::client::conn::http1;
use hyper::client::conn::http2;
use hyper::header;
use hyper_util::rt::TokioExecutor;
use hyper_util::rt::TokioIo;
use tokio::io::AsyncRead;
use tokio::io::AsyncWrite;
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

use crate::ClientError;
use crate::Endpoint;
use crate::Result;
use crate::pinned;

/// How long to wait for the direct LAN address before falling back to the
/// relay.
const DIRECT_CONNECT: Duration = Duration::from_secs(2);

/// Head start given to the direct LAN address before starting a parallel relay
/// dial (Happy Eyeballs).
const HAPPY_EYEBALLS_HEADSTART: Duration = Duration::from_millis(150);

/// How long to skip direct LAN attempts after the direct leg fails and the
/// relay succeeds.
const DIRECT_FAILURE_COOLDOWN: Duration = Duration::from_secs(30);

/// Maximum idle HTTP/1.1 connections kept per pool.
const MAX_H1_IDLE: usize = 8;

/// Idle TTL for pooled HTTP/1.1 connections.
const H1_IDLE_TTL: Duration = Duration::from_secs(30);

/// Maximum decompressed response size (64 MiB).
const MAX_DECOMPRESSED_RESPONSE: usize = 64 * 1024 * 1024;

// Aborting a timed-out upload or dropped pool releases the detached HTTP
// driver's request buffers and socket immediately.
struct ConnectionTask(tokio::task::JoinHandle<Result<(), hyper::Error>>);

impl Drop for ConnectionTask {
	fn drop(&mut self) {
		self.0.abort();
	}
}

struct H1Conn {
	sender: http1::SendRequest<Full<Bytes>>,
	_driver: ConnectionTask,
	idle_since: Instant,
}

struct H2Conn {
	sender: http2::SendRequest<Full<Bytes>>,
	driver: Arc<ConnectionTask>,
}

/// Reusable request parameters so a request can be retried once if a pooled
/// idle connection closed right before reuse.
pub(crate) struct WireRequest {
	pub(crate) method: Method,
	pub(crate) path: String,
	pub(crate) headers: Vec<(String, String)>,
	pub(crate) body: Bytes,
}

impl WireRequest {
	fn build(&self) -> Result<Request<Full<Bytes>>> {
		let mut builder = Request::builder()
			.method(self.method.clone())
			.uri(&self.path)
			.header(header::HOST, "quantd");
		for (name, value) in &self.headers {
			builder = builder.header(name.as_str(), value.as_str());
		}
		builder
			.body(Full::new(self.body.clone()))
			.map_err(|e| ClientError::Http(e.to_string()))
	}
}

/// Shared connection pool for one [`Endpoint`]. Cheaply cloned via [`Arc`]
/// across cloned [`crate::Client`] and [`crate::OwnerSession`] handles.
pub(crate) struct TransportPool {
	endpoint: Endpoint,
	h2: tokio::sync::Mutex<Option<H2Conn>>,
	/// Serializes cold HTTP/2 connection dials so a burst of concurrent
	/// requests (for example a 6-way `tokio::join!` refresh) shares one
	/// TCP/TLS/Relay handshake and immediately multiplexes over H2 streams.
	h2_dial: tokio::sync::Mutex<()>,
	h1_idle: Mutex<Vec<H1Conn>>,
	direct_cooldown_until: Mutex<Option<Instant>>,
}

impl std::fmt::Debug for TransportPool {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.debug_struct("TransportPool")
			.field("endpoint", &self.endpoint)
			.finish_non_exhaustive()
	}
}

impl TransportPool {
	pub(crate) fn new(endpoint: Endpoint) -> Self {
		Self {
			endpoint,
			h2: tokio::sync::Mutex::new(None),
			h2_dial: tokio::sync::Mutex::new(()),
			h1_idle: Mutex::new(Vec::new()),
			direct_cooldown_until: Mutex::new(None),
		}
	}

	pub(crate) fn endpoint(&self) -> &Endpoint {
		&self.endpoint
	}

	fn endpoint_label(&self) -> String {
		match &self.endpoint {
			Endpoint::Unix(path) => path.display().to_string(),
			Endpoint::Tcp(address) | Endpoint::Tls { address, .. } => address.clone(),
			Endpoint::Relay { url, .. } => url.clone(),
		}
	}

	fn unreachable(&self, source: std::io::Error) -> ClientError {
		ClientError::Unreachable {
			endpoint: self.endpoint_label(),
			source,
		}
	}

	fn supports_h2(&self) -> bool {
		matches!(self.endpoint, Endpoint::Tls { .. } | Endpoint::Relay { .. })
	}

	fn pop_h1(&self) -> Option<H1Conn> {
		let now = Instant::now();
		let mut idle = self
			.h1_idle
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		while let Some(conn) = idle.pop() {
			if now.duration_since(conn.idle_since) <= H1_IDLE_TTL && !conn.sender.is_closed() {
				return Some(conn);
			}
		}
		None
	}

	fn push_h1(&self, mut conn: H1Conn) {
		if conn.sender.is_closed() {
			return;
		}
		conn.idle_since = Instant::now();
		let mut idle = self
			.h1_idle
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		if idle.len() < MAX_H1_IDLE {
			idle.push(conn);
		}
	}

	/// Send one HTTP request over a pooled HTTP/2 or HTTP/1.1 connection,
	/// transparently decompressing `Content-Encoding: gzip` responses.
	pub(crate) async fn send_typed(
		&self,
		req: &WireRequest,
	) -> Result<(StatusCode, Option<String>, Bytes)> {
		// Fast path 1: existing multiplexed HTTP/2 connection (TLS / Relay).
		if self.supports_h2()
			&& let Some((mut sender, _driver)) = self.clone_live_h2().await
		{
			let built = req.build()?;
			match exchange_h2(&mut sender, built).await {
				Ok(resp) => return Ok(resp),
				Err(_) => {
					// Stale/broken H2 connection; clear slot and dial
					// fresh.
					self.clear_dead_h2(&sender).await;
				}
			}
		}

		// Fast path 2: existing idle HTTP/1.1 keep-alive connection.
		if let Some(mut conn) = self.pop_h1() {
			let built = req.build()?;
			if let Ok(resp) = exchange_h1(&mut conn.sender, built).await {
				self.push_h1(conn);
				return Ok(resp);
			}
		}

		// Slow path: establish a fresh transport connection (boxed so warm
		// pooled request futures don't carry the TLS/relay handshake state).
		if self.supports_h2() {
			let fresh = {
				let _dial = self.h2_dial.lock().await;
				// Another task may have completed the handshake while we
				// waited.
				if let Some((sender, driver)) = self.clone_live_h2().await {
					FreshConn::H2(sender, driver)
				} else {
					let conn = Box::pin(self.connect()).await?;
					if let FreshConn::H2(ref sender, ref driver) = conn {
						let mut slot = self.h2.lock().await;
						*slot = Some(H2Conn {
							sender: sender.clone(),
							driver: Arc::clone(driver),
						});
					}
					conn
				}
			};
			return match fresh {
				FreshConn::H2(mut sender, _driver) => {
					let built = req.build()?;
					let res = exchange_h2(&mut sender, built).await;
					if res.is_err() {
						self.clear_dead_h2(&sender).await;
					}
					res
				}
				FreshConn::H1(mut conn) => {
					let built = req.build()?;
					let resp = exchange_h1(&mut conn.sender, built).await?;
					self.push_h1(conn);
					Ok(resp)
				}
			};
		}

		match Box::pin(self.connect()).await? {
			FreshConn::H2(mut sender, driver) => {
				{
					let mut slot = self.h2.lock().await;
					*slot = Some(H2Conn {
						sender: sender.clone(),
						driver: Arc::clone(&driver),
					});
				}
				let built = req.build()?;
				let res = exchange_h2(&mut sender, built).await;
				if res.is_err() {
					self.clear_dead_h2(&sender).await;
				}
				res
			}
			FreshConn::H1(mut conn) => {
				let built = req.build()?;
				let resp = exchange_h1(&mut conn.sender, built).await?;
				self.push_h1(conn);
				Ok(resp)
			}
		}
	}

	async fn clone_live_h2(
		&self,
	) -> Option<(http2::SendRequest<Full<Bytes>>, Arc<ConnectionTask>)> {
		let mut slot = self.h2.lock().await;
		if let Some(entry) = slot.as_ref() {
			if !entry.sender.is_closed() {
				return Some((entry.sender.clone(), Arc::clone(&entry.driver)));
			}
			*slot = None;
		}
		None
	}

	async fn clear_dead_h2(&self, failed: &http2::SendRequest<Full<Bytes>>) {
		let mut slot = self.h2.lock().await;
		if let Some(entry) = slot.as_ref()
			&& (entry.sender.is_closed() || failed.is_closed())
		{
			*slot = None;
		}
	}

	fn direct_in_cooldown(&self) -> bool {
		let guard = self
			.direct_cooldown_until
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		guard.is_some_and(|until| Instant::now() < until)
	}

	fn note_direct_failed(&self) {
		let mut guard = self
			.direct_cooldown_until
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		*guard = Some(Instant::now() + DIRECT_FAILURE_COOLDOWN);
	}

	fn clear_direct_cooldown(&self) {
		let mut guard = self
			.direct_cooldown_until
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		*guard = None;
	}

	async fn connect(&self) -> Result<FreshConn> {
		match &self.endpoint {
			#[cfg(unix)]
			Endpoint::Unix(path) => {
				let stream = tokio::net::UnixStream::connect(path)
					.await
					.map_err(|e| self.unreachable(e))?;
				handshake_h1(stream).await
			}
			// Windows: the daemon serves TLS on a loopback port and names it,
			// with its certificate, in the file at the socket's path.
			#[cfg(not(unix))]
			Endpoint::Unix(path) => {
				let named = quant_core::paths::read_loopback_endpoint(path)
					.map_err(|e| self.unreachable(e))?;
				let fingerprint =
					crate::parse_fingerprint(&named.fingerprint).ok_or_else(|| {
						self.unreachable(std::io::Error::other(
							"the daemon's fingerprint is invalid",
						))
					})?;
				let tls = connect_direct_tls(&named.address.to_string(), fingerprint)
					.await
					.map_err(|e| self.unreachable(e))?;
				handshake_tls(tls).await
			}
			Endpoint::Tcp(address) => {
				let tcp = TcpStream::connect(address)
					.await
					.map_err(|e| self.unreachable(e))?;
				let _ = tcp.set_nodelay(true);
				handshake_h1(tcp).await
			}
			Endpoint::Tls {
				address,
				fingerprint,
			} => {
				let tls = connect_direct_tls(address, *fingerprint)
					.await
					.map_err(|e| self.unreachable(e))?;
				handshake_tls(tls).await
			}
			Endpoint::Relay {
				url,
				rid,
				fingerprint,
				address,
			} => {
				if let Some(direct_addr) = address
					&& !self.direct_in_cooldown()
				{
					// Happy Eyeballs: give the direct LAN leg a brief head
					// start, and immediately fall back or
					// race the relay if direct fails
					// (including fast ECONNREFUSED/ENETUNREACH) or takes
					// >150ms.
					let direct_fut =
						connect_direct_tls_timeout(direct_addr, *fingerprint, DIRECT_CONNECT);
					tokio::pin!(direct_fut);
					match tokio::time::timeout(HAPPY_EYEBALLS_HEADSTART, &mut direct_fut).await {
						Ok(Ok(tls)) => {
							self.clear_direct_cooldown();
							return handshake_tls(tls).await;
						}
						Ok(Err(_)) => {
							// Fast direct failure: skip straight to relay and
							// cool down.
							self.note_direct_failed();
							let tls = self.connect_relay_tls(url, rid, *fingerprint).await?;
							return handshake_tls(tls).await;
						}
						Err(_) => {
							// Direct still connecting: race remaining direct
							// against relay.
							let relay_fut = self.connect_relay_tls(url, rid, *fingerprint);
							tokio::pin!(relay_fut);
							tokio::select! {
								direct_res = &mut direct_fut => {
									if let Ok(tls) = direct_res {
										self.clear_direct_cooldown();
										return handshake_tls(tls).await;
									}
									self.note_direct_failed();
									let tls = relay_fut.await?;
									return handshake_tls(tls).await;
								}
								relay_res = &mut relay_fut => {
									match relay_res {
										Ok(tls) => {
											self.note_direct_failed();
											return handshake_tls(tls).await;
										}
										Err(relay_err) => {
											if let Ok(tls) = direct_fut.await {
												self.clear_direct_cooldown();
												return handshake_tls(tls).await;
											}
											return Err(relay_err);
										}
									}
								}
							}
						}
					}
				}
				let tls = self.connect_relay_tls(url, rid, *fingerprint).await?;
				handshake_tls(tls).await
			}
		}
	}

	async fn connect_relay_tls(
		&self,
		url: &str,
		rid: &str,
		fingerprint: [u8; 32],
	) -> Result<TlsStream<quant_relay::dial::WsStream>> {
		let parsed =
			quant_relay::RelayUrl::parse(url).map_err(|e| ClientError::Http(e.to_string()))?;
		let socket = quant_relay::dial::dial(&parsed.connect(rid))
			.await
			.map_err(|e| self.unreachable(e))?;
		let stream = quant_relay::dial::WsStream::new(socket);
		let connector =
			pinned::connector(fingerprint).map_err(|e| ClientError::Http(e.to_string()))?;
		let name = rustls::pki_types::ServerName::try_from("quantd.local").expect("valid name");
		connector
			.connect(name, stream)
			.await
			.map_err(|e| self.unreachable(e))
	}
}

enum FreshConn {
	H1(H1Conn),
	H2(http2::SendRequest<Full<Bytes>>, Arc<ConnectionTask>),
}

async fn connect_direct_tls(
	address: &str,
	fingerprint: [u8; 32],
) -> std::io::Result<TlsStream<TcpStream>> {
	let tcp = TcpStream::connect(address).await?;
	let _ = tcp.set_nodelay(true);
	let connector = pinned::connector(fingerprint).map_err(std::io::Error::other)?;
	let name = rustls::pki_types::ServerName::try_from("quantd.local").expect("valid name");
	connector.connect(name, tcp).await
}

async fn connect_direct_tls_timeout(
	address: &str,
	fingerprint: [u8; 32],
	timeout: Duration,
) -> std::io::Result<TlsStream<TcpStream>> {
	tokio::time::timeout(timeout, connect_direct_tls(address, fingerprint))
		.await
		.map_err(|_| {
			std::io::Error::new(std::io::ErrorKind::TimedOut, "direct connect timed out")
		})?
}

async fn handshake_h1<S>(stream: S) -> Result<FreshConn>
where
	S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
	let (sender, connection) = http1::handshake(TokioIo::new(stream))
		.await
		.map_err(|e| ClientError::Http(e.to_string()))?;
	let driver = ConnectionTask(tokio::spawn(connection));
	Ok(FreshConn::H1(H1Conn {
		sender,
		_driver: driver,
		idle_since: Instant::now(),
	}))
}

async fn handshake_tls<S>(tls: TlsStream<S>) -> Result<FreshConn>
where
	S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
	let is_h2 = tls.get_ref().1.alpn_protocol() == Some(b"h2".as_slice());
	if is_h2 {
		let mut builder = http2::Builder::new(TokioExecutor::new());
		builder
			.initial_stream_window_size(Some(2 * 1024 * 1024))
			.initial_connection_window_size(Some(4 * 1024 * 1024))
			.max_frame_size(Some(65_536));
		let (sender, connection) = builder
			.handshake(TokioIo::new(tls))
			.await
			.map_err(|e| ClientError::Http(e.to_string()))?;
		let driver = Arc::new(ConnectionTask(tokio::spawn(connection)));
		Ok(FreshConn::H2(sender, driver))
	} else {
		handshake_h1(tls).await
	}
}

async fn exchange_h1(
	sender: &mut http1::SendRequest<Full<Bytes>>,
	request: Request<Full<Bytes>>,
) -> Result<(StatusCode, Option<String>, Bytes)> {
	sender
		.ready()
		.await
		.map_err(|e| ClientError::Http(e.to_string()))?;
	let response = sender
		.send_request(request)
		.await
		.map_err(|e| ClientError::Http(e.to_string()))?;
	finish_response(response).await
}

async fn exchange_h2(
	sender: &mut http2::SendRequest<Full<Bytes>>,
	request: Request<Full<Bytes>>,
) -> Result<(StatusCode, Option<String>, Bytes)> {
	sender
		.ready()
		.await
		.map_err(|e| ClientError::Http(e.to_string()))?;
	let response = sender
		.send_request(request)
		.await
		.map_err(|e| ClientError::Http(e.to_string()))?;
	finish_response(response).await
}

async fn finish_response(
	response: hyper::Response<hyper::body::Incoming>,
) -> Result<(StatusCode, Option<String>, Bytes)> {
	let status = response.status();
	let content_type = response
		.headers()
		.get(header::CONTENT_TYPE)
		.and_then(|v| v.to_str().ok())
		.map(ToOwned::to_owned);
	let is_gzip = response
		.headers()
		.get(header::CONTENT_ENCODING)
		.and_then(|v| v.to_str().ok())
		.is_some_and(|v| v.trim().eq_ignore_ascii_case("gzip"));
	let collected = response
		.into_body()
		.collect()
		.await
		.map_err(|e| ClientError::Http(e.to_string()))?;
	let raw = collected.to_bytes();
	if is_gzip && !raw.is_empty() {
		let mut decoder = flate2::read::GzDecoder::new(raw.as_ref());
		let mut out =
			Vec::with_capacity(raw.len().saturating_mul(3).min(MAX_DECOMPRESSED_RESPONSE));
		let mut limited = (&mut decoder).take((MAX_DECOMPRESSED_RESPONSE + 1) as u64);
		limited
			.read_to_end(&mut out)
			.map_err(|e| ClientError::Http(format!("gzip decode: {e}")))?;
		if out.len() > MAX_DECOMPRESSED_RESPONSE {
			return Err(ClientError::Http(
				"decompressed response exceeded limit".into(),
			));
		}
		return Ok((status, content_type, Bytes::from(out)));
	}
	Ok((status, content_type, raw))
}
