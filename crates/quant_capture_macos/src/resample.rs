//! Converting device audio to 16 kHz mono 16-bit, the format speech
//! recognisers expect.

/// The rate every speech segment is stored and transcribed at.
pub const TARGET_RATE: u32 = 16_000;

/// Average interleaved frames of `channels` samples down to mono, appending
/// into `out` to avoid repeated allocations on hot audio callbacks.
pub fn downmix_into(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
	if channels <= 1 {
		out.extend_from_slice(interleaved);
		return;
	}
	if channels == 2 {
		let (pairs, _) = interleaved.as_chunks::<2>();
		#[allow(clippy::manual_midpoint)]
		out.extend(pairs.iter().map(|&[a, b]| (a + b) * 0.5));
		return;
	}
	#[allow(clippy::cast_precision_loss)]
	let scale = 1.0 / channels as f32;
	let frames = interleaved.chunks_exact(channels);
	out.extend(frames.map(|frame| frame.iter().sum::<f32>() * scale));
}

/// Average interleaved frames of `channels` samples down to mono.
pub fn downmix(interleaved: &[f32], channels: usize) -> Vec<f32> {
	if channels <= 1 {
		return interleaved.to_vec();
	}
	let mut out = Vec::with_capacity(interleaved.len() / channels);
	downmix_into(interleaved, channels, &mut out);
	out
}

/// The rate-changing core, shared by the 16-bit speech path and the float
/// join path.
#[derive(Debug)]
struct Machine {
	/// Input samples per output sample.
	step: f64,
	/// Exact integer decimation factor when `input_rate > output_rate` and
	/// `input_rate % output_rate == 0` (e.g. 48 kHz → 16 kHz = 3).
	int_factor: Option<u32>,
	/// Downsampling: how far into the current output period we are.
	phase: f64,
	sum: f64,
	count: u32,
	/// Upsampling: the previous input sample and the fractional read position.
	previous: Option<f32>,
	position: f64,
}

impl Machine {
	fn new(input_rate: u32, output_rate: u32) -> Self {
		let in_r = input_rate.max(1);
		let out_r = output_rate.max(1);
		let int_factor = (in_r > out_r && in_r.is_multiple_of(out_r)).then_some(in_r / out_r);
		Self {
			step: f64::from(in_r) / f64::from(out_r),
			int_factor,
			phase: 0.0,
			sum: 0.0,
			count: 0,
			previous: None,
			position: 0.0,
		}
	}

	/// Consume any partial integer-decimation period carried from an earlier
	/// callback, returning the remaining aligned slice.
	#[allow(clippy::cast_possible_truncation)]
	#[inline]
	fn finish_partial<'a, F: FnMut(f32)>(
		&mut self,
		input: &'a [f32],
		factor: u32,
		emit: &mut F,
	) -> &'a [f32] {
		if self.count == 0 {
			return input;
		}
		let need = (factor - self.count) as usize;
		let take = need.min(input.len());
		for &sample in &input[..take] {
			self.sum += f64::from(sample);
		}
		self.count += take as u32;
		let rest = &input[take..];
		if self.count == factor {
			emit((self.sum / f64::from(factor)) as f32);
			self.sum = 0.0;
			self.count = 0;
		}
		rest
	}

	/// Convert the next run of mono samples, handing each output sample to
	/// `emit`. Monomorphized per caller so `emit` inlines directly into the
	/// inner loop.
	#[allow(clippy::cast_possible_truncation)]
	#[inline]
	fn feed<F: FnMut(f32)>(&mut self, input: &[f32], mut emit: F) {
		if let Some(factor) = self.int_factor {
			let factor_usize = factor as usize;
			let rest = self.finish_partial(input, factor, &mut emit);
			if self.count > 0 {
				return;
			}
			// Fast path for exact integer decimation (48 kHz -> 16 kHz = 3:1,
			// 32 kHz -> 16 kHz = 2:1, etc.).
			if factor_usize == 3 {
				const INV3: f32 = 1.0 / 3.0;
				let (chunks, rem) = rest.as_chunks::<3>();
				for &[a, b, c] in chunks {
					emit((a + b + c) * INV3);
				}
				for &sample in rem {
					self.sum += f64::from(sample);
					self.count += 1;
				}
			} else if factor_usize == 2 {
				let (chunks, rem) = rest.as_chunks::<2>();
				for &[a, b] in chunks {
					#[allow(clippy::manual_midpoint)]
					emit((a + b) * 0.5);
				}
				for &sample in rem {
					self.sum += f64::from(sample);
					self.count += 1;
				}
			} else {
				let inv = 1.0 / f64::from(factor);
				let chunks = rest.chunks_exact(factor_usize);
				let rem = chunks.remainder();
				for c in chunks {
					let mut acc = 0.0_f64;
					for &sample in c {
						acc += f64::from(sample);
					}
					emit((acc * inv) as f32);
				}
				for &sample in rem {
					self.sum += f64::from(sample);
					self.count += 1;
				}
			}
			return;
		}
		if (self.step - 1.0).abs() < f64::EPSILON {
			for &sample in input {
				emit(sample);
			}
		} else if self.step > 1.0 {
			for &sample in input {
				self.sum += f64::from(sample);
				self.count += 1;
				self.phase += 1.0;
				if self.phase >= self.step {
					self.phase -= self.step;
					#[allow(clippy::cast_precision_loss)]
					emit((self.sum / f64::from(self.count)) as f32);
					self.sum = 0.0;
					self.count = 0;
				}
			}
		} else {
			for &sample in input {
				let previous = self.previous.unwrap_or(sample);
				// Emit every output position that falls between the previous
				// input sample (at 0) and this one (at 1).
				while self.position < 1.0 {
					#[allow(clippy::cast_precision_loss)]
					let t = self.position as f32;
					emit(previous + (sample - previous) * t);
					self.position += self.step;
				}
				self.position -= 1.0;
				self.previous = Some(sample);
			}
		}
	}
}

/// Streaming sample-rate converter.
///
/// Downsampling averages every input sample that falls inside an output
/// sample's period, which doubles as a crude anti-aliasing filter and is
/// plenty for speech. Upsampling interpolates linearly.
#[derive(Debug)]
pub struct Resampler {
	machine: Machine,
	input_rate: u32,
	output_rate: u32,
}

impl Resampler {
	/// A converter from `input_rate` Hz to [`TARGET_RATE`].
	pub fn new(input_rate: u32) -> Self {
		Self::with_rates(input_rate, TARGET_RATE)
	}

	/// A converter between any two rates, for re-encoding saved clips.
	pub fn with_rates(input_rate: u32, output_rate: u32) -> Self {
		Self {
			machine: Machine::new(input_rate, output_rate),
			input_rate,
			output_rate,
		}
	}

	/// The rate this converter accepts.
	pub fn input_rate(&self) -> u32 {
		self.input_rate
	}

	/// The rate this converter emits.
	pub fn output_rate(&self) -> u32 {
		self.output_rate
	}

	fn expected_output(&self, input_len: usize) -> usize {
		let in_r = u64::from(self.input_rate.max(1));
		let out_r = u64::from(self.output_rate.max(1));
		usize::try_from((input_len as u64).saturating_mul(out_r).div_ceil(in_r)).unwrap_or(0)
	}

	/// Convert the next run of mono samples, appending 16-bit output.
	pub fn process(&mut self, input: &[f32], out: &mut Vec<i16>) {
		if self.machine.int_factor == Some(3) {
			const INV3: f32 = 1.0 / 3.0;
			let mut emit = |sample: f32| out.push(to_i16(sample));
			let rest = self.machine.finish_partial(input, 3, &mut emit);
			if self.machine.count > 0 {
				return;
			}
			let (chunks, rem) = rest.as_chunks::<3>();
			out.extend(chunks.iter().map(|&[a, b, c]| to_i16((a + b + c) * INV3)));
			for &sample in rem {
				self.machine.sum += f64::from(sample);
				self.machine.count += 1;
			}
			return;
		}
		if self.machine.int_factor == Some(2) {
			let mut emit = |sample: f32| out.push(to_i16(sample));
			let rest = self.machine.finish_partial(input, 2, &mut emit);
			if self.machine.count > 0 {
				return;
			}
			let (chunks, rem) = rest.as_chunks::<2>();
			#[allow(clippy::manual_midpoint)]
			out.extend(chunks.iter().map(|&[a, b]| to_i16((a + b) * 0.5)));
			for &sample in rem {
				self.machine.sum += f64::from(sample);
				self.machine.count += 1;
			}
			return;
		}
		out.reserve(self.expected_output(input.len()));
		self.machine.feed(input, |sample| out.push(to_i16(sample)));
	}

	/// Convert the next run of mono samples, appending float output.
	pub fn process_f32(&mut self, input: &[f32], out: &mut Vec<f32>) {
		out.reserve(self.expected_output(input.len()));
		self.machine.feed(input, |sample| out.push(sample));
	}
}

/// Clamp a float sample to 16 bits, rounding half away from zero inline without
/// calling libm `roundf`.
#[inline]
pub fn to_i16(sample: f32) -> i16 {
	let scaled = sample.clamp(-1.0, 1.0) * f32::from(i16::MAX);
	let shifted = if scaled >= 0.0 {
		scaled + 0.5
	} else {
		scaled - 0.5
	};
	#[allow(clippy::cast_possible_truncation)]
	let value = shifted as i16;
	value
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn downmix_averages_channels() {
		assert_eq!(downmix(&[1.0, 0.0, 0.5, 0.5], 2), vec![0.5, 0.5]);
		assert_eq!(downmix(&[0.25, -0.25], 1), vec![0.25, -0.25]);
	}

	#[test]
	fn converts_to_clamped_16_bit() {
		assert_eq!(to_i16(0.0), 0);
		assert_eq!(to_i16(1.0), i16::MAX);
		assert_eq!(to_i16(2.0), i16::MAX);
		assert_eq!(to_i16(-1.0), -i16::MAX);
	}

	fn convert(rate: u32, seconds: usize) -> Vec<i16> {
		let mut resampler = Resampler::new(rate);
		let mut out = Vec::new();
		let input = vec![0.5f32; rate as usize * seconds];
		// Feed in uneven chunks, as a device would.
		for chunk in input.chunks(437) {
			resampler.process(chunk, &mut out);
		}
		out
	}

	#[test]
	fn common_rates_land_on_16k() {
		for rate in [8_000, 16_000, 44_100, 48_000, 96_000] {
			let out = convert(rate, 2);
			let expected = 2 * TARGET_RATE as usize;
			assert!(
				out.len().abs_diff(expected) <= 2,
				"{rate} Hz gave {} samples",
				out.len()
			);
			assert!(
				out.iter().all(|&s| s == to_i16(0.5)),
				"{rate} Hz changed the level"
			);
		}
	}

	#[test]
	fn any_pair_of_rates_round_trips_in_length() {
		for (from, to) in [(16_000, 22_050), (44_100, 16_000), (48_000, 48_000)] {
			let mut resampler = Resampler::with_rates(from, to);
			assert_eq!(resampler.output_rate(), to);
			let mut out = Vec::new();
			resampler.process_f32(&vec![0.25f32; from as usize], &mut out);
			assert!(
				out.len().abs_diff(to as usize) <= 2,
				"{from} → {to} gave {} samples",
				out.len()
			);
		}
	}

	#[test]
	fn downsampling_averages_away_alternating_noise() {
		let mut resampler = Resampler::new(48_000);
		let input: Vec<f32> = (0..4800)
			.map(|i| if i % 2 == 0 { 0.9 } else { -0.9 })
			.collect();
		let mut out = Vec::new();
		resampler.process(&input, &mut out);
		let peak = out.iter().map(|s| s.unsigned_abs()).max().unwrap();
		assert!(peak < 12_000, "aliasing peak {peak}");
	}
}
