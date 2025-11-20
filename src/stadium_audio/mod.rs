use std::fs::{self, File};
use std::io::BufWriter;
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

// Import new processing modules
pub mod dsp;
pub mod normalization;
pub mod presets;
pub mod processing;
pub mod timeline;
pub mod variants;

// Re-export public types
pub use presets::StadiumPreset;
pub use variants::{VariantId, NUM_VARIANTS};

/// Cached stadium-processed audio directory path to avoid repeated resolution
static STADIUM_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Legacy profile type for backward compatibility
/// Now maps to StadiumPreset internally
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

/// Version tag for the stadium processing algorithm.
/// Bump this when the processing characteristics change in a way that should
/// invalidate previous cache entries.
const PROFILE_VERSION: u32 = 2; // Bumped for new preset system

/// Maximum window length for stadium processing, in milliseconds.
/// This is a safety cap; the effective window will also be bounded by the
/// configured playback length and the actual track duration.
pub const MAX_STADIUM_WINDOW_MS: u64 = 60_000; // 60 seconds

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

/// Ensure stadium-processed WAV exists with preset and variant support
///
/// New API that supports the enhanced preset system with variants.
///
/// # Arguments
/// * `src_path` - Source audio file path
/// * `start_offset_ms` - Start position in milliseconds
/// * `window_ms` - Window length in milliseconds
/// * `preset` - Stadium preset to use
/// * `variant_id` - Which variant (1, 2, or 3)
///
/// # Returns
/// Path to cached processed WAV file
pub fn ensure_stadium_wav_with_preset(
    src_path: &Path,
    start_offset_ms: u64,
    window_ms: u64,
    preset: StadiumPreset,
    variant_id: VariantId,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let stadium_dir = get_stadium_dir()?;

    let meta = fs::metadata(src_path)?;
    let size = meta.len();
    let modified_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let stem_raw = src_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("track");
    let slug = slugify(stem_raw);

    let window_ms = window_ms.min(MAX_STADIUM_WINDOW_MS);

    let out_name = format!(
        "{}-v{}-{}-var{}-m{}-s{}-off{}-win{}.wav",
        slug,
        PROFILE_VERSION,
        preset.short_name(),
        variant_id.number(),
        modified_secs,
        size,
        start_offset_ms,
        window_ms
    );

    let out_path = stadium_dir.join(out_name);
    if out_path.exists() {
        return Ok(out_path);
    }

    preprocess_with_preset(
        src_path,
        &out_path,
        start_offset_ms,
        window_ms,
        preset,
        variant_id,
    )?;
    Ok(out_path)
}

/// Legacy API: Ensure stadium-processed WAV (uses old intensity parameter)
///
/// Maintained for backward compatibility. Maps to new preset system.
pub fn ensure_stadium_wav_for_window(
    src_path: &Path,
    start_offset_ms: u64,
    window_ms: u64,
    profile: StadiumProfile,
    intensity: f32,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    // Map legacy profile to preset
    let preset = profile.to_preset();

    // Map intensity to variant (0.0-0.7 = v1, 0.7-1.3 = v2, 1.3-2.0 = v3)
    let variant_id = if intensity < 0.7 {
        VariantId::new(1).unwrap()
    } else if intensity < 1.3 {
        VariantId::new(2).unwrap()
    } else {
        VariantId::new(3).unwrap()
    };

    ensure_stadium_wav_with_preset(src_path, start_offset_ms, window_ms, preset, variant_id)
}

pub fn ensure_windowed_wav_for_offset(
    src_path: &Path,
    start_offset_ms: u64,
    window_ms: u64,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let stadium_dir = get_stadium_dir()?;

    let meta = fs::metadata(src_path)?;
    let size = meta.len();
    let modified_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let stem_raw = src_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("track");
    let slug = slugify(stem_raw);

    let window_ms = window_ms.min(MAX_STADIUM_WINDOW_MS);

    let out_name = format!(
        "{}-v{}-raw-m{}-s{}-off{}-win{}.wav",
        slug, PROFILE_VERSION, modified_secs, size, start_offset_ms, window_ms
    );

    let out_path = stadium_dir.join(out_name);
    if out_path.exists() {
        return Ok(out_path);
    }

    preprocess_window_only_to_wav(src_path, &out_path, start_offset_ms, window_ms)?;
    Ok(out_path)
}

/// Preprocess audio with preset and variant
fn preprocess_with_preset(
    src_path: &Path,
    dst_path: &Path,
    start_offset_ms: u64,
    window_ms: u64,
    preset: StadiumPreset,
    variant_id: VariantId,
) -> Result<(), Box<dyn std::error::Error>> {
    // Open media source
    let src = File::open(src_path)?;
    let mss = MediaSourceStream::new(Box::new(src), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = src_path.extension() {
        if let Some(ext_str) = ext.to_str() {
            hint.with_extension(ext_str);
        }
    }

    let meta_opts: MetadataOptions = Default::default();
    let fmt_opts: FormatOptions = Default::default();
    let probed = symphonia::default::get_probe().format(&hint, mss, &fmt_opts, &meta_opts)?;
    let mut format = probed.format;

    // Find first decodable track
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or("No supported audio tracks found")?;

    let dec_opts: DecoderOptions = Default::default();
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &dec_opts)?;

    let track_id = track.id;
    let sample_rate = track
        .codec_params
        .sample_rate
        .ok_or("Unknown sample rate")?;
    let channels = track.codec_params.channels.ok_or("Unknown channel count")?;
    let channel_count = channels.count() as usize;

    if channel_count == 0 {
        return Err("Track has zero channels".into());
    }

    // Decode full track into per-channel buffers (f32)
    let mut channel_samples: Vec<Vec<f32>> = vec![Vec::new(); channel_count];

    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(symphonia::core::errors::Error::ResetRequired) => {
                break;
            }
            Err(symphonia::core::errors::Error::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(err) => {
                return Err(Box::new(err));
            }
        };

        if packet.track_id() != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(decoded) => push_samples_to_channels(&mut channel_samples, &decoded)?,
            Err(symphonia::core::errors::Error::IoError(_)) => continue,
            Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
            Err(err) => return Err(Box::new(err)),
        }
    }

    // Nothing decoded
    if channel_samples[0].is_empty() {
        return Err("No audio samples decoded".into());
    }

    let total_samples = channel_samples[0].len() as u64;
    let sr_f = sample_rate as f64;

    // Compute start sample from offset and clamp if beyond end
    let mut start_sample = ((start_offset_ms as f64 / 1000.0) * sr_f).round() as u64;

    if start_sample >= total_samples {
        let min_tail_samples = (0.5 * sr_f).round() as u64;
        if total_samples > min_tail_samples {
            start_sample = total_samples - min_tail_samples;
        } else {
            start_sample = 0;
        }
    }

    let max_window_samples = ((window_ms as f64 / 1000.0) * sr_f).round() as u64;
    let end_sample = (start_sample + max_window_samples).min(total_samples);

    let start_idx = start_sample as usize;
    let end_idx = end_sample as usize;

    // Slice the effective window for processing
    let mut window_channels: Vec<Vec<f32>> = channel_samples
        .iter()
        .map(|ch| ch[start_idx..end_idx].to_vec())
        .collect();

    // Generate deterministic variant params based on file path
    let file_path_str = src_path.to_string_lossy();
    let variant_params = variants::generate_deterministic_variant(&file_path_str, variant_id);

    // Apply new processing pipeline
    processing::apply_complete_processing(
        preset,
        sample_rate,
        &mut window_channels,
        Some(&file_path_str),
        Some(variant_params),
    );

    write_window_to_wav(dst_path, sample_rate, channel_count, &window_channels)
}

/// Legacy preprocessing function (for backward compatibility)
fn preprocess_to_wav(
    src_path: &Path,
    dst_path: &Path,
    start_offset_ms: u64,
    window_ms: u64,
    profile: StadiumProfile,
    intensity: f32,
) -> Result<(), Box<dyn std::error::Error>> {
    // Map to new API
    let preset = profile.to_preset();
    let variant_id = if intensity < 0.7 {
        VariantId::new(1).unwrap()
    } else if intensity < 1.3 {
        VariantId::new(2).unwrap()
    } else {
        VariantId::new(3).unwrap()
    };

    preprocess_with_preset(
        src_path,
        dst_path,
        start_offset_ms,
        window_ms,
        preset,
        variant_id,
    )
}

/// Old implementation kept for reference (not used)
#[allow(dead_code)]
fn preprocess_to_wav_old(
    src_path: &Path,
    dst_path: &Path,
    start_offset_ms: u64,
    window_ms: u64,
    profile: StadiumProfile,
    intensity: f32,
) -> Result<(), Box<dyn std::error::Error>> {
    // Open media source
    let src = File::open(src_path)?;
    let mss = MediaSourceStream::new(Box::new(src), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = src_path.extension() {
        if let Some(ext_str) = ext.to_str() {
            hint.with_extension(ext_str);
        }
    }

    let meta_opts: MetadataOptions = Default::default();
    let fmt_opts: FormatOptions = Default::default();
    let probed = symphonia::default::get_probe().format(&hint, mss, &fmt_opts, &meta_opts)?;
    let mut format = probed.format;

    // Find first decodable track
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or("No supported audio tracks found")?;

    let dec_opts: DecoderOptions = Default::default();
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &dec_opts)?;

    let track_id = track.id;
    let sample_rate = track
        .codec_params
        .sample_rate
        .ok_or("Unknown sample rate")?;
    let channels = track.codec_params.channels.ok_or("Unknown channel count")?;
    let channel_count = channels.count() as usize;

    if channel_count == 0 {
        return Err("Track has zero channels".into());
    }

    // Decode full track into per-channel buffers (f32)
    let mut channel_samples: Vec<Vec<f32>> = vec![Vec::new(); channel_count];

    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(symphonia::core::errors::Error::ResetRequired) => {
                // Stream reset not handled in this simplified pipeline.
                break;
            }
            Err(symphonia::core::errors::Error::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(err) => {
                return Err(Box::new(err));
            }
        };

        if packet.track_id() != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(decoded) => push_samples_to_channels(&mut channel_samples, &decoded)?,
            Err(symphonia::core::errors::Error::IoError(_)) => continue,
            Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
            Err(err) => return Err(Box::new(err)),
        }
    }

    // Nothing decoded
    if channel_samples[0].is_empty() {
        return Err("No audio samples decoded".into());
    }

    let total_samples = channel_samples[0].len() as u64;
    let sr_f = sample_rate as f64;

    // Compute start sample from offset and clamp if beyond end
    let mut start_sample = ((start_offset_ms as f64 / 1000.0) * sr_f).round() as u64;

    if start_sample >= total_samples {
        // Clamp so that we still have at least ~0.5s of audio, if possible
        let min_tail_samples = (0.5 * sr_f).round() as u64;
        if total_samples > min_tail_samples {
            start_sample = total_samples - min_tail_samples;
        } else {
            start_sample = 0;
        }
    }

    let max_window_samples = ((window_ms as f64 / 1000.0) * sr_f).round() as u64;
    let end_sample = (start_sample + max_window_samples).min(total_samples);

    let start_idx = start_sample as usize;
    let end_idx = end_sample as usize;

    // Slice the effective window for processing
    let mut window_channels: Vec<Vec<f32>> = channel_samples
        .iter()
        .map(|ch| ch[start_idx..end_idx].to_vec())
        .collect();

    // Map legacy parameters to new system
    let preset = profile.to_preset();
    let variant_params = variants::VariantParams {
        reverb_wet_factor: 1.0,
        crowd_balance_adjustment_db: 0.0,
        fade_in_duration_ms: 400.0,
    };

    processing::apply_complete_processing(
        preset,
        sample_rate,
        &mut window_channels,
        Some(&src_path.to_string_lossy()),
        Some(variant_params),
    );

    write_window_to_wav(dst_path, sample_rate, channel_count, &window_channels)
}

fn preprocess_window_only_to_wav(
    src_path: &Path,
    dst_path: &Path,
    start_offset_ms: u64,
    window_ms: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    let src = File::open(src_path)?;
    let mss = MediaSourceStream::new(Box::new(src), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = src_path.extension() {
        if let Some(ext_str) = ext.to_str() {
            hint.with_extension(ext_str);
        }
    }

    let meta_opts: MetadataOptions = Default::default();
    let fmt_opts: FormatOptions = Default::default();
    let probed = symphonia::default::get_probe().format(&hint, mss, &fmt_opts, &meta_opts)?;
    let mut format = probed.format;

    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or("No supported audio tracks found")?;

    let dec_opts: DecoderOptions = Default::default();
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &dec_opts)?;

    let track_id = track.id;
    let sample_rate = track
        .codec_params
        .sample_rate
        .ok_or("Unknown sample rate")?;
    let channels = track.codec_params.channels.ok_or("Unknown channel count")?;
    let channel_count = channels.count() as usize;

    if channel_count == 0 {
        return Err("Track has zero channels".into());
    }

    let mut channel_samples: Vec<Vec<f32>> = vec![Vec::new(); channel_count];

    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(symphonia::core::errors::Error::ResetRequired) => {
                break;
            }
            Err(symphonia::core::errors::Error::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(err) => {
                return Err(Box::new(err));
            }
        };

        if packet.track_id() != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(decoded) => push_samples_to_channels(&mut channel_samples, &decoded)?,
            Err(symphonia::core::errors::Error::IoError(_)) => continue,
            Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
            Err(err) => return Err(Box::new(err)),
        }
    }

    if channel_samples[0].is_empty() {
        return Err("No audio samples decoded".into());
    }

    let total_samples = channel_samples[0].len() as u64;
    let sr_f = sample_rate as f64;

    let mut start_sample = ((start_offset_ms as f64 / 1000.0) * sr_f).round() as u64;

    if start_sample >= total_samples {
        let min_tail_samples = (0.5 * sr_f).round() as u64;
        if total_samples > min_tail_samples {
            start_sample = total_samples - min_tail_samples;
        } else {
            start_sample = 0;
        }
    }

    let max_window_samples = ((window_ms as f64 / 1000.0) * sr_f).round() as u64;
    let end_sample = (start_sample + max_window_samples).min(total_samples);

    let start_idx = start_sample as usize;
    let end_idx = end_sample as usize;

    let window_channels: Vec<Vec<f32>> = channel_samples
        .iter()
        .map(|ch| ch[start_idx..end_idx].to_vec())
        .collect();

    write_window_to_wav(dst_path, sample_rate, channel_count, &window_channels)
}

fn write_window_to_wav(
    dst_path: &Path,
    sample_rate: u32,
    channel_count: usize,
    window_channels: &[Vec<f32>],
) -> Result<(), Box<dyn std::error::Error>> {
    let spec = hound::WavSpec {
        channels: channel_count as u16,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };

    let mut writer = hound::WavWriter::create(dst_path, spec)?;

    if let Some(first_channel) = window_channels.first() {
        let frames = first_channel.len();
        for frame in 0..frames {
            for ch in 0..channel_count {
                let sample = window_channels[ch][frame].clamp(-1.0, 1.0);
                let sample_i16 = (sample * i16::MAX as f32) as i16;
                writer.write_sample(sample_i16)?;
            }
        }
    }

    writer.finalize()?;
    Ok(())
}

fn push_samples_to_channels(
    channels_out: &mut [Vec<f32>],
    decoded: &AudioBufferRef,
) -> Result<(), Box<dyn std::error::Error>> {
    let num_channels = decoded.spec().channels.count();
    let num_frames = decoded.frames();

    if num_channels == 0 {
        return Ok(());
    }

    for frame in 0..num_frames {
        for ch in 0..num_channels {
            let sample_f32 = match decoded {
                AudioBufferRef::F32(buf) => buf.chan(ch)[frame],
                AudioBufferRef::F64(buf) => buf.chan(ch)[frame] as f32,
                AudioBufferRef::S16(buf) => buf.chan(ch)[frame] as f32 / i16::MAX as f32,
                AudioBufferRef::S32(buf) => buf.chan(ch)[frame] as f32 / i32::MAX as f32,
                AudioBufferRef::U8(buf) => {
                    let v = buf.chan(ch)[frame] as f32;
                    (v - 128.0) / 128.0
                }
                AudioBufferRef::U16(buf) => {
                    let v = buf.chan(ch)[frame] as f32;
                    (v - 32768.0) / 32768.0
                }
                AudioBufferRef::U24(buf) => {
                    let v = buf.chan(ch)[frame].inner() as f32;
                    (v - 8_388_608.0) / 8_388_608.0
                }
                AudioBufferRef::U32(buf) => {
                    let v = buf.chan(ch)[frame] as f32;
                    (v - 2_147_483_648.0) / 2_147_483_648.0
                }
                AudioBufferRef::S24(buf) => {
                    let v = buf.chan(ch)[frame].inner() as f32;
                    v / 8_388_608.0
                }
                AudioBufferRef::S8(buf) => {
                    let v = buf.chan(ch)[frame] as f32;
                    v / 128.0
                }
            };

            if let Some(out) = channels_out.get_mut(ch) {
                out.push(sample_f32);
            }
        }
    }

    Ok(())
}

// Old processing functions have been moved to the new modular system
// See: processing.rs, dsp.rs for the new implementations
