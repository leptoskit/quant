//! The source threads Linux and Windows share: each enabled source runs on
//! its own low-priority thread, reports through the sink, and a panic in
//! one is reported as that source crashing instead of taking the daemon
//! down.

use std::panic;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::thread;
use std::thread::JoinHandle;

use quant_core::DeviceId;
use quant_core::Record;
use quant_core::Sink;

use crate::control::Status;
use crate::control::Stop;

/// What every source thread needs.
#[derive(Clone)]
pub(crate) struct Context {
	pub(crate) sink: Arc<dyn Sink>,
	pub(crate) device: DeviceId,
	pub(crate) stop: Stop,
}

impl Context {
	/// Hand a record to the sink, logging (not failing) if it refuses.
	pub(crate) fn emit(&self, record: Record) {
		let stream = record.stream.clone();
		if let Err(error) = self.sink.record(record) {
			tracing::warn!(%stream, %error, "sink refused a record");
		}
	}

	pub(crate) fn status(&self, name: &'static str) -> Status {
		Status::new(Arc::clone(&self.sink), name)
	}
}

/// The running source threads.
pub(crate) struct Threads {
	context: Context,
	handles: Vec<JoinHandle<()>>,
}

impl Threads {
	pub(crate) fn new(sink: Arc<dyn Sink>, device: DeviceId, stop: &Stop) -> Self {
		Self {
			context: Context {
				sink,
				device,
				stop: stop.clone(),
			},
			handles: Vec::new(),
		}
	}

	/// Start `run` on its own thread as the source `name`, or report it
	/// disabled.
	pub(crate) fn start(
		&mut self,
		name: &'static str,
		enabled: bool,
		run: Box<dyn FnOnce(&Context) + Send>,
	) {
		if !enabled {
			self.context
				.sink
				.status(name, false, Some("disabled".to_owned()));
			return;
		}
		let thread_context = self.context.clone();
		let spawned = thread::Builder::new()
			.name(format!("quant-{name}"))
			.spawn(move || {
				crate::lower_priority();
				let context = thread_context;
				let outcome = panic::catch_unwind(AssertUnwindSafe(|| run(&context)));
				if let Err(panic) = outcome {
					let message = panic
						.downcast_ref::<&str>()
						.map(ToString::to_string)
						.or_else(|| panic.downcast_ref::<String>().cloned())
						.unwrap_or_else(|| "unknown panic".to_owned());
					tracing::error!(source = name, %message, "capture source crashed");
					context
						.sink
						.status(name, false, Some(format!("crashed: {message}")));
				}
			});
		match spawned {
			Ok(handle) => self.handles.push(handle),
			Err(error) => {
				self.context.sink.status(
					name,
					false,
					Some(format!("could not start thread: {error}")),
				);
			}
		}
	}

	pub(crate) fn into_handles(self) -> Vec<JoinHandle<()>> {
		self.handles
	}
}
