//! The `apps` source on Linux: which window has focus, on X11.
//!
//! It asks `xdotool` for the active window's title and process, and
//! `xprintidle` (when installed) how long the person has been away. Wayland
//! sessions give no app a way to read another's focus, so there it reports
//! that and stops; the rolling buffer and calls do not depend on it.

use std::process::Command;
use std::process::Stdio;
use std::time::Duration;

use jiff::SignedDuration;
use jiff::Timestamp;
use quant_core::Record;

use super::Context;
use crate::config::AppsConfig;
use crate::focus::Focus;
use crate::focus::FocusTracker;
use crate::focus::Presence;
use crate::focus::PresenceTracker;
use crate::focus::Span;
use crate::privacy::Exclusions;
use crate::stream;

/// Poll focus until stopped.
pub(crate) fn run(cx: &Context, config: &AppsConfig, exclusions: &Exclusions) {
	let mut status = cx.status("apps");
	if std::env::var_os("DISPLAY").is_none_or(|display| display.is_empty()) {
		status.stopped("needs an X11 session to see the focused window");
		cx.stop.wait(Duration::MAX);
		return;
	}
	if let Err(error) = active_window() {
		status.stopped(&error);
		cx.stop.wait(Duration::MAX);
		return;
	}
	status.running();
	let poll = Duration::from_millis(config.poll_ms.max(250));
	let idle_after = Duration::from_secs(config.idle_secs.max(1));
	let max_gap = SignedDuration::try_from(poll * 10)
		.unwrap_or_default()
		.max(SignedDuration::from_secs(30));
	let mut focus = FocusTracker::default();
	let mut presence = PresenceTracker::new(max_gap);
	loop {
		let now = Timestamp::now();
		let idle_for = idle_time();
		let state = Presence {
			locked: false,
			display_asleep: false,
			idle: idle_for.is_some_and(|idle| idle >= idle_after),
		};
		let (transitions, slept_at) = presence.observe(state, now);
		if let Some(at) = slept_at
			&& let Some(span) = focus.close(at)
		{
			emit_span(cx, span);
		}
		for transition in transitions {
			cx.emit(
				Record::new(stream("device.state"), cx.device)
					.starting(transition.at)
					.with("state", transition.state),
			);
		}
		if state.active() {
			let current = active_window().ok().map(|mut current| {
				if exclusions.excludes(current.bundle_id.as_deref(), current.title.as_deref()) {
					current.title = None;
				}
				current
			});
			if let Some(span) = focus.observe(current, now) {
				emit_span(cx, span);
			}
		} else {
			let away = idle_for
				.and_then(|idle| SignedDuration::try_from(idle).ok())
				.unwrap_or_default();
			let ended = now.checked_sub(away).unwrap_or(now);
			if let Some(span) = focus.close(ended) {
				emit_span(cx, span);
			}
		}
		if cx.stop.wait(poll) {
			break;
		}
	}
	if let Some(span) = focus.close(Timestamp::now()) {
		emit_span(cx, span);
	}
	status.stopped("stopped");
}

/// The focused window, from `xdotool`.
fn active_window() -> Result<Focus, String> {
	let output = Command::new("xdotool")
		.args(["getactivewindow", "getwindowname", "getwindowpid"])
		.stdin(Stdio::null())
		.stderr(Stdio::null())
		.output()
		.map_err(|error| {
			format!(
				"needs xdotool to see the focused window (for example `sudo apt install xdotool`) \
				 ({error})"
			)
		})?;
	if !output.status.success() {
		return Err("xdotool could not read the focused window".to_owned());
	}
	let text = String::from_utf8_lossy(&output.stdout);
	let mut lines = text.lines();
	let title = lines
		.next()
		.map(str::trim)
		.filter(|title| !title.is_empty());
	let pid = lines.next().and_then(|pid| pid.trim().parse::<u32>().ok());
	let process = pid.and_then(|pid| {
		std::fs::read_to_string(format!("/proc/{pid}/comm"))
			.ok()
			.map(|name| name.trim().to_owned())
			.filter(|name| !name.is_empty())
	});
	Ok(focus(process, title))
}

/// What had focus, named after its process when it has one.
fn focus(process: Option<String>, title: Option<&str>) -> Focus {
	let app = process
		.as_deref()
		.map(display_name)
		.or_else(|| title.map(str::to_owned))
		.unwrap_or_else(|| "Unknown".to_owned());
	Focus {
		app,
		bundle_id: process,
		title: title.map(str::to_owned),
	}
}

/// A process name as a person would write it: `firefox` reads "Firefox".
fn display_name(process: &str) -> String {
	let process = process.trim_end_matches("-bin");
	let mut chars = process.chars();
	chars.next().map_or_else(String::new, |first| {
		first.to_uppercase().chain(chars).collect()
	})
}

/// How long since the last input, from `xprintidle`, when installed.
fn idle_time() -> Option<Duration> {
	let output = Command::new("xprintidle")
		.stdin(Stdio::null())
		.stderr(Stdio::null())
		.output()
		.ok()?;
	let millis: u64 = String::from_utf8_lossy(&output.stdout)
		.trim()
		.parse()
		.ok()?;
	Some(Duration::from_millis(millis))
}

fn emit_span(cx: &Context, span: Span) {
	let mut record = Record::new(stream("apps.focus"), cx.device)
		.starting(span.start)
		.ending(span.end)
		.with("app", span.focus.app);
	if let Some(bundle_id) = span.focus.bundle_id {
		record = record.with("bundle_id", bundle_id);
	}
	if let Some(title) = span.focus.title {
		record = record.with("title", title);
	}
	cx.emit(record);
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn names_an_app_after_its_process() {
		let named = focus(Some("firefox".to_owned()), Some("Inbox — Mozilla Firefox"));
		assert_eq!(named.app, "Firefox");
		assert_eq!(named.bundle_id.as_deref(), Some("firefox"));
		assert_eq!(display_name("signal-desktop-bin"), "Signal-desktop");
		assert_eq!(focus(None, Some("Terminal")).app, "Terminal");
	}
}
