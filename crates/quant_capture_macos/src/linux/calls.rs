//! The `calls` source on Linux: a `comms.call` record for each call,
//! noticed from which apps are recording through the sound server.
//!
//! It reads only the server's list of recording streams, never audio; the
//! daemon keeps the call's stretch of the rolling buffer once it ends.

use std::time::Duration;

use jiff::tz::TimeZone;
use quant_core::Record;

use super::Context;
use super::pulse;
use crate::calls::Call;
use crate::calls::CallTracker;
use crate::config::CallsConfig;
use crate::stream;

/// Check for calls until stopped.
pub(crate) fn run(cx: &Context, config: &CallsConfig) {
	let mut status = cx.status("calls");
	let poll = Duration::from_millis(config.poll_ms.max(250));
	let mut tracker = CallTracker::new(config);
	loop {
		let now = jiff::Timestamp::now();
		match pulse::recording_apps() {
			Ok(users) => {
				if let Some(call) = tracker.observe(&users, now) {
					emit(cx, config, call);
				}
				match tracker.current() {
					Some((app, since)) => {
						let since = since.to_zoned(TimeZone::system()).strftime("%H:%M");
						let keeping = if config.record {
							"keeping its audio"
						} else {
							"not keeping its audio"
						};
						status.set(
							true,
							Some(&format!("on a call in {app} since {since}, {keeping}")),
						);
					}
					None => status.set(true, Some("listening for calls")),
				}
			}
			Err(error) => status.set(false, Some(&error)),
		}
		if cx.stop.wait(poll) {
			break;
		}
	}
	if let Some(call) = tracker.close() {
		emit(cx, config, call);
	}
	status.stopped("stopped");
}

fn emit(cx: &Context, config: &CallsConfig, call: Call) {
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
		.with("lead_in_secs", config.lead_in_secs)
		.with_text(format!("Call on {}", call.app));
	if let Some(bundle_id) = call.bundle_id {
		record = record.with("bundle_id", bundle_id);
	}
	cx.emit(record);
}
