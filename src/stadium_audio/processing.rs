/// Core audio processing implementation
///
/// Applies the complete DSP chain: normalization, EQ, reverb, delay,
/// saturation, and compression according to preset parameters.
use super::dsp::*;
use super::normalization::normalize_loudness;
use super::presets::{PresetParams, StadiumPreset};

/// Apply complete stadium processing chain to audio channels
///
/// This is the main processing function that applies all effects in order:
/// 1. Loudness normalization
/// 2. Stadium EQ (HPF, LPF, mid boost/cut)
/// 3. Reverb
/// 4. Slapback delay
/// 5. Soft saturation
/// 6. Optional compression (TV Broadcast preset)
///
/// # Arguments
/// * `preset` - Which preset to use
/// * `sample_rate` - Sample rate in Hz
/// * `channels` - Audio channels to process (modified in-place)
/// * `file_path` - Source file path (for deterministic variant seeding)
/// * `variant_id` - Which variant to apply
pub fn apply_complete_processing(
    preset: StadiumPreset,
    sample_rate: u32,
    channels: &mut [Vec<f32>],
    _file_path: Option<&str>,
    variant_params: Option<super::variants::VariantParams>,
) {
    if channels.is_empty() || channels[0].is_empty() {
        return;
    }

    // Get preset parameters
    let mut params = preset.params();

    // Apply variant adjustments if provided
    if let Some(vp) = variant_params {
        params = super::variants::apply_variant_to_preset(params, vp);
    }

    // 1. Loudness normalization (applies to all channels)
    let _analysis = normalize_loudness(channels);

    // 2-6. Apply DSP chain to each channel
    for channel in channels.iter_mut() {
        apply_stadium_eq(sample_rate, channel, &params.eq);
        apply_stadium_reverb(sample_rate, channel, &params.reverb);
        apply_stadium_slapback(sample_rate, channel, &params.slapback);
        apply_soft_saturation(channel, params.saturation.drive);

        if let Some(comp) = params.compression {
            apply_simple_compressor(
                channel,
                sample_rate,
                comp.threshold_db,
                comp.ratio,
                comp.attack_ms,
                comp.release_ms,
            );
        }
    }

    // Apply preset-specific mix adjustments
    if params.music_trim_db != 0.0 {
        for channel in channels.iter_mut() {
            apply_gain(channel, params.music_trim_db);
        }
    }
}

/// Apply stadium EQ curve
///
/// Applies the complete EQ chain: HPF, LPF, mid boost, and low-mid cut.
fn apply_stadium_eq(
    sample_rate: u32,
    samples: &mut [f32],
    eq_params: &super::presets::EqParams,
) {
    if samples.is_empty() {
        return;
    }

    // High-pass filter
    let hpf = BiquadCoeffs::highpass(sample_rate, eq_params.highpass_hz, 0.707);
    apply_biquad_filter(samples, &hpf);

    // Low-pass filter
    let lpf = BiquadCoeffs::lowpass(sample_rate, eq_params.lowpass_hz, 0.707);
    apply_biquad_filter(samples, &lpf);

    // Mid boost (for vocal/melody presence)
    if eq_params.mid_boost_db.abs() > 0.1 {
        let mid_boost = BiquadCoeffs::peaking(
            sample_rate,
            eq_params.mid_boost_hz,
            eq_params.mid_boost_db,
            eq_params.mid_boost_q,
        );
        apply_biquad_filter(samples, &mid_boost);
    }

    // Low-mid cut (to reduce muddiness)
    if eq_params.low_mid_cut_db.abs() > 0.1 {
        let low_mid_cut = BiquadCoeffs::peaking(
            sample_rate,
            eq_params.low_mid_cut_hz,
            eq_params.low_mid_cut_db,
            eq_params.low_mid_cut_q,
        );
        apply_biquad_filter(samples, &low_mid_cut);
    }
}

/// Apply stadium reverb
///
/// Multi-tap delay reverb with pre-delay and decay control.
fn apply_stadium_reverb(
    sample_rate: u32,
    samples: &mut [f32],
    reverb_params: &super::presets::ReverbParams,
) {
    if samples.is_empty() || reverb_params.wet_mix <= 0.0 {
        return;
    }

    let sr = sample_rate as f32;

    // Pre-delay
    let pre_delay_samples = ((reverb_params.pre_delay_ms / 1000.0) * sr) as usize;

    // Multi-tap delays for reverb simulation
    // Based on decay time, we create multiple delays
    let base_delays_ms = [67.0, 101.0, 137.0, 181.0];
    let decay_factor = (reverb_params.decay_time_ms / 2000.0).min(1.5);

    let delays_ms: Vec<f32> = base_delays_ms.iter().map(|&d| d * decay_factor).collect();

    // Calculate feedback based on decay time
    // Longer decay = more feedback
    let feedback = (0.5 + (decay_factor - 1.0) * 0.2).min(0.85);

    let mut buffers: Vec<Vec<f32>> = delays_ms
        .iter()
        .map(|&ms| {
            let n = ((ms / 1000.0) * sr).max(1.0) as usize;
            vec![0.0; n]
        })
        .collect();
    let mut indices: Vec<usize> = vec![0; buffers.len()];

    // Pre-delay buffer
    let mut pre_delay_buf = vec![0.0; pre_delay_samples.max(1)];
    let mut pre_delay_idx = 0;

    let wet_gain = reverb_params.wet_mix;
    let dry_gain = 1.0 - wet_gain * 0.5; // Preserve some dry signal energy

    for sample in samples.iter_mut() {
        let x = *sample;

        // Apply pre-delay
        let delayed_input = if pre_delay_samples > 0 {
            let delayed = pre_delay_buf[pre_delay_idx];
            pre_delay_buf[pre_delay_idx] = x;
            pre_delay_idx = (pre_delay_idx + 1) % pre_delay_buf.len();
            delayed
        } else {
            x
        };

        // Multi-tap reverb
        let mut reverb_sum = 0.0_f32;
        for (buf, idx) in buffers.iter_mut().zip(indices.iter_mut()) {
            let y = buf[*idx];
            reverb_sum += y;
            buf[*idx] = delayed_input + y * feedback;
            *idx = (*idx + 1) % buf.len();
        }

        let wet = reverb_sum / buffers.len() as f32;
        let output = dry_gain * x + wet_gain * wet;
        *sample = output.clamp(-1.0, 1.0);
    }
}

/// Apply slapback delay
///
/// Short delay for spatial depth without obvious echo.
fn apply_stadium_slapback(
    sample_rate: u32,
    samples: &mut [f32],
    slapback_params: &super::presets::SlapbackParams,
) {
    if samples.is_empty() || slapback_params.wet_mix <= 0.0 {
        return;
    }

    let sr = sample_rate as f32;
    let delay_samples = ((slapback_params.delay_ms / 1000.0) * sr) as usize;

    if delay_samples == 0 {
        return;
    }

    let mut delay_buffer = vec![0.0; delay_samples];
    let mut write_idx = 0;

    let feedback = slapback_params.feedback;
    let wet_gain = slapback_params.wet_mix;
    let dry_gain = 1.0;

    for sample in samples.iter_mut() {
        let x = *sample;
        let delayed = delay_buffer[write_idx];

        // Write to delay buffer with feedback
        delay_buffer[write_idx] = x + delayed * feedback;
        write_idx = (write_idx + 1) % delay_buffer.len();

        // Mix dry and wet
        *sample = dry_gain * x + wet_gain * delayed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_apply_complete_processing() {
        let preset = StadiumPreset::StadiumLight;
        let sample_rate = 44100;
        let mut channels = vec![vec![0.1; 44100], vec![0.1; 44100]];

        apply_complete_processing(preset, sample_rate, &mut channels, None, None);

        // Samples should be processed (different from input)
        // Due to normalization and effects
        let has_changes = channels[0].iter().any(|&s| (s - 0.1).abs() > 0.01);
        assert!(has_changes);
    }

    #[test]
    fn test_stadium_eq() {
        let sample_rate = 44100;
        let mut samples = vec![0.5; 1000];

        let eq_params = super::super::presets::EqParams {
            highpass_hz: 100.0,
            lowpass_hz: 10000.0,
            mid_boost_hz: 2000.0,
            mid_boost_db: 2.0,
            mid_boost_q: 1.0,
            low_mid_cut_hz: 350.0,
            low_mid_cut_db: -2.0,
            low_mid_cut_q: 1.0,
        };

        apply_stadium_eq(sample_rate, &mut samples, &eq_params);

        // EQ should modify samples
        let has_changes = samples.iter().any(|&s| (s - 0.5).abs() > 0.01);
        assert!(has_changes);
    }

    #[test]
    fn test_stadium_reverb() {
        let sample_rate = 44100;
        let mut samples = vec![1.0; 100];
        samples.extend(vec![0.0; 44000]); // Impulse + silence

        let reverb_params = super::super::presets::ReverbParams {
            pre_delay_ms: 20.0,
            decay_time_ms: 1500.0,
            wet_mix: 0.2,
        };

        apply_stadium_reverb(sample_rate, &mut samples, &reverb_params);

        // After the impulse, there should be reverb tail
        assert!(samples[5000].abs() > 0.001);
    }

    #[test]
    fn test_slapback_delay() {
        let sample_rate = 44100;
        let mut samples = vec![1.0; 100];
        samples.extend(vec![0.0; 44000]);

        let slapback_params = super::super::presets::SlapbackParams {
            delay_ms: 100.0,
            feedback: 0.1,
            wet_mix: 0.1,
        };

        apply_stadium_slapback(sample_rate, &mut samples, &slapback_params);

        // Should have delayed echo around 4410 samples later (100ms at 44.1kHz)
        assert!(samples[4500].abs() > 0.001);
    }
}
