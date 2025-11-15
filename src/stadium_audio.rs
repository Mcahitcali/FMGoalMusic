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

/// Cached stadium-processed audio directory path to avoid repeated resolution
static STADIUM_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Profile type to tune stadium processing characteristics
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
}

/// Version tag for the stadium processing algorithm.
/// Bump this when the processing characteristics change in a way that should
/// invalidate previous cache entries.
const PROFILE_VERSION: u32 = 1;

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

/// Ensure stadium-processed WAV exists for the requested window and return its path.
///
/// - `src_path`: Source audio path (typically a WAV managed by the app).
/// - `start_offset_ms`: Start offset inside the source.
/// - `window_ms`: Desired processing window; will be clamped internally.
/// - `profile`: Stadium profile (goal music vs ambiance).
pub fn ensure_stadium_wav_for_window(
    src_path: &Path,
    start_offset_ms: u64,
    window_ms: u64,
    profile: StadiumProfile,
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

    // Clamp window to a reasonable maximum
    let window_ms = window_ms.min(MAX_STADIUM_WINDOW_MS);

    let out_name = format!(
        "{}-v{}-{}-m{}-s{}-off{}-win{}.wav",
        slug,
        PROFILE_VERSION,
        profile.short_name(),
        modified_secs,
        size,
        start_offset_ms,
        window_ms
    );

    let out_path = stadium_dir.join(out_name);
    if out_path.exists() {
        return Ok(out_path);
    }

    preprocess_to_wav(src_path, &out_path, start_offset_ms, window_ms, profile)?;
    Ok(out_path)
}

fn preprocess_to_wav(
    src_path: &Path,
    dst_path: &Path,
    start_offset_ms: u64,
    window_ms: u64,
    profile: StadiumProfile,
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

    // Apply stadium effect in-place
    apply_stadium_processing(profile, sample_rate, &mut window_channels);

    // Write processed window to WAV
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

fn apply_stadium_processing(profile: StadiumProfile, sample_rate: u32, channels: &mut [Vec<f32>]) {
    for channel in channels.iter_mut() {
        apply_eq(sample_rate, channel);
        apply_reverb(profile, sample_rate, channel);
    }
}

fn apply_eq(sample_rate: u32, samples: &mut [f32]) {
    if samples.is_empty() {
        return;
    }

    let sr = sample_rate as f32;

    // Simple 1st-order high-pass to remove low rumble (~120 Hz)
    let hp_cutoff = 120.0_f32;
    let rc_hp = 1.0 / (2.0 * std::f32::consts::PI * hp_cutoff);
    let dt = 1.0 / sr;
    let alpha_hp = rc_hp / (rc_hp + dt);

    let mut prev_x = samples[0];
    let mut prev_y = samples[0];
    for x in samples.iter_mut() {
        let input = *x;
        let y = alpha_hp * (prev_y + input - prev_x);
        prev_x = input;
        prev_y = y;
        *x = y;
    }

    // Gentle high-shelf like effect: simple gain tilt towards highs.
    // This is a crude approximation: apply a slight pre-emphasis.
    let mut prev = samples[0];
    for x in samples.iter_mut() {
        let emphasized = *x + 0.1 * (*x - prev);
        prev = *x;
        *x = emphasized.clamp(-1.0, 1.0);
    }
}

fn apply_reverb(profile: StadiumProfile, sample_rate: u32, samples: &mut [f32]) {
    if samples.is_empty() {
        return;
    }

    let sr = sample_rate as f32;
    let (delays_ms, feedback, wet_gain, dry_gain) = match profile {
        StadiumProfile::GoalMusic => (&[45.0, 67.0, 89.0, 113.0][..], 0.65, 0.7, 0.7),
        StadiumProfile::Ambiance => (&[30.0, 53.0, 79.0, 101.0][..], 0.7, 0.8, 0.6),
    };

    let mut buffers: Vec<Vec<f32>> = delays_ms
        .iter()
        .map(|&ms| {
            let n = ((ms / 1000.0) * sr).max(1.0) as usize;
            vec![0.0; n]
        })
        .collect();
    let mut indices: Vec<usize> = vec![0; buffers.len()];

    for sample in samples.iter_mut() {
        let x = *sample;
        let mut acc = 0.0_f32;

        for (buf, idx) in buffers.iter_mut().zip(indices.iter_mut()) {
            let y = buf[*idx];
            acc += y;
            buf[*idx] = x + y * feedback;
            *idx += 1;
            if *idx >= buf.len() {
                *idx = 0;
            }
        }

        let wet = acc / buffers.len() as f32;
        let y = dry_gain * x + wet_gain * wet;
        *sample = y.clamp(-1.0, 1.0);
    }
}
