/// Digital Signal Processing building blocks
///
/// Provides fundamental DSP components for audio processing:
/// - Biquad filters (HPF, LPF, peaking EQ)
/// - Soft saturation (tape-style harmonic generation)
/// - Simple RMS compressor
/// - Utility functions
use std::f32::consts::PI;

/// Biquad filter coefficients
#[derive(Debug, Clone, Copy)]
pub struct BiquadCoeffs {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

/// Biquad filter state (per channel)
#[derive(Debug, Clone, Copy, Default)]
pub struct BiquadState {
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl BiquadCoeffs {
    /// Create high-pass filter coefficients
    ///
    /// # Arguments
    /// * `sample_rate` - Sample rate in Hz
    /// * `cutoff_hz` - Cutoff frequency in Hz
    /// * `q` - Quality factor (typically 0.707 for Butterworth response)
    pub fn highpass(sample_rate: u32, cutoff_hz: f32, q: f32) -> Self {
        let sr = sample_rate as f32;
        let w0 = 2.0 * PI * cutoff_hz / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q);

        let b0 = (1.0 + cos_w0) / 2.0;
        let b1 = -(1.0 + cos_w0);
        let b2 = (1.0 + cos_w0) / 2.0;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha;

        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    /// Create low-pass filter coefficients
    ///
    /// # Arguments
    /// * `sample_rate` - Sample rate in Hz
    /// * `cutoff_hz` - Cutoff frequency in Hz
    /// * `q` - Quality factor (typically 0.707 for Butterworth response)
    pub fn lowpass(sample_rate: u32, cutoff_hz: f32, q: f32) -> Self {
        let sr = sample_rate as f32;
        let w0 = 2.0 * PI * cutoff_hz / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q);

        let b0 = (1.0 - cos_w0) / 2.0;
        let b1 = 1.0 - cos_w0;
        let b2 = (1.0 - cos_w0) / 2.0;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha;

        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    /// Create peaking EQ filter coefficients
    ///
    /// # Arguments
    /// * `sample_rate` - Sample rate in Hz
    /// * `center_hz` - Center frequency in Hz
    /// * `gain_db` - Gain in dB (positive = boost, negative = cut)
    /// * `q` - Quality factor (bandwidth)
    pub fn peaking(sample_rate: u32, center_hz: f32, gain_db: f32, q: f32) -> Self {
        let sr = sample_rate as f32;
        let w0 = 2.0 * PI * center_hz / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let a_gain = 10_f32.powf(gain_db / 40.0);
        let alpha = sin_w0 / (2.0 * q);

        let b0 = 1.0 + alpha * a_gain;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a_gain;
        let a0 = 1.0 + alpha / a_gain;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a_gain;

        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    /// Process a single sample through the biquad filter
    pub fn process(&self, state: &mut BiquadState, input: f32) -> f32 {
        let output = self.b0 * input + self.b1 * state.x1 + self.b2 * state.x2
            - self.a1 * state.y1
            - self.a2 * state.y2;

        // Update state
        state.x2 = state.x1;
        state.x1 = input;
        state.y2 = state.y1;
        state.y1 = output;

        output
    }
}

/// Apply biquad filter to a buffer of samples
pub fn apply_biquad_filter(samples: &mut [f32], coeffs: &BiquadCoeffs) {
    let mut state = BiquadState::default();
    for sample in samples.iter_mut() {
        *sample = coeffs.process(&mut state, *sample);
    }
}

/// Soft saturation using hyperbolic tangent
///
/// Provides tape-style harmonic generation with smooth clipping.
///
/// # Arguments
/// * `samples` - Audio buffer to process
/// * `drive` - Drive amount (1.0 = unity, higher = more saturation)
pub fn apply_soft_saturation(samples: &mut [f32], drive: f32) {
    let drive = drive.max(1.0);
    let makeup_gain = 1.0 / drive.tanh();

    for sample in samples.iter_mut() {
        let driven = *sample * drive;
        *sample = driven.tanh() * makeup_gain;
    }
}

/// Simple RMS-based compressor
///
/// # Arguments
/// * `samples` - Audio buffer to process
/// * `sample_rate` - Sample rate in Hz
/// * `threshold_db` - Threshold in dB below which no compression occurs
/// * `ratio` - Compression ratio (e.g., 3.0 = 3:1)
/// * `attack_ms` - Attack time in milliseconds
/// * `release_ms` - Release time in milliseconds
pub fn apply_simple_compressor(
    samples: &mut [f32],
    sample_rate: u32,
    threshold_db: f32,
    ratio: f32,
    attack_ms: f32,
    release_ms: f32,
) {
    if samples.is_empty() {
        return;
    }

    let threshold_linear = db_to_linear(threshold_db);
    let sr = sample_rate as f32;

    // Calculate time constants
    let attack_coeff = (-1000.0 / (attack_ms * sr)).exp();
    let release_coeff = (-1000.0 / (release_ms * sr)).exp();

    let mut envelope = 0.0_f32;

    for sample in samples.iter_mut() {
        let input_abs = sample.abs();

        // Envelope follower
        if input_abs > envelope {
            envelope = attack_coeff * envelope + (1.0 - attack_coeff) * input_abs;
        } else {
            envelope = release_coeff * envelope + (1.0 - release_coeff) * input_abs;
        }

        // Calculate gain reduction
        let gain_reduction = if envelope > threshold_linear {
            let over_db = linear_to_db(envelope / threshold_linear);
            let compressed_db = over_db / ratio;
            let reduction_db = over_db - compressed_db;
            db_to_linear(-reduction_db)
        } else {
            1.0
        };

        *sample *= gain_reduction;
    }
}

/// Calculate RMS (Root Mean Square) of a buffer
///
/// Returns the RMS value in linear scale (0.0 to 1.0+)
pub fn calculate_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }

    let sum_squares: f32 = samples.iter().map(|&s| s * s).sum();
    (sum_squares / samples.len() as f32).sqrt()
}

/// Convert decibels to linear gain
#[inline]
pub fn db_to_linear(db: f32) -> f32 {
    10_f32.powf(db / 20.0)
}

/// Convert linear gain to decibels
#[inline]
pub fn linear_to_db(linear: f32) -> f32 {
    20.0 * linear.max(1e-10).log10()
}

/// Apply gain to samples
#[inline]
pub fn apply_gain(samples: &mut [f32], gain_db: f32) {
    let gain_linear = db_to_linear(gain_db);
    for sample in samples.iter_mut() {
        *sample *= gain_linear;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_db_conversion() {
        assert!((db_to_linear(0.0) - 1.0).abs() < 1e-6);
        assert!((db_to_linear(6.0) - 2.0).abs() < 0.01);
        assert!((linear_to_db(1.0) - 0.0).abs() < 1e-6);
        assert!((linear_to_db(2.0) - 6.0).abs() < 0.1);
    }

    #[test]
    fn test_rms_calculation() {
        let samples = vec![0.5, -0.5, 0.5, -0.5];
        let rms = calculate_rms(&samples);
        assert!((rms - 0.5).abs() < 1e-6);
    }

    #[test]
    fn test_soft_saturation() {
        let mut samples = vec![0.0, 0.5, 1.0, 1.5];
        apply_soft_saturation(&mut samples, 1.0);
        // Should not clip hard
        assert!(samples.iter().all(|&s| s.abs() <= 1.0));
    }

    #[test]
    fn test_biquad_highpass() {
        let coeffs = BiquadCoeffs::highpass(44100, 100.0, 0.707);
        let mut samples = vec![1.0; 100];
        apply_biquad_filter(&mut samples, &coeffs);
        // DC should be attenuated
        let final_val = samples.last().unwrap();
        assert!(final_val.abs() < 0.5);
    }
}
