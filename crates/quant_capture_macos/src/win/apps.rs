//! The `apps` source on Windows: which window is in the foreground.
//!
//! It asks Win32 for the foreground window's title and the program behind
//! it, and how long since the last keyboard or mouse input. The lock screen
//! is its own program, `LockApp.exe`, so a locked session shows as locked.

use std::time::Duration;

use jiff::SignedDuration;
use jiff::Timestamp;
use quant_core::Record;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::OpenProcess;
use windows::Win32::System::Threading::PROCESS_NAME_WIN32;
use windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
use windows::Win32::System::Threading::QueryFullProcessImageNameW;
use windows::Win32::UI::Input::KeyboardAndMouse::GetLastInputInfo;
use windows::Win32::UI::Input::KeyboardAndMouse::LASTINPUTINFO;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::Win32::UI::WindowsAndMessaging::GetWindowTextW;
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use windows::core::PWSTR;

use crate::config::AppsConfig;
use crate::focus::Focus;
use crate::focus::FocusTracker;
use crate::focus::Presence;
use crate::focus::PresenceTracker;
use crate::focus::Span;
use crate::privacy::Exclusions;
use crate::stream;
use crate::threads::Context;

/// Poll focus until stopped.
pub(crate) fn run(cx: &Context, config: &AppsConfig, exclusions: &Exclusions) {
	let mut status = cx.status("apps");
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
		let current = foreground();
		let locked = current
			.as_ref()
			.and_then(|current| current.bundle_id.as_deref())
			.is_some_and(|program| program.eq_ignore_ascii_case("LockApp.exe"));
		let state = Presence {
			locked,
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
			let current = current.map(|mut current| {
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
				.filter(|_| !locked)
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

/// The foreground window, or `None` when there is none (the desktop is
/// switching, or a secure screen such as a UAC prompt is up).
fn foreground() -> Option<Focus> {
	// SAFETY: these calls only read the foreground window's title and
	// process id into buffers this function owns, sized as passed.
	let (title, pid) = unsafe {
		let window = GetForegroundWindow();
		if window.is_invalid() {
			return None;
		}
		let mut buffer = [0u16; 512];
		let length = usize::try_from(GetWindowTextW(window, &mut buffer)).unwrap_or(0);
		let title = String::from_utf16_lossy(&buffer[..length.min(buffer.len())]);
		let mut pid = 0u32;
		GetWindowThreadProcessId(window, Some(&raw mut pid));
		(title, pid)
	};
	let title = title.trim();
	let program = (pid != 0).then(|| program_file(pid)).flatten();
	Some(focus(program, (!title.is_empty()).then_some(title)))
}

/// The file name of the program running as `pid`, such as `msedge.exe`.
fn program_file(pid: u32) -> Option<String> {
	// SAFETY: the process handle is opened for limited queries only and
	// closed before returning; the name is written into a local buffer
	// whose length is passed in and updated by the call.
	unsafe {
		let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
		let mut buffer = [0u16; 1024];
		let mut length = u32::try_from(buffer.len()).unwrap_or(0);
		let read = QueryFullProcessImageNameW(
			process,
			PROCESS_NAME_WIN32,
			PWSTR(buffer.as_mut_ptr()),
			&raw mut length,
		);
		let _ = CloseHandle(process);
		read.ok()?;
		let path = String::from_utf16_lossy(&buffer[..usize::try_from(length).ok()?]);
		path.rsplit('\\').next().map(str::to_owned)
	}
}

/// What had focus, named after its program when there is one.
fn focus(program: Option<String>, title: Option<&str>) -> Focus {
	let app = program
		.as_deref()
		.map(display_name)
		.or_else(|| title.map(str::to_owned))
		.unwrap_or_else(|| "Unknown".to_owned());
	Focus {
		app,
		bundle_id: program,
		title: title.map(str::to_owned),
	}
}

/// A program file as a person would name it: `msedge.exe` is "Edge",
/// `slack.exe` "Slack".
fn display_name(program: &str) -> String {
	let stem = program.rsplit_once('.').map_or(program, |(stem, _)| stem);
	let known = [
		("msedge", "Edge"),
		("chrome", "Chrome"),
		("firefox", "Firefox"),
		("ms-teams", "Teams"),
		("code", "Visual Studio Code"),
		("explorer", "File Explorer"),
		("windowsterminal", "Terminal"),
		("winword", "Word"),
		("excel", "Excel"),
		("powerpnt", "PowerPoint"),
		("outlook", "Outlook"),
		("olk", "Outlook"),
	];
	if let Some((_, name)) = known
		.iter()
		.find(|(file, _)| stem.eq_ignore_ascii_case(file))
	{
		return (*name).to_owned();
	}
	let mut chars = stem.chars();
	chars.next().map_or_else(String::new, |first| {
		first.to_uppercase().chain(chars).collect()
	})
}

/// How long since the last keyboard or mouse input in this session.
fn idle_time() -> Option<Duration> {
	let mut info = LASTINPUTINFO {
		cbSize: u32::try_from(std::mem::size_of::<LASTINPUTINFO>()).ok()?,
		dwTime: 0,
	};
	// SAFETY: `info` is a local, correctly sized `LASTINPUTINFO`; the tick
	// count call has no preconditions.
	let (read, now) = unsafe { (GetLastInputInfo(&raw mut info), GetTickCount()) };
	if !read.as_bool() {
		return None;
	}
	// Both counters wrap after 49.7 days; the difference does not.
	Some(Duration::from_millis(u64::from(
		now.wrapping_sub(info.dwTime),
	)))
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
	fn names_programs_as_people_do() {
		let edge = focus(Some("msedge.exe".to_owned()), Some("Inbox - Outlook"));
		assert_eq!(edge.app, "Edge");
		assert_eq!(edge.bundle_id.as_deref(), Some("msedge.exe"));
		assert_eq!(display_name("slack.exe"), "Slack");
		assert_eq!(focus(None, Some("Settings")).app, "Settings");
	}
}
