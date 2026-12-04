//! The Linux sources.
//!
//! Linux has no single capture API, so these sources lean on the tools a
//! desktop already has: `parec` and `pactl` from `PulseAudio` (`PipeWire`
//! answers both through `pipewire-pulse`) for sound and calls, `ffmpeg` to
//! compress the rolling buffer, and `xdotool` for the focused window on X11. A
//! source whose tool is missing says which one, and the rest carry on.
//!
//! - **rewind**: the microphone and what the computer plays, as the same
//!   one-minute `audio.buffer` AAC chunks the Mac keeps.
//! - **calls**: a `comms.call` record for each call, noticed from which apps
//!   are recording; the daemon keeps the call's stretch of the buffer.
//! - **apps**: `apps.focus` spans of the focused window, on X11.
//!
//! Screenshots, input counts and the live listener are macOS only for now;
//! they report so rather than failing.

mod apps;
mod calls;
pub(crate) mod pulse;
mod rewind;

use std::panic;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::thread;
use std::thread::JoinHandle;

use quant_core::DeviceId;
use quant_core::Record;
use quant_core::Sink;

use crate::config::CaptureConfig;
use crate::control::Status;
use crate::control::Stop;
use crate::privacy::Exclusions;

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

/// Lower the calling thread's scheduling priority, so capture never
/// competes with what the person is doing.
pub(crate) fn lower_priority() {
	// SAFETY: `nice` only changes the calling thread's priority on Linux.
	let _ = unsafe { libc::nice(10) };
}

/// Start a thread for each enabled source.
pub(crate) fn spawn(
	config: CaptureConfig,
	sink: Arc<dyn Sink>,
	device: DeviceId,
	stop: &Stop,
) -> Vec<JoinHandle<()>> {
	let context = Context {
		sink,
		device,
		stop: stop.clone(),
	};
	let mut threads = Vec::new();

	let mut start = |name: &'static str, enabled: bool, run: Box<dyn FnOnce(&Context) + Send>| {
		if !enabled {
			context
				.sink
				.status(name, false, Some("disabled".to_owned()));
			return;
		}
		let thread_context = context.clone();
		let spawned = thread::Builder::new()
			.name(format!("quant-{name}"))
			.spawn(move || {
				lower_priority();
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
			Ok(handle) => threads.push(handle),
			Err(error) => {
				context.sink.status(
					name,
					false,
					Some(format!("could not start thread: {error}")),
				);
			}
		}
	};

	let CaptureConfig {
		screen,
		apps,
		input,
		audio,
		rewind,
		calls,
	} = config;
	let exclusions = Exclusions::new(&screen.excluded_bundle_ids, &screen.excluded_title_patterns);
	start(
		"apps",
		apps.enabled,
		Box::new(move |cx| apps::run(cx, &apps, &exclusions)),
	);
	start(
		"rewind",
		rewind.enabled,
		Box::new(move |cx| rewind::run(cx, &rewind)),
	);
	start(
		"calls",
		calls.enabled,
		Box::new(move |cx| calls::run(cx, &calls)),
	);
	for (name, enabled) in [
		("screen", screen.enabled),
		("input", input.enabled),
		("audio", audio.enabled),
	] {
		let detail = if enabled {
			"not available on Linux yet"
		} else {
			"disabled"
		};
		context.sink.status(name, false, Some(detail.to_owned()));
	}
	threads
}
