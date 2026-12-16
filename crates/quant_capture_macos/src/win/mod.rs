//! The Windows sources.
//!
//! - **rewind**: the default microphone and what the computer plays (the
//!   default output in WASAPI loopback), as the same one-minute `audio.buffer`
//!   AAC chunks the Mac keeps, compressed by `ffmpeg`.
//! - **calls**: a `comms.call` record for each call, noticed from which apps
//!   Windows' privacy settings say are using the microphone right now; the
//!   daemon keeps the call's stretch of the buffer.
//! - **apps**: `apps.focus` spans of the foreground window, and `device.state`
//!   idle and lock transitions.
//!
//! Screenshots, input counts and the live listener are macOS only for now.

mod apps;
mod calls;
pub(crate) mod input;

use std::sync::Arc;
use std::thread::JoinHandle;

use quant_core::DeviceId;
use quant_core::Sink;

use crate::config::CaptureConfig;
use crate::control::Stop;
use crate::privacy::Exclusions;
use crate::threads::Threads;

/// Lower the calling thread's priority, so capture never competes with
/// what the person is doing.
pub(crate) fn lower_priority() {
	use windows::Win32::System::Threading::GetCurrentThread;
	use windows::Win32::System::Threading::SetThreadPriority;
	use windows::Win32::System::Threading::THREAD_PRIORITY_BELOW_NORMAL;

	// SAFETY: the pseudo-handle names the calling thread and needs no
	// closing; only its scheduling priority changes.
	let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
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
	// Screenshots, input counts and the live listener have no Windows side
	// yet, so they are not listed rather than shown as forever off.
	let _ = (input, audio);
	threads.into_handles()
}
