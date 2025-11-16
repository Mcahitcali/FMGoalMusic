/// Loudness normalization module
///
/// Provides RMS-based loudness analysis and normalization to ensure
/// consistent playback levels across different source tracks.
use super::dsp::{apply_gain, calculate_rms, db_to_linear, linear_to_db};

/// Target loudness level in dB (approximates -12 LUFS for goal music)
const TARGET_LOUDNESS_DB: f32 = -12.0;

/// Minimum RMS to avoid extreme gain on silence
const MIN_RMS_FLOOR: f32 = 0.001; // -60 dB

/// Maximum gain boost to prevent noise amplification
const MAX_GAIN_DB: f32 = 18.0;

/// Maximum gain cut to prevent over-attenuation
const MAX_CUT_DB: f32 = -12.0;

/// Loudness analysis result
#[derive(Debug, Clone, Copy)]
pub struct LoudnessAnalysis {
    /// RMS level in dB
    pub rms_db: f32,
    /// Peak level in dB
    pub peak_db: f32,
    /// Recommended gain adjustment in dB
    pub gain_adjustment_db: f32,
}

/// Analyze loudness of audio channels
///
/// Calculates RMS and peak levels across all channels and determines
/// the gain adjustment needed to reach target loudness.
///
/// # Arguments
/// * `channels` - Vec of audio channels (each channel is a Vec<f32>)
///
/// # Returns
/// LoudnessAnalysis with RMS, peak, and recommended gain
pub fn analyze_loudness(channels: &[Vec<f32>]) -> LoudnessAnalysis {
    if channels.is_empty() || channels[0].is_empty() {
        return LoudnessAnalysis {
            rms_db: -96.0,
            peak_db: -96.0,
            gain_adjustment_db: 0.0,
        };
    }

    // Calculate RMS for each channel
    let channel_rms: Vec<f32> = channels.iter().map(|ch| calculate_rms(ch)).collect();

    // Use the maximum RMS across channels (loudest channel)
    let max_rms = channel_rms
        .iter()
        .copied()
        .max_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or(0.0)
        .max(MIN_RMS_FLOOR);

    // Calculate peak across all channels
    let peak = channels
        .iter()
        .flat_map(|ch| ch.iter().map(|&s| s.abs()))
        .max_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or(0.0)
        .max(MIN_RMS_FLOOR);

    let rms_db = linear_to_db(max_rms);
    let peak_db = linear_to_db(peak);

    // Calculate gain needed to reach target loudness
    let raw_gain_db = TARGET_LOUDNESS_DB - rms_db;

    // Clamp gain to safe limits
    let gain_adjustment_db = raw_gain_db.clamp(MAX_CUT_DB, MAX_GAIN_DB);

    // Additional safety: ensure we don't clip after gain
    // Leave 1 dB headroom below 0 dBFS
    let peak_after_gain_db = peak_db + gain_adjustment_db;
    let final_gain_db = if peak_after_gain_db > -1.0 {
        gain_adjustment_db - (peak_after_gain_db + 1.0)
    } else {
        gain_adjustment_db
    };

    LoudnessAnalysis {
        rms_db,
        peak_db,
        gain_adjustment_db: final_gain_db,
    }
}

/// Normalize loudness of audio channels
///
/// Analyzes and applies gain to reach target loudness level while
/// preventing clipping and excessive amplification.
///
/// # Arguments
/// * `channels` - Mutable Vec of audio channels to normalize
///
/// # Returns
/// LoudnessAnalysis containing the applied gain
pub fn normalize_loudness(channels: &mut [Vec<f32>]) -> LoudnessAnalysis {
    let analysis = analyze_loudness(channels);

    // Apply gain to all channels
    for channel in channels.iter_mut() {
        apply_gain(channel, analysis.gain_adjustment_db);
    }

    tracing::debug!(
        "Loudness normalization: RMS {:.1} dB → {:.1} dB (gain: {:+.1} dB)",
        analysis.rms_db,
        analysis.rms_db + analysis.gain_adjustment_db,
        analysis.gain_adjustment_db
    );

    analysis
}

/// Calculate integrated loudness with gating (simplified EBU R128-inspired)
///
/// This is a simplified version that uses block-based RMS with gating
/// to better approximate LUFS. Not a full LUFS implementation but closer
/// than simple RMS.
///
/// # Arguments
/// * `channels` - Audio channels to analyze
/// * `sample_rate` - Sample rate in Hz
///
/// # Returns
/// Integrated loudness in dB
pub fn calculate_integrated_loudness(channels: &[Vec<f32>], sample_rate: u32) -> f32 {
    if channels.is_empty() || channels[0].is_empty() {
        return -96.0;
    }

    // Block size: 400ms (EBU R128 uses 400ms blocks)
    let block_size = ((sample_rate as f32 * 0.4) as usize).max(1);
    let num_samples = channels[0].len();
    let num_blocks = (num_samples + block_size - 1) / block_size;

    if num_blocks == 0 {
        return -96.0;
    }

    let mut block_loudnesses = Vec::with_capacity(num_blocks);

    // Calculate loudness for each block
    for block_idx in 0..num_blocks {
        let start = block_idx * block_size;
        let end = (start + block_size).min(num_samples);

        // Calculate mean square for this block across all channels
        let mut sum_squares = 0.0_f32;
        let mut count = 0;

        for channel in channels.iter() {
            for sample in &channel[start..end] {
                sum_squares += sample * sample;
                count += 1;
            }
        }

        if count > 0 {
            let block_rms = (sum_squares / count as f32).sqrt();
            block_loudnesses.push(block_rms);
        }
    }

    if block_loudnesses.is_empty() {
        return -96.0;
    }

    // Apply absolute gate at -70 LUFS (simplified)
    let absolute_gate = db_to_linear(-70.0);
    let gated_blocks: Vec<f32> = block_loudnesses
        .iter()
        .copied()
        .filter(|&rms| rms > absolute_gate)
        .collect();

    if gated_blocks.is_empty() {
        return -96.0;
    }

    // Calculate relative gate (simplified: -10 dB below average)
    let mean_gated: f32 = gated_blocks.iter().sum::<f32>() / gated_blocks.len() as f32;
    let relative_gate = mean_gated * db_to_linear(-10.0);

    // Final gated mean
    let final_gated: Vec<f32> = gated_blocks
        .into_iter()
        .filter(|&rms| rms > relative_gate)
        .collect();

    if final_gated.is_empty() {
        return linear_to_db(mean_gated);
    }

    let integrated_rms = final_gated.iter().sum::<f32>() / final_gated.len() as f32;
    linear_to_db(integrated_rms.max(MIN_RMS_FLOOR))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_analyze_loudness_silence() {
        let channels = vec![vec![0.0; 1000], vec![0.0; 1000]];
        let analysis = analyze_loudness(&channels);
        assert!(analysis.rms_db < -60.0);
        assert!(analysis.peak_db < -60.0);
    }

    #[test]
    fn test_analyze_loudness_unity() {
        // Create test signal at -20 dBFS RMS
        let level = db_to_linear(-20.0);
        let channels = vec![vec![level; 1000], vec![level; 1000]];
        let analysis = analyze_loudness(&channels);

        // Should recommend boost to reach -12 dB target
        assert!(analysis.gain_adjustment_db > 0.0);
        assert!(analysis.gain_adjustment_db < MAX_GAIN_DB);
    }

    #[test]
    fn test_normalize_loudness() {
        let mut channels = vec![vec![0.1; 1000], vec![0.1; 1000]];
        let analysis = normalize_loudness(&mut channels);

        // After normalization, samples should be scaled
        assert_ne!(channels[0][0], 0.1);
        // Should have applied some gain
        assert_ne!(analysis.gain_adjustment_db, 0.0);
    }

    #[test]
    fn test_clipping_prevention() {
        // Create signal that would clip if boosted
        let channels = vec![vec![0.9; 1000], vec![0.9; 1000]];
        let analysis = analyze_loudness(&channels);

        // Gain should be limited to prevent clipping
        let peak_after = analysis.peak_db + analysis.gain_adjustment_db;
        assert!(peak_after < 0.0);
    }

    #[test]
    fn test_integrated_loudness() {
        let channels = vec![vec![0.1; 44100], vec![0.1; 44100]];
        let loudness = calculate_integrated_loudness(&channels, 44100);
        assert!(loudness > -96.0);
        assert!(loudness < 0.0);
    }
}
