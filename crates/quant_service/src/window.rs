//! The window's capability on Linux and Windows.
//!
//! The Linux and Windows hosts are the app's own Rust runners (GTK and
//! Win32), whose plugin host takes async plugins rather than the app
//! services the Apple and Android hosts poll.
//! This plugin answers the same two methods as [`crate::service`] (`WATCH`
//! for snapshots, `COMMAND` for work) over the same daemon worker, so the
//! window's guest is identical on every desktop. There is no menu bar: the
//! window is the app.

use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use leptoskit_bridge::Bytes;
use leptoskit_bridge::Error;
use leptoskit_bridge::MethodId;
use leptoskit_bridge::async_host::AsyncPlugin;
use leptoskit_bridge::async_host::CancellationToken;
use leptoskit_bridge::async_host::PluginFuture;
use quant_model::Command;
use quant_model::Reply;
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;

use crate::daemon;
use crate::daemon::Config;
use crate::daemon::Request;
use crate::daemon::Shared;

/// The most a snapshot or a reply may take on the wire: History pages and
/// QR codes are the largest, well under this.
///
/// The runner's host reserves twice this for every call in flight out of
/// 32 MiB in all, and the window always has a watch waiting. At 8 MiB a
/// second call was refused as "bridge capacity exceeded"; 2 MiB leaves room
/// for seven.
const REPLY_LIMIT: usize = 2 * 1024 * 1024;

/// Start the daemon worker and return the window's capability. `cache` is
/// where clips wait while they play.
pub fn plugin(cache: &Path) -> std::io::Result<Arc<dyn AsyncPlugin>> {
	let shared = Arc::new(Shared::default());
	shared.update(|s| s.opens_at_login = crate::autostart::is_registered());
	let (jobs, _worker) =
		daemon::spawn(Config::from_env(cache.to_path_buf()), Arc::clone(&shared))?;
	let desktop = Arc::new(Desktop {
		shared: Arc::clone(&shared),
		jobs: Mutex::new(Some(jobs)),
		changed: Notify::new(),
		waiting: Mutex::new(HashMap::new()),
		next_ticket: AtomicU64::new(0),
	});
	let notified = Arc::downgrade(&desktop);
	shared.set_notify(Arc::new(move || {
		if let Some(desktop) = notified.upgrade() {
			desktop.deliver();
		}
	}));
	// The first look, with saved moments, as the Mac's window does on open.
	desktop.send(daemon::Job::Refresh { moments: true }, None);
	shared.fast.store(true, Ordering::Release);
	Ok(desktop)
}

struct Desktop {
	shared: Arc<Shared>,
	/// Dropped at shutdown, which stops the worker.
	jobs: Mutex<Option<UnboundedSender<Request>>>,
	/// Woken whenever the snapshot changes or a reply arrives.
	changed: Notify,
	/// Command calls waiting for the worker, by ticket.
	waiting: Mutex<HashMap<u64, oneshot::Sender<Reply>>>,
	next_ticket: AtomicU64,
}

impl Desktop {
	fn send(&self, job: daemon::Job, ticket: Option<u64>) -> bool {
		self.jobs
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.as_ref()
			.is_some_and(|jobs| jobs.send(Request { job, ticket }).is_ok())
	}

	/// Hand the worker's replies to the calls waiting for them, and wake
	/// every watch. Runs on whichever thread changed the state.
	fn deliver(&self) {
		let replies = self.shared.take_replies();
		if !replies.is_empty() {
			let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
			for (ticket, reply) in replies {
				if let Some(sender) = waiting.remove(&ticket) {
					let _ = sender.send(reply);
				}
			}
		}
		self.changed.notify_waiters();
	}

	async fn watch(&self, seen: u64, cancellation: CancellationToken) -> Result<Bytes, Error> {
		loop {
			let changed = self.changed.notified();
			if let Some(snapshot) = self.shared.snapshot_since(seen) {
				return serde_json::to_vec(&snapshot)
					.map(Bytes::from)
					.map_err(|_| Error::Native);
			}
			tokio::select! { biased;
				() = cancellation.cancelled() => return Err(Error::Cancelled),
				() = changed => {}
			}
		}
	}

	async fn command(
		&self,
		command: Command,
		cancellation: CancellationToken,
	) -> Result<Bytes, Error> {
		let Some(job) = crate::service::job_for(command) else {
			return encode(&Reply {
				ok: true,
				error: None,
				data: None,
			});
		};
		let ticket = self.next_ticket.fetch_add(1, Ordering::Relaxed) + 1;
		let (sender, receiver) = oneshot::channel();
		self.waiting
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.insert(ticket, sender);
		if !self.send(job, Some(ticket)) {
			self.forget(ticket);
			return Err(Error::Unavailable);
		}
		// A reply that arrived before the waiting call was registered is
		// still queued; take it now.
		self.deliver();
		tokio::select! { biased;
			() = cancellation.cancelled() => {
				self.forget(ticket);
				Err(Error::Cancelled)
			}
			reply = receiver => encode(&reply.map_err(|_| Error::Unavailable)?),
		}
	}

	fn forget(&self, ticket: u64) {
		self.waiting
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.remove(&ticket);
	}
}

fn encode(reply: &Reply) -> Result<Bytes, Error> {
	serde_json::to_vec(reply)
		.map(Bytes::from)
		.map_err(|_| Error::Native)
}

impl AsyncPlugin for Desktop {
	fn name(&self) -> &'static str {
		quant_model::SERVICE
	}

	fn methods(&self) -> &'static [MethodId] {
		const METHODS: [MethodId; 2] =
			[MethodId(quant_model::WATCH), MethodId(quant_model::COMMAND)];
		&METHODS
	}

	fn reply_limit(&self, method: MethodId) -> Result<usize, Error> {
		if self.methods().contains(&method) {
			Ok(REPLY_LIMIT)
		} else {
			Err(Error::Unavailable)
		}
	}

	fn invoke(
		&self,
		method: MethodId,
		payload: Bytes,
		cancellation: CancellationToken,
	) -> PluginFuture<'_> {
		Box::pin(async move {
			match method.0 {
				quant_model::WATCH => {
					let seen = payload
						.get(..8)
						.and_then(|bytes| bytes.try_into().ok())
						.map_or(0, u64::from_le_bytes);
					self.watch(seen, cancellation).await.map(Into::into)
				}
				quant_model::COMMAND => {
					let command: Command =
						serde_json::from_slice(&payload).map_err(|_| Error::InvalidArgument)?;
					self.command(command, cancellation).await.map(Into::into)
				}
				_ => Err(Error::Unavailable),
			}
		})
	}

	fn shutdown(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
		Box::pin(async move {
			// Dropping the sender stops the worker, which locks the owner
			// session on its way out.
			self.jobs
				.lock()
				.unwrap_or_else(PoisonError::into_inner)
				.take();
			self.waiting
				.lock()
				.unwrap_or_else(PoisonError::into_inner)
				.clear();
		})
	}
}
