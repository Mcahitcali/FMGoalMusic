/// Stadium audio presets
///
/// Defines 4 distinct stadium atmosphere presets with different
/// EQ curves, reverb characteristics, and crowd balance.
use serde::{Deserialize, Serialize};

/// Stadium preset selection
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StadiumPreset {
    /// Lightweight stadium effect - subtle but present
    StadiumLight,
    /// Big arena with longer reverb tail
    BigArena,
    /// TV broadcast style - narrower frequency range, compressed
    TVBroadcast,
    /// Ultra crowd mode - crowd-forward mix
    UltraCrowd,
}

impl Default for StadiumPreset {
    fn default() -> Self {
        Self::StadiumLight
    }
}

impl StadiumPreset {
    /// Get short name for cache file naming
    pub fn short_name(self) -> &'static str {
        match self {
            StadiumPreset::StadiumLight => "light",
            StadiumPreset::BigArena => "arena",
            StadiumPreset::TVBroadcast => "tvbc",
            StadiumPreset::UltraCrowd => "ultra",
        }
    }

    /// Get display name for UI
    pub fn display_name(self) -> &'static str {
        match self {
            StadiumPreset::StadiumLight => "Stadium Light",
            StadiumPreset::BigArena => "Big Arena",
            StadiumPreset::TVBroadcast => "TV Broadcast",
            StadiumPreset::UltraCrowd => "Ultra Crowd",
        }
    }

    /// Get all available presets for UI dropdown
    pub fn all() -> Vec<Self> {
        vec![
            Self::StadiumLight,
            Self::BigArena,
            Self::TVBroadcast,
            Self::UltraCrowd,
        ]
    }

    /// Get preset parameters
    pub fn params(self) -> PresetParams {
        match self {
            StadiumPreset::StadiumLight => PresetParams {
                eq: EqParams {
                    highpass_hz: 90.0,
                    lowpass_hz: 11000.0,
                    mid_boost_hz: 2000.0,
                    mid_boost_db: 1.5,
                    mid_boost_q: 1.0,
                    low_mid_cut_hz: 350.0,
                    low_mid_cut_db: -1.5,
                    low_mid_cut_q: 1.0,
                },
                reverb: ReverbParams {
                    pre_delay_ms: 25.0,
                    decay_time_ms: 1650.0,
                    wet_mix: 0.175,
                },
                slapback: SlapbackParams {
                    delay_ms: 90.0,
                    feedback: 0.05,
                    wet_mix: 0.06,
                },
                saturation: SaturationParams { drive: 1.05 },
                compression: None,
                crowd_balance_db: -1.5,
                music_trim_db: 0.0,
            },

            StadiumPreset::BigArena => PresetParams {
                eq: EqParams {
                    highpass_hz: 90.0,
                    lowpass_hz: 10250.0,
                    mid_boost_hz: 2000.0,
                    mid_boost_db: 1.5,
                    mid_boost_q: 1.0,
                    low_mid_cut_hz: 350.0,
                    low_mid_cut_db: -1.5,
                    low_mid_cut_q: 1.0,
                },
                reverb: ReverbParams {
                    pre_delay_ms: 35.0,
                    decay_time_ms: 2250.0,
                    wet_mix: 0.225,
                },
                slapback: SlapbackParams {
                    delay_ms: 105.0,
                    feedback: 0.075,
                    wet_mix: 0.085,
                },
                saturation: SaturationParams { drive: 1.08 },
                compression: None,
                crowd_balance_db: 0.0,
                music_trim_db: 0.0,
            },

            StadiumPreset::TVBroadcast => PresetParams {
                eq: EqParams {
                    highpass_hz: 135.0,
                    lowpass_hz: 9250.0,
                    mid_boost_hz: 3000.0,
                    mid_boost_db: 2.5,
                    mid_boost_q: 1.2,
                    low_mid_cut_hz: 350.0,
                    low_mid_cut_db: -2.0,
                    low_mid_cut_q: 1.0,
                },
                reverb: ReverbParams {
                    pre_delay_ms: 15.0,
                    decay_time_ms: 1150.0,
                    wet_mix: 0.125,
                },
                slapback: SlapbackParams {
                    delay_ms: 85.0,
                    feedback: 0.05,
                    wet_mix: 0.05,
                },
                saturation: SaturationParams { drive: 1.15 },
                compression: Some(CompressionParams {
                    threshold_db: -12.0,
                    ratio: 2.5,
                    attack_ms: 5.0,
                    release_ms: 50.0,
                }),
                crowd_balance_db: -3.5,
                music_trim_db: 0.0,
            },

            StadiumPreset::UltraCrowd => PresetParams {
                eq: EqParams {
                    highpass_hz: 85.0,
                    lowpass_hz: 10000.0,
                    mid_boost_hz: 650.0,
                    mid_boost_db: 1.5,
                    mid_boost_q: 1.5,
                    low_mid_cut_hz: 350.0,
                    low_mid_cut_db: -1.0,
                    low_mid_cut_q: 1.0,
                },
                reverb: ReverbParams {
                    pre_delay_ms: 30.0,
                    decay_time_ms: 2150.0,
                    wet_mix: 0.25,
                },
                slapback: SlapbackParams {
                    delay_ms: 110.0,
                    feedback: 0.09,
                    wet_mix: 0.1,
                },
                saturation: SaturationParams { drive: 1.12 },
                compression: None,
                crowd_balance_db: 3.0,
                music_trim_db: -2.0,
            },
        }
    }
}

/// Complete preset parameters
#[derive(Debug, Clone, Copy)]
pub struct PresetParams {
    pub eq: EqParams,
    pub reverb: ReverbParams,
    pub slapback: SlapbackParams,
    pub saturation: SaturationParams,
    pub compression: Option<CompressionParams>,
    /// Crowd balance adjustment in dB (positive = louder crowd)
    pub crowd_balance_db: f32,
    /// Music trim in dB (typically negative for UltraCrowd)
    pub music_trim_db: f32,
}

/// EQ parameters for stadium curve
#[derive(Debug, Clone, Copy)]
pub struct EqParams {
    /// High-pass filter cutoff frequency
    pub highpass_hz: f32,
    /// Low-pass filter cutoff frequency
    pub lowpass_hz: f32,
    /// Mid-range boost center frequency
    pub mid_boost_hz: f32,
    /// Mid-range boost gain in dB
    pub mid_boost_db: f32,
    /// Mid-range boost Q (bandwidth)
    pub mid_boost_q: f32,
    /// Low-mid cut center frequency
    pub low_mid_cut_hz: f32,
    /// Low-mid cut gain in dB (negative)
    pub low_mid_cut_db: f32,
    /// Low-mid cut Q (bandwidth)
    pub low_mid_cut_q: f32,
}

/// Reverb parameters
#[derive(Debug, Clone, Copy)]
pub struct ReverbParams {
    /// Pre-delay in milliseconds
    pub pre_delay_ms: f32,
    /// Reverb decay time in milliseconds
    pub decay_time_ms: f32,
    /// Wet/dry mix (0.0 = dry, 1.0 = wet)
    pub wet_mix: f32,
}

/// Slapback delay parameters
#[derive(Debug, Clone, Copy)]
pub struct SlapbackParams {
    /// Delay time in milliseconds
    pub delay_ms: f32,
    /// Feedback amount (0.0 to 1.0)
    pub feedback: f32,
    /// Wet/dry mix (0.0 = dry, 1.0 = wet)
    pub wet_mix: f32,
}

/// Saturation parameters
#[derive(Debug, Clone, Copy)]
pub struct SaturationParams {
    /// Drive amount (1.0 = unity, higher = more saturation)
    pub drive: f32,
}

/// Compression parameters
#[derive(Debug, Clone, Copy)]
pub struct CompressionParams {
    /// Threshold in dB
    pub threshold_db: f32,
    /// Compression ratio (e.g., 3.0 = 3:1)
    pub ratio: f32,
    /// Attack time in milliseconds
    pub attack_ms: f32,
    /// Release time in milliseconds
    pub release_ms: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_preset_short_names() {
        assert_eq!(StadiumPreset::StadiumLight.short_name(), "light");
        assert_eq!(StadiumPreset::BigArena.short_name(), "arena");
        assert_eq!(StadiumPreset::TVBroadcast.short_name(), "tvbc");
        assert_eq!(StadiumPreset::UltraCrowd.short_name(), "ultra");
    }

    #[test]
    fn test_all_presets() {
        let presets = StadiumPreset::all();
        assert_eq!(presets.len(), 4);
    }

    #[test]
    fn test_preset_params() {
        for preset in StadiumPreset::all() {
            let params = preset.params();
            // Verify EQ parameters are reasonable
            assert!(params.eq.highpass_hz > 0.0);
            assert!(params.eq.lowpass_hz > params.eq.highpass_hz);
            // Verify reverb parameters
            assert!(params.reverb.wet_mix >= 0.0 && params.reverb.wet_mix <= 1.0);
            // Verify slapback parameters
            assert!(params.slapback.feedback >= 0.0 && params.slapback.feedback <= 1.0);
        }
    }

    #[test]
    fn test_tv_broadcast_has_compression() {
        let params = StadiumPreset::TVBroadcast.params();
        assert!(params.compression.is_some());
    }

    #[test]
    fn test_ultra_crowd_balance() {
        let params = StadiumPreset::UltraCrowd.params();
        // Ultra crowd should have positive crowd balance
        assert!(params.crowd_balance_db > 0.0);
        // And negative music trim
        assert!(params.music_trim_db < 0.0);
    }
}
