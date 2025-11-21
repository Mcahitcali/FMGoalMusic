use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use crossbeam_channel::{unbounded, Receiver, Sender, TryRecvError};
use dirs::config_dir;
use image::DynamicImage;
use parking_lot::Mutex;
use rand::seq::SliceRandom;

use crate::audio::AudioManager;
use crate::audio_converter;
use crate::capture::{CaptureManager, CaptureRegion};
use crate::config::{Config, MusicEntry as ConfigMusicEntry, SelectedTeam};
use crate::detection::i18n::{I18nPhrases, Language};
use crate::ocr::text_extraction;
use crate::ocr::OcrManager;
use crate::slug::slugify;
use crate::stadium_audio::{
    ensure_stadium_wav_for_window, ensure_windowed_wav_for_offset, StadiumProfile,
    MAX_STADIUM_WINDOW_MS,
};
use crate::state::{AppState, MusicEntry, ProcessState};
use crate::team_assets;
use crate::team_matcher::TeamMatcher;
use crate::teams::{Team, TeamDatabase};
use crate::update_checker::{self, UpdateCheckResult};
use crate::utils::Debouncer;
use tracing::{error, info, warn};
use xcap::Monitor;

#[derive(Clone, Debug)]
pub struct MonitorSummary {
    pub index: usize,
    pub label: String,
}

fn format_time_mmss(ms: u64) -> String {
    let seconds = ms / 1_000;
    let minutes = seconds / 60;
    let secs = seconds % 60;
    format!("{}:{:02}", minutes, secs)
}

const DEFAULT_BENCH_FRAMES: usize = 500;
const AUDIO_FADE_MS: u64 = 200;

enum DetectionCommand {
    Stop,
    StopAudio,
}

#[derive(Clone)]
pub struct GuiController {
    inner: Arc<ControllerInner>,
}

struct ControllerInner {
    state: Arc<Mutex<AppState>>,
    team_database: Mutex<Option<TeamDatabase>>,
    detection_thread: Mutex<Option<thread::JoinHandle<()>>>,
    detection_cmd_tx: Mutex<Option<Sender<DetectionCommand>>>,
}

impl GuiController {
    pub fn new() -> Result<Self> {
        let state = Arc::new(Mutex::new(AppState::default()));
        let team_database = TeamDatabase::load().ok();

        if let Some(ref db) = team_database {
            if let Err(err) = team_assets::ensure_default_team_logos(db) {
                warn!("[logo] Failed to prepare default team logos: {err:#}");
            }
        }

        if let Ok(config) = Config::load() {
            apply_config(&state, &config);
        }

        Ok(Self {
            inner: Arc::new(ControllerInner {
                state,
                team_database: Mutex::new(team_database),
                detection_thread: Mutex::new(None),
                detection_cmd_tx: Mutex::new(None),
            }),
        })
    }

    pub fn set_goal_music_start_offset(&self, index: usize, offset_ms: u64) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            if index >= state.music_list.len() {
                return Ok(());
            }
            state.sync_goal_music_start_offsets();
            if let Some(slot) = state.goal_music_start_offsets.get_mut(index) {
                *slot = offset_ms;
            }
            state.status_message = format!(
                "Track #{} start offset set to {}",
                index + 1,
                format_time_mmss(offset_ms)
            );
        }

        self.save_config()
    }

    pub fn set_ambiance_start_offset_ms(&self, offset_ms: u64) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.ambiance_start_offset_ms = offset_ms;
            state.status_message = format!(
                "Ambiance start offset set to {}",
                format_time_mmss(state.ambiance_start_offset_ms)
            );
        }
        self.save_config()
    }

    pub fn set_stadium_intensity(&self, intensity: f32) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            let clamped = intensity.clamp(0.0, 2.0);
            state.stadium_intensity = clamped;
            state.status_message =
                format!("Stadium intensity set to {}%", (clamped * 100.0).round());
        }
        self.save_config()
    }

    pub fn set_stadium_effect_enabled(&self, enabled: bool) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.stadium_effect_enabled = enabled;
            state.status_message = if enabled {
                "Stadium effect enabled".to_string()
            } else {
                "Stadium effect disabled".to_string()
            };
        }
        self.save_config()
    }

    pub fn set_stadium_preset(&self, preset: crate::stadium_audio::StadiumPreset) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.stadium_preset = preset;
            state.status_message = format!("Stadium preset set to {}", preset.display_name());
        }
        self.save_config()
    }

    pub fn get_all_stadium_presets() -> Vec<(crate::stadium_audio::StadiumPreset, String)> {
        crate::stadium_audio::StadiumPreset::all()
            .into_iter()
            .map(|p| (p, p.display_name().to_string()))
            .collect()
    }

    pub fn state(&self) -> Arc<Mutex<AppState>> {
        Arc::clone(&self.inner.state)
    }

    pub fn team_database(&self) -> Option<TeamDatabase> {
        self.inner.team_database.lock().clone()
    }

    pub fn status_message(&self) -> String {
        self.inner.state.lock().status_message.clone()
    }

    pub fn monitor_summaries(&self) -> Vec<MonitorSummary> {
        match Monitor::all() {
            Ok(monitors) if !monitors.is_empty() => monitors
                .into_iter()
                .enumerate()
                .map(|(idx, monitor)| {
                    let width = monitor.width().unwrap_or(0);
                    let height = monitor.height().unwrap_or(0);
                    let name = monitor.name().unwrap_or_else(|_| "Unknown".to_string());
                    MonitorSummary {
                        index: idx,
                        label: format!("Display {} · {}x{} ({})", idx + 1, width, height, name),
                    }
                })
                .collect(),
            _ => vec![MonitorSummary {
                index: 0,
                label: "Display 1".to_string(),
            }],
        }
    }

    fn shutdown_detection_runtime(&self) {
        if let Some(tx) = self.inner.detection_cmd_tx.lock().take() {
            let _ = tx.send(DetectionCommand::Stop);
        }
        if let Some(handle) = self.inner.detection_thread.lock().take() {
            let _ = handle.join();
        }
    }

    fn mark_start_failure(&self, message: impl Into<String>) {
        let mut state = self.inner.state.lock();
        state.process_state = ProcessState::Stopped;
        state.status_message = message.into();
    }

    pub fn capture_preview(&self) -> Result<PathBuf> {
        let (region, monitor_index, generation) = {
            let state = self.inner.state.lock();
            (
                state.capture_region,
                state.selected_monitor_index,
                state.preview_generation,
            )
        };

        let mut capture_manager =
            CaptureManager::new(CaptureRegion::from_array(region), monitor_index)
                .map_err(|err| anyhow!("Preview capture init failed: {err}"))?;
        let image = capture_manager
            .capture_region()
            .map_err(|err| anyhow!("Failed to capture preview: {err}"))?;

        // Use generation counter in filename to bust cache
        let new_generation = generation.wrapping_add(1);
        let preview_path = preview_image_path_with_generation(new_generation)?;

        DynamicImage::ImageRgba8(image)
            .save(&preview_path)
            .map_err(|err| anyhow!("Failed to save preview: {err}"))?;

        // Clean up old preview files
        if let Ok(old_path) = preview_image_path_with_generation(generation) {
            let _ = fs::remove_file(old_path); // Ignore errors if file doesn't exist
        }
        // Also clean up the one before that (in case of rapid clicks)
        if generation > 0 {
            if let Ok(old_path) = preview_image_path_with_generation(generation - 1) {
                let _ = fs::remove_file(old_path);
            }
        }

        {
            let mut state = self.inner.state.lock();
            state.preview_image_path = Some(preview_path.clone());
            state.preview_generation = new_generation;
            state.status_message = "Capture preview updated".into();
        }

        Ok(preview_path)
    }

    pub fn capture_fullscreen_for_selection(&self) -> Result<RegionCapture> {
        let selected_monitor = {
            let state = self.inner.state.lock();
            state.selected_monitor_index
        };

        let monitors =
            Monitor::all().map_err(|err| anyhow!("Failed to enumerate monitors: {err}"))?;
        if monitors.is_empty() {
            return Err(anyhow!("No monitors detected"));
        }

        let monitor = monitors
            .into_iter()
            .nth(selected_monitor)
            .or_else(|| Monitor::all().ok()?.into_iter().next())
            .ok_or_else(|| anyhow!("Unable to acquire monitor handle"))?;

        let logical_w = monitor.width().unwrap_or(0);
        let logical_h = monitor.height().unwrap_or(0);
        let image = monitor
            .capture_image()
            .map_err(|err| anyhow!("Failed to capture screen: {err}"))?;
        let physical_w = image.width();
        let physical_h = image.height();
        let device_scale = if logical_w > 0 {
            physical_w as f32 / logical_w as f32
        } else {
            1.0
        };

        let path = region_selection_image_path()?;
        DynamicImage::ImageRgba8(image)
            .save(&path)
            .map_err(|err| anyhow!("Failed to save capture snapshot: {err}"))?;

        Ok(RegionCapture {
            image_path: path,
            physical_size: (physical_w, physical_h),
            logical_size: (logical_w, logical_h),
            device_scale,
        })
    }

    pub fn add_music_file(&self, path: PathBuf) -> Result<()> {
        let final_path = audio_converter::convert_to_wav(&path)
            .map_err(|err| anyhow!("failed to convert audio {}: {err}", path.display()))?;

        let name = final_path
            .file_stem()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Unknown".to_string());

        {
            let mut state = self.inner.state.lock();
            state.music_list.push(MusicEntry {
                name,
                path: final_path,
                shortcut: None,
            });
            state.goal_music_start_offsets.push(0);
            state.selected_music_index = Some(state.music_list.len().saturating_sub(1));
            state.status_message = "Music file added".to_string();
        }

        self.save_config()?;
        Ok(())
    }

    pub fn remove_music(&self, index: usize) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            if index < state.music_list.len() {
                state.music_list.remove(index);
                if index < state.goal_music_start_offsets.len() {
                    state.goal_music_start_offsets.remove(index);
                }
                if state.selected_music_index == Some(index) {
                    state.selected_music_index = None;
                } else if let Some(sel) = state.selected_music_index {
                    if index < sel {
                        state.selected_music_index = Some(sel - 1);
                    }
                }
                state.goal_music_indices.retain(|&i| i != index);
                for idx_ref in &mut state.goal_music_indices {
                    if *idx_ref > index {
                        *idx_ref -= 1;
                    }
                }
                if let Some(last) = state.last_played_music_index {
                    if last == index {
                        state.last_played_music_index = None;
                    } else if last > index {
                        state.last_played_music_index = Some(last - 1);
                    }
                }
                state.status_message = "Music entry removed".to_string();
            }
        }

        self.save_config()?;
        Ok(())
    }

    pub fn select_music(&self, index: Option<usize>) {
        let mut state = self.inner.state.lock();
        state.selected_music_index = index;
        state.status_message = match index {
            Some(idx) => format!("Selected music #{idx}"),
            None => "No music selected".to_string(),
        };
    }

    pub fn set_goal_playlist_membership(&self, index: usize, in_playlist: bool) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            if index >= state.music_list.len() {
                return Ok(());
            }

            if in_playlist {
                if !state.goal_music_indices.contains(&index) {
                    state.goal_music_indices.push(index);
                }
                state.status_message = format!("Added track #{} to goal playlist", index + 1);
            } else {
                state.goal_music_indices.retain(|&i| i != index);
                if let Some(last) = state.last_played_music_index {
                    if last == index {
                        state.last_played_music_index = None;
                    }
                }
                state.status_message = format!("Removed track #{} from goal playlist", index + 1);
            }
        }

        self.save_config()?;
        Ok(())
    }

    pub fn set_league(&self, league: Option<String>) {
        {
            let mut state = self.inner.state.lock();
            if league.is_none() {
                state.selected_team = None;
            }
        }

        if let Some(team_db) = self.team_database() {
            let mut data = self.inner.state.lock();
            if let Some(league_name) = league {
                if !team_db.get_leagues().contains(&league_name) {
                    data.status_message = format!("League '{league_name}' not found");
                } else {
                    if let Some(selected) = data
                        .selected_team
                        .as_mut()
                        .filter(|team| team.league != league_name)
                    {
                        selected.league = league_name.clone();
                        selected.team_key.clear();
                    }
                    data.status_message = format!("League set to {league_name}");
                }
            } else {
                data.status_message = "Cleared league selection".to_string();
            }
        }
    }

    pub fn select_team(&self, league: &str, team_key: &str) -> Result<()> {
        let team_db = self
            .team_database()
            .ok_or_else(|| anyhow::anyhow!("team database not available"))?;

        let team = team_db
            .find_team(league, team_key)
            .ok_or_else(|| anyhow::anyhow!("team not found in database"))?;

        {
            let mut state = self.inner.state.lock();
            state.selected_team = Some(SelectedTeam {
                league: league.to_string(),
                team_key: team_key.to_string(),
                display_name: team.display_name.clone(),
            });
            state.status_message = format!("Selected team {}", team.display_name);
        }

        self.save_config()?;
        Ok(())
    }

    pub fn add_custom_team(
        &self,
        league_name: String,
        team_name: String,
        variations: Vec<String>,
        allow_create_league: bool,
        logo_path: Option<PathBuf>,
    ) -> Result<SelectedTeam> {
        let mut guard = self.inner.team_database.lock();
        let db = guard
            .as_mut()
            .ok_or_else(|| anyhow!("team database not available"))?;

        if !db.has_league(&league_name) {
            if allow_create_league {
                db.add_league(league_name.clone()).map_err(|e| anyhow!(e))?;
            } else {
                return Err(anyhow!("League '{league_name}' not found"));
            }
        }

        let team_key = slugify(&team_name);
        let team = Team {
            display_name: team_name.clone(),
            variations,
            is_custom: true,    // Mark as user-created team
            is_modified: false, // Not applicable for new custom teams
        };

        db.add_team(league_name.clone(), team_key.clone(), team)
            .map_err(|e| anyhow!(e))?;
        db.save()
            .map_err(|err| anyhow!("failed to save team database: {err}"))?;

        if let Some(path) = logo_path {
            self.save_team_logo(&league_name, &team_key, &path)?;
        }

        let selected_team = SelectedTeam {
            league: league_name.clone(),
            team_key: team_key.clone(),
            display_name: team_name.clone(),
        };

        {
            let mut state = self.inner.state.lock();
            state.selected_team = Some(selected_team.clone());
            state.status_message = format!("Added {team_name} to {league_name}");
        }

        self.save_config()?;
        Ok(selected_team)
    }

    fn save_team_logo(
        &self,
        league_name: &str,
        team_key: &str,
        source_path: &PathBuf,
    ) -> Result<()> {
        if !source_path.exists() {
            return Err(anyhow!(format!(
                "Logo file does not exist: {}",
                source_path.display()
            )));
        }

        let extension_valid = source_path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("png"))
            .unwrap_or(false);

        if !extension_valid {
            return Err(anyhow!("Team logo must be a PNG file"));
        }

        let base_dir = config_dir()
            .ok_or_else(|| anyhow!("Could not determine user config directory"))?
            .join("FMGoalMusic")
            .join("teams")
            .join(league_name);

        fs::create_dir_all(&base_dir)
            .with_context(|| format!("Failed to create logo directory: {}", base_dir.display()))?;

        let target_path = base_dir.join(format!("{}.png", team_key));

        fs::copy(source_path, &target_path).with_context(|| {
            format!(
                "Failed to copy logo from {} to {}",
                source_path.display(),
                target_path.display()
            )
        })?;

        info!(
            "[logo] Saved custom team logo for {} ({}) to {}",
            team_key,
            league_name,
            target_path.display()
        );

        Ok(())
    }

    /// Update an existing team (edit functionality)
    pub fn update_team(
        &self,
        league_name: String,
        old_team_key: String,
        new_team_name: String,
        new_variations: Vec<String>,
        new_logo_path: Option<PathBuf>,
    ) -> Result<()> {
        let mut guard = self.inner.team_database.lock();
        let db = guard
            .as_mut()
            .ok_or_else(|| anyhow!("team database not available"))?;

        // Get the current team to check if it's custom or modified
        let current_team = db
            .find_team(&league_name, &old_team_key)
            .ok_or_else(|| anyhow!("Team not found"))?;

        let new_team_key = slugify(&new_team_name);

        // Create updated team, preserving or setting the appropriate flags
        let updated_team = Team {
            display_name: new_team_name.clone(),
            variations: new_variations,
            is_custom: current_team.is_custom,
            is_modified: if current_team.is_custom {
                false // Custom teams can't be "modified"
            } else {
                true // Built-in teams become modified when edited
            },
        };

        // Update the team in database
        db.update_team(&league_name, &old_team_key, updated_team, &new_team_key)
            .map_err(|e| anyhow!(e))?;

        // Handle logo updates
        if let Some(path) = new_logo_path {
            // Save new logo
            self.save_team_logo(&league_name, &new_team_key, &path)?;
        } else if old_team_key != new_team_key {
            // Team name changed - rename existing logo if it exists
            self.rename_team_logo(&league_name, &old_team_key, &new_team_key)?;
        }

        // Save database
        db.save()
            .map_err(|err| anyhow!("failed to save team database: {err}"))?;

        // Update selected team if we just edited the currently selected team
        {
            let mut state = self.inner.state.lock();
            if let Some(ref selected) = state.selected_team {
                if selected.league == league_name && selected.team_key == old_team_key {
                    state.selected_team = Some(SelectedTeam {
                        league: league_name.clone(),
                        team_key: new_team_key.clone(),
                        display_name: new_team_name.clone(),
                    });
                }
            }
            state.status_message = format!("Updated team: {}", new_team_name);
        }

        self.save_config()?;
        Ok(())
    }

    /// Delete a custom team
    pub fn delete_team(&self, league_name: String, team_key: String) -> Result<()> {
        let mut guard = self.inner.team_database.lock();
        let db = guard
            .as_mut()
            .ok_or_else(|| anyhow!("team database not available"))?;

        // Remove team (this will fail if it's not custom)
        db.remove_team(&league_name, &team_key)
            .map_err(|e| anyhow!(e))?;

        // Delete logo if exists
        self.delete_team_logo(&league_name, &team_key)?;

        // Save database
        db.save()
            .map_err(|err| anyhow!("failed to save team database: {err}"))?;

        // Clear selection if we just deleted the currently selected team
        {
            let mut state = self.inner.state.lock();
            if let Some(ref selected) = state.selected_team {
                if selected.league == league_name && selected.team_key == team_key {
                    state.selected_team = None;
                }
            }
            state.status_message = format!("Deleted custom team");
        }

        self.save_config()?;
        Ok(())
    }

    /// Restore a modified built-in team to its default state
    pub fn restore_team(&self, league_name: String, team_key: String) -> Result<()> {
        let mut guard = self.inner.team_database.lock();
        let db = guard
            .as_mut()
            .ok_or_else(|| anyhow!("team database not available"))?;

        // Restore to default and get the final key under which the team is stored.
        let final_key = db
            .restore_team_to_default(&league_name, &team_key)
            .map_err(|e| anyhow!(e))?;

        // Preserve any existing custom logo file by renaming it if the
        // team's key changed during restore. This keeps the logo associated
        // with the restored team instead of leaving it orphaned under the
        // old key.
        if final_key != team_key {
            if let Err(err) = self.rename_team_logo(&league_name, &team_key, &final_key) {
                tracing::error!(
                    "[logo] Failed to rename logo when restoring team {} in {}: {err}",
                    team_key,
                    league_name
                );
            }
        }

        // Save database
        db.save()
            .map_err(|err| anyhow!("failed to save team database: {err}"))?;

        // Update status
        {
            let mut state = self.inner.state.lock();
            state.status_message = format!("Restored team to default");
        }

        Ok(())
    }

    /// Rename a team logo file when team name changes
    fn rename_team_logo(
        &self,
        league_name: &str,
        old_team_key: &str,
        new_team_key: &str,
    ) -> Result<()> {
        let base_dir = config_dir()
            .ok_or_else(|| anyhow!("Could not determine user config directory"))?
            .join("FMGoalMusic")
            .join("teams")
            .join(league_name);

        let old_path = base_dir.join(format!("{}.png", old_team_key));
        let new_path = base_dir.join(format!("{}.png", new_team_key));

        // Only rename if old logo exists
        if old_path.exists() {
            fs::rename(&old_path, &new_path).with_context(|| {
                format!(
                    "Failed to rename logo from {} to {}",
                    old_path.display(),
                    new_path.display()
                )
            })?;
            info!(
                "[logo] Renamed team logo: {} -> {}",
                old_team_key, new_team_key
            );
        }

        Ok(())
    }

    /// Delete a team logo file
    fn delete_team_logo(&self, league_name: &str, team_key: &str) -> Result<()> {
        let logo_path = config_dir()
            .ok_or_else(|| anyhow!("Could not determine user config directory"))?
            .join("FMGoalMusic")
            .join("teams")
            .join(league_name)
            .join(format!("{}.png", team_key));

        // Only delete if exists
        if logo_path.exists() {
            fs::remove_file(&logo_path)
                .with_context(|| format!("Failed to delete logo: {}", logo_path.display()))?;
            info!("[logo] Deleted team logo: {}", team_key);
        }

        Ok(())
    }

    /// Check if a team is custom (user-created)
    pub fn is_team_custom(&self, league_name: &str, team_key: &str) -> bool {
        let guard = self.inner.team_database.lock();
        guard
            .as_ref()
            .map(|db| db.is_team_custom(league_name, team_key))
            .unwrap_or(false)
    }

    /// Check if a team is modified (built-in team that was edited)
    pub fn is_team_modified(&self, league_name: &str, team_key: &str) -> bool {
        let guard = self.inner.team_database.lock();
        guard
            .as_ref()
            .map(|db| db.is_team_modified(league_name, team_key))
            .unwrap_or(false)
    }

    /// Get team info (display name and variations) for a specific team
    pub fn get_team_info(
        &self,
        league_name: &str,
        team_key: &str,
    ) -> Option<(String, Vec<String>)> {
        let guard = self.inner.team_database.lock();
        guard.as_ref().and_then(|db| {
            db.find_team(league_name, team_key)
                .map(|team| (team.display_name, team.variations))
        })
    }

    pub fn clear_team_selection(&self) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.selected_team = None;
            state.status_message = "Team selection cleared".to_string();
        }
        self.save_config()?;
        Ok(())
    }

    pub fn update_capture_region(&self, region: [u32; 4]) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.capture_region = region;
            state.status_message = format!(
                "Capture region set to [{}, {}, {}, {}]",
                region[0], region[1], region[2], region[3]
            );
        }
        self.save_config()?;
        Ok(())
    }

    pub fn set_monitor_index(&self, index: usize) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.selected_monitor_index = index;
            state.status_message = format!("Monitor set to {}", index + 1);
        }
        self.save_config()?;
        Ok(())
    }

    pub fn set_status(&self, message: impl Into<String>) {
        let mut state = self.inner.state.lock();
        state.status_message = message.into();
    }

    pub fn config_file_path(&self) -> Option<PathBuf> {
        Config::config_path().ok()
    }

    pub fn logs_directory(&self) -> Option<PathBuf> {
        config_dir().map(|dir| dir.join("FMGoalMusic").join("logs"))
    }

    pub fn start_monitoring(&self) -> Result<()> {
        self.shutdown_detection_runtime();

        let setup = {
            let mut state = self.inner.state.lock();
            if state.process_state.is_running() {
                drop(state);
                self.set_status("Detection already running");
                return Ok(());
            }

            state
                .validate_region()
                .map_err(|err| anyhow!(err.to_string()))?;
            state
                .validate_music_selection()
                .map_err(|err| anyhow!(err.to_string()))?;

            // Ensure per-track offsets are in sync with the music list
            state.sync_goal_music_start_offsets();

            let playlist_indices = state.goal_playlist_indices();
            if playlist_indices.is_empty() {
                return Err(anyhow!(
                    "Select at least one music file before starting detection"
                ));
            }

            let playlist_entries: Vec<MusicEntry> = playlist_indices
                .iter()
                .filter_map(|&idx| state.music_list.get(idx).cloned())
                .collect();

            DetectionSetup {
                playlist_indices,
                playlist_entries,
                capture_region: state.capture_region,
                monitor_index: state.selected_monitor_index,
                ocr_threshold: state.ocr_threshold,
                enable_morph_open: state.enable_morph_open,
                debounce_ms: state.debounce_ms,
                selected_team: state.selected_team.clone(),
                music_volume: state.music_volume,
                ambiance_volume: state.ambiance_volume,
                ambiance_path: state.goal_ambiance_path.clone(),
                ambiance_enabled: state.ambiance_enabled,
                music_length_ms: state.music_length_ms,
                ambiance_length_ms: state.ambiance_length_ms,
                stadium_effect_enabled: state.stadium_effect_enabled,
                stadium_intensity: state.stadium_intensity,
                goal_music_start_offsets: state.goal_music_start_offsets.clone(),
                ambiance_start_offset_ms: state.ambiance_start_offset_ms,
                custom_goal_phrases: state.custom_goal_phrases.clone(),
                selected_language: state.selected_language,
            }
        };

        let mut music_bytes_list: Vec<Arc<Vec<u8>>> = Vec::new();
        for (pos, entry) in setup.playlist_entries.iter().enumerate() {
            let mut src_path = entry.path.clone();

            if let Some(&original_idx) = setup.playlist_indices.get(pos) {
                let start_offset_ms = setup
                    .goal_music_start_offsets
                    .get(original_idx)
                    .copied()
                    .unwrap_or(0);
                let window_ms = setup.music_length_ms;

                if setup.stadium_effect_enabled {
                    match ensure_stadium_wav_for_window(
                        &entry.path,
                        start_offset_ms,
                        window_ms,
                        StadiumProfile::GoalMusic,
                        setup.stadium_intensity,
                    ) {
                        Ok(processed_path) => {
                            src_path = processed_path;
                        }
                        Err(err) => {
                            warn!(
                                "Stadium processing failed for '{}': {err}. Falling back to raw windowed audio.",
                                entry.path.display()
                            );
                        }
                    }
                } else if window_ms > 0 {
                    match ensure_windowed_wav_for_offset(&entry.path, start_offset_ms, window_ms) {
                        Ok(windowed_path) => {
                            src_path = windowed_path;
                        }
                        Err(err) => {
                            warn!(
                                "Windowing failed for '{}': {err}. Falling back to raw audio.",
                                entry.path.display()
                            );
                        }
                    }
                }
            }

            let bytes = match fs::read(&src_path)
                .with_context(|| format!("Failed to read audio {}", src_path.display()))
            {
                Ok(bytes) => bytes,
                Err(err) => {
                    self.mark_start_failure(format!("{err:#}"));
                    return Err(err);
                }
            };
            music_bytes_list.push(Arc::new(bytes));
        }

        let ambiance_bytes = if setup.ambiance_enabled {
            if let Some(ref path_str) = setup.ambiance_path {
                let mut src_path = PathBuf::from(path_str);

                if setup.stadium_effect_enabled {
                    match ensure_stadium_wav_for_window(
                        Path::new(path_str),
                        setup.ambiance_start_offset_ms,
                        setup.ambiance_length_ms,
                        StadiumProfile::Ambiance,
                        setup.stadium_intensity,
                    ) {
                        Ok(processed_path) => {
                            src_path = processed_path;
                        }
                        Err(err) => {
                            warn!(
                                "Stadium processing failed for ambiance '{}': {err}. Falling back to raw windowed audio.",
                                path_str
                            );
                        }
                    }
                } else if setup.ambiance_length_ms > 0 {
                    match ensure_windowed_wav_for_offset(
                        Path::new(path_str),
                        setup.ambiance_start_offset_ms,
                        setup.ambiance_length_ms,
                    ) {
                        Ok(windowed_path) => {
                            src_path = windowed_path;
                        }
                        Err(err) => {
                            warn!(
                                "Windowing failed for ambiance '{}': {err}. Falling back to raw audio.",
                                path_str
                            );
                        }
                    }
                }

                match fs::read(&src_path)
                    .with_context(|| format!("Failed to read ambiance {}", src_path.display()))
                {
                    Ok(bytes) => Some(Arc::new(bytes)),
                    Err(err) => {
                        self.mark_start_failure(format!("{err:#}"));
                        return Err(err);
                    }
                }
            } else {
                None
            }
        } else {
            None
        };

        let team_profile = setup.selected_team.as_ref().and_then(|team| {
            self.team_database()
                .and_then(|db| db.find_team(&team.league, &team.team_key))
        });

        let track_name = if setup.playlist_entries.len() == 1 {
            setup
                .playlist_entries
                .get(0)
                .map(|e| e.name.clone())
                .unwrap_or_else(|| "Unknown track".to_string())
        } else {
            format!("{} tracks (random playlist)", setup.playlist_entries.len())
        };

        {
            let mut state = self.inner.state.lock();
            state.process_state = ProcessState::Running {
                since: Instant::now(),
            };
            state.detection_count = 0;
            state.status_message = format!("Monitoring goals — will play '{}'", track_name);
        }

        let (cmd_tx, cmd_rx) = unbounded();
        {
            let mut tx_slot = self.inner.detection_cmd_tx.lock();
            *tx_slot = Some(cmd_tx);
        }

        let state_arc = Arc::clone(&self.inner.state);
        let handle = thread::spawn(move || {
            if let Err(err) = run_detection_loop(
                state_arc,
                cmd_rx,
                setup,
                music_bytes_list,
                ambiance_bytes,
                team_profile,
            ) {
                error!("Detection loop exited with error: {err:#}");
            }
        });

        let mut thread_slot = self.inner.detection_thread.lock();
        *thread_slot = Some(handle);

        Ok(())
    }

    pub fn stop_monitoring(&self) -> Result<()> {
        self.shutdown_detection_runtime();
        let mut state = self.inner.state.lock();
        state.process_state = ProcessState::Stopped;
        state.status_message = "Monitoring stopped".to_string();
        Ok(())
    }

    /// Stop currently playing goal celebration music without stopping monitoring
    pub fn stop_goal_music(&self) -> Result<()> {
        if let Some(tx) = self.inner.detection_cmd_tx.lock().as_ref() {
            tx.send(DetectionCommand::StopAudio)
                .map_err(|e| anyhow::anyhow!("Failed to send stop audio command: {}", e))?;
            let mut state = self.inner.state.lock();
            state.status_message = "Goal music stopped".to_string();
        }
        Ok(())
    }

    pub fn set_ambiance_enabled(&self, enabled: bool) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.ambiance_enabled = enabled;
            state.status_message = if enabled {
                "Ambiance enabled".to_string()
            } else {
                "Ambiance disabled".to_string()
            };
        }
        self.save_config()
    }

    pub fn set_goal_ambiance_path(&self, path: Option<PathBuf>) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.goal_ambiance_path = path.as_ref().map(|p| p.to_string_lossy().to_string());
            state.status_message = match &state.goal_ambiance_path {
                Some(p) => format!("Ambiance sound set to {}", p),
                None => "Ambiance sound cleared".to_string(),
            };
        }
        self.save_config()
    }

    pub fn set_music_volume(&self, volume: f32) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.music_volume = volume.clamp(0.0, 1.0);
            state.status_message = format!(
                "Music volume set to {}%",
                (state.music_volume * 100.0).round()
            );
        }
        self.save_config()
    }

    pub fn set_ambiance_volume(&self, volume: f32) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.ambiance_volume = volume.clamp(0.0, 1.0);
            state.status_message = format!(
                "Ambiance volume set to {}%",
                (state.ambiance_volume * 100.0).round()
            );
        }
        self.save_config()
    }

    pub fn set_music_length_ms(&self, length_ms: u64) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.music_length_ms = length_ms.clamp(1_000, 120_000);
            state.status_message = format!(
                "Music playback length set to {}s",
                state.music_length_ms / 1000
            );
        }
        self.save_config()
    }

    pub fn set_ambiance_length_ms(&self, length_ms: u64) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.ambiance_length_ms = length_ms.clamp(1_000, 120_000);
            state.status_message = format!(
                "Ambiance playback length set to {}s",
                state.ambiance_length_ms / 1000
            );
        }
        self.save_config()
    }

    pub fn set_ocr_threshold(&self, value: i16) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            let clamped = value.clamp(0, 255) as u8;
            state.ocr_threshold = clamped;
            if clamped == 0 {
                state.status_message = "OCR threshold set to Auto (Otsu)".to_string();
            } else {
                state.status_message = format!("OCR threshold set to {}", clamped);
            }
        }
        self.save_config()
    }

    pub fn adjust_ocr_threshold(&self, delta: i16) -> Result<()> {
        let current = { self.inner.state.lock().ocr_threshold };
        self.set_ocr_threshold(current as i16 + delta)
    }

    pub fn set_debounce_ms(&self, debounce_ms: u64) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.debounce_ms = debounce_ms.clamp(100, 60_000);
            state.status_message = format!("Debounce set to {} ms", state.debounce_ms);
        }
        self.save_config()
    }

    pub fn adjust_debounce_ms(&self, delta: i64) -> Result<()> {
        let current = { self.inner.state.lock().debounce_ms };
        let new_val = (current as i64 + delta).clamp(100, 60_000) as u64;
        self.set_debounce_ms(new_val)
    }

    pub fn set_morph_open(&self, enabled: bool) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.enable_morph_open = enabled;
            state.status_message = if enabled {
                "Morphological opening enabled".to_string()
            } else {
                "Morphological opening disabled".to_string()
            };
        }
        self.save_config()
    }

    pub fn set_auto_check_updates(&self, enabled: bool) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.auto_check_updates = enabled;
            state.status_message = if enabled {
                "Will check for updates on startup".to_string()
            } else {
                "Auto update checks disabled".to_string()
            };
        }
        self.save_config()
    }

    pub fn adjust_capture_region(&self, index: usize, delta: i32) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            if let Some(value) = state.capture_region.get_mut(index) {
                let min_value = if index >= 2 { 1 } else { 0 };
                let new_value = (*value as i64 + delta as i64).max(min_value as i64) as u32;
                *value = new_value;
                state.status_message = format!(
                    "Capture region updated to [{}, {}, {}, {}]",
                    state.capture_region[0],
                    state.capture_region[1],
                    state.capture_region[2],
                    state.capture_region[3]
                );
            }
        }
        self.save_config()
    }

    pub fn reset_capture_region(&self, region: [u32; 4]) -> Result<()> {
        self.update_capture_region(region)
    }

    pub fn set_selected_language(&self, language: Language) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state.selected_language = language;
            state.status_message = format!("Language set to {}", language.name());
        }
        self.save_config()
    }

    pub fn get_available_languages() -> Vec<(Language, String)> {
        vec![
            (Language::English, Language::English.name().to_string()),
            (Language::Turkish, Language::Turkish.name().to_string()),
            (Language::Spanish, Language::Spanish.name().to_string()),
            (Language::French, Language::French.name().to_string()),
            (Language::German, Language::German.name().to_string()),
            (Language::Italian, Language::Italian.name().to_string()),
            (
                Language::Portuguese,
                Language::Portuguese.name().to_string(),
            ),
        ]
    }

    pub fn add_custom_goal_phrase(&self, phrase: String) -> Result<()> {
        // Validate phrase
        let trimmed = phrase.trim();
        if trimmed.is_empty() {
            return Err(anyhow!("Phrase cannot be empty"));
        }
        if trimmed.len() > 100 {
            return Err(anyhow!("Phrase too long (max 100 characters)"));
        }

        {
            let mut state = self.inner.state.lock();
            // Check if phrase already exists
            if state
                .custom_goal_phrases
                .iter()
                .any(|p| p.eq_ignore_ascii_case(trimmed))
            {
                return Err(anyhow!("Phrase already exists"));
            }
            state.custom_goal_phrases.push(trimmed.to_string());
            state.status_message = format!("Custom goal phrase added: '{}'", trimmed);
        }

        self.save_config()
    }

    pub fn remove_custom_goal_phrase(&self, phrase: &str) -> Result<()> {
        {
            let mut state = self.inner.state.lock();
            state
                .custom_goal_phrases
                .retain(|p| !p.eq_ignore_ascii_case(phrase));
            state.status_message = format!("Custom goal phrase removed: '{}'", phrase);
        }
        self.save_config()
    }

    pub fn get_custom_goal_phrases(&self) -> Vec<String> {
        self.inner.state.lock().custom_goal_phrases.clone()
    }

    pub fn check_for_updates(&self) {
        self.set_status("Checking for updates...");
        let state = Arc::clone(&self.inner.state);
        thread::spawn(move || {
            let result = update_checker::check_for_updates();
            let mut guard = state.lock();
            guard.status_message = match result {
                UpdateCheckResult::UpdateAvailable {
                    latest_version,
                    current_version,
                    ..
                } => format!("Update available: {current_version} → {latest_version}"),
                UpdateCheckResult::UpToDate { current_version } => {
                    format!("Up to date (v{current_version})")
                }
                UpdateCheckResult::Error { message } => {
                    format!("Update check failed: {message}")
                }
            };
        });
    }

    fn save_config(&self) -> Result<()> {
        let state = self.inner.state.lock();
        let config = Config {
            capture_region: state.capture_region,
            ocr_threshold: state.ocr_threshold,
            debounce_ms: state.debounce_ms,
            enable_morph_open: state.enable_morph_open,
            bench_frames: DEFAULT_BENCH_FRAMES,
            music_list: state
                .music_list
                .iter()
                .map(|entry| ConfigMusicEntry {
                    name: entry.name.clone(),
                    path: entry.path.to_string_lossy().to_string(),
                    shortcut: entry.shortcut.clone(),
                })
                .collect(),
            selected_music_index: state.selected_music_index,
            goal_music_indices: state.goal_music_indices.clone(),
            goal_music_start_offsets: state.goal_music_start_offsets.clone(),
            goal_ambiance_path: state.goal_ambiance_path.clone(),
            ambiance_enabled: state.ambiance_enabled,
            music_volume: state.music_volume,
            ambiance_volume: state.ambiance_volume,
            music_length_ms: state.music_length_ms,
            ambiance_length_ms: state.ambiance_length_ms,
            stadium_effect_enabled: state.stadium_effect_enabled,
            stadium_intensity: state.stadium_intensity,
            ambiance_start_offset_ms: state.ambiance_start_offset_ms,
            selected_team: state.selected_team.clone(),
            auto_check_updates: state.auto_check_updates,
            skipped_version: state.skipped_version.clone(),
            selected_monitor_index: state.selected_monitor_index,
            selected_language: state.selected_language,
            custom_goal_phrases: state.custom_goal_phrases.clone(),
            stadium_preset: state.stadium_preset,
        };
        drop(state);

        config
            .save()
            .map_err(|err| anyhow!("failed to save config: {err}"))
    }
}

fn apply_config(state: &Arc<Mutex<AppState>>, config: &Config) {
    let mut st = state.lock();
    st.capture_region = config.capture_region;
    st.ocr_threshold = config.ocr_threshold;
    st.debounce_ms = config.debounce_ms;
    st.enable_morph_open = config.enable_morph_open;
    st.music_list = config
        .music_list
        .iter()
        .map(|entry| MusicEntry {
            name: entry.name.clone(),
            path: PathBuf::from(&entry.path),
            shortcut: entry.shortcut.clone(),
        })
        .collect();
    st.selected_music_index = config.selected_music_index;
    st.goal_music_indices = config.goal_music_indices.clone();
    st.last_played_music_index = None;
    st.goal_music_start_offsets = config.goal_music_start_offsets.clone();
    st.goal_ambiance_path = config.goal_ambiance_path.clone();
    st.ambiance_enabled = config.ambiance_enabled;
    st.music_volume = config.music_volume;
    st.ambiance_volume = config.ambiance_volume;
    st.music_length_ms = config.music_length_ms;
    st.ambiance_length_ms = config.ambiance_length_ms;
    st.stadium_effect_enabled = config.stadium_effect_enabled;
    st.stadium_intensity = config.stadium_intensity;
    st.ambiance_start_offset_ms = config.ambiance_start_offset_ms;
    st.selected_team = config.selected_team.clone();
    st.auto_check_updates = config.auto_check_updates;
    st.skipped_version = config.skipped_version.clone();
    st.selected_monitor_index = config.selected_monitor_index;
    st.selected_language = config.selected_language;
    st.custom_goal_phrases = config.custom_goal_phrases.clone();
    st.stadium_preset = config.stadium_preset;
    st.sync_goal_music_start_offsets();
    st.status_message = "Ready".to_string();
    st.process_state = ProcessState::Stopped;
    st.preview_image_path = None;
}

struct DetectionSetup {
    playlist_indices: Vec<usize>,
    playlist_entries: Vec<MusicEntry>,
    capture_region: [u32; 4],
    monitor_index: usize,
    ocr_threshold: u8,
    enable_morph_open: bool,
    debounce_ms: u64,
    selected_team: Option<SelectedTeam>,
    music_volume: f32,
    ambiance_volume: f32,
    ambiance_path: Option<String>,
    ambiance_enabled: bool,
    music_length_ms: u64,
    ambiance_length_ms: u64,
    stadium_effect_enabled: bool,
    stadium_intensity: f32,
    goal_music_start_offsets: Vec<u64>,
    ambiance_start_offset_ms: u64,
    custom_goal_phrases: Vec<String>,
    selected_language: Language,
}

pub struct RegionCapture {
    pub image_path: PathBuf,
    pub physical_size: (u32, u32),
    pub logical_size: (u32, u32),
    pub device_scale: f32,
}

fn preview_image_path() -> Result<PathBuf> {
    let base = config_dir().ok_or_else(|| anyhow!("Unable to locate config directory"))?;
    let dir = base.join("FMGoalMusic").join("previews");
    fs::create_dir_all(&dir).context("Failed to create preview directory")?;
    Ok(dir.join("capture_preview.png"))
}

fn preview_image_path_with_generation(generation: u32) -> Result<PathBuf> {
    let base = config_dir().ok_or_else(|| anyhow!("Unable to locate config directory"))?;
    let dir = base.join("FMGoalMusic").join("previews");
    fs::create_dir_all(&dir).context("Failed to create preview directory")?;
    Ok(dir.join(format!("capture_preview_{}.png", generation)))
}

fn region_selection_image_path() -> Result<PathBuf> {
    let base = config_dir().ok_or_else(|| anyhow!("Unable to locate config directory"))?;
    let dir = base.join("FMGoalMusic").join("previews");
    fs::create_dir_all(&dir).context("Failed to create preview directory")?;
    Ok(dir.join("region_selection.png"))
}

fn contains_custom_goal_phrase(text: &str, phrases: &[String]) -> bool {
    if phrases.is_empty() {
        return false;
    }

    let normalized = text.to_lowercase();
    phrases.iter().any(|p| {
        let p_norm = p.to_lowercase();
        !p_norm.is_empty() && normalized.contains(&p_norm)
    })
}

fn run_detection_loop(
    state: Arc<Mutex<AppState>>,
    cmd_rx: Receiver<DetectionCommand>,
    setup: DetectionSetup,
    music_bytes_list: Vec<Arc<Vec<u8>>>,
    ambiance_bytes: Option<Arc<Vec<u8>>>,
    team_profile: Option<Team>,
) -> Result<()> {
    let DetectionSetup {
        playlist_indices,
        playlist_entries,
        capture_region,
        monitor_index,
        ocr_threshold,
        enable_morph_open,
        debounce_ms,
        selected_team,
        music_volume,
        ambiance_volume,
        ambiance_path: _,
        ambiance_enabled,
        music_length_ms,
        ambiance_length_ms,
        stadium_effect_enabled: _,
        stadium_intensity: _,
        goal_music_start_offsets: _,
        ambiance_start_offset_ms: _,
        custom_goal_phrases,
        selected_language,
    } = setup;

    if playlist_entries.is_empty() || playlist_indices.is_empty() || music_bytes_list.is_empty() {
        return Err(anyhow!("No goal music tracks available in playlist"));
    }

    let first_bytes = music_bytes_list
        .get(0)
        .cloned()
        .ok_or_else(|| anyhow!("No audio data for goal playlist"))?;

    let mut audio_manager = AudioManager::from_preloaded(first_bytes)
        .map_err(|err| anyhow!("Failed to initialize audio output: {err}"))?;
    audio_manager.set_volume(music_volume);

    let ambiance_manager = if ambiance_enabled {
        if let Some(bytes) = ambiance_bytes {
            let manager = AudioManager::from_preloaded(bytes)
                .map_err(|err| anyhow!("Failed to initialize ambiance audio: {err}"))?;
            manager.set_volume(ambiance_volume);
            Some(manager)
        } else {
            None
        }
    } else {
        None
    };

    let mut capture_manager =
        CaptureManager::new(CaptureRegion::from_array(capture_region), monitor_index)
            .map_err(|err| anyhow!("Failed to initialize capture manager: {err}"))?;

    let mut ocr_manager = OcrManager::new_with_options(ocr_threshold, enable_morph_open)
        .map_err(|err| anyhow!("Failed to initialize OCR manager: {err}"))?;

    let team_matcher = team_profile.as_ref().map(|team| TeamMatcher::new(team));
    if let Some(team) = &team_profile {
        info!("Team-specific monitoring enabled for {}", team.display_name);
    }

    let mut debouncer = Debouncer::new(debounce_ms.max(100));

    loop {
        match cmd_rx.try_recv() {
            Ok(DetectionCommand::Stop) => {
                audio_manager.stop();
                if let Some(ref ambiance) = ambiance_manager {
                    ambiance.stop();
                }
                let mut st = state.lock();
                st.process_state = ProcessState::Stopped;
                st.status_message = "Monitoring stopped".to_string();
                return Ok(());
            }
            Ok(DetectionCommand::StopAudio) => {
                audio_manager.stop();
                if let Some(ref ambiance) = ambiance_manager {
                    ambiance.stop();
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                let mut st = state.lock();
                st.process_state = ProcessState::Stopped;
                st.status_message = "Monitoring stopped".to_string();
                return Ok(());
            }
        }

        let image = match capture_manager.capture_region() {
            Ok(img) => img,
            Err(err) => {
                let mut st = state.lock();
                st.process_state = ProcessState::Stopped;
                st.status_message = format!("Capture error: {err}");
                return Err(anyhow!("Capture error: {err}"));
            }
        };

        // Run OCR once and apply detection rules in the following order
        // (for both team-selected and non-team modes):
        // 1) Language goal phrases (if any)
        // 2) Custom goal phrases (if any)
        // 3) Default GOL/GOAL FOR detection
        let text = match ocr_manager.get_text(&image) {
            Ok(t) => t,
            Err(err) => {
                warn!("OCR error: {err}");
                String::new()
            }
        };

        let i18n_phrases = I18nPhrases::new(selected_language);
        let has_language_phrases = !i18n_phrases.goal_phrases.is_empty();
        let has_custom_phrases = !custom_goal_phrases.is_empty();

        let mut goal_detected = false;

        if !text.is_empty() {
            // 1) Language phrases (if configured)
            if has_language_phrases && i18n_phrases.contains_goal_phrase(&text) {
                goal_detected = true;
            } else if has_custom_phrases && contains_custom_goal_phrase(&text, &custom_goal_phrases)
            {
                // 2) Custom phrases (if any)
                goal_detected = true;
            } else if text_extraction::contains_goal_text(&text) {
                // 3) Default GOL/GOAL FOR fallback
                goal_detected = true;
            }
        }

        let should_play = if let Some(matcher) = &team_matcher {
            if goal_detected && matcher.matches(&text) {
                info!("Goal detected for selected team from text: {}", text);
                true
            } else {
                false
            }
        } else {
            goal_detected
        };

        if should_play && debouncer.should_trigger() {
            if let Some(ref ambiance) = ambiance_manager {
                let result = if ambiance_length_ms > 0 {
                    ambiance.play_sound_with_fade_and_limit(AUDIO_FADE_MS, ambiance_length_ms)
                } else {
                    ambiance.play_sound_with_fade(AUDIO_FADE_MS)
                };
                if let Err(err) = result {
                    warn!("Failed to play ambiance: {err}");
                }
            }
            let playlist_len = playlist_indices.len();
            let chosen_pos = if playlist_len <= 1 {
                0
            } else {
                let last_played = {
                    let st = state.lock();
                    st.last_played_music_index
                };

                let mut positions: Vec<usize> = (0..playlist_len).collect();
                if let Some(last) = last_played {
                    positions.retain(|&pos| playlist_indices[pos] != last);
                    if positions.is_empty() {
                        positions = (0..playlist_len).collect();
                    }
                }

                let mut rng = rand::thread_rng();
                *positions.choose(&mut rng).unwrap_or(&0)
            };

            if let Some(bytes) = music_bytes_list.get(chosen_pos) {
                audio_manager.set_audio_data(Arc::clone(bytes));
            }

            let selected_name = playlist_entries
                .get(chosen_pos)
                .map(|e| e.name.clone())
                .unwrap_or_else(|| "Unknown track".to_string());

            let music_result = if music_length_ms > 0 {
                audio_manager.play_sound_with_fade_and_limit(AUDIO_FADE_MS, music_length_ms)
            } else {
                audio_manager.play_sound_with_fade(AUDIO_FADE_MS)
            };

            if let Err(err) = music_result {
                let mut st = state.lock();
                st.status_message = format!("Failed to play music: {err}");
            } else {
                let mut st = state.lock();
                st.detection_count += 1;
                if let Some(original_idx) = playlist_indices.get(chosen_pos) {
                    st.last_played_music_index = Some(*original_idx);
                }
                let ambiance_note = if ambiance_manager.is_some() {
                    " + crowd cheer"
                } else {
                    ""
                };
                st.status_message = format!(
                    "Goal detected! Played '{}'{} (total: {})",
                    selected_name, ambiance_note, st.detection_count
                );

                if let Some(team) = &selected_team {
                    info!(
                        "Goal #{} for {} ({}) detected",
                        st.detection_count, team.display_name, team.league
                    );
                }
            }
        }

        thread::sleep(Duration::from_millis(16));
    }
}
