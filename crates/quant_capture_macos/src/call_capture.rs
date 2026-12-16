//! The desktop call pollers supply microphone users. In calls-only mode
//! this loop also owns Rewind, so it cannot outlive the detector.

use std::thread::JoinHandle;
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use quant_core::Record;

use crate::CallsConfig;
use crate::RewindConfig;
use crate::calls::AudioUser;
use crate::calls::Call;
use crate::calls::CallTracker;
use crate::control::Stop;
#[cfg(target_os = "macos")]
use crate::macos::Context;
#[cfg(target_os = "macos")]
use crate::macos::rewind::run as record;
#[cfg(ffmpeg)]
use crate::rolling::run as record;
use crate::stream;
#[cfg(ffmpeg)]
use crate::threads::Context;

struct Recording(Stop, Option<JoinHandle<()>>);

impl Recording {
	fn start(cx: &Context, config: RewindConfig) -> std::io::Result<Self> {
		let child = Context {
			stop: Stop::default(),
			..cx.clone()
		};
		let stop = child.stop.clone();
		let handle = std::thread::Builder::new()
			.name("quant-call-rewind".into())
			.spawn(move || {
				crate::lower_priority();
				record(&child, &config);
			})?;
		Ok(Self(stop, Some(handle)))
	}
}

impl Drop for Recording {
	fn drop(&mut self) {
		self.0.trigger();
		if let Some(handle) = self.1.take() {
			// Flush the last partial chunks before the daemon assembles the
			// clip.
			let _ = handle.join();
		}
	}
}

pub(crate) fn run(
	cx: &Context,
	config: &CallsConfig,
	gated: Option<&RewindConfig>,
	mut users: impl FnMut() -> Result<Vec<AudioUser>, String>,
) {
	let mut status = cx.status("calls");
	let poll = Duration::from_millis(config.poll_ms.max(250));
	let mut tracker = CallTracker::new(config);
	let mut recording = None;
	let waiting = || {
		cx.sink
			.status("rewind", false, Some("waiting for a call".into()));
	};
	if gated.is_some() {
		waiting();
	}
	loop {
		let result = users();
		if cx.stop.is_set() {
			break;
		}
		let now = Timestamp::now();
		let ended = tracker.observe(result.as_deref().unwrap_or_default(), now);
		if let Some(rewind) = gated {
			if tracker.detected() {
				if recording.is_none() {
					match Recording::start(cx, rewind.clone()) {
						Ok(started) => recording = Some(started),
						Err(error) => cx.sink.status("rewind", false, Some(error.to_string())),
					}
				}
			} else if let Some(worker) = recording.take() {
				drop(worker);
				waiting();
			}
		}
		if let Some(call) = ended {
			emit(cx, config, call, gated.is_some());
		}
		match (result, tracker.current()) {
			(Err(error), _) => status.stopped(&error),
			(Ok(_), Some((app, since))) if tracker.detected() => {
				let since = since.to_zoned(TimeZone::system()).strftime("%H:%M");
				let keeping = if config.record {
					"set to save from Rewind"
				} else {
					"not keeping its audio"
				};
				status.set(
					true,
					Some(&format!("on a call in {app} since {since}, {keeping}")),
				);
			}
			_ => status.set(true, Some("listening for calls")),
		}
		if cx.stop.wait(poll) {
			break;
		}
	}
	drop(recording);
	if let Some(call) = tracker.close() {
		emit(cx, config, call, gated.is_some());
	}
	status.stopped("stopped");
}

fn emit(cx: &Context, config: &CallsConfig, call: Call, gated: bool) {
	tracing::info!(
		app = call.app,
		seconds = call.duration().as_secs(),
		"call ended"
	);
	let mut record = Record::new(stream("comms.call"), cx.device)
		.starting(call.start)
		.ending(call.end)
		.with("app", call.app.as_str())
		.with("browser", call.browser)
		.with("keep_audio", config.record)
		.with("lead_in_secs", if gated { 0 } else { config.lead_in_secs })
		.with_text(format!("Call on {}", call.app));
	if let Some(bundle_id) = call.bundle_id {
		record = record.with("bundle_id", bundle_id);
	}
	cx.emit(record);
}
