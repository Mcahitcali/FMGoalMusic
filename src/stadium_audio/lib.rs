//! Stadium audio processing - Public API module  
//!
//! This file contains the public interface and re-exports for stadium audio processing.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use parking_lot::Mutex;
use symphonia::core::audio::{AudioBufferRef, Signal};
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use crate::slug::slugify;

// Submodules
pub mod dsp;
pub mod normalization;
pub mod presets;
pub mod processing;
pub mod timeline;
pub mod variants;

// Re-exports
pub use presets::{StadiumPreset, PresetParams};
pub use processing::apply_complete_processing;
pub use variants::{VariantId, VariantParams, NUM_VARIANTS};
pub use timeline::TimelineMixConfig;

/// Cached stadium-processed audio directory path
static STADIUM_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Maximum window length for stadium processing, in milliseconds
pub const MAX_STADIUM_WINDOW_MS: u64 = 60_000; // 60 seconds

/// Version tag for the stadium processing algorithm
const PROFILE_VERSION: u32 = 2; // Bumped for new preset system

/// Legacy profile type for backward compatibility
#[derive(Clone, Copy, Debug)]
pub enum StadiumProfile {
    GoalMusic,
    Ambiance,
}

impl StadiumProfile {
    fn short_name(self) -> &'static str {
        match self {
            StadiumProfile::GoalMusic => "gm",
            StadiumProfile::Ambiance => "amb",
        }
    }

    fn to_preset(self) -> StadiumPreset {
        match self {
            StadiumProfile::GoalMusic => StadiumPreset::BigArena,
            StadiumProfile::Ambiance => StadiumPreset::StadiumLight,
        }
    }
}

fn get_stadium_dir() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let mut cache = STADIUM_DIR.lock();
    if let Some(ref path) = *cache {
        return Ok(path.clone());
    }
    let base = dirs::data_dir().ok_or("Could not determine user data directory")?;
    let app_dir = base.join("FMGoalMusic");
    let stadium_dir = app_dir.join("stadium_cache");
    fs::create_dir_all(&stadium_dir)?;
    *cache = Some(stadium_dir.clone());
    Ok(stadium_dir)
}

