//! Recording through WASAPI, for the rolling buffer.
//!
//! The microphone is the default input device. What the computer plays is
//! the default output device opened for input, which WASAPI serves as a
//! loopback recording. Loopback hands over nothing while the output is
//! silent, so a silent stream plays on the same device for as long as it
//! records: the buffer keeps real time, and a minute of quiet is a minute
//! long. Each recorder downmixes and resamples on the audio thread and
//! hands over 16-bit mono at the rate the buffer encodes at.

use std::sync::mpsc;

use cpal::FromSample;
use cpal::Sample;
use cpal::SampleFormat;
use cpal::SizedSample;
use cpal::Stream;
use cpal::StreamConfig;
use cpal::traits::DeviceTrait;
use cpal::traits::HostTrait;
use cpal::traits::StreamTrait;

use crate::resample::Resampler;
use crate::resample::downmix_into;

/// Where a recording comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Device {
	/// The default microphone.
	Microphone,
	/// What the default output plays, in loopback.
	Monitor,
}

/// What a recorder sends.
pub(crate) enum Message {
	/// 16-bit mono samples.
	Samples(Vec<i16>),
	/// The recorder ended, with why.
	Ended(String),
}

/// A running WASAPI capture. Dropping it stops recording.
pub(crate) struct Recorder {
	_stream: Stream,
	/// The silence that keeps loopback flowing.
	_silence: Option<Stream>,
	pub(crate) receiver: mpsc::Receiver<Message>,
}

impl Recorder {
	/// Start recording `device` as 16-bit mono at `rate`.
	pub(crate) fn start(device: Device, rate: u32) -> Result<Self, String> {
		let host = cpal::default_host();
		let (endpoint, supported) = match device {
			Device::Microphone => {
				let endpoint = host
					.default_input_device()
					.ok_or("no microphone found; check Settings, Sound")?;
				let supported = endpoint.default_input_config().map_err(|error| {
					format!(
						"the microphone is unavailable: {error}; check Settings, Privacy & \
						 security, Microphone"
					)
				})?;
				(endpoint, supported)
			}
			Device::Monitor => {
				let endpoint = host
					.default_output_device()
					.ok_or("no speakers or headphones found")?;
				let supported = endpoint
					.default_output_config()
					.map_err(|error| format!("the speakers are unavailable: {error}"))?;
				(endpoint, supported)
			}
		};
		let (sender, receiver) = mpsc::channel();
		let config = supported.config();
		let stream = open(
			&endpoint,
			supported.sample_format(),
			config.clone(),
			rate,
			sender,
		)?;
		stream
			.play()
			.map_err(|error| format!("could not start recording: {error}"))?;
		let silence = match device {
			Device::Microphone => None,
			Device::Monitor => Some(silence(&endpoint, config)?),
		};
		Ok(Self {
			_stream: stream,
			_silence: silence,
			receiver,
		})
	}
}

fn open(
	device: &cpal::Device,
	format: SampleFormat,
	config: StreamConfig,
	rate: u32,
	sender: mpsc::Sender<Message>,
) -> Result<Stream, String> {
	match format {
		SampleFormat::F32 => typed::<f32>(device, config, rate, sender),
		SampleFormat::I16 => typed::<i16>(device, config, rate, sender),
		SampleFormat::I32 => typed::<i32>(device, config, rate, sender),
		SampleFormat::U8 => typed::<u8>(device, config, rate, sender),
		SampleFormat::U16 => typed::<u16>(device, config, rate, sender),
		other => Err(format!("unsupported sample format {other}")),
	}
}

fn typed<T>(
	device: &cpal::Device,
	config: StreamConfig,
	rate: u32,
	sender: mpsc::Sender<Message>,
) -> Result<Stream, String>
where
	T: SizedSample + Send + 'static,
	f32: FromSample<T>,
{
	let channels = usize::from(config.channels).max(1);
	let mut resampler = Resampler::with_rates(config.sample_rate, rate);
	let mut interleaved = Vec::new();
	let mut mono = Vec::new();
	let errors = sender.clone();
	device
		.build_input_stream::<T, _, _>(
			config,
			move |data: &[T], _| {
				interleaved.clear();
				interleaved.extend(data.iter().map(|&sample| f32::from_sample(sample)));
				mono.clear();
				downmix_into(&interleaved, channels, &mut mono);
				let mut samples = Vec::with_capacity(mono.len());
				resampler.process(&mono, &mut samples);
				if !samples.is_empty() {
					let _ = sender.send(Message::Samples(samples));
				}
			},
			move |error| {
				let _ = errors.send(Message::Ended(error.to_string()));
			},
			None,
		)
		.map_err(|error| format!("could not open the recording: {error}"))
}

/// Play silence on `device`, so its loopback recording runs on while
/// nothing else plays.
fn silence(device: &cpal::Device, config: StreamConfig) -> Result<Stream, String> {
	let stream = device
		.build_output_stream::<f32, _, _>(
			config,
			|data: &mut [f32], _| data.fill(0.0),
			|error| tracing::debug!(%error, "silence stream"),
			None,
		)
		.map_err(|error| format!("could not keep the speakers' recording running: {error}"))?;
	stream
		.play()
		.map_err(|error| format!("could not keep the speakers' recording running: {error}"))?;
	Ok(stream)
}

/// The name of a device, for records.
pub(crate) fn device_name(device: Device) -> String {
	let host = cpal::default_host();
	let found = match device {
		Device::Microphone => host.default_input_device(),
		Device::Monitor => host.default_output_device(),
	};
	match (device, found.map(|found| found.to_string())) {
		(Device::Microphone, Some(name)) => name,
		(Device::Monitor, Some(name)) => format!("{name} (what plays)"),
		(Device::Microphone, None) => "default microphone".to_owned(),
		(Device::Monitor, None) => "system audio".to_owned(),
	}
}
