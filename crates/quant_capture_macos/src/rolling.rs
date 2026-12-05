//! The `rewind` source on Linux and Windows: a rolling buffer of the last
//! day of sound.
//!
//! It records the default microphone and what the computer plays (on Linux
//! the default output's monitor through `parec`, on Windows the default
//! output in WASAPI loopback), measures each with the same voice detector
//! the Mac uses, and cuts a one-minute `audio.buffer` AAC chunk per track,
//! encoded by `ffmpeg` on a low-priority thread. Nothing is transcribed
//! while it runs. A recorder that stops, such as when the sound server
//! restarts or a headset is unplugged, is started again.

use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;
use std::time::Instant;

use jiff::Timestamp;
use quant_core::Record;

use crate::aac::AacFile;
use crate::aac::AacWriter;
use crate::config::AudioConfig;
use crate::config::RewindConfig;
use crate::control::Status;
use crate::rewind::Chunking;
use crate::rewind::Command;
use crate::rewind::Finished;
use crate::rewind::Track;
use crate::rewind::peak_dbfs;
use crate::rewind::release_control;
use crate::rewind::take_control;
use crate::stream;
use crate::sys::input::Device;
use crate::sys::input::Message;
use crate::sys::input::Recorder;
use crate::threads::Context;
use crate::vad::Vad;
use crate::vad::VadSettings;
use crate::wav::duration_ms;

/// How long one wait for sound lasts before the loop re-checks rotation,
/// the daemon's requests and stop.
const POLL: Duration = Duration::from_millis(50);

/// How long to give the encoder when a chunk must be closed right now.
const CLOSE_WAIT: Duration = Duration::from_secs(10);

/// How long to wait before starting a recorder that stopped.
const RETRY: Duration = Duration::from_secs(5);

enum ToEncoder {
	Write { track: Track, samples: Vec<f32> },
	Close { track: Track },
	Stop,
}

enum FromEncoder {
	Chunk { track: Track, file: AacFile },
	Empty { track: Track },
	Failed { track: Track, error: String },
	Stopped,
}

/// Run the rolling buffer until stopped.
pub(crate) fn run(cx: &Context, config: &RewindConfig) {
	let mut status = cx.status("rewind");
	if let Err(reason) = listen(cx, config, &mut status) {
		tracing::warn!(%reason, "rolling audio buffer unavailable");
		status.stopped(&reason);
		// Stay parked so the reported reason is the last word until stopped.
		cx.stop.wait(Duration::MAX);
		return;
	}
	status.stopped("stopped");
}

/// One input and the recorder filling it.
struct Input {
	track: Track,
	device: Device,
	recorder: Option<Recorder>,
	/// When to try again after the recorder stopped.
	retry_at: Option<Instant>,
	/// Why it last stopped.
	problem: Option<String>,
}

fn listen(cx: &Context, config: &RewindConfig, status: &mut Status) -> Result<(), String> {
	crate::ffmpeg::available()?;
	let mut inputs = Vec::new();
	if config.mic {
		inputs.push((Track::Mic, Device::Microphone));
	}
	if config.system_audio {
		inputs.push((Track::System, Device::Monitor));
	}
	if inputs.is_empty() {
		return Err("neither the microphone nor system audio is selected".to_owned());
	}
	let mut first_error = None;
	let mut inputs: Vec<Input> = inputs
		.into_iter()
		.map(|(track, device)| {
			let (recorder, problem) = match Recorder::start(device, config.sample_rate) {
				Ok(recorder) => (Some(recorder), None),
				Err(error) => {
					first_error.get_or_insert_with(|| error.clone());
					(None, Some(error))
				}
			};
			Input {
				track,
				device,
				retry_at: recorder.is_none().then(|| Instant::now() + RETRY),
				recorder,
				problem,
			}
		})
		.collect();
	if inputs.iter().all(|input| input.recorder.is_none()) {
		return Err(first_error.unwrap_or_else(|| "could not start recording".to_owned()));
	}

	let (to_encoder, inbox) = mpsc::channel::<ToEncoder>();
	let (outbox, from_encoder) = mpsc::channel::<FromEncoder>();
	let encoder = std::thread::Builder::new()
		.name("quant-rewind-encode".to_owned())
		.spawn({
			let rates = (config.sample_rate, config.bitrate);
			move || {
				crate::lower_priority();
				encoder_loop(rates, &inbox, &outbox);
			}
		})
		.map_err(|error| format!("could not start the encoder thread: {error}"))?;

	let (control_tx, control_rx) = mpsc::channel::<Command>();
	if !take_control(control_tx) {
		let _ = to_encoder.send(ToEncoder::Stop);
		let _ = encoder.join();
		return Err("another rolling buffer is already running".to_owned());
	}
	let mut state = State::new(cx, config, to_encoder.clone(), &inputs);
	report(status, &inputs);

	loop {
		turn(&mut state, &mut inputs, status);
		drain_encoder(&mut state, &from_encoder);
		while let Ok(command) = control_rx.try_recv() {
			match command {
				Command::CloseAll { ack } => {
					close_chunks(&mut state, &from_encoder);
					let _ = ack.send(());
				}
			}
		}
		if cx.stop.is_set() {
			break;
		}
		let now = Timestamp::now();
		let due: Vec<Track> = state
			.chunking
			.iter()
			.filter(|(_, chunking)| chunking.due(now))
			.map(|(track, _)| *track)
			.collect();
		for track in due {
			state.rotate(track, now);
		}
	}

	for input in &mut inputs {
		input.recorder = None;
	}
	close_chunks(&mut state, &from_encoder);
	let _ = to_encoder.send(ToEncoder::Stop);
	while let Ok(message) = from_encoder.recv_timeout(CLOSE_WAIT) {
		match message {
			FromEncoder::Stopped => break,
			FromEncoder::Chunk { track, file } => state.store(track, &file),
			_ => {}
		}
	}
	let _ = encoder.join();
	release_control();
	Ok(())
}

/// Say what is being recorded, and what is not.
fn report(status: &mut Status, inputs: &[Input]) {
	let recording: Vec<&str> = inputs
		.iter()
		.filter(|input| input.recorder.is_some())
		.map(|input| {
			match input.track {
				Track::Mic => "the microphone",
				Track::System => "what plays",
			}
		})
		.collect();
	let problem = inputs
		.iter()
		.find(|input| input.recorder.is_none())
		.and_then(|input| input.problem.as_deref());
	match (recording.as_slice(), problem) {
		([], Some(problem)) => status.set(false, Some(problem)),
		([], None) => status.set(false, Some("waiting for the sound server")),
		(recording, None) => {
			status.set(
				true,
				Some(&format!("buffering {}", recording.join(" and "))),
			);
		}
		(recording, Some(problem)) => {
			status.set(
				true,
				Some(&format!(
					"buffering {} only: {problem}",
					recording.join(" and ")
				)),
			);
		}
	}
}

/// Take what each recorder has, restarting any that stopped.
fn turn(state: &mut State<'_>, inputs: &mut [Input], status: &mut Status) {
	let mut changed = false;
	let mut waited = false;
	for input in inputs.iter_mut() {
		if input.recorder.is_none() {
			if input
				.retry_at
				.is_some_and(|retry_at| Instant::now() >= retry_at)
			{
				match Recorder::start(input.device, state.config.sample_rate) {
					Ok(recorder) => {
						input.recorder = Some(recorder);
						input.problem = None;
						input.retry_at = None;
					}
					Err(error) => {
						input.problem = Some(error);
						input.retry_at = Some(Instant::now() + RETRY);
					}
				}
				changed = true;
			}
			continue;
		}
		let Some(recorder) = input.recorder.as_ref() else {
			continue;
		};
		let mut next = if waited {
			recorder.receiver.try_recv().ok()
		} else {
			waited = true;
			recorder.receiver.recv_timeout(POLL).ok()
		};
		let mut ended = None;
		while let Some(message) = next {
			match message {
				Message::Samples(samples) => state.feed(input.track, &samples),
				Message::Ended(reason) => {
					ended = Some(reason);
					break;
				}
			}
			next = recorder.receiver.try_recv().ok();
		}
		if let Some(reason) = ended {
			tracing::warn!(track = input.track.as_str(), %reason, "recorder stopped");
			input.recorder = None;
			input.problem = Some(reason);
			input.retry_at = Some(Instant::now() + RETRY);
			changed = true;
		}
	}
	if !waited {
		std::thread::sleep(POLL);
	}
	if changed {
		report(status, inputs);
	}
}

fn drain_encoder(state: &mut State<'_>, from_encoder: &mpsc::Receiver<FromEncoder>) {
	while let Ok(message) = from_encoder.try_recv() {
		match message {
			FromEncoder::Chunk { track, file } => state.store(track, &file),
			FromEncoder::Empty { track } => {
				state.pending.remove(&track);
			}
			FromEncoder::Failed { track, error } => {
				tracing::warn!(track = track.as_str(), %error, "audio chunk encoding failed");
				state.pending.remove(&track);
			}
			FromEncoder::Stopped => {}
		}
	}
}

/// Close every chunk now and wait for the encoder to hand them back, so a
/// save can rely on "just now" being stored.
fn close_chunks(state: &mut State<'_>, from_encoder: &mpsc::Receiver<FromEncoder>) {
	let now = Timestamp::now();
	let tracks: Vec<Track> = state.chunking.keys().copied().collect();
	let mut waiting: Vec<Track> = tracks
		.into_iter()
		.filter(|track| state.rotate(*track, now))
		.collect();
	let deadline = Instant::now() + CLOSE_WAIT;
	while !waiting.is_empty() {
		let left = deadline.saturating_duration_since(Instant::now());
		if left.is_zero() {
			break;
		}
		match from_encoder.recv_timeout(left) {
			Ok(FromEncoder::Chunk { track, file }) => {
				state.store(track, &file);
				waiting.retain(|waiting| *waiting != track);
			}
			Ok(FromEncoder::Empty { track } | FromEncoder::Failed { track, .. }) => {
				state.pending.remove(&track);
				waiting.retain(|waiting| *waiting != track);
			}
			Ok(FromEncoder::Stopped) | Err(_) => break,
		}
	}
}

/// Everything the main loop tracks.
struct State<'a> {
	cx: &'a Context,
	config: &'a RewindConfig,
	to_encoder: mpsc::Sender<ToEncoder>,
	chunking: HashMap<Track, Chunking>,
	vad: HashMap<Track, Vad>,
	/// Stats of chunks the encoder is still closing.
	pending: HashMap<Track, Finished>,
	/// Device name by track, for records.
	devices: HashMap<Track, String>,
}

impl State<'_> {
	fn new<'a>(
		cx: &'a Context,
		config: &'a RewindConfig,
		to_encoder: mpsc::Sender<ToEncoder>,
		inputs: &[Input],
	) -> State<'a> {
		let now = Timestamp::now();
		let settings = VadSettings::from_config(&AudioConfig::default());
		let mut chunking = HashMap::new();
		let mut vad = HashMap::new();
		let mut devices = HashMap::new();
		for input in inputs {
			chunking.insert(
				input.track,
				Chunking::new(now, config.chunk_secs, config.sample_rate),
			);
			vad.insert(input.track, Vad::new(settings.clone()));
			devices.insert(input.track, crate::sys::input::device_name(input.device));
		}
		State {
			cx,
			config,
			to_encoder,
			chunking,
			vad,
			pending: HashMap::new(),
			devices,
		}
	}

	/// Measure a run of samples and hand the encoder its float copy.
	fn feed(&mut self, track: Track, samples: &[i16]) {
		if samples.is_empty() {
			return;
		}
		let rate = self.config.sample_rate;
		let mut speech_ms = 0;
		if let Some(vad) = self.vad.get_mut(&track) {
			for segment in vad.push(samples) {
				speech_ms += duration_ms(segment.len(), rate);
			}
		}
		let peak = peak_dbfs(samples);
		if let Some(chunking) = self.chunking.get_mut(&track) {
			chunking.note(samples.len(), speech_ms, peak);
		}
		let pcm: Vec<f32> = samples
			.iter()
			.map(|&sample| f32::from(sample) / f32::from(i16::MAX))
			.collect();
		let _ = self.to_encoder.send(ToEncoder::Write {
			track,
			samples: pcm,
		});
	}

	/// Close `track`'s chunk, opening the next at `now`. Returns whether the
	/// encoder has a chunk to finish.
	fn rotate(&mut self, track: Track, now: Timestamp) -> bool {
		let Some(chunking) = self.chunking.get_mut(&track) else {
			return false;
		};
		let finished = chunking.rotate(now);
		if finished.ended <= finished.started {
			return false;
		}
		self.pending.insert(track, finished);
		let _ = self.to_encoder.send(ToEncoder::Close { track });
		true
	}

	/// Store one finished chunk as an `audio.buffer` record.
	fn store(&mut self, track: Track, file: &AacFile) {
		let Some(finished) = self.pending.remove(&track) else {
			return;
		};
		let device = self
			.devices
			.get(&track)
			.cloned()
			.unwrap_or_else(|| "unknown".to_owned());
		#[allow(clippy::cast_possible_truncation)]
		let peak = (finished.peak_dbfs * 10.0).round() / 10.0;
		let mut record = Record::new(stream("audio.buffer"), self.cx.device)
			.starting(finished.started)
			.ending(finished.ended)
			.with("source", track.as_str())
			.with("device", device)
			.with("speech_ms", finished.speech_ms)
			.with("duration_ms", file.duration_ms())
			.with("bytes", file.bytes.len())
			.with("peak_dbfs", peak);
		match self
			.cx
			.sink
			.media(&stream("audio.buffer"), &file.bytes, "audio/mp4")
		{
			Ok(media) => {
				record = record.with_media(media);
				self.cx.emit(record);
			}
			Err(error) => tracing::warn!(%error, "sink refused an audio chunk"),
		}
	}
}

/// The encoder thread: fills chunk writers, encoding each as it closes.
fn encoder_loop(
	(sample_rate, bitrate): (u32, u32),
	inbox: &mpsc::Receiver<ToEncoder>,
	outbox: &mpsc::Sender<FromEncoder>,
) {
	let mut writers: HashMap<Track, AacWriter> = HashMap::new();
	while let Ok(message) = inbox.recv() {
		match message {
			ToEncoder::Write { track, samples } => {
				let writer = match writers.entry(track) {
					std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
					std::collections::hash_map::Entry::Vacant(entry) => {
						match AacWriter::new(sample_rate, bitrate) {
							Ok(writer) => entry.insert(writer),
							Err(error) => {
								let _ = outbox.send(FromEncoder::Failed { track, error });
								continue;
							}
						}
					}
				};
				if let Err(error) = writer.write(&samples) {
					let _ = outbox.send(FromEncoder::Failed { track, error });
					writers.remove(&track);
				}
			}
			ToEncoder::Close { track } => {
				let message = match writers.remove(&track).map(AacWriter::finish) {
					Some(Ok(file)) => FromEncoder::Chunk { track, file },
					Some(Err(error)) => FromEncoder::Failed { track, error },
					None => FromEncoder::Empty { track },
				};
				let _ = outbox.send(message);
			}
			ToEncoder::Stop => {
				for (track, writer) in writers.drain() {
					if let Ok(file) = writer.finish() {
						let _ = outbox.send(FromEncoder::Chunk { track, file });
					}
				}
				break;
			}
		}
	}
	let _ = outbox.send(FromEncoder::Stopped);
}
