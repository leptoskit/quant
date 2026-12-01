//! Authorization for the Apple Speech backend.

use std::sync::mpsc;
use std::time::Duration;
use std::time::Instant;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::autoreleasepool;
use objc2_foundation::NSDate;
use objc2_foundation::NSRunLoop;
use objc2_foundation::NSTimer;
use objc2_speech::SFSpeechRecognizer;
use objc2_speech::SFSpeechRecognizerAuthorizationStatus as Status;

/// Ask for Speech Recognition permission if macOS has no decision yet.
/// Call only on the main thread of an interactive executable with a Speech
/// Recognition purpose string, in response to an explicit user action.
pub fn authorize_speech() -> Result<(), &'static str> {
	let main_thread =
		MainThreadMarker::new().ok_or("Speech authorization needs the main thread")?;
	autoreleasepool(|_| {
		authorize(authorization_status(), || {
			request_authorization(main_thread)
		})
	})
}

/// Check Speech Recognition permission without asking for it.
pub(super) fn check_speech_permission() -> Result<(), &'static str> {
	require_authorized(authorization_status())
}

fn authorization_status() -> Status {
	// SAFETY: this class method reads the current status without prompting.
	unsafe { SFSpeechRecognizer::authorizationStatus() }
}

fn authorize(
	status: Status,
	request: impl FnOnce() -> Result<Status, &'static str>,
) -> Result<(), &'static str> {
	let status = match status {
		Status::NotDetermined => request()?,
		status => status,
	};

	require_authorized(status)
}

fn require_authorized(status: Status) -> Result<(), &'static str> {
	match status {
		Status::Authorized => Ok(()),
		Status::NotDetermined => {
			Err(
				"Speech Recognition permission is undecided. Run `quant capture authorize-speech` \
				 from a terminal in your Mac login session using the installed daemon executable.",
			)
		}
		Status::Denied => {
			Err(
				"Speech Recognition access was denied. Check System Settings → Privacy & Security \
				 → Speech Recognition for the entry macOS used.",
			)
		}
		Status::Restricted => {
			Err(
				"Speech Recognition is restricted on this Mac. Ask the device administrator about \
				 the restriction.",
			)
		}
		_ => {
			Err(
				"macOS returned an unknown Speech Recognition permission status. Check System \
				 Settings → Privacy & Security → Speech Recognition.",
			)
		}
	}
}

fn request_authorization(_main_thread: MainThreadMarker) -> Result<Status, &'static str> {
	const WAIT: Duration = Duration::from_secs(120);
	const POLL: f64 = 0.1;

	let run_loop = NSRunLoop::currentRunLoop();
	// Keep a source on the run loop while waiting. Speech may call back on
	// the main queue, so blocking the main thread on the receiver can hang.
	let tick = RcBlock::new(|_| {});
	// SAFETY: the timer block captures nothing and can run on any thread.
	let timer = unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(POLL, true, &tick) };
	let (sender, receiver) = mpsc::channel();
	let handler = RcBlock::new(move |status| {
		let _ = sender.send(status);
	});
	// SAFETY: the handler only sends the status over a thread-safe channel.
	unsafe { SFSpeechRecognizer::requestAuthorization(&handler) };
	drop(handler);

	let deadline = Instant::now() + WAIT;
	let result = loop {
		match receiver.try_recv() {
			Ok(status) => break Ok(status),
			Err(mpsc::TryRecvError::Disconnected) => {
				break Err(
					"macOS ended the Speech Recognition request without a result. Try again from \
					 your Mac login session.",
				);
			}
			Err(mpsc::TryRecvError::Empty) => {}
		}

		if Instant::now() >= deadline {
			break Err(
				"Timed out waiting for Speech Recognition permission. Respond to the macOS prompt \
				 or try again from your Mac login session.",
			);
		}

		run_loop.runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(POLL));
	};
	timer.invalidate();
	result
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn settled_and_unknown_statuses_never_request_permission() {
		for (status, hint) in [
			(Status::Authorized, None),
			(Status::Denied, Some("System Settings")),
			(Status::Restricted, Some("device administrator")),
			(
				objc2_speech::SFSpeechRecognizerAuthorizationStatus(99),
				Some("unknown"),
			),
		] {
			let result = authorize(status, || {
				panic!("only an undecided status may request permission")
			});

			if let Some(hint) = hint {
				assert!(result.unwrap_err().contains(hint));
			} else {
				assert_eq!(result, Ok(()));
			}
		}
	}

	#[test]
	fn undecided_status_requests_permission_and_reports_the_decision() {
		assert_eq!(
			authorize(Status::NotDetermined, || Ok(Status::Authorized)),
			Ok(())
		);
		assert!(
			authorize(Status::NotDetermined, || Ok(Status::Denied))
				.unwrap_err()
				.contains("System Settings")
		);
		assert!(
			authorize(Status::NotDetermined, || Ok(Status::Restricted))
				.unwrap_err()
				.contains("device administrator")
		);
		assert!(
			authorize(Status::NotDetermined, || Ok(Status::NotDetermined))
				.unwrap_err()
				.contains("quant capture authorize-speech")
		);
		assert_eq!(
			authorize(Status::NotDetermined, || Err("timed out")),
			Err("timed out")
		);
	}

	#[test]
	fn background_permission_check_points_undecided_owners_to_the_cli() {
		assert!(
			require_authorized(Status::NotDetermined)
				.unwrap_err()
				.contains("quant capture authorize-speech")
		);
	}
}
