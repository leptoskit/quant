//! Dialing a relay, and carrying a byte stream over WebSocket frames.
//!
//! Both the daemon (its listener, standby pool, and accepted connections) and
//! clients dial *out* to the relay, so one dialer serves everyone. The control
//! frames of the handshake are JSON text; after that, [`WsStream`] presents
//! the binary frames as an ordinary byte stream, which is what TLS runs over.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::LazyLock;
use std::task::Context;
use std::task::Poll;
use std::time::Duration;

use bytes::Buf;
use bytes::BytesMut;
use futures_util::SinkExt;
use futures_util::StreamExt;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio_tungstenite::Connector;
use tokio_tungstenite::MaybeTlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::connect_async_tls_with_config;
use tokio_tungstenite::tungstenite::Bytes;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderName;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::proto::AcceptAnswer;
use crate::proto::Challenge;

/// A dialed relay socket.
pub type Dial = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

/// How much of a write becomes one binary frame; the relay's frame limit is
/// a mebibyte, and this leaves room for any transport overhead.
const CHUNK: usize = 256 * 1024;

/// Keepalive interval for idle standby sockets waiting on the relay.
const STANDBY_PING_INTERVAL: Duration = Duration::from_secs(30);
/// Maximum wait for a Pong reply before declaring a standby socket dead.
const STANDBY_PONG_TIMEOUT: Duration = Duration::from_secs(15);

/// Process-wide TLS connector shared across all `wss://` relay dials so we
/// avoid cloning 146 `WebPKI` root certificates per connection and enable outer
/// TLS 1.3 session ticket resumption.
static SHARED_CONNECTOR: LazyLock<Connector> = LazyLock::new(|| {
	let mut root_store = rustls::RootCertStore::empty();
	root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
	let provider = Arc::new(rustls::crypto::ring::default_provider());
	let config = rustls::ClientConfig::builder_with_provider(provider)
		.with_safe_default_protocol_versions()
		.expect("default rustls protocol versions are valid")
		.with_root_certificates(root_store)
		.with_no_client_auth();
	Connector::Rustls(Arc::new(config))
});

fn data_ws_config() -> WebSocketConfig {
	WebSocketConfig::default()
		.read_buffer_size(64 * 1024)
		.write_buffer_size(0)
		.max_write_buffer_size(2 * 1024 * 1024)
		.max_message_size(Some(1024 * 1024))
		.max_frame_size(Some(1024 * 1024))
}

fn control_ws_config() -> WebSocketConfig {
	WebSocketConfig::default()
		.read_buffer_size(4 * 1024)
		.write_buffer_size(0)
		.max_write_buffer_size(64 * 1024)
		.max_message_size(Some(64 * 1024))
		.max_frame_size(Some(64 * 1024))
}

async fn dial_configured(
	url: &str,
	config: WebSocketConfig,
	header: Option<(&str, &str)>,
) -> io::Result<Dial> {
	let mut request = url
		.into_client_request()
		.map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
	if let Some((name, value)) = header {
		let header_name = HeaderName::from_bytes(name.as_bytes())
			.map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
		let header_value = HeaderValue::from_str(value)
			.map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
		request.headers_mut().insert(header_name, header_value);
	}
	let (socket, _) =
		connect_async_tls_with_config(request, Some(config), true, Some(SHARED_CONNECTOR.clone()))
			.await
			.map_err(|error| {
				io::Error::other(format!("cannot reach the relay at {url}: {error}"))
			})?;
	Ok(socket)
}

/// Open a data WebSocket to `url` (`ws://` or `wss://`) with `TCP_NODELAY`,
/// tuned frame buffers, and a shared TLS connector.
pub async fn dial(url: &str) -> io::Result<Dial> {
	dial_configured(url, data_ws_config(), None).await
}

/// Open a low-memory control WebSocket to `url` (`ws://` or `wss://`).
pub async fn dial_control(url: &str) -> io::Result<Dial> {
	dial_configured(url, control_ws_config(), None).await
}

/// Open a data WebSocket to `url` carrying an extra HTTP request header (used
/// for 0-RTT accept authentication via
/// [`crate::proto::ACCEPT_SIGNATURE_HEADER`]).
pub async fn dial_with_header(url: &str, name: &str, value: &str) -> io::Result<Dial> {
	dial_configured(url, data_ws_config(), Some((name, value))).await
}

/// One event read from a relay control socket.
pub enum ControlFrame<T> {
	/// A decoded JSON control message.
	Text(T),
	/// A Pong or Ping frame proving the peer is still alive.
	Alive,
	/// The socket closed cleanly.
	Closed,
}

/// Receive the next control frame (JSON text, liveness ping/pong, or close).
pub async fn recv_control<T: DeserializeOwned>(socket: &mut Dial) -> io::Result<ControlFrame<T>> {
	loop {
		match socket.next().await {
			Some(Ok(Message::Text(text))) => {
				return serde_json::from_str(&text)
					.map(ControlFrame::Text)
					.map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error));
			}
			Some(Ok(Message::Ping(_) | Message::Pong(_))) => return Ok(ControlFrame::Alive),
			Some(Ok(Message::Frame(_))) => {}
			Some(Ok(Message::Close(_))) | None => return Ok(ControlFrame::Closed),
			Some(Ok(Message::Binary(_))) => {
				return Err(io::Error::new(
					io::ErrorKind::InvalidData,
					"the relay sent binary where text was expected",
				));
			}
			Some(Err(error)) => return Err(io::Error::other(error)),
		}
	}
}

/// Receive the next text frame as JSON, skipping pings. `Ok(None)` means the
/// socket closed.
pub async fn recv_text<T: DeserializeOwned>(socket: &mut Dial) -> io::Result<Option<T>> {
	loop {
		match recv_control(socket).await? {
			ControlFrame::Text(value) => return Ok(Some(value)),
			ControlFrame::Alive => {}
			ControlFrame::Closed => return Ok(None),
		}
	}
}

/// Send one value as a JSON text frame.
pub async fn send_text<T: Serialize>(socket: &mut Dial, value: &T) -> io::Result<()> {
	let text = serde_json::to_string(value).map_err(io::Error::other)?;
	socket
		.send(Message::Text(text.into()))
		.await
		.map_err(io::Error::other)
}

/// Send a ping, which is what keeps the listener's connection alive through
/// NATs and proxies.
pub async fn ping(socket: &mut Dial) -> io::Result<()> {
	socket
		.send(Message::Ping(Bytes::new()))
		.await
		.map_err(io::Error::other)
}

/// Close the socket politely.
pub async fn close(socket: &mut Dial) {
	let _ = socket.close(None).await;
}

/// Run the listen handshake: read the challenge, answer signed by `key` for
/// `host`.
pub async fn listen_handshake(
	socket: &mut Dial,
	host: &str,
	key: &crate::key::RelayKey,
	invite: Option<&str>,
) -> io::Result<()> {
	let challenge: Challenge = recv_text(socket)
		.await?
		.ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "relay closed"))?;
	let bytes = crate::proto::challenge_bytes(&challenge.challenge)
		.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad relay challenge"))?;
	let mut answer = key.sign_listen(host, &bytes);
	answer.invite = invite.map(ToOwned::to_owned);
	send_text(socket, &answer).await
}

/// Run the accept handshake for `conn`, as `key` for `host`. On success the
/// socket is authenticated and ready to carry bytes.
pub async fn accept_handshake(
	socket: &mut Dial,
	host: &str,
	conn: &str,
	key: &crate::key::RelayKey,
) -> io::Result<()> {
	let challenge: Challenge = recv_text(socket)
		.await?
		.ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "relay closed"))?;
	let bytes = crate::proto::challenge_bytes(&challenge.challenge)
		.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad relay challenge"))?;
	let answer: AcceptAnswer = key.sign_accept(host, conn, &bytes);
	send_text(socket, &answer).await
}

/// Run the standby handshake for `rid`, as `key` for `host`. On success the
/// socket is registered in the relay's pre-warmed standby pool.
pub async fn standby_handshake(
	socket: &mut Dial,
	host: &str,
	rid: &str,
	key: &crate::key::RelayKey,
) -> io::Result<()> {
	let challenge: Challenge = recv_text(socket)
		.await?
		.ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "relay closed"))?;
	let bytes = crate::proto::challenge_bytes(&challenge.challenge)
		.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad relay challenge"))?;
	let answer: AcceptAnswer = key.sign_standby(host, rid, &bytes);
	send_text(socket, &answer).await
}

/// Wait on an authenticated standby socket until a client claims it and sends
/// the first binary frame (e.g. TLS `ClientHello`), keeping the socket alive
/// with periodic pings in the meantime. Returns `Ok(None)` if the relay closes
/// the socket or stops answering pings.
pub async fn wait_for_first_binary(socket: &mut Dial) -> io::Result<Option<Bytes>> {
	let mut awaiting_pong = false;
	let timer = tokio::time::sleep(STANDBY_PING_INTERVAL);
	tokio::pin!(timer);
	loop {
		tokio::select! {
			frame = socket.next() => match frame {
				Some(Ok(Message::Binary(bytes))) => {
					if !bytes.is_empty() {
						return Ok(Some(bytes));
					}
				}
				Some(Ok(Message::Ping(_) | Message::Pong(_))) => {
					awaiting_pong = false;
					timer.as_mut().reset(tokio::time::Instant::now() + STANDBY_PING_INTERVAL);
				}
				Some(Ok(Message::Frame(_))) => {}
				Some(Ok(Message::Close(_))) | None => return Ok(None),
				Some(Ok(Message::Text(_))) => {
					return Err(io::Error::new(
						io::ErrorKind::InvalidData,
						"text frame on standby data socket",
					));
				}
				Some(Err(error)) => return Err(io::Error::other(error)),
			},
			() = &mut timer => {
				if awaiting_pong {
					return Ok(None);
				}
				ping(socket).await?;
				awaiting_pong = true;
				timer.as_mut().reset(tokio::time::Instant::now() + STANDBY_PONG_TIMEOUT);
			}
		}
	}
}

/// A dialed socket as a byte stream. Reads concatenate binary frames;
/// writes are coalesced via vectored I/O and split into frames no larger than
/// the relay accepts.
pub struct WsStream {
	socket: Dial,
	pending: Bytes,
	closed: bool,
}

impl WsStream {
	/// Wrap a dialed socket.
	pub fn new(socket: Dial) -> Self {
		Self {
			socket,
			pending: Bytes::new(),
			closed: false,
		}
	}

	/// Wrap a dialed socket, pre-seeded with the first binary frame already
	/// read (used by pre-warmed standby sockets).
	pub fn with_initial(socket: Dial, initial: Bytes) -> Self {
		Self {
			socket,
			pending: initial,
			closed: false,
		}
	}
}

impl tokio::io::AsyncRead for WsStream {
	fn poll_read(
		mut self: Pin<&mut Self>,
		cx: &mut Context<'_>,
		out: &mut tokio::io::ReadBuf<'_>,
	) -> Poll<io::Result<()>> {
		loop {
			if !self.pending.is_empty() {
				let take = out.remaining().min(self.pending.len());
				out.put_slice(&self.pending[..take]);
				self.pending.advance(take);
				if self.pending.is_empty() {
					self.pending = Bytes::new();
				}
				return Poll::Ready(Ok(()));
			}
			if self.closed {
				return Poll::Ready(Ok(()));
			}
			match self.socket.poll_next_unpin(cx) {
				Poll::Ready(Some(Ok(Message::Binary(bytes)))) => self.pending = bytes,
				Poll::Ready(Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_)))) => {}
				Poll::Ready(Some(Ok(Message::Close(_))) | None) => {
					self.closed = true;
					return Poll::Ready(Ok(()));
				}
				Poll::Ready(Some(Ok(Message::Text(_)))) => {
					return Poll::Ready(Err(io::Error::new(
						io::ErrorKind::InvalidData,
						"text frame inside a spliced stream",
					)));
				}
				Poll::Ready(Some(Err(error))) => {
					return Poll::Ready(Err(io::Error::other(error)));
				}
				Poll::Pending => return Poll::Pending,
			}
		}
	}
}

impl tokio::io::AsyncWrite for WsStream {
	fn poll_write(
		mut self: Pin<&mut Self>,
		cx: &mut Context<'_>,
		buf: &[u8],
	) -> Poll<io::Result<usize>> {
		if buf.is_empty() {
			return Poll::Ready(Ok(0));
		}
		if let Err(error) = std::task::ready!(self.socket.poll_ready_unpin(cx)) {
			return Poll::Ready(Err(io::Error::other(error)));
		}
		let take = buf.len().min(CHUNK);
		let frame = Message::Binary(Bytes::copy_from_slice(&buf[..take]));
		if let Err(error) = self.socket.start_send_unpin(frame) {
			return Poll::Ready(Err(io::Error::other(error)));
		}
		Poll::Ready(Ok(take))
	}

	fn is_write_vectored(&self) -> bool {
		true
	}

	fn poll_write_vectored(
		mut self: Pin<&mut Self>,
		cx: &mut Context<'_>,
		bufs: &[io::IoSlice<'_>],
	) -> Poll<io::Result<usize>> {
		let total: usize = bufs
			.iter()
			.map(|slice| slice.len())
			.fold(0usize, usize::saturating_add)
			.min(CHUNK);
		if total == 0 {
			return Poll::Ready(Ok(0));
		}
		if let Err(error) = std::task::ready!(self.socket.poll_ready_unpin(cx)) {
			return Poll::Ready(Err(io::Error::other(error)));
		}
		let mut coalesced = BytesMut::with_capacity(total);
		let mut remaining = total;
		for slice in bufs {
			if remaining == 0 {
				break;
			}
			if slice.is_empty() {
				continue;
			}
			let take = slice.len().min(remaining);
			coalesced.extend_from_slice(&slice[..take]);
			remaining -= take;
		}
		let written = coalesced.len();
		let frame = Message::Binary(coalesced.freeze());
		if let Err(error) = self.socket.start_send_unpin(frame) {
			return Poll::Ready(Err(io::Error::other(error)));
		}
		Poll::Ready(Ok(written))
	}

	fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
		self.socket.poll_flush_unpin(cx).map_err(io::Error::other)
	}

	fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
		if !self.closed {
			if let Err(error) = std::task::ready!(self.socket.poll_ready_unpin(cx)) {
				return Poll::Ready(Err(io::Error::other(error)));
			}
			if let Err(error) = self.socket.start_send_unpin(Message::Close(None)) {
				return Poll::Ready(Err(io::Error::other(error)));
			}
			self.closed = true;
		}
		self.socket.poll_flush_unpin(cx).map_err(io::Error::other)
	}
}
