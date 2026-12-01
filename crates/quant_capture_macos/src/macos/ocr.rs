//! A screen source owns one Vision subprocess and sends it one frame at a time.

use std::io;
use std::io::ErrorKind;
use std::io::Read;
use std::io::Write;
use std::net::Shutdown;
use std::os::fd::AsFd;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;

use objc2::rc::autoreleasepool;
use objc2_core_foundation::CFData;
use objc2_core_graphics::CGBitmapInfo;
use objc2_core_graphics::CGColorRenderingIntent;
use objc2_core_graphics::CGColorSpace;
use objc2_core_graphics::CGDataProvider;
use objc2_core_graphics::CGImage;
use objc2_core_graphics::CGImageAlphaInfo;

use super::image;
use super::image::VisionError;
use super::image::VisionText;
use crate::config::OcrLevel;
use crate::control::Stop;

const WORKER_ARG: &str = "--internal-screen-ocr";
const OCR_TIMEOUT: Duration = Duration::from_secs(5);
const FAST_STARTUP_TIMEOUT: Duration = Duration::from_secs(15);
const ACCURATE_STARTUP_TIMEOUT: Duration = Duration::from_secs(120);
const IO_INTERVAL: Duration = Duration::from_millis(20);
const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 1024 * 1024;

pub(super) struct Ocr {
	worker: Option<Worker>,
	command: fn() -> io::Result<Command>,
	#[cfg(test)]
	timeout: Option<Duration>,
}

impl Default for Ocr {
	fn default() -> Self {
		Self {
			worker: None,
			command: worker_command,
			#[cfg(test)]
			timeout: None,
		}
	}
}

impl Ocr {
	fn timeout(&self, level: OcrLevel) -> Duration {
		#[cfg(test)]
		if let Some(timeout) = self.timeout {
			return timeout;
		}

		if self
			.worker
			.as_ref()
			.is_some_and(|worker| worker.recognized == Some(level))
		{
			return OCR_TIMEOUT;
		}

		// A fresh Vision model can compile on the first request.
		match level {
			OcrLevel::Fast => FAST_STARTUP_TIMEOUT,
			OcrLevel::Accurate => ACCURATE_STARTUP_TIMEOUT,
		}
	}

	pub(super) fn recognize(
		&mut self,
		frame: &CGImage,
		level: OcrLevel,
		stop: &Stop,
	) -> io::Result<VisionText> {
		let deadline = Deadline {
			end: Instant::now() + self.timeout(level),
			stop,
		};

		deadline.check()?;
		let (width, height) = (CGImage::width(Some(frame)), CGImage::height(Some(frame)));
		let mut pixels = vec![0; frame_len(width, height)?];
		image::draw_rgba(frame, width, height, &mut pixels)
			.ok_or_else(|| io::Error::other("could not rasterize OCR frame"))?;

		deadline.check()?;
		let mut worker = match self.worker.take() {
			Some(worker) => worker,
			None => Worker::spawn((self.command)()?)?,
		};
		let result = worker.recognize(&pixels, width, height, level, &deadline);

		// Only reuse a worker after a complete reply. Dropping it on error
		// kills and reaps it and discards any partial reply with the socket.
		if let Ok(text) = &result {
			worker.recognized = Some(if text.used_fallback {
				OcrLevel::Fast
			} else {
				level
			});
			self.worker = Some(worker);
		}

		result
	}
}

fn worker_command() -> io::Result<Command> {
	let mut command = Command::new(std::env::current_exe()?.canonicalize()?);
	command.arg0("quant").arg(WORKER_ARG).env_clear();
	Ok(command)
}

struct Worker {
	child: Child,
	socket: UnixStream,
	parent_lifetime: UnixStream,
	recognized: Option<OcrLevel>,
}

impl Worker {
	fn spawn(mut command: Command) -> io::Result<Self> {
		let (socket, ipc) = UnixStream::pair()?;
		let (parent_lifetime, lifetime) = UnixStream::pair()?;
		socket.set_read_timeout(Some(IO_INTERVAL))?;
		socket.set_write_timeout(Some(IO_INTERVAL))?;
		let child = command
			.current_dir("/")
			.stdin(Stdio::from(OwnedFd::from(ipc)))
			.stdout(Stdio::from(OwnedFd::from(lifetime)))
			.stderr(Stdio::null())
			.spawn()?;

		Ok(Self {
			child,
			socket,
			parent_lifetime,
			recognized: None,
		})
	}

	fn recognize(
		&mut self,
		pixels: &[u8],
		width: usize,
		height: usize,
		level: OcrLevel,
		deadline: &Deadline<'_>,
	) -> io::Result<VisionText> {
		let width = u32::try_from(width).map_err(|_| invalid("OCR frame width out of range"))?;
		let height = u32::try_from(height).map_err(|_| invalid("OCR frame height out of range"))?;
		let mut header = [0; 9];
		header[0] = u8::from(level == OcrLevel::Accurate);
		header[1..5].copy_from_slice(&width.to_be_bytes());
		header[5..9].copy_from_slice(&height.to_be_bytes());

		deadline.transfer(header.len(), |offset| self.socket.write(&header[offset..]))?;
		deadline.transfer(pixels.len(), |offset| self.socket.write(&pixels[offset..]))?;

		let mut reply = [0; 5];
		deadline.transfer(reply.len(), |offset| self.socket.read(&mut reply[offset..]))?;
		let used_fallback = match reply[0] {
			0 => false,
			1 if level == OcrLevel::Accurate => true,
			2 => return Err(io::Error::other("Vision OCR failed")),
			3 => {
				return Err(io::Error::new(
					ErrorKind::TimedOut,
					"Vision reported an OCR timeout",
				));
			}
			_ => return Err(invalid("invalid OCR reply")),
		};
		let len = u32::from_be_bytes([reply[1], reply[2], reply[3], reply[4]]) as usize;

		if len > MAX_TEXT_BYTES {
			return Err(invalid("OCR reply exceeds the text limit"));
		}

		let mut text = vec![0; len];
		deadline.transfer(len, |offset| self.socket.read(&mut text[offset..]))?;

		Ok(VisionText {
			text: String::from_utf8(text).map_err(|_| invalid("invalid OCR text encoding"))?,
			used_fallback,
		})
	}
}

impl Drop for Worker {
	fn drop(&mut self) {
		let _ = self.parent_lifetime.shutdown(Shutdown::Both);
		// Child::kill is harmless if the child already exited. wait reaps it.
		let _ = self.child.kill();

		if let Err(error) = self.child.wait() {
			tracing::error!(%error, "could not reap the screen OCR worker");
		}
	}
}

struct Deadline<'a> {
	end: Instant,
	stop: &'a Stop,
}

impl Deadline<'_> {
	fn check(&self) -> io::Result<()> {
		if self.stop.is_set() {
			return Err(io::Error::new(
				ErrorKind::Interrupted,
				"screen capture stopped",
			));
		}

		if Instant::now() >= self.end {
			return Err(io::Error::new(
				ErrorKind::TimedOut,
				"screen OCR deadline elapsed",
			));
		}

		Ok(())
	}

	fn transfer(
		&self,
		len: usize,
		mut step: impl FnMut(usize) -> io::Result<usize>,
	) -> io::Result<()> {
		let mut offset = 0;

		while offset < len {
			self.check()?;

			match step(offset) {
				Ok(0) => {
					return Err(io::Error::new(
						ErrorKind::UnexpectedEof,
						"screen OCR worker disconnected",
					));
				}
				Ok(count) => offset += count,
				Err(error)
					if matches!(
						error.kind(),
						ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
					) => {}
				Err(error) => return Err(error),
			}
		}

		self.check()
	}
}

fn frame_len(width: usize, height: usize) -> io::Result<usize> {
	width
		.checked_mul(height)
		.and_then(|area| area.checked_mul(4))
		.filter(|len| (1..=MAX_FRAME_BYTES).contains(len))
		.ok_or_else(|| invalid("OCR frame exceeds the pixel limit"))
}

fn invalid(message: &'static str) -> io::Error {
	io::Error::new(ErrorKind::InvalidData, message)
}

pub(crate) fn run_if_requested() -> Option<io::Result<()>> {
	let mut args = std::env::args_os().skip(1);

	if args.next().as_deref() != Some(WORKER_ARG.as_ref()) || args.next().is_some() {
		return None;
	}

	Some(run_worker())
}

fn worker_socket() -> io::Result<UnixStream> {
	let socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
	let mut lifetime = UnixStream::from(io::stdout().as_fd().try_clone_to_owned()?);
	socket.peer_addr()?;
	lifetime.peer_addr()?;

	// Vision can block even through normal EOF. A dedicated thread exits
	// this process if the parent disappears without getting to signal it.
	std::thread::Builder::new()
		.name("quant-ocr-parent".into())
		.spawn(move || {
			loop {
				match lifetime.read(&mut [0]) {
					Err(error) if error.kind() == ErrorKind::Interrupted => {}
					// SAFETY: this is the OCR subprocess. Exit immediately
					// without running handlers that could wait on Vision.
					_ => unsafe { libc::_exit(0) },
				}
			}
		})?;

	Ok(socket)
}

fn run_worker() -> io::Result<()> {
	let mut warmed_up = false;
	serve(worker_socket()?, move |pixels, width, height, level| {
		let result = autoreleasepool(|_| recognize_rgba(pixels, width, height, level));

		if result.is_ok() && !warmed_up {
			// Let the first model compile at normal priority. Reused
			// workers run alongside capture at utility priority.
			super::system::lower_priority();
			warmed_up = true;
		}

		result
	})
}

fn serve(
	mut socket: UnixStream,
	mut recognize: impl FnMut(&[u8], usize, usize, OcrLevel) -> Result<VisionText, VisionError>,
) -> io::Result<()> {
	loop {
		let mut header = [0; 9];
		socket.read_exact(&mut header)?;
		let level = match header[0] {
			0 => OcrLevel::Fast,
			1 => OcrLevel::Accurate,
			_ => return Err(invalid("invalid OCR level")),
		};
		let width = u32::from_be_bytes([header[1], header[2], header[3], header[4]]) as usize;
		let height = u32::from_be_bytes([header[5], header[6], header[7], header[8]]) as usize;
		let mut pixels = vec![0; frame_len(width, height)?];
		socket.read_exact(&mut pixels)?;

		let (status, text) = match recognize(&pixels, width, height, level) {
			Ok(result) => (u8::from(result.used_fallback), result.text),
			Err(VisionError::Failed) => (2, String::new()),
			Err(VisionError::TimedOut) => (3, String::new()),
		};

		if text.len() > MAX_TEXT_BYTES {
			return Err(invalid("OCR result exceeds the text limit"));
		}

		let len = u32::try_from(text.len()).map_err(|_| invalid("OCR result too large"))?;
		let mut reply = [status; 5];
		reply[1..].copy_from_slice(&len.to_be_bytes());
		socket.write_all(&reply)?;
		socket.write_all(text.as_bytes())?;
	}
}

fn recognize_rgba(
	pixels: &[u8],
	width: usize,
	height: usize,
	level: OcrLevel,
) -> Result<VisionText, VisionError> {
	let space = CGColorSpace::new_device_rgb().ok_or(VisionError::Failed)?;
	let data = CFData::from_bytes(pixels);
	let provider = CGDataProvider::with_cf_data(Some(&data)).ok_or(VisionError::Failed)?;

	// SAFETY: the provider retains the data and the wire reader verified
	// that it matches this tightly packed RGBA layout. No decode array.
	let frame = unsafe {
		CGImage::new(
			width,
			height,
			8,
			32,
			width * 4,
			Some(&space),
			CGBitmapInfo(CGImageAlphaInfo::PremultipliedLast.0),
			Some(&provider),
			std::ptr::null(),
			false,
			CGColorRenderingIntent::RenderingIntentDefault,
		)
	}
	.ok_or(VisionError::Failed)?;

	image::recognize_text(&frame, level)
}

#[cfg(test)]
pub(super) mod tests {
	use super::*;

	const TEST_MODE: &str = "QUANT_TEST_SCREEN_OCR";

	fn test_command(mode: &str) -> io::Result<Command> {
		let mut command = Command::new(std::env::current_exe()?);
		command
			.args(["--exact", "macos::ocr::tests::worker_entry", "--nocapture"])
			.env_clear()
			.env(TEST_MODE, mode);
		Ok(command)
	}

	pub(in crate::macos) fn vision_ocr() -> Ocr {
		Ocr {
			command: || test_command("vision"),
			..Ocr::default()
		}
	}

	pub(in crate::macos) fn successful_ocr() -> Ocr {
		Ocr {
			command: || test_command("success"),
			..Ocr::default()
		}
	}

	pub(in crate::macos) fn stalled_ocr(timeout: Duration) -> (Ocr, u32, UnixStream) {
		let worker = Worker::spawn(test_command("stall").unwrap()).unwrap();
		let pid = worker.child.id();
		let ready = worker.parent_lifetime.try_clone().unwrap();
		let ocr = Ocr {
			worker: Some(worker),
			timeout: Some(timeout),
			..successful_ocr()
		};

		(ocr, pid, ready)
	}

	pub(in crate::macos) fn wait_until_stalled(mut ready: &UnixStream) {
		ready
			.set_read_timeout(Some(Duration::from_secs(3)))
			.unwrap();
		let mut byte = [1];
		while byte[0] != 0 {
			ready.read_exact(&mut byte).unwrap();
		}
	}

	pub(in crate::macos) fn assert_reaped(pid: u32) {
		let pid = i32::try_from(pid).unwrap();
		// SAFETY: this reads the state of the worker subprocess by PID.
		let result = unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) };
		assert_eq!(
			result, -1,
			"worker was still running or had not been reaped"
		);
		assert_eq!(
			io::Error::last_os_error().raw_os_error(),
			Some(libc::ECHILD)
		);
	}

	#[test]
	fn worker_entry() {
		match std::env::var(TEST_MODE).as_deref() {
			Ok("vision") => {
				let _ = run_worker();
			}
			Ok("success") => {
				let _ = serve(worker_socket().unwrap(), |pixels, width, height, level| {
					assert_eq!(level, OcrLevel::Fast);
					assert_eq!((width, height, pixels.len()), (900, 160, 576_000));
					Ok(VisionText {
						text: "Synthetic next frame".into(),
						used_fallback: false,
					})
				});
			}
			Ok("stall") => {
				let _ = serve(worker_socket().unwrap(), |_, _, _, _| {
					let mut ready = io::stdout().lock();
					ready.write_all(&[0]).unwrap();
					ready.flush().unwrap();
					drop(ready);

					loop {
						std::thread::park();
					}
				});
			}
			Ok("timeout") => {
				let _ = serve(worker_socket().unwrap(), |_, _, _, _| {
					Err(VisionError::TimedOut)
				});
			}
			_ => {}
		}
	}

	#[test]
	fn worker_exits_if_parent_lifetime_ends_while_stalled() {
		let (mut ocr, pid, ready) = stalled_ocr(Duration::from_secs(4));
		let thread = std::thread::spawn(move || {
			let frame = image::render_text("Synthetic frame", 900, 160);
			ocr.recognize(&frame, OcrLevel::Accurate, &Stop::default())
				.unwrap_err()
		});

		wait_until_stalled(&ready);
		ready.shutdown(Shutdown::Write).unwrap();
		let error = thread.join().unwrap();
		assert_eq!(error.kind(), ErrorKind::UnexpectedEof);
		assert_reaped(pid);
	}

	#[test]
	fn vendor_timeout_returns_an_error_and_retires_worker() {
		let worker = Worker::spawn(test_command("timeout").unwrap()).unwrap();
		let pid = worker.child.id();
		let mut ocr = Ocr {
			worker: Some(worker),
			..successful_ocr()
		};
		let frame = image::render_text("Synthetic frame", 900, 160);
		let error = ocr
			.recognize(&frame, OcrLevel::Accurate, &Stop::default())
			.unwrap_err();

		assert_eq!(error.kind(), ErrorKind::TimedOut);
		assert_eq!(error.to_string(), "Vision reported an OCR timeout");
		assert_reaped(pid);
	}

	#[test]
	#[ignore = "synthetic steady-state latency measurement"]
	fn fast_ocr_worker_overhead() {
		super::super::system::lower_priority();
		let frame = image::render_text("Quant reads the screen", 900, 160);
		let stop = Stop::default();
		let mut ocr = vision_ocr();
		let mut direct =
			|| autoreleasepool(|_| image::recognize_text(&frame, OcrLevel::Fast).unwrap());
		let mut worker = || ocr.recognize(&frame, OcrLevel::Fast, &stop).unwrap();

		for _ in 0..3 {
			assert_eq!(direct().text, "Quant reads the screen");
			assert_eq!(worker().text, "Quant reads the screen");
		}

		let mut direct_ms = Vec::new();
		let mut worker_ms = Vec::new();
		for _ in 0..20 {
			for (measurements, recognize) in [
				(
					&mut direct_ms,
					&mut direct as &mut dyn FnMut() -> VisionText,
				),
				(&mut worker_ms, &mut worker),
			] {
				let began = Instant::now();
				let read = recognize();
				measurements.push(began.elapsed().as_secs_f64() * 1000.0);
				assert_eq!(read.text, "Quant reads the screen");
				assert!(!read.used_fallback);
			}
		}

		for (label, mut samples) in [("inline", direct_ms), ("worker", worker_ms)] {
			samples.sort_by(f64::total_cmp);
			println!(
				"{label}: n={}, median={:.2} ms, range={:.2}–{:.2} ms",
				samples.len(),
				f64::midpoint(samples[9], samples[10]),
				samples[0],
				samples[19],
			);
		}
	}
}
