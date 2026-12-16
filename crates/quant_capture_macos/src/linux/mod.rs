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

use std::sync::Arc;
use std::thread::JoinHandle;

/// The rolling buffer's recorders: `parec`.
pub(crate) use pulse as input;
use quant_core::DeviceId;
use quant_core::Sink;

use crate::config::CaptureConfig;
use crate::control::Stop;
use crate::privacy::Exclusions;
pub(crate) use crate::threads::Context;
use crate::threads::Threads;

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
	let mut threads = Threads::new(sink, device, stop);
	let CaptureConfig {
		screen,
		apps,
		input,
		audio,
		rewind,
		calls,
	} = config;
	let exclusions = Exclusions::new(&screen.excluded_bundle_ids, &screen.excluded_title_patterns);
	threads.start(
		"apps",
		apps.enabled,
		Box::new(move |cx| apps::run(cx, &apps, &exclusions)),
	);
	let gated = (rewind.enabled && rewind.calls_only && calls.record).then(|| rewind.clone());
	threads.start(
		"rewind",
		rewind.enabled && !rewind.calls_only,
		Box::new(move |cx| crate::rolling::run(cx, &rewind)),
	);
	threads.start(
		"calls",
		calls.enabled,
		Box::new(move |cx| calls::run(cx, &calls, gated.as_ref())),
	);
	// Screenshots, input counts and the live listener have no Linux side
	// yet. They report nothing, so the window and `quant status` list only
	// what this computer can record instead of three sources forever off.
	let _ = (input, audio);
	threads.into_handles()
}
