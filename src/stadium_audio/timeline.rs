/// Timeline mixing engine
///
/// Orchestrates the temporal relationship between goal shout, crowd noise,
/// and goal music according to the specified timeline:
/// - 0.0-0.7s: Goal shout + crowd dominant, music silent/very quiet
/// - 0.7-1.0s: Music fades in quickly, crowd slightly reduced
/// - 1.0s+: Music full, crowd as background ambiance

use super::dsp::db_to_linear;

/// Timeline mixing configuration
#[derive(Debug, Clone, Copy)]
pub struct TimelineMixConfig {
    /// When music starts fading in (seconds)
    pub music_fade_start_s: f32,
    /// Music fade-in duration (seconds)
    pub music_fade_duration_s: f32,
    /// Music level before fade-in (dB, typically very low)
    pub music_pre_fade_db: f32,
    /// Crowd reduction during music fade-in (dB)
    pub crowd_reduction_during_fade_db: f32,
    /// Crowd reduction after music is full (dB, for background)
    pub crowd_reduction_after_fade_db: f32,
}

impl Default for TimelineMixConfig {
    fn default() -> Self {
        Self {
            music_fade_start_s: 0.7,
            music_fade_duration_s: 0.3, // 300ms fade from 0.7s to 1.0s
            music_pre_fade_db: -40.0,   // Near silent before fade
            crowd_reduction_during_fade_db: -2.5,
            crowd_reduction_after_fade_db: -2.5,
        }
    }
}

/// Apply timeline envelope to music samples
///
/// Generates the volume envelope for music according to the timeline.
///
/// # Arguments
/// * `samples` - Music samples to process (modified in-place)
/// * `sample_rate` - Sample rate in Hz
/// * `config` - Timeline configuration
/// * `fade_in_duration_ms` - Variant-specific fade-in duration override (optional)
pub fn apply_music_timeline_envelope(
    samples: &mut [f32],
    sample_rate: u32,
    config: &TimelineMixConfig,
    fade_in_duration_ms: Option<f32>,
) {
    if samples.is_empty() {
        return;
    }

    let sr = sample_rate as f32;
    let total_samples = samples.len();

    // Override fade duration if specified by variant
    let fade_duration_s = if let Some(ms) = fade_in_duration_ms {
        ms / 1000.0
    } else {
        config.music_fade_duration_s
    };

    let fade_start_sample = (config.music_fade_start_s * sr) as usize;
    let fade_end_sample = (fade_start_sample as f32 + fade_duration_s * sr) as usize;

    let pre_fade_gain = db_to_linear(config.music_pre_fade_db);

    for (i, sample) in samples.iter_mut().enumerate() {
        let gain = if i < fade_start_sample {
            // Before fade: very quiet
            pre_fade_gain
        } else if i < fade_end_sample {
            // During fade: smooth curve from pre_fade to 1.0
            let fade_progress = (i - fade_start_sample) as f32
                / (fade_end_sample - fade_start_sample).max(1) as f32;
            // Use sine curve for smooth perception
            let curved_progress = ((fade_progress * std::f32::consts::PI / 2.0).sin());
            pre_fade_gain + curved_progress * (1.0 - pre_fade_gain)
        } else {
            // After fade: full volume
            1.0
        };

        *sample *= gain;
    }
}

/// Apply timeline envelope to crowd/ambiance samples
///
/// Crowd stays full until music fade begins, then reduces slightly.
///
/// # Arguments
/// * `samples` - Crowd samples to process (modified in-place)
/// * `sample_rate` - Sample rate in Hz
/// * `config` - Timeline configuration
pub fn apply_crowd_timeline_envelope(
    samples: &mut [f32],
    sample_rate: u32,
    config: &TimelineMixConfig,
) {
    if samples.is_empty() {
        return;
    }

    let sr = sample_rate as f32;
    let total_samples = samples.len();

    let fade_start_sample = (config.music_fade_start_s * sr) as usize;
    let fade_duration_s = config.music_fade_duration_s;
    let fade_end_sample = (fade_start_sample as f32 + fade_duration_s * sr) as usize;

    let during_fade_gain = db_to_linear(config.crowd_reduction_during_fade_db);
    let after_fade_gain = db_to_linear(config.crowd_reduction_after_fade_db);

    for (i, sample) in samples.iter_mut().enumerate() {
        let gain = if i < fade_start_sample {
            // Before music fade: crowd at full volume
            1.0
        } else if i < fade_end_sample {
            // During music fade: crowd starts reducing
            let fade_progress = (i - fade_start_sample) as f32
                / (fade_end_sample - fade_start_sample).max(1) as f32;
            1.0 + fade_progress * (during_fade_gain - 1.0)
        } else {
            // After music fade: crowd at reduced background level
            after_fade_gain
        };

        *sample *= gain;
    }
}

/// Mix multiple audio sources into a single output
///
/// Combines music, crowd, and goal shout into final mix with proper gain staging.
///
/// # Arguments
/// * `music` - Processed music samples (already has timeline envelope)
/// * `crowd` - Crowd/ambiance samples (optional)
/// * `goal_shout` - Goal shout samples (optional)
/// * `crowd_volume` - User's crowd volume setting (0.0-1.0)
/// * `music_volume` - User's music volume setting (0.0-1.0)
///
/// # Returns
/// Mixed audio samples
pub fn mix_sources(
    music: &[f32],
    crowd: Option<&[f32]>,
    goal_shout: Option<&[f32]>,
    crowd_volume: f32,
    music_volume: f32,
) -> Vec<f32> {
    let max_len = music
        .len()
        .max(crowd.map(|c| c.len()).unwrap_or(0))
        .max(goal_shout.map(|g| g.len()).unwrap_or(0));

    let mut output = vec![0.0; max_len];

    // Mix music
    for (i, sample) in music.iter().enumerate() {
        output[i] += sample * music_volume;
    }

    // Mix crowd (if present)
    if let Some(crowd_samples) = crowd {
        for (i, sample) in crowd_samples.iter().enumerate() {
            if i < output.len() {
                output[i] += sample * crowd_volume;
            }
        }
    }

    // Mix goal shout (if present)
    // Goal shout is typically part of crowd/ambiance but can be separate
    if let Some(shout_samples) = goal_shout {
        for (i, sample) in shout_samples.iter().enumerate() {
            if i < output.len() {
                // Goal shout uses crowd volume setting
                output[i] += sample * crowd_volume;
            }
        }
    }

    // Apply soft limiting to prevent clipping
    for sample in output.iter_mut() {
        *sample = sample.clamp(-1.0, 1.0);
    }

    output
}

/// Calculate fade envelope
///
/// Generates a fade curve (useful for debugging/visualization).
///
/// # Arguments
/// * `num_samples` - Length of the envelope
/// * `fade_type` - "in" or "out"
/// * `curve` - "linear", "sine", or "exponential"
///
/// # Returns
/// Vec of gain values (0.0 to 1.0)
pub fn generate_fade_envelope(num_samples: usize, fade_type: &str, curve: &str) -> Vec<f32> {
    let mut envelope = vec![0.0; num_samples];

    for (i, gain) in envelope.iter_mut().enumerate() {
        let progress = i as f32 / num_samples.max(1) as f32;

        let curved_progress = match curve {
            "sine" => (progress * std::f32::consts::PI / 2.0).sin(),
            "exponential" => progress * progress,
            _ => progress, // linear
        };

        *gain = match fade_type {
            "out" => 1.0 - curved_progress,
            _ => curved_progress, // "in"
        };
    }

    envelope
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_music_timeline_envelope() {
        let sample_rate = 44100;
        let duration_s = 2.0;
        let mut samples = vec![1.0; (sample_rate as f32 * duration_s) as usize];

        let config = TimelineMixConfig::default();
        apply_music_timeline_envelope(&mut samples, sample_rate, &config, None);

        // First 0.7s should be very quiet
        let sample_at_0_5s = samples[(sample_rate as f32 * 0.5) as usize];
        assert!(sample_at_0_5s < 0.01);

        // After 1.0s should be full volume
        let sample_at_1_5s = samples[(sample_rate as f32 * 1.5) as usize];
        assert!((sample_at_1_5s - 1.0).abs() < 0.01);
    }

    #[test]
    fn test_crowd_timeline_envelope() {
        let sample_rate = 44100;
        let duration_s = 2.0;
        let mut samples = vec![1.0; (sample_rate as f32 * duration_s) as usize];

        let config = TimelineMixConfig::default();
        apply_crowd_timeline_envelope(&mut samples, sample_rate, &config);

        // First 0.7s should be full volume
        let sample_at_0_5s = samples[(sample_rate as f32 * 0.5) as usize];
        assert!((sample_at_0_5s - 1.0).abs() < 0.01);

        // After 1.0s should be reduced
        let sample_at_1_5s = samples[(sample_rate as f32 * 1.5) as usize];
        assert!(sample_at_1_5s < 1.0);
    }

    #[test]
    fn test_mix_sources() {
        let music = vec![0.5; 1000];
        let crowd = vec![0.3; 1000];

        let mixed = mix_sources(&music, Some(&crowd), None, 0.8, 1.0);

        assert_eq!(mixed.len(), 1000);
        // Should be mix of music and crowd
        assert!(mixed[500] > 0.5);
        assert!(mixed[500] <= 1.0);
    }

    #[test]
    fn test_mix_prevents_clipping() {
        let music = vec![0.9; 1000];
        let crowd = vec![0.9; 1000];

        let mixed = mix_sources(&music, Some(&crowd), None, 1.0, 1.0);

        // Should not exceed ±1.0
        assert!(mixed.iter().all(|&s| s.abs() <= 1.0));
    }

    #[test]
    fn test_generate_fade_envelope() {
        let env = generate_fade_envelope(100, "in", "linear");
        assert_eq!(env.len(), 100);
        assert!(env[0] < 0.01);
        assert!((env[99] - 1.0).abs() < 0.01);

        let env_sine = generate_fade_envelope(100, "in", "sine");
        // Sine curve should be different from linear
        assert_ne!(env[50], env_sine[50]);
    }

    #[test]
    fn test_variant_fade_duration_override() {
        let sample_rate = 44100;
        let duration_s = 2.0;
        let mut samples = vec![1.0; (sample_rate as f32 * duration_s) as usize];

        let config = TimelineMixConfig::default();
        // Override with 500ms fade
        apply_music_timeline_envelope(&mut samples, sample_rate, &config, Some(500.0));

        // Fade should complete around 1.2s (0.7s start + 0.5s duration)
        let sample_at_1_3s = samples[(sample_rate as f32 * 1.3) as usize];
        assert!((sample_at_1_3s - 1.0).abs() < 0.05);
    }
}
