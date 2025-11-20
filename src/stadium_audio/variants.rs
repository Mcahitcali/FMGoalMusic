/// Variant generation system
///
/// Creates multiple slightly different versions of the same preset
/// to add natural variation and prevent repetitive sound.
use super::presets::{PresetParams, ReverbParams, SlapbackParams};
use rand::Rng;

/// Number of variants to generate per preset
pub const NUM_VARIANTS: usize = 3;

/// Variant identifier (1, 2, or 3)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VariantId(pub usize);

impl VariantId {
    /// Create a new variant ID (1-indexed)
    pub fn new(id: usize) -> Option<Self> {
        if id >= 1 && id <= NUM_VARIANTS {
            Some(Self(id))
        } else {
            None
        }
    }

    /// Get zero-indexed variant number (0, 1, or 2)
    pub fn index(self) -> usize {
        self.0 - 1
    }

    /// Get one-indexed variant number (1, 2, or 3)
    pub fn number(self) -> usize {
        self.0
    }

    /// Get all variant IDs
    pub fn all() -> Vec<Self> {
        (1..=NUM_VARIANTS).map(|i| Self(i)).collect()
    }
}

/// Variant-specific parameters (randomized within tight bounds)
#[derive(Debug, Clone, Copy)]
pub struct VariantParams {
    /// Reverb wet mix adjustment (multiplicative factor)
    pub reverb_wet_factor: f32,
    /// Crowd balance adjustment in dB
    pub crowd_balance_adjustment_db: f32,
    /// Fade-in duration in milliseconds
    pub fade_in_duration_ms: f32,
}

/// Generate variant parameters with controlled randomization
///
/// # Arguments
/// * `variant_id` - Which variant to generate (1, 2, or 3)
/// * `seed` - Optional seed for deterministic randomization
///
/// # Returns
/// VariantParams with subtle randomization applied
pub fn generate_variant_params(variant_id: VariantId, seed: Option<u64>) -> VariantParams {
    use rand::SeedableRng;
    let mut rng = if let Some(s) = seed {
        rand::rngs::StdRng::seed_from_u64(s)
    } else {
        rand::rngs::StdRng::from_entropy()
    };

    // Reverb wet mix: ±3-5% variation
    // Base on variant ID for some consistency, then add randomness
    let reverb_base_offset = match variant_id.number() {
        1 => -0.03, // Variant 1: slightly dryer
        2 => 0.0,   // Variant 2: centered
        3 => 0.03,  // Variant 3: slightly wetter
        _ => 0.0,
    };
    let reverb_random = rng.gen_range(-0.02..=0.02);
    let reverb_wet_factor = 1.0 + reverb_base_offset + reverb_random;

    // Crowd balance: ±1-2 dB variation
    let crowd_base_offset = match variant_id.number() {
        1 => -1.0,
        2 => 0.0,
        3 => 1.0,
        _ => 0.0,
    };
    let crowd_random = rng.gen_range(-0.5..=0.5);
    let crowd_balance_adjustment_db = crowd_base_offset + crowd_random;

    // Fade-in duration: 250-550ms with variant-specific ranges
    let fade_range = match variant_id.number() {
        1 => (250.0, 350.0), // Variant 1: faster fade
        2 => (350.0, 450.0), // Variant 2: medium fade
        3 => (450.0, 550.0), // Variant 3: slower fade
        _ => (350.0, 450.0),
    };
    let fade_in_duration_ms = rng.gen_range(fade_range.0..=fade_range.1);

    VariantParams {
        reverb_wet_factor,
        crowd_balance_adjustment_db,
        fade_in_duration_ms,
    }
}

/// Apply variant parameters to preset parameters
///
/// Creates a new PresetParams with variant-specific adjustments applied.
///
/// # Arguments
/// * `base_params` - Base preset parameters
/// * `variant_params` - Variant-specific adjustments
///
/// # Returns
/// Modified PresetParams with variant adjustments
pub fn apply_variant_to_preset(
    base_params: PresetParams,
    variant_params: VariantParams,
) -> PresetParams {
    let mut params = base_params;

    // Apply reverb wet mix adjustment
    params.reverb.wet_mix *= variant_params.reverb_wet_factor;
    params.reverb.wet_mix = params.reverb.wet_mix.clamp(0.0, 0.5);

    // Apply crowd balance adjustment
    params.crowd_balance_db += variant_params.crowd_balance_adjustment_db;

    params
}

/// Get all variants for a preset
///
/// Generates all variant parameter sets for a given preset.
///
/// # Arguments
/// * `seed` - Optional seed for deterministic generation
///
/// # Returns
/// Vec of 3 VariantParams
pub fn generate_all_variants(seed: Option<u64>) -> Vec<(VariantId, VariantParams)> {
    VariantId::all()
        .into_iter()
        .map(|id| {
            let params = if let Some(s) = seed {
                // Derive unique seed for each variant
                generate_variant_params(id, Some(s.wrapping_add(id.number() as u64)))
            } else {
                generate_variant_params(id, None)
            };
            (id, params)
        })
        .collect()
}

/// Generate deterministic variant params based on file path and variant
///
/// This ensures the same file always gets the same variants, even across
/// different application runs.
///
/// # Arguments
/// * `file_path` - Path to the audio file (for seeding)
/// * `variant_id` - Which variant to generate
///
/// # Returns
/// VariantParams with deterministic randomization
pub fn generate_deterministic_variant(file_path: &str, variant_id: VariantId) -> VariantParams {
    // Create seed from file path hash
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    file_path.hash(&mut hasher);
    let base_seed = hasher.finish();

    // Add variant number to seed
    let seed = base_seed.wrapping_add(variant_id.number() as u64);

    generate_variant_params(variant_id, Some(seed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_variant_id_creation() {
        assert!(VariantId::new(1).is_some());
        assert!(VariantId::new(3).is_some());
        assert!(VariantId::new(0).is_none());
        assert!(VariantId::new(4).is_none());
    }

    #[test]
    fn test_variant_id_all() {
        let all = VariantId::all();
        assert_eq!(all.len(), NUM_VARIANTS);
        assert_eq!(all[0].number(), 1);
        assert_eq!(all[2].number(), 3);
    }

    #[test]
    fn test_variant_params_generation() {
        let v1 = generate_variant_params(VariantId::new(1).unwrap(), Some(12345));
        let v2 = generate_variant_params(VariantId::new(2).unwrap(), Some(12345));
        let v3 = generate_variant_params(VariantId::new(3).unwrap(), Some(12345));

        // All variants should have valid parameters
        assert!(v1.reverb_wet_factor > 0.9 && v1.reverb_wet_factor < 1.1);
        assert!(v2.reverb_wet_factor > 0.9 && v2.reverb_wet_factor < 1.1);
        assert!(v3.reverb_wet_factor > 0.9 && v3.reverb_wet_factor < 1.1);

        // Fade durations should be in range
        assert!(v1.fade_in_duration_ms >= 250.0 && v1.fade_in_duration_ms <= 550.0);
        assert!(v2.fade_in_duration_ms >= 250.0 && v2.fade_in_duration_ms <= 550.0);
        assert!(v3.fade_in_duration_ms >= 250.0 && v3.fade_in_duration_ms <= 550.0);
    }

    #[test]
    fn test_deterministic_generation() {
        let v1a = generate_deterministic_variant("path/to/song.mp3", VariantId::new(1).unwrap());
        let v1b = generate_deterministic_variant("path/to/song.mp3", VariantId::new(1).unwrap());

        // Same path + variant should produce same params
        assert!((v1a.reverb_wet_factor - v1b.reverb_wet_factor).abs() < 1e-6);
        assert!((v1a.fade_in_duration_ms - v1b.fade_in_duration_ms).abs() < 1e-6);

        // Different paths should produce different params
        let v1c = generate_deterministic_variant("different/song.mp3", VariantId::new(1).unwrap());
        assert_ne!(v1a.fade_in_duration_ms, v1c.fade_in_duration_ms);
    }

    #[test]
    fn test_apply_variant_to_preset() {
        use super::super::presets::*;

        let base = PresetParams {
            eq: EqParams {
                highpass_hz: 100.0,
                lowpass_hz: 10000.0,
                mid_boost_hz: 2000.0,
                mid_boost_db: 2.0,
                mid_boost_q: 1.0,
                low_mid_cut_hz: 350.0,
                low_mid_cut_db: -2.0,
                low_mid_cut_q: 1.0,
            },
            reverb: ReverbParams {
                pre_delay_ms: 30.0,
                decay_time_ms: 2000.0,
                wet_mix: 0.2,
            },
            slapback: SlapbackParams {
                delay_ms: 100.0,
                feedback: 0.1,
                wet_mix: 0.1,
            },
            saturation: SaturationParams { drive: 1.1 },
            compression: None,
            crowd_balance_db: 0.0,
            music_trim_db: 0.0,
        };

        let variant = VariantParams {
            reverb_wet_factor: 1.05,
            crowd_balance_adjustment_db: 1.5,
            fade_in_duration_ms: 400.0,
        };

        let modified = apply_variant_to_preset(base, variant);

        // Reverb wet should be adjusted
        assert!((modified.reverb.wet_mix - 0.21).abs() < 0.01);
        // Crowd balance should be adjusted
        assert!((modified.crowd_balance_db - 1.5).abs() < 0.01);
    }

    #[test]
    fn test_generate_all_variants() {
        let variants = generate_all_variants(Some(42));
        assert_eq!(variants.len(), NUM_VARIANTS);

        // Each variant should be different
        let fade_times: Vec<f32> = variants
            .iter()
            .map(|(_, v)| v.fade_in_duration_ms)
            .collect();
        // Not all should be exactly the same
        assert!(!(fade_times[0] == fade_times[1] && fade_times[1] == fade_times[2]));
    }
}
