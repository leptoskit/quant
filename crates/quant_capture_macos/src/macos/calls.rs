//! The `calls` source: which processes have the microphone open, read from
//! Core Audio's process objects (macOS 14.2 and later).
//!
//! Only the list of processes and their running flags are read, never any
//! audio. A finished call becomes one `comms.call` record; the daemon keeps
//! its audio from the Rewind buffer when the settings say to.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::ptr::NonNull;
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use objc2::rc::autoreleasepool;
use objc2_core_audio::AudioObjectGetPropertyData;
use objc2_core_audio::AudioObjectGetPropertyDataSize;
use objc2_core_audio::AudioObjectID;
use objc2_core_audio::AudioObjectPropertyAddress;
use objc2_core_audio::AudioObjectPropertySelector;
use objc2_core_audio::kAudioHardwarePropertyProcessObjectList;
use objc2_core_audio::kAudioObjectPropertyElementMain;
use objc2_core_audio::kAudioObjectPropertyScopeGlobal;
use objc2_core_audio::kAudioObjectSystemObject;
use objc2_core_audio::kAudioProcessPropertyBundleID;
use objc2_core_audio::kAudioProcessPropertyIsRunningInput;
use objc2_core_audio::kAudioProcessPropertyPID;
use objc2_core_foundation::CFRetained;
use objc2_core_foundation::CFString;
use quant_core::Record;

use super::Context;
use crate::calls::AudioUser;
use crate::calls::Call;
use crate::calls::CallTracker;
use crate::config::CallsConfig;
use crate::stream;

/// Check for calls until stopped.
pub(crate) fn run(cx: &Context, config: &CallsConfig) {
	let mut status = cx.status("calls");
	if let Err(code) = process_objects() {
		status.stopped(&format!(
			"needs macOS 14.2 or later to notice calls (Core Audio said {code})"
		));
		return;
	}
	let me = i32::try_from(std::process::id()).unwrap_or(-1);
	let poll = Duration::from_millis(config.poll_ms.max(250));
	let mut tracker = CallTracker::new(config);
	loop {
		let users = autoreleasepool(|_| audio_users(me));
		let now = Timestamp::now();
		match users {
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
			Err(code) => status.set(false, Some(&format!("could not list audio apps ({code})"))),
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

fn address(selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
	AudioObjectPropertyAddress {
		mSelector: selector,
		mScope: kAudioObjectPropertyScopeGlobal,
		mElement: kAudioObjectPropertyElementMain,
	}
}

#[allow(clippy::cast_sign_loss, reason = "the system object id is 1")]
const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;

/// Every process Core Audio knows about.
fn process_objects() -> Result<Vec<AudioObjectID>, i32> {
	let mut address = address(kAudioHardwarePropertyProcessObjectList);
	let mut size = 0_u32;
	// SAFETY: the address and size point at live locals.
	let status = unsafe {
		AudioObjectGetPropertyDataSize(
			SYSTEM,
			NonNull::from(&mut address),
			0,
			ptr::null(),
			NonNull::from(&mut size),
		)
	};
	if status != 0 {
		return Err(status);
	}
	let count = size as usize / size_of::<AudioObjectID>();
	let mut ids: Vec<AudioObjectID> = vec![0; count];
	if count == 0 {
		return Ok(ids);
	}
	let mut size = u32::try_from(count * size_of::<AudioObjectID>()).unwrap_or(u32::MAX);
	// SAFETY: `ids` holds `size` bytes; Core Audio writes at most that and
	// says how much it used.
	let status = unsafe {
		AudioObjectGetPropertyData(
			SYSTEM,
			NonNull::from(&mut address),
			0,
			ptr::null(),
			NonNull::from(&mut size),
			NonNull::new(ids.as_mut_ptr().cast::<c_void>())
				.expect("a vector's pointer is not null"),
		)
	};
	if status != 0 {
		return Err(status);
	}
	ids.truncate(size as usize / size_of::<AudioObjectID>());
	Ok(ids)
}

/// A fixed-size property of one process object.
fn plain<T: Copy + Default>(
	object: AudioObjectID,
	selector: AudioObjectPropertySelector,
) -> Option<T> {
	let mut address = address(selector);
	let mut value = T::default();
	let mut size = u32::try_from(size_of::<T>()).ok()?;
	// SAFETY: `value` is a live `T` of `size` bytes.
	let status = unsafe {
		AudioObjectGetPropertyData(
			object,
			NonNull::from(&mut address),
			0,
			ptr::null(),
			NonNull::from(&mut size),
			NonNull::from(&mut value).cast::<c_void>(),
		)
	};
	(status == 0).then_some(value)
}

/// A process object's bundle id, which Core Audio hands over retained.
fn bundle_id(object: AudioObjectID) -> Option<String> {
	let mut address = address(kAudioProcessPropertyBundleID);
	let mut value: *const CFString = ptr::null();
	let mut size = u32::try_from(size_of::<*const CFString>()).ok()?;
	// SAFETY: `value` is a live pointer-sized slot.
	let status = unsafe {
		AudioObjectGetPropertyData(
			object,
			NonNull::from(&mut address),
			0,
			ptr::null(),
			NonNull::from(&mut size),
			NonNull::from(&mut value).cast::<c_void>(),
		)
	};
	if status != 0 {
		return None;
	}
	let value = NonNull::new(value.cast_mut())?;
	// SAFETY: the property follows the Copy rule, so we own this reference.
	let string = unsafe { CFRetained::from_raw(value) };
	Some(string.to_string()).filter(|id| !id.is_empty())
}

/// A process's short name, for daemons without a bundle id.
fn process_name(pid: i32) -> Option<String> {
	let mut buffer = [0_u8; 256];
	let length = u32::try_from(buffer.len()).unwrap_or(0);
	// SAFETY: the buffer is live and `length` bytes long.
	let written = unsafe { libc::proc_name(pid, buffer.as_mut_ptr().cast(), length) };
	let written = usize::try_from(written).ok().filter(|n| *n > 0)?;
	String::from_utf8(buffer[..written.min(buffer.len())].to_vec()).ok()
}

/// The processes with audio open, apart from Quant itself.
fn audio_users(me: i32) -> Result<Vec<AudioUser>, i32> {
	let objects = process_objects()?;
	Ok(objects
		.into_iter()
		.filter_map(|object| {
			let input = plain::<u32>(object, kAudioProcessPropertyIsRunningInput)? != 0;
			if !input {
				return None;
			}
			let pid = plain::<i32>(object, kAudioProcessPropertyPID)?;
			if pid == me {
				return None;
			}
			Some(AudioUser {
				pid,
				bundle_id: bundle_id(object),
				name: process_name(pid),
				input,
			})
		})
		.collect())
}
