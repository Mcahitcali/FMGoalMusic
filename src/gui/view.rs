use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use dirs::config_dir;
use gpui::prelude::FluentBuilder;
use gpui::{
    div, img, px, AnyElement, App, AppContext, Bounds, ClickEvent, Context, CursorStyle, Element,
    Entity, FocusHandle, Focusable, Image as GpuiImage, ImageFormat, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit,
    ParentElement, Pixels, Point, Render, SharedString, Styled, StyledImage, Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariant, ButtonVariants},
    input::{Input, InputState},
    scroll::ScrollbarAxis,
    select::{Select, SelectEvent, SelectItem, SelectState},
    slider::{Slider, SliderEvent, SliderState},
    switch::Switch,
    ActiveTheme, Disableable, Icon, IconName, IndexPath, Selectable, Sizable, Size, StyledExt,
};

use super::actions::{self, *};
use super::controller::{GuiController, RegionCapture};
use super::hotkeys::{ActionId, HotkeyConfig};
use super::state::AppTab;
use crate::audio::AudioManager;
use crate::stadium_audio::{
    ensure_stadium_wav_for_window,
    ensure_windowed_wav_for_offset,
    StadiumProfile,
    MAX_STADIUM_WINDOW_MS,
};
use crate::state::{MusicEntry, ProcessState};

struct PreviewSound {
    manager: AudioManager,
    path: PathBuf,
}

struct CachedAudio {
    path: PathBuf,
    data: Arc<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq)]
enum EditMode {
    Add,
    Edit { league: String, team_key: String },
}

struct AddTeamForm {
    mode: EditMode,
    expanded: bool,
    use_existing_league: bool,
    selected_league: Option<String>,
    error: Option<String>,
    team_name_input: Entity<InputState>,
    new_league_input: Entity<InputState>,
    variations_input: Entity<InputState>,
    logo_path: Option<PathBuf>,
    logo_preview: Option<Arc<GpuiImage>>,
}

struct RegionSelection {
    image_path: PathBuf,
    physical_size: (u32, u32),
    logical_size: (u32, u32),
    device_scale: f32,
    render_scale: f32,
    drag_start: Option<Point<gpui::Pixels>>,
    drag_current: Option<Point<gpui::Pixels>>,
    dragging: bool,
    points_local: bool,
}

impl RegionSelection {
    fn from_capture(capture: RegionCapture) -> Self {
        let physical_w = capture.physical_size.0.max(1) as f32;
        let render_scale = (960.0 / physical_w).min(1.0);
        Self {
            image_path: capture.image_path,
            physical_size: capture.physical_size,
            logical_size: capture.logical_size,
            device_scale: capture.device_scale.max(0.0001),
            render_scale,
            drag_start: None,
            drag_current: None,
            dragging: false,
            points_local: false,
        }
    }

    fn display_size(&self) -> (f32, f32) {
        (
            self.physical_size.0 as f32 * self.render_scale,
            self.physical_size.1 as f32 * self.render_scale,
        )
    }

    fn adjust_point(point: Point<gpui::Pixels>, bounds: Bounds<Pixels>) -> Point<gpui::Pixels> {
        Point::new(point.x - bounds.origin.x, point.y - bounds.origin.y)
    }

    fn ensure_local(&mut self, bounds: Bounds<Pixels>) {
        if self.points_local {
            return;
        }
        if let Some(start) = self.drag_start {
            self.drag_start = Some(Self::adjust_point(start, bounds));
        }
        if let Some(current) = self.drag_current {
            self.drag_current = Some(Self::adjust_point(current, bounds));
        }
        self.points_local = true;
    }

    fn start_drag(&mut self, point: Point<gpui::Pixels>, bounds: Option<Bounds<Pixels>>) {
        if let Some(bounds) = bounds {
            let local = Self::adjust_point(point, bounds);
            self.drag_start = Some(local);
            self.drag_current = Some(local);
            self.points_local = true;
        } else {
            self.drag_start = Some(point);
            self.drag_current = Some(point);
            self.points_local = false;
        }
        self.dragging = true;
    }

    fn update_drag(&mut self, point: Point<gpui::Pixels>, bounds: Option<Bounds<Pixels>>) {
        if self.dragging {
            if let Some(bounds) = bounds {
                if !self.points_local {
                    self.ensure_local(bounds);
                }
                let local = Self::adjust_point(point, bounds);
                self.drag_current = Some(local);
            } else {
                self.drag_current = Some(point);
            }
        }
    }

    fn finish_drag(&mut self, point: Point<gpui::Pixels>, bounds: Option<Bounds<Pixels>>) {
        if self.dragging {
            if let Some(bounds) = bounds {
                if !self.points_local {
                    self.ensure_local(bounds);
                }
                let local = Self::adjust_point(point, bounds);
                self.drag_current = Some(local);
            } else {
                self.drag_current = Some(point);
            }
            self.dragging = false;
        }
    }

    fn logical_rect(&self) -> Option<[u32; 4]> {
        let start = self.drag_start?;
        let current = self.drag_current?;
        let (disp_w, disp_h) = self.display_size();
        let clamp = |value: f32, max| value.clamp(0.0, max);
        let sx = clamp(f32::from(start.x), disp_w);
        let sy = clamp(f32::from(start.y), disp_h);
        let cx = clamp(f32::from(current.x), disp_w);
        let cy = clamp(f32::from(current.y), disp_h);
        let width = (sx - cx).abs();
        let height = (sy - cy).abs();
        if width < 2.0 || height < 2.0 {
            return None;
        }

        let physical_min_x = sx.min(cx) / self.render_scale;
        let physical_min_y = sy.min(cy) / self.render_scale;
        let physical_width = width / self.render_scale;
        let physical_height = height / self.render_scale;

        let mut logical_x = (physical_min_x / self.device_scale).round() as i64;
        let mut logical_y = (physical_min_y / self.device_scale).round() as i64;
        let mut logical_w = (physical_width / self.device_scale).round().max(1.0) as i64;
        let mut logical_h = (physical_height / self.device_scale).round().max(1.0) as i64;

        let max_w = self.logical_size.0.max(1) as i64;
        let max_h = self.logical_size.1.max(1) as i64;
        logical_x = logical_x.clamp(0, max_w.saturating_sub(1));
        logical_y = logical_y.clamp(0, max_h.saturating_sub(1));
        if logical_x + logical_w > max_w {
            logical_w = max_w - logical_x;
        }
        if logical_y + logical_h > max_h {
            logical_h = max_h - logical_y;
        }

        Some([
            logical_x.max(0) as u32,
            logical_y.max(0) as u32,
            logical_w.max(1) as u32,
            logical_h.max(1) as u32,
        ])
    }

    fn overlay_rect(&self) -> Option<(f32, f32, f32, f32)> {
        let start = self.drag_start?;
        let current = self.drag_current?;
        let (disp_w, disp_h) = self.display_size();
        let clamp = |value: f32, max| value.clamp(0.0, max);
        let sx = clamp(f32::from(start.x), disp_w);
        let sy = clamp(f32::from(start.y), disp_h);
        let cx = clamp(f32::from(current.x), disp_w);
        let cy = clamp(f32::from(current.y), disp_h);
        let width = (sx - cx).abs();
        let height = (sy - cy).abs();
        if width < 1.0 || height < 1.0 {
            return None;
        }
        Some((sx.min(cx), sy.min(cy), width, height))
    }
}
#[derive(Clone)]
struct MonitorOption {
    label: SharedString,
    value: usize,
}

impl MonitorOption {
    fn new(label: impl Into<SharedString>, value: usize) -> Self {
        Self {
            label: label.into(),
            value,
        }
    }
}

impl SelectItem for MonitorOption {
    type Value = usize;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }
}

#[derive(Clone)]
struct LanguageOption {
    label: SharedString,
    language: crate::detection::i18n::Language,
}

impl LanguageOption {
    fn new(label: impl Into<SharedString>, language: crate::detection::i18n::Language) -> Self {
        Self {
            label: label.into(),
            language,
        }
    }
}

impl SelectItem for LanguageOption {
    type Value = crate::detection::i18n::Language;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.language
    }
}

#[derive(Clone)]
struct PresetOption {
    label: SharedString,
    preset: crate::stadium_audio::StadiumPreset,
}

impl PresetOption {
    fn new(label: impl Into<SharedString>, preset: crate::stadium_audio::StadiumPreset) -> Self {
        Self {
            label: label.into(),
            preset,
        }
    }
}

impl SelectItem for PresetOption {
    type Value = crate::stadium_audio::StadiumPreset;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.preset
    }
}

pub struct MainView {
    controller: GuiController,
    focus_handle: FocusHandle,
    active_tab: AppTab,
    status_text: SharedString,
    active_league: Option<String>,
    music_volume_slider: Entity<SliderState>,
    ambiance_volume_slider: Entity<SliderState>,
    music_length_slider: Entity<SliderState>,
    ambiance_length_slider: Entity<SliderState>,
    stadium_intensity_slider: Entity<SliderState>,
    stadium_preset_select: Entity<SelectState<Vec<PresetOption>>>,
    ocr_slider: Entity<SliderState>,
    debounce_slider: Entity<SliderState>,
    language_select: Entity<SelectState<Vec<LanguageOption>>>,
    goal_offset_input: Entity<InputState>,
    ambiance_offset_input: Entity<InputState>,
    custom_phrase_input: Entity<InputState>,
    subscriptions: Vec<Subscription>,
    music_preview: Option<PreviewSound>,
    music_preview_playing: bool,
    ambiance_preview: Option<PreviewSound>,
    ambiance_preview_playing: bool,
    cached_audio: Option<CachedAudio>,
    add_team_form: AddTeamForm,
    team_being_hovered: Option<(String, String)>,  // (league, team_key)
    confirm_delete_team: Option<(String, String)>, // (league, team_key) - for confirmation dialog
    confirm_restore_team: Option<(String, String)>, // (league, team_key) - for confirmation dialog
    monitor_select: Entity<SelectState<Vec<MonitorOption>>>,
    monitor_options: Vec<MonitorOption>,
    region_selection: Option<RegionSelection>,
    region_canvas_bounds: Option<Bounds<Pixels>>,
    hotkey_config: HotkeyConfig,
    search_query: String,
}

impl MainView {
    fn try_set_logo_preview(&mut self, path: &Path) -> Result<(), String> {
        let is_png = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("png"))
            .unwrap_or(false);

        if !is_png {
            return Err("Team logo must be a PNG file".to_string());
        }

        let bytes = fs::read(path).map_err(|_| "Failed to read logo file".to_string())?;
        let image = GpuiImage::from_bytes(ImageFormat::Png, bytes);
        self.add_team_form.logo_preview = Some(Arc::new(image));
        Ok(())
    }

    fn get_embedded_png(&self, file: &str) -> Option<Arc<GpuiImage>> {
        match file {
            "assets/icons/dashboard.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icons/dashboard.png").to_vec(),
            ))),
            "assets/icons/library.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icons/library.png").to_vec(),
            ))),
            "assets/icons/team.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icons/team.png").to_vec(),
            ))),
            "assets/icons/detection.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icons/detection.png").to_vec(),
            ))),
            "assets/icons/settings.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icons/settings.png").to_vec(),
            ))),
            "assets/icons/help.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icons/help.png").to_vec(),
            ))),
            "assets/icons/shield.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icons/shield.png").to_vec(),
            ))),
            "assets/icons/waveform.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icons/waveform.png").to_vec(),
            ))),
            "assets/icons/music.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icons/music.png").to_vec(),
            ))),
            "assets/fmgoalmusic_logo.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/fmgoalmusic_logo.png").to_vec(),
            ))),
            "assets/icons/play.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icons/play.png").to_vec(),
            ))),
            "assets/icons/pause.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icons/pause.png").to_vec(),
            ))),
            "assets/icons/trash.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icons/trash.png").to_vec(),
            ))),
            "assets/icons/edit.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icons/edit.png").to_vec(),
            ))),
            "assets/icons/restore.png" => Some(Arc::new(GpuiImage::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icons/restore.png").to_vec(),
            ))),
            _ => None,
        }
    }

    fn render_png_icon(&self, file: &str, size: f32, alt: &str) -> AnyElement {
        if let Some(image) = self.get_embedded_png(file) {
            img(image)
                .object_fit(ObjectFit::Contain)
                .w(px(size))
                .h(px(size))
                .into_any_element()
        } else if Path::new(file).exists() {
            img(file)
                .object_fit(ObjectFit::Contain)
                .w(px(size))
                .h(px(size))
                .into_any_element()
        } else {
            div().text_xl().child(alt.to_string()).into_any_element()
        }
    }

    fn render_tab_icon(&self, tab: AppTab) -> AnyElement {
        match tab {
            AppTab::Dashboard => self.render_png_icon("assets/icons/dashboard.png", 18.0, "🏟️"),
            AppTab::Library => self.render_png_icon("assets/icons/library.png", 18.0, "🎵"),
            AppTab::TeamSelection => {
                self.render_png_icon("assets/icons/team.png", 18.0, "⚽")
            }
            AppTab::Detection => {
                self.render_png_icon("assets/icons/detection.png", 18.0, "🛰")
            }
            AppTab::Settings => {
                self.render_png_icon("assets/icons/settings.png", 18.0, "⚙️")
            }
            AppTab::Shortcuts => {
                self.render_png_icon("assets/icons/keyboard.png", 18.0, "⌨️")
            }
            AppTab::Help => self.render_png_icon("assets/icons/help.png", 18.0, "ℹ️"),
        }
    }

    fn render_team_logo(
        &self,
        team_key: &str,
        league: &str,
        size: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Try to load logo from user config directory
        let logo_path = if let Some(base) = config_dir() {
            base.join("FMGoalMusic")
                .join("teams")
                .join(league)
                .join(format!("{}.png", team_key))
        } else {
            PathBuf::new()
        };

        tracing::debug!(
            "[logo] Attempting to load logo for team: {} (league: {})",
            team_key,
            league
        );
        tracing::debug!("[logo] Logo path: {}", logo_path.display());
        tracing::debug!("[logo] Logo exists: {}", logo_path.exists());

        if logo_path.exists() {
            let path_str = logo_path.to_string_lossy().to_string();
            tracing::info!("[logo] Successfully loading logo from: {}", path_str);

            // Read the image file and load it as GPUI image
            if let Ok(image_data) = fs::read(&logo_path) {
                let gpui_image = GpuiImage::from_bytes(ImageFormat::Png, image_data);
                img(Arc::new(gpui_image))
                    .object_fit(ObjectFit::Contain)
                    .w(px(size))
                    .h(px(size))
                    .into_any_element()
            } else {
                tracing::error!("[logo] Failed to read logo file: {}", path_str);
                // Fallback to initial
                let initial = team_key
                    .chars()
                    .find(|c| c.is_alphabetic())
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "?".to_string());

                div()
                    .w(px(size))
                    .h(px(size))
                    .bg(cx.theme().muted)
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().text_2xl().child(initial))
                    .into_any_element()
            }
        } else {
            tracing::warn!("[logo] Logo not found for {} in {}", team_key, league);
            // Fallback: show first letter of team key in a circle
            let initial = team_key
                .chars()
                .find(|c| c.is_alphabetic())
                .map(|c| c.to_string())
                .unwrap_or_else(|| "?".to_string());

            div()
                .w(px(size))
                .h(px(size))
                .bg(cx.theme().muted)
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .child(div().text_2xl().child(initial))
                .into_any_element()
        }
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>, controller: GuiController) -> Self {
        // Initial state snapshot from controller
        let (
            music_volume,
            ambiance_volume,
            music_length_ms,
            ambiance_length_ms,
            ocr_threshold,
            debounce_ms,
            selected_team,
            selected_monitor_index,
            stadium_intensity,
        ) = {
            let state = controller.state();
            let guard = state.lock();
            (
                guard.music_volume,
                guard.ambiance_volume,
                guard.music_length_ms,
                guard.ambiance_length_ms,
                guard.ocr_threshold,
                guard.debounce_ms,
                guard.selected_team.clone(),
                guard.selected_monitor_index,
                guard.stadium_intensity,
            )
        };

        // Focus handle for keyboard shortcuts / focus tracking
        let focus_handle = cx.focus_handle();
        // Seed status text from current controller status
        let status_text: SharedString = controller.status_message().into();

        let music_volume_slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value((music_volume * 100.0).round())
        });
        let ambiance_volume_slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value((ambiance_volume * 100.0).round())
        });
        let music_length_slider = cx.new(|_| {
            SliderState::new()
                .min(1.)
                .max(60.)
                .step(1.)
                .default_value((music_length_ms as f32 / 1000.0).clamp(1.0, 60.0))
        });
        let ambiance_length_slider = cx.new(|_| {
            SliderState::new()
                .min(1.)
                .max(60.)
                .step(1.)
                .default_value((ambiance_length_ms as f32 / 1000.0).clamp(1.0, 60.0))
        });
        let stadium_intensity_slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(200.)
                .step(1.)
                .default_value((stadium_intensity * 100.0).clamp(0.0, 200.0))
        });
        let ocr_slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(255.)
                .step(1.)
                .default_value(ocr_threshold as f32)
        });
        let debounce_slider = cx.new(|_| {
            SliderState::new()
                .min(100.)
                .max(60_000.)
                .step(100.)
                .default_value(debounce_ms as f32)
        });

        // Language selector
        let languages = GuiController::get_available_languages();
        let language_options = languages
            .into_iter()
            .map(|(lang, name)| LanguageOption::new(name, lang))
            .collect::<Vec<_>>();
        let language_select = {
            let lang_data = language_options.clone();
            cx.new(|cx| SelectState::new(lang_data.clone(), None, window, cx))
        };

        // Stadium preset selector
        let presets = GuiController::get_all_stadium_presets();
        let preset_options = presets
            .into_iter()
            .map(|(preset, name)| PresetOption::new(name, preset))
            .collect::<Vec<_>>();
        let stadium_preset_select = {
            let preset_data = preset_options.clone();
            cx.new(|cx| SelectState::new(preset_data.clone(), None, window, cx))
        };

        // Custom phrase and offset inputs
        let custom_phrase_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Add custom goal phrase"));
        let goal_offset_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("mm:ss")
                .clean_on_escape()
        });
        let ambiance_offset_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("mm:ss")
                .clean_on_escape()
        });
        let active_league = selected_team.as_ref().map(|team| team.league.clone());

        let team_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Team display name")
                .clean_on_escape()
        });
        let new_league_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("New league name")
                .clean_on_escape()
        });
        let variations_input = cx.new(|cx| {
            InputState::new(window, cx)
                .multi_line()
                .rows(4)
                .placeholder("Variations (one per line)")
        });

        let monitor_options = {
            let summaries = controller.monitor_summaries();
            if summaries.is_empty() {
                vec![MonitorOption::new("Display 1", 0)]
            } else {
                summaries
                    .into_iter()
                    .map(|summary| MonitorOption::new(summary.label, summary.index))
                    .collect::<Vec<_>>()
            }
        };
        let monitor_initial_ix = monitor_options
            .iter()
            .position(|option| option.value == selected_monitor_index)
            .or_else(|| (!monitor_options.is_empty()).then_some(0))
            .map(|idx| IndexPath::default().row(idx));
        let monitor_select = {
            let monitor_data = monitor_options.clone();
            cx.new(move |cx| SelectState::new(monitor_data.clone(), monitor_initial_ix, window, cx))
        };

        // Load hotkey configuration
        let hotkey_config = HotkeyConfig::load().unwrap_or_else(|e| {
            tracing::warn!("Failed to load hotkey config: {}, using defaults", e);
            HotkeyConfig::default()
        });

        let mut view = Self {
            controller,
            focus_handle,
            active_tab: AppTab::Dashboard,
            status_text,
            active_league: active_league.clone(),
            search_query: String::new(),
            music_volume_slider,
            ambiance_volume_slider,
            music_length_slider,
            ambiance_length_slider,
            stadium_intensity_slider,
            stadium_preset_select,
            ocr_slider,
            debounce_slider,
            language_select,
            goal_offset_input,
            ambiance_offset_input,
            custom_phrase_input,
            subscriptions: Vec::new(),
            music_preview: None,
            music_preview_playing: false,
            ambiance_preview: None,
            ambiance_preview_playing: false,
            cached_audio: None,
            add_team_form: AddTeamForm {
                mode: EditMode::Add,
                expanded: false,
                use_existing_league: true,
                selected_league: active_league,
                error: None,
                team_name_input,
                new_league_input,
                variations_input,
                logo_path: None,
                logo_preview: None,
            },
            team_being_hovered: None,
            confirm_delete_team: None,
            confirm_restore_team: None,
            monitor_select,
            monitor_options,
            region_selection: None,
            region_canvas_bounds: None,
            hotkey_config,
        };

        view.register_slider_subscriptions(cx);
        view.register_monitor_subscription(cx);
        view.register_language_subscription(cx);
        view.register_preset_subscription(cx);
        view
    }

    fn refresh_status(&mut self) {
        self.status_text = self.controller.status_message().into();
    }

    fn register_slider_subscriptions(&mut self, cx: &mut Context<Self>) {
        let subscribe_volume = cx.subscribe(
            &self.music_volume_slider,
            |this, _, event: &SliderEvent, cx| match event {
                SliderEvent::Change(value) => {
                    let pct = value.start().clamp(0.0, 100.0);
                    if let Err(err) = this.controller.set_music_volume(pct / 100.0) {
                        this.status_text = format!("{err:#}").into();
                    } else {
                        this.refresh_status();
                    }
                    cx.notify();
                }
            },
        );
        self.subscriptions.push(subscribe_volume);

        let subscribe_ambiance_volume = cx.subscribe(
            &self.ambiance_volume_slider,
            |this, _, event: &SliderEvent, cx| match event {
                SliderEvent::Change(value) => {
                    let pct = value.start().clamp(0.0, 100.0);
                    if let Err(err) = this.controller.set_ambiance_volume(pct / 100.0) {
                        this.status_text = format!("{err:#}").into();
                    } else {
                        this.refresh_status();
                    }
                    cx.notify();
                }
            },
        );
        self.subscriptions.push(subscribe_ambiance_volume);

        let subscribe_music_length = cx.subscribe(
            &self.music_length_slider,
            |this, _, event: &SliderEvent, cx| match event {
                SliderEvent::Change(value) => {
                    let seconds = value.start().clamp(1.0, 60.0);
                    if let Err(err) = this
                        .controller
                        .set_music_length_ms((seconds * 1000.0).round() as u64)
                    {
                        this.status_text = format!("{err:#}").into();
                    } else {
                        this.refresh_status();
                    }
                    cx.notify();
                }
            },
        );
        self.subscriptions.push(subscribe_music_length);

        let subscribe_ambiance_length = cx.subscribe(
            &self.ambiance_length_slider,
            |this, _, event: &SliderEvent, cx| match event {
                SliderEvent::Change(value) => {
                    let seconds = value.start().clamp(1.0, 60.0);
                    if let Err(err) = this
                        .controller
                        .set_ambiance_length_ms((seconds * 1000.0).round() as u64)
                    {
                        this.status_text = format!("{err:#}").into();
                    } else {
                        this.refresh_status();
                    }
                    cx.notify();
                }
            },
        );
        self.subscriptions.push(subscribe_ambiance_length);

        let subscribe_stadium_intensity = cx.subscribe(
            &self.stadium_intensity_slider,
            |this, _, event: &SliderEvent, cx| match event {
                SliderEvent::Change(value) => {
                    let pct = value.start().clamp(0.0, 200.0);
                    if let Err(err) = this.controller.set_stadium_intensity(pct / 100.0) {
                        this.status_text = format!("{err:#}").into();
                    } else {
                        this.refresh_status();
                    }
                    cx.notify();
                }
            },
        );
        self.subscriptions.push(subscribe_stadium_intensity);

        let subscribe_ocr =
            cx.subscribe(
                &self.ocr_slider,
                |this, _, event: &SliderEvent, cx| match event {
                    SliderEvent::Change(value) => {
                        if let Err(err) = this
                            .controller
                            .set_ocr_threshold(value.start().round() as i16)
                        {
                            this.status_text = format!("{err:#}").into();
                        } else {
                            this.refresh_status();
                        }
                        cx.notify();
                    }
                },
            );
        self.subscriptions.push(subscribe_ocr);

        let subscribe_debounce = cx.subscribe(
            &self.debounce_slider,
            |this, _, event: &SliderEvent, cx| match event {
                SliderEvent::Change(value) => {
                    if let Err(err) = this
                        .controller
                        .set_debounce_ms(value.start().round().clamp(100.0, 60_000.0) as u64)
                    {
                        this.status_text = format!("{err:#}").into();
                    } else {
                        this.refresh_status();
                    }
                    cx.notify();
                }
            },
        );
        self.subscriptions.push(subscribe_debounce);
    }

    fn register_monitor_subscription(&mut self, cx: &mut Context<Self>) {
        let subscription = cx.subscribe(
            &self.monitor_select,
            |this, _, event: &SelectEvent<Vec<MonitorOption>>, _cx| {
                if let SelectEvent::Confirm(Some(index)) = event {
                    if let Err(err) = this.controller.set_monitor_index(*index) {
                        this.status_text = format!("{err:#}").into();
                    } else {
                        this.refresh_status();
                    }
                }
            },
        );
        self.subscriptions.push(subscription);
    }

    fn register_language_subscription(&mut self, cx: &mut Context<Self>) {
        let subscription = cx.subscribe(
            &self.language_select,
            |this, _, event: &SelectEvent<Vec<LanguageOption>>, _cx| {
                if let SelectEvent::Confirm(Some(language)) = event {
                    if let Err(err) = this.controller.set_selected_language(*language) {
                        this.status_text = format!("{err:#}").into();
                    } else {
                        this.refresh_status();
                    }
                }
            },
        );
        self.subscriptions.push(subscription);
    }

    fn register_preset_subscription(&mut self, cx: &mut Context<Self>) {
        let subscription = cx.subscribe(
            &self.stadium_preset_select,
            |this, _, event: &SelectEvent<Vec<PresetOption>>, _cx| {
                if let SelectEvent::Confirm(Some(preset)) = event {
                    if let Err(err) = this.controller.set_stadium_preset(*preset) {
                        this.status_text = format!("{err:#}").into();
                    } else {
                        this.refresh_status();
                    }
                }
            },
        );
        self.subscriptions.push(subscription);
    }

    // ============================================================================
    // Keyboard Shortcut Action Handlers
    // ============================================================================

    /// Check if any text input field currently has focus
    /// This prevents keyboard shortcuts from interfering with text input
    fn is_any_input_focused(&self, window: &Window, cx: &App) -> bool {
        // Check add team form inputs
        if self.add_team_form.team_name_input.read(cx).focus_handle(cx).is_focused(window) {
            return true;
        }
        if self.add_team_form.new_league_input.read(cx).focus_handle(cx).is_focused(window) {
            return true;
        }
        if self.add_team_form.variations_input.read(cx).focus_handle(cx).is_focused(window) {
            return true;
        }

        // Check other inputs
        if self.custom_phrase_input.read(cx).focus_handle(cx).is_focused(window) {
            return true;
        }
        if self.goal_offset_input.read(cx).focus_handle(cx).is_focused(window) {
            return true;
        }
        if self.ambiance_offset_input.read(cx).focus_handle(cx).is_focused(window) {
            return true;
        }

        false
    }

    /// Toggle monitoring (start/stop)
    fn toggle_monitoring(
        &mut self,
        _: &ToggleMonitoring,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.controller.state();
        let is_running = matches!(state.lock().process_state, ProcessState::Running { .. });

        if is_running {
            if let Err(err) = self.controller.stop_monitoring() {
                self.status_text = format!("{err:#}").into();
            }
        } else {
            if let Err(err) = self.controller.start_monitoring() {
                self.status_text = format!("{err:#}").into();
            }
        }
        self.refresh_status();
        cx.notify();
    }

    /// Preview play/pause music
    fn preview_play_pause(
        &mut self,
        _: &PreviewPlayPause,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Don't trigger if user is typing in an input field
        if self.is_any_input_focused(window, cx) {
            return;
        }

        // Only works if we're on the Library tab
        if self.active_tab != AppTab::Library {
            return;
        }

        // Use the existing toggle_music_preview method
        if let Err(err) = self.toggle_music_preview() {
            self.status_text = err.into();
        }
        cx.notify();
    }

    /// Stop currently playing goal celebration music
    fn stop_goal_music(&mut self, _: &StopGoalMusic, _window: &mut Window, cx: &mut Context<Self>) {
        // Send StopAudio command to detection thread
        if let Err(err) = self.controller.stop_goal_music() {
            self.status_text = format!("Failed to stop music: {err:#}").into();
        } else {
            self.status_text = "Goal music stopped".into();
        }
        cx.notify();
    }

    /// Navigate to next tab
    fn next_tab(&mut self, _: &NextTab, _window: &mut Window, cx: &mut Context<Self>) {
        let current_index = AppTab::ALL
            .iter()
            .position(|&t| t == self.active_tab)
            .unwrap_or(0);
        let next_index = (current_index + 1) % AppTab::ALL.len();
        self.active_tab = AppTab::ALL[next_index];
        cx.notify();
    }

    /// Navigate to previous tab
    fn previous_tab(&mut self, _: &PreviousTab, _window: &mut Window, cx: &mut Context<Self>) {
        let current_index = AppTab::ALL
            .iter()
            .position(|&t| t == self.active_tab)
            .unwrap_or(0);
        let prev_index = if current_index == 0 {
            AppTab::ALL.len() - 1
        } else {
            current_index - 1
        };
        self.active_tab = AppTab::ALL[prev_index];
        cx.notify();
    }

    /// Open help tab
    fn open_help(&mut self, _: &OpenHelp, _window: &mut Window, cx: &mut Context<Self>) {
        self.active_tab = AppTab::Help;
        cx.notify();
    }

    /// Open region selector for capturing screen area
    fn open_region_selector(
        &mut self,
        _: &OpenRegionSelector,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.controller.capture_fullscreen_for_selection() {
            Ok(capture) => {
                self.region_selection = Some(RegionSelection::from_capture(capture));
                self.active_tab = AppTab::Detection; // Switch to Detection tab
                self.status_text = "Select region by dragging on the screen".into();
            }
            Err(err) => {
                self.status_text = format!("Failed to open region selector: {err:#}").into();
            }
        }
        cx.notify();
    }

    /// Capture preview of current region
    fn capture_preview(
        &mut self,
        _: &CapturePreview,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(err) = self.controller.capture_preview() {
            self.status_text = format!("Preview capture failed: {err:#}").into();
        } else {
            self.status_text = "Preview captured successfully".into();
        }
        cx.notify();
    }

    /// Add music file to library
    fn add_music_file(&mut self, _: &AddMusicFile, _window: &mut Window, cx: &mut Context<Self>) {
        // Open file dialog
        cx.spawn(|weak: gpui::WeakEntity<MainView>, app: &mut gpui::AsyncApp| {
            let app = app.clone();
            async move {
                if let Some(handle) = rfd::AsyncFileDialog::new()
                    .add_filter("Audio Files", &["mp3", "wav", "ogg", "flac", "m4a"])
                    .pick_file()
                    .await
                {
                    let path = handle.path().to_path_buf();
                    let _ = app.update(|app_ctx: &mut App| {
                        let _ = weak.update(app_ctx, move |this: &mut MainView, cx| {
                            if let Err(err) = this.controller.add_music_file(path.clone()) {
                                this.status_text = format!("Failed to add music: {err:#}").into();
                            } else {
                                this.status_text = format!("Added: {}", path.display()).into();
                                this.active_tab = AppTab::Library; // Switch to library tab
                            }
                            cx.notify();
                        });
                    });
                }
            }
        }).detach();
    }

    /// Remove selected music file
    fn remove_music_file(
        &mut self,
        _: &RemoveMusicFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Don't trigger if user is typing in an input field
        if self.is_any_input_focused(window, cx) {
            return;
        }

        let selected = self.controller.state().lock().selected_music_index;
        if let Some(idx) = selected {
            if let Err(err) = self.controller.remove_music(idx) {
                self.status_text = format!("Failed to remove music: {err:#}").into();
            } else {
                self.status_text = "Music removed".into();
            }
        } else {
            self.status_text = "No music selected".into();
        }
        cx.notify();
    }

    /// Increase music volume
    fn increase_volume(
        &mut self,
        _: &IncreaseVolume,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_volume = self.controller.state().lock().music_volume;
        let new_volume = (current_volume + 0.05).min(1.0);
        if let Err(err) = self.controller.set_music_volume(new_volume) {
            self.status_text = format!("Failed to adjust volume: {err:#}").into();
        } else {
            self.status_text = format!("Music volume: {}%", (new_volume * 100.0).round()).into();
        }
        self.refresh_status();
        cx.notify();
    }

    /// Decrease music volume
    fn decrease_volume(
        &mut self,
        _: &DecreaseVolume,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_volume = self.controller.state().lock().music_volume;
        let new_volume = (current_volume - 0.05).max(0.0);
        if let Err(err) = self.controller.set_music_volume(new_volume) {
            self.status_text = format!("Failed to adjust volume: {err:#}").into();
        } else {
            self.status_text = format!("Music volume: {}%", (new_volume * 100.0).round()).into();
        }
        self.refresh_status();
        cx.notify();
    }

    /// Increase ambiance volume
    fn increase_ambiance_volume(
        &mut self,
        _: &IncreaseAmbianceVolume,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_volume = self.controller.state().lock().ambiance_volume;
        let new_volume = (current_volume + 0.05).min(1.0);
        if let Err(err) = self.controller.set_ambiance_volume(new_volume) {
            self.status_text = format!("Failed to adjust ambiance volume: {err:#}").into();
        } else {
            self.status_text = format!("Ambiance volume: {}%", (new_volume * 100.0).round()).into();
        }
        self.refresh_status();
        cx.notify();
    }

    /// Decrease ambiance volume
    fn decrease_ambiance_volume(
        &mut self,
        _: &DecreaseAmbianceVolume,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_volume = self.controller.state().lock().ambiance_volume;
        let new_volume = (current_volume - 0.05).max(0.0);
        if let Err(err) = self.controller.set_ambiance_volume(new_volume) {
            self.status_text = format!("Failed to adjust ambiance volume: {err:#}").into();
        } else {
            self.status_text = format!("Ambiance volume: {}%", (new_volume * 100.0).round()).into();
        }
        self.refresh_status();
        cx.notify();
    }

    /// Open settings tab
    fn open_settings(&mut self, _: &OpenSettings, _window: &mut Window, cx: &mut Context<Self>) {
        self.active_tab = AppTab::Settings;
        cx.notify();
    }

    /// Check for application updates
    fn check_for_updates(
        &mut self,
        _: &CheckForUpdates,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Trigger update check (runs in background thread)
        self.controller.check_for_updates();
        self.status_text = "Checking for updates...".into();
        cx.notify();
    }

    /// Quit the entire application (e.g., via Cmd+Q on macOS)
    fn quit_app(&mut self, _: &QuitApp, _window: &mut Window, cx: &mut Context<Self>) {
        cx.quit();
    }

    fn render_dashboard_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        // Get core dashboard state
        let state = self.controller.state();
        let (selected_team, music_list, playlist_indices) = {
            let guard = state.lock();
            (
                guard.selected_team.clone(),
                guard.music_list.clone(),
                guard.goal_playlist_indices(),
            )
        };

        // Team callout tile
        let team_callout = div()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            // PNG shield icon with emoji fallback
                            .child(self.render_png_icon("assets/icons/shield.png", 18.0, "🛡"))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_lg().font_semibold().child("Team Selection"))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("The team currently being monitored. Click configure to change it."),
                                    ),
                            ),
                    )
                    .child(
                        Button::new("dash-open-team-selection")
                            .primary()
                            .label("Configure")
                            .on_click(cx.listener(|this, _event: &ClickEvent, _window, _cx| {
                                this.active_tab = AppTab::TeamSelection;
                            })),
                    ),
            )
            .child(
                if let Some(team) = selected_team.clone() {
                    div()
                        .flex()
                        .items_center()
                        .gap_4()
                        .p_4()
                        .rounded_lg()
                        .bg(cx.theme().tab_active)
                        .child(
                            // Team Logo
                            self.render_team_logo(&team.team_key, &team.league, 64.0, cx),
                        )
                        .child(
                            // Team Info
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xl()
                                        .font_bold()
                                        .text_color(cx.theme().foreground)
                                        .child(team.display_name.clone()),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("League: {}", team.league)),
                                ),
                        )
                        .into_any_element()
                } else {
                    div()
                        .p_4()
                        .rounded_lg()
                        .bg(cx.theme().muted)
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .text_2xl()
                                .child("⚽"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_lg()
                                        .font_semibold()
                                        .text_color(cx.theme().foreground)
                                        .child("No Team Selected"),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Click Configure to select a team"),
                                ),
                        )
                        .into_any_element()
                },
            );

        // Music cards with a hero area
        let goal_music = div()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(160.0))
                    .rounded_lg()
                    .bg(cx.theme().tab_active)
                    .relative()
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded_lg()
                            .bg(gpui::linear_gradient(
                                135.,
                                gpui::linear_color_stop(cx.theme().primary, 0.0).opacity(0.20),
                                gpui::linear_color_stop(cx.theme().primary, 1.0).opacity(0.05),
                            )),
                    )
                    .flex()
                    .items_center()
                    .justify_center()
                    // PNG waveform icon with emoji fallback
                    .child(self.render_png_icon("assets/icons/waveform.png", 36.0, "🔈")),
            )
            .child(
                div()
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_lg().font_semibold().child("Goal Music"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child({
                                if playlist_indices.is_empty() {
                                    "Manage celebration tracks for goals.".to_string()
                                } else if playlist_indices.len() == 1 {
                                    let idx = playlist_indices[0];
                                    if let Some(entry) = music_list.get(idx) {
                                        format!("Currently: {}", entry.name)
                                    } else {
                                        "Manage celebration tracks for goals.".to_string()
                                    }
                                } else {
                                    format!(
                                        "Playlist: {} tracks (random, no repeat)",
                                        playlist_indices.len()
                                    )
                                }
                            }),
                    )
                    .child(
                        Button::new("dash-open-library-1")
                            .ghost()
                            .label("Browse Library →")
                            .on_click(cx.listener(|this, _event: &ClickEvent, _window, _cx| {
                                this.active_tab = AppTab::Library;
                            })),
                    ),
            );

        // Get ambiance data from state
        let ambiance_path = {
            let guard = state.lock();
            guard.goal_ambiance_path.clone()
        };

        let other_music = div()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(160.0))
                    .rounded_lg()
                    .bg(cx.theme().tab)
                    .relative()
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded_lg()
                            .bg(gpui::linear_gradient(
                                135.,
                                gpui::linear_color_stop(gpui::rgb(0xA855F7), 0.0).opacity(0.20),
                                gpui::linear_color_stop(gpui::rgb(0xA855F7), 1.0).opacity(0.05),
                            )),
                    )
                    .flex()
                    .items_center()
                    .justify_center()
                    // PNG music icon with emoji fallback
                    .child(self.render_png_icon("assets/icons/music.png", 36.0, "🎵")),
            )
            .child(
                div()
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_lg().font_semibold().child("Other Music"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(if let Some(path) = ambiance_path {
                                use std::path::Path;
                                let filename = Path::new(&path)
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("Unknown");
                                format!("Currently: {}", filename)
                            } else {
                                "Optional crowd or ambient layers.".to_string()
                            }),
                    )
                    .child(
                        Button::new("dash-open-library-2")
                            .ghost()
                            .label("Browse Library →")
                            .on_click(cx.listener(|this, _event: &ClickEvent, _window, _cx| {
                                this.active_tab = AppTab::Library;
                            })),
                    ),
            );

        // Header with title (left) and status chip (right)
        let header = {
            let state = self.controller.state();
            let guard = state.lock();
            let process_state = guard.process_state;
            drop(guard);

            div()
                .flex()
                .justify_between()
                .items_center()
                .child(div().text_xl().font_semibold().child("Dashboard"))
                .child(self.render_status_chip(process_state, cx))
        };

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(header)
            .child(
                // Team Selection - Full width
                div().w_full().child(team_callout),
            )
            .child(
                // Goal Music and Other Music - Side by side, 50% each
                div()
                    .flex()
                    .gap_5()
                    .child(div().flex_1().child(goal_music))
                    .child(div().flex_1().child(other_music)),
            )
    }

    fn render_status_chip(
        &self,
        process_state: ProcessState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        match process_state {
            ProcessState::Running { .. } => div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .rounded_full()
                .bg(cx.theme().tab_active)
                .child(div().w_2().h_2().rounded_full().bg(cx.theme().success))
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().success)
                        .child("Running"),
                )
                .into_any_element(),
            _ => div().into_any_element(),
        }
    }

    fn get_audio_duration_ms(&self, path: &str) -> Option<u64> {
        use rodio::{Decoder, Source};
        use std::fs::File;
        use std::io::BufReader;

        let file = File::open(path).ok()?;
        let source = Decoder::new(BufReader::new(file)).ok()?;
        source.total_duration().map(|d| d.as_millis() as u64)
    }

    fn get_audio_duration(&self, path: &str) -> String {
        if let Some(ms) = self.get_audio_duration_ms(path) {
            let total_secs = ms / 1000;
            let minutes = total_secs / 60;
            let seconds = total_secs % 60;
            format!("{}:{:02}", minutes, seconds)
        } else {
            "?:??".to_string()
        }
    }

    fn render_library_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.controller.state();
        let (
            music_list,
            selected_index,
            playlist_indices,
            ambiance_enabled,
            ambiance_path,
            stadium_enabled,
            goal_music_start_offsets,
            ambiance_offset,
        ) = {
            let guard = state.lock();
            (
                guard.music_list.clone(),
                guard.selected_music_index,
                guard.goal_music_indices.clone(),
                guard.ambiance_enabled,
                guard.goal_ambiance_path.clone(),
                guard.stadium_effect_enabled,
                guard.goal_music_start_offsets.clone(),
                guard.ambiance_start_offset_ms,
            )
        };

        let header = div().text_xl().font_semibold().child("Library");

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(header)
            .child(self.render_stadium_toggle(cx, stadium_enabled))
            .child(self.render_music_collection_panel(
                cx,
                &music_list,
                selected_index,
                &playlist_indices,
                &goal_music_start_offsets,
            ))
            .child(self.render_ambiance_panel(cx, ambiance_enabled, ambiance_path, ambiance_offset))
    }

    fn render_stadium_toggle(&mut self, cx: &mut Context<Self>, enabled: bool) -> impl IntoElement {
        let intensity_pct = self
            .stadium_intensity_slider
            .read(cx)
            .value()
            .start();
        let intensity_pct = if intensity_pct.is_nan() {
            let state = self.controller.state();
            let guard = state.lock();
            guard.stadium_intensity * 100.0
        } else {
            intensity_pct
        };
        let intensity_label = format!("{:.0}%", intensity_pct);

        div()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_lg().font_semibold().child("Stadium effect"))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(
                                        "Adds high-energy reverb/EQ to goal music and ambience using preprocessed audio.",
                                    ),
                            ),
                    )
                    .child(
                        Switch::new("stadium-effect-toggle")
                            .checked(enabled)
                            .label("Enabled")
                            .on_click(cx.listener(|this, checked: &bool, _window, cx| {
                                if let Err(err) =
                                    this.controller.set_stadium_effect_enabled(*checked)
                                {
                                    this.status_text = format!("{err:#}").into();
                                } else {
                                    this.refresh_status();
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child("Stadium preset"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("Sound design profile for stadium atmosphere"),
                    )
                    .child(Select::new(&self.stadium_preset_select)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child("Stadium intensity"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(intensity_label),
                            ),
                    )
                    .child(Slider::new(&self.stadium_intensity_slider)),
            )
    }

    fn render_music_collection_panel(
        &mut self,
        cx: &mut Context<Self>,
        music_list: &[MusicEntry],
        selected_index: Option<usize>,
        playlist_indices: &[usize],
        goal_music_start_offsets: &[u64],
    ) -> impl IntoElement {
        let header_row = div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().text_lg().font_semibold().child("Goal Music"))
            .child(
                Button::new("library-add-goal")
                    .primary()
                    .child(div().mr_1p5().child("+"))
                    .label("Add Music")
                    .on_click(cx.listener(|_this, _event: &ClickEvent, _window, cx| {
                        cx.spawn(|weak: gpui::WeakEntity<MainView>, app: &mut gpui::AsyncApp| {
                            let app = app.clone();
                            async move {
                                if let Some(handle) = rfd::AsyncFileDialog::new()
                                    .add_filter(
                                        "Audio Files",
                                        &["mp3", "wav", "ogg", "flac", "m4a"],
                                    )
                                    .pick_file()
                                    .await
                                {
                                    let path = handle.path().to_path_buf();
                                    let _ = app.update(|app_ctx: &mut App| {
                                        let _ = weak.update(app_ctx, move |this: &mut MainView, cx| {
                                            if let Err(err) = this.controller.add_music_file(path) {
                                                this.status_text = format!("{err:#}").into();
                                            } else {
                                                this.refresh_status();
                                            }
                                            cx.notify();
                                        });
                                    });
                                }
                            }
                        }).detach();
                    })),
            );

        let playlist_summary = if playlist_indices.is_empty() {
            "No tracks in the goal playlist yet.".to_string()
        } else if playlist_indices.len() == 1 {
            let idx = playlist_indices[0];
            if let Some(entry) = music_list.get(idx) {
                format!("Playlist: {}", entry.name)
            } else {
                "Playlist: 1 track".to_string()
            }
        } else {
            format!(
                "Playlist: {} tracks (random, no repeat last track)",
                playlist_indices.len()
            )
        };

        let list_body = if music_list.is_empty() {
            div()
                .child(
                    div()
                        .h(px(140.0))
                        .rounded_lg()
                        .bg(cx.theme().tab_active)
                        .relative()
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded_lg()
                                .bg(gpui::linear_gradient(
                                    135.,
                                    gpui::linear_color_stop(cx.theme().primary, 0.0).opacity(0.20),
                                    gpui::linear_color_stop(cx.theme().primary, 1.0).opacity(0.05),
                                )),
                        )
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(self.render_png_icon("assets/icons/waveform.png", 32.0, "🔈")),
                )
                .child(
                    div()
                        .pt_3()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(
                            "No celebration tracks yet. Use Add Music to include MP3/WAV files.",
                        ),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .children(music_list.iter().enumerate().map(|(idx, entry)| {
                    let duration = self.get_audio_duration(entry.path.to_str().unwrap_or(""));
                    let offset_ms = goal_music_start_offsets.get(idx).copied().unwrap_or(0);
                    let offset_label = Self::format_time_mmss(offset_ms);

                    let is_previewing = self
                        .music_preview
                        .as_ref()
                        .map(|preview| preview.path == entry.path)
                        .unwrap_or(false)
                        && self.music_preview_playing;

                    let in_playlist = playlist_indices.contains(&idx);

                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .p_4()
                        .rounded_lg()
                        .bg(cx.theme().tab_active)
                        .cursor_pointer()
                        .when(selected_index == Some(idx), |this| {
                            this.border_1().border_color(cx.theme().primary)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                                this.controller.select_music(Some(idx));
                                this.refresh_status();
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .flex_1()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .text_base()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(cx.theme().foreground)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(entry.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(duration),
                                ),
                        )
                        .child(
                            Switch::new(("goal-playlist-toggle", idx))
                                .label("In playlist")
                                .checked(in_playlist)
                                .on_click(cx.listener(move |this, checked: &bool, _window, cx| {
                                    if let Err(err) =
                                        this.controller.set_goal_playlist_membership(idx, *checked)
                                    {
                                        this.status_text = format!("{err:#}").into();
                                    } else {
                                        this.refresh_status();
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("Start offset: {offset_label}")),
                                )
                                .when(selected_index == Some(idx), |row| {
                                    let track_path = entry.path.clone();
                                    row.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                Input::new(&self.goal_offset_input)
                                                    .w(px(72.0)),
                                            )
                                            .child(
                                                Button::new(("goal-offset-apply-row", idx))
                                                    .ghost()
                                                    .label("Set")
                                                    .on_click(cx.listener(
                                                        move |this, _event: &ClickEvent, _window, cx| {
                                                            let raw = this
                                                                .goal_offset_input
                                                                .read(cx)
                                                                .value()
                                                                .to_string();
                                                            if let Some(mut ms) =
                                                                Self::parse_mmss_to_ms(&raw)
                                                            {
                                                                let max_ms = this
                                                                    .get_audio_duration_ms(
                                                                        track_path
                                                                            .to_str()
                                                                            .unwrap_or(""),
                                                                    )
                                                                    .unwrap_or(0);
                                                                if max_ms > 0 && ms > max_ms {
                                                                    ms = max_ms;
                                                                }
                                                                if let Err(err) = this
                                                                    .controller
                                                                    .set_goal_music_start_offset(idx, ms)
                                                                {
                                                                    this.status_text =
                                                                        format!("{err:#}").into();
                                                                } else {
                                                                    this.refresh_status();
                                                                }
                                                            }
                                                            cx.notify();
                                                        },
                                                    )),
                                            ),
                                    )
                                }),
                        )
                        .child(
                            Button::new(("music-preview", idx))
                                .ghost()
                                .child(if is_previewing {
                                    self.render_png_icon("assets/icons/pause.png", 20.0, "⏸")
                                } else {
                                    self.render_png_icon("assets/icons/play.png", 20.0, "▶")
                                })
                                .on_click(cx.listener(
                                    move |this, _event: &ClickEvent, _window, cx| {
                                        this.controller.select_music(Some(idx));
                                        if let Err(err) = this.toggle_music_preview() {
                                            this.status_text = err.into();
                                        } else {
                                            this.refresh_status();
                                        }
                                        cx.notify();
                                    },
                                )),
                        )
                        .child(
                            Button::new(("music-remove", idx))
                                .ghost()
                                .child(self.render_png_icon("assets/icons/trash.png", 20.0, "🗑"))
                                .on_click(cx.listener(
                                    move |this, _event: &ClickEvent, _window, cx| {
                                        if let Err(err) = this.controller.remove_music(idx) {
                                            this.status_text = format!("{err:#}").into();
                                        } else {
                                            this.refresh_status();
                                        }
                                        cx.notify();
                                    },
                                )),
                        )
                        .into_any_element()
                }))
                .into_any_element()
        };

        div()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .child(header_row)
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(playlist_summary),
            )
            .child(list_body)
    }

    fn render_ambiance_panel(
        &mut self,
        cx: &mut Context<Self>,
        _ambiance_enabled: bool,
        ambiance_path: Option<String>,
        ambiance_offset: u64,
    ) -> impl IntoElement {
        let header_row = div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().text_lg().font_semibold().child("Ambience Music"))
            .child(
                Button::new("library-add-ambiance")
                    .primary()
                    .child(div().mr_1p5().child("+"))
                    .label("Add Music")
                    .on_click(cx.listener(|_this, _event: &ClickEvent, _window, cx| {
                        cx.spawn(|weak: gpui::WeakEntity<MainView>, app: &mut gpui::AsyncApp| {
                            let app = app.clone();
                            async move {
                                if let Some(handle) = rfd::AsyncFileDialog::new()
                                    .add_filter("Audio", &["wav"])
                                    .pick_file()
                                    .await
                                {
                                    let path = handle.path().to_path_buf();
                                    let _ = app.update(|app_ctx: &mut App| {
                                        let _ = weak.update(app_ctx, move |this: &mut MainView, cx| {
                                            if let Err(err) = this
                                                .controller
                                                .set_goal_ambiance_path(Some(path))
                                            {
                                                this.status_text = format!("{err:#}").into();
                                            } else {
                                                this.refresh_status();
                                            }
                                            cx.notify();
                                        });
                                    });
                                }
                            }
                        }).detach();
                    })),
            );

        let list_body = if let Some(path) = ambiance_path {
            let display = std::path::Path::new(&path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| path.clone());

            let duration = self.get_audio_duration(&path);

            // Check if ambiance is currently being previewed
            let is_previewing = self.ambiance_preview_playing;

            div()
                .flex()
                .items_center()
                .gap_3()
                .p_4()
                .rounded_lg()
                .bg(cx.theme().tab_active)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .flex_1()
                        .overflow_hidden()
                        .child(
                            div()
                                .text_base()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(cx.theme().foreground)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(display),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(duration),
                        ),
                )
                .child(
                    Button::new("ambience-preview")
                        .ghost()
                        .child(if is_previewing {
                            self.render_png_icon("assets/icons/pause.png", 20.0, "⏸")
                        } else {
                            self.render_png_icon("assets/icons/play.png", 20.0, "▶")
                        })
                        .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                            if let Err(err) = this.toggle_ambiance_preview() {
                                this.status_text = err.into();
                            } else {
                                this.refresh_status();
                            }
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!(
                                    "Start offset: {}",
                                    Self::format_time_mmss(ambiance_offset)
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Input::new(&self.ambiance_offset_input)
                                        .w(px(72.0)),
                                )
                                .child(
                                    Button::new("ambiance-offset-apply")
                                        .ghost()
                                        .label("Set")
                                        .on_click(cx.listener(
                                            move |this, _event: &ClickEvent, _window, cx| {
                                                let raw = this
                                                    .ambiance_offset_input
                                                    .read(cx)
                                                    .value()
                                                    .to_string();
                                                if let Some(mut ms) =
                                                    Self::parse_mmss_to_ms(&raw)
                                                {
                                                    let max_ms = this
                                                        .get_audio_duration_ms(&path)
                                                        .unwrap_or(0);
                                                    if max_ms > 0 && ms > max_ms {
                                                        ms = max_ms;
                                                    }
                                                    if let Err(err) = this
                                                        .controller
                                                        .set_ambiance_start_offset_ms(ms)
                                                    {
                                                        this.status_text =
                                                            format!("{err:#}").into();
                                                    } else {
                                                        this.refresh_status();
                                                    }
                                                }
                                                cx.notify();
                                            },
                                        )),
                                ),
                        ),
                )
                .child(
                    Button::new("ambience-remove")
                        .ghost()
                        .child(self.render_png_icon("assets/icons/trash.png", 20.0, "🗑"))
                        .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                            if let Err(err) = this.controller.set_goal_ambiance_path(None) {
                                this.status_text = format!("{err:#}").into();
                            } else {
                                this.refresh_status();
                            }
                            cx.notify();
                        })),
                )
                .into_any_element()
        } else {
            div()
                .child(
                    div()
                        .h(px(140.0))
                        .rounded_lg()
                        .bg(cx.theme().tab)
                        .relative()
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded_lg()
                                .bg(gpui::linear_gradient(
                                    135.,
                                    gpui::linear_color_stop(gpui::rgb(0xA855F7), 0.0).opacity(0.20),
                                    gpui::linear_color_stop(gpui::rgb(0xA855F7), 1.0).opacity(0.05),
                                )),
                        )
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(self.render_png_icon("assets/icons/music.png", 32.0, "🎵")),
                )
                .child(
                    div()
                        .pt_3()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(
                            "No ambience selected. Use Add Music to choose a crowd cheer sound.",
                        ),
                )
                .into_any_element()
        };

        div()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .child(header_row)
            .child(list_body)
    }

    fn format_time_mmss(ms: u64) -> String {
        let seconds = ms / 1_000;
        let minutes = seconds / 60;
        let secs = seconds % 60;
        format!("{}:{:02}", minutes, secs)
    }

    fn parse_mmss_to_ms(input: &str) -> Option<u64> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return None;
        }

        let parts: Vec<_> = trimmed.split(':').collect();
        if parts.len() == 1 {
            let secs: u64 = parts[0].parse().ok()?;
            return Some(secs.saturating_mul(1_000));
        }

        if parts.len() == 2 {
            let mins: u64 = parts[0].parse().ok()?;
            let secs: u64 = parts[1].parse().ok()?;
            if secs >= 60 {
                return None;
            }
            return Some(mins.saturating_mul(60_000).saturating_add(secs.saturating_mul(1_000)));
        }

        None
    }

    fn render_music_inspector_panel(
        &mut self,
        cx: &mut Context<Self>,
        music_list: &[MusicEntry],
        selected_index: Option<usize>,
    ) -> impl IntoElement {
        let selection = selected_index.and_then(|idx| music_list.get(idx));

        let body = if let Some(entry) = selection {
            let file_name = entry
                .path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| entry.name.clone());
            let shortcut = entry
                .shortcut
                .clone()
                .unwrap_or_else(|| "Not set".to_string());
            let location = entry.path.display().to_string();

            let (offset_ms, track_duration_ms) = if let Some(idx) = selected_index {
                let state = self.controller.state();
                let guard = state.lock();
                let offset_ms = guard
                    .goal_music_start_offsets
                    .get(idx)
                    .copied()
                    .unwrap_or(0);
                let duration_ms = self
                    .get_audio_duration_ms(entry.path.to_str().unwrap_or(""));
                (offset_ms, duration_ms)
            } else {
                (0, None)
            };

            let offset_label = Self::format_time_mmss(offset_ms);
            let duration_label = if let Some(ms) = track_duration_ms {
                Self::format_time_mmss(ms)
            } else {
                "?:??".to_string()
            };

            let track_path = entry.path.clone();
            let idx_opt = selected_index;

            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_lg().font_semibold().child(file_name))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("Shortcut: {}", shortcut)),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("Location: {}", location)),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("Track duration: {}", duration_label)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("Start offset: {}", offset_label)),
                        )
                        .child(
                            Input::new(&self.goal_offset_input)
                                .w(px(72.0)),
                        )
                        .child(
                            Button::new("goal-offset-apply")
                                .ghost()
                                .label("Set")
                                .on_click(cx.listener(
                                    move |this, _event: &ClickEvent, _window, cx| {
                                        if let Some(idx) = idx_opt {
                                            let raw = this
                                                .goal_offset_input
                                                .read(cx)
                                                .value()
                                                .to_string();
                                            if let Some(mut ms) = Self::parse_mmss_to_ms(&raw) {
                                                let max_by_track = this
                                                    .get_audio_duration_ms(
                                                        track_path.to_str().unwrap_or(""),
                                                    )
                                                    .unwrap_or(MAX_STADIUM_WINDOW_MS);
                                                let max_ms = max_by_track
                                                    .min(MAX_STADIUM_WINDOW_MS);
                                                if ms > max_ms {
                                                    ms = max_ms;
                                                }
                                                if let Err(err) = this
                                                    .controller
                                                    .set_goal_music_start_offset(idx, ms)
                                                {
                                                    this.status_text =
                                                        format!("{err:#}").into();
                                                } else {
                                                    this.refresh_status();
                                                }
                                            }
                                        }
                                        cx.notify();
                                    },
                                )),
                        ),
                )
        } else {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("Select a track to see details and preview information.")
        };

        div()
            .flex()
            .flex_col()
            .gap_3()
            .flex_grow()
            .min_w(px(360.0))
            .bg(cx.theme().list)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_3()
            .child(div().text_lg().font_semibold().child("Selection Details"))
            .child(body)
    }

    fn render_team_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(database) = self.controller.team_database() else {
            return div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_lg().font_semibold().child("⚽ Team Selection"))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Team database not available. Download assets/teams/teams.json to enable this tab."),
                );
        };

        let (selected_team, leagues) = {
            let state = self.controller.state();
            let guard = state.lock();
            (guard.selected_team.clone(), database.get_leagues())
        };

        if self.active_league.is_none() {
            if let Some(team) = selected_team.as_ref() {
                self.active_league = Some(team.league.clone());
            } else if let Some(first) = leagues.first() {
                self.active_league = Some(first.clone());
            }
        }
        let active_league = self.active_league.clone();

        // Leagues rendered horizontally
        let leagues_row = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Leagues"),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(leagues.iter().enumerate().map(|(idx, league)| {
                        let selected = active_league
                            .as_ref()
                            .map(|active| active == league)
                            .unwrap_or(false);
                        Button::new(("league", idx))
                            .ghost()
                            .selected(selected)
                            .label(league.clone())
                            .on_click(cx.listener({
                                let league = league.clone();
                                move |this, _event: &ClickEvent, _window, cx| {
                                    this.active_league = Some(league.clone());
                                    this.controller.set_league(Some(league.clone()));
                                    this.refresh_status();
                                    cx.notify();
                                }
                            }))
                    })),
            );

        let team_grid =
            if let Some(ref league) = active_league {
                if let Some(teams) = database.get_teams(league) {
                    // Filter teams by search query
                    let filtered_teams = if self.search_query.trim().is_empty() {
                        teams
                    } else {
                        teams
                            .iter()
                            .filter(|(key, team)| {
                                team.display_name
                                    .to_lowercase()
                                    .contains(&self.search_query.to_lowercase())
                                    || team.variations.iter().any(|v| {
                                        v.to_lowercase().contains(&self.search_query.to_lowercase())
                                    })
                                    || key
                                        .to_lowercase()
                                        .contains(&self.search_query.to_lowercase())
                            })
                            .cloned()
                            .collect::<Vec<_>>()
                    };

                    div()
                        .grid()
                        .grid_cols(3) // 3-column grid
                        .gap_4()
                        .children(filtered_teams.into_iter().enumerate().map(
                            |(idx, (key, team))| {
                                let is_selected = selected_team
                                    .as_ref()
                                    .map(|st| st.league == *league && st.team_key == key)
                                    .unwrap_or(false);
                                self.render_team_card(
                                    cx,
                                    &key,
                                    &team.display_name,
                                    is_selected,
                                    idx,
                                    league,
                                )
                            },
                        ))
                        .child(self.render_add_team_placeholder(cx)) // Add Custom Team placeholder
                } else {
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("No teams found for this league.")
                }
            } else {
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Pick a league to browse teams.")
            };

        let selection_summary = selected_team
            .as_ref()
            .map(|team| format!("Selected: {} ({})", team.display_name, team.league))
            .unwrap_or_else(|| {
                "No team selected — celebrations trigger for all goals.".to_string()
            });

        let clear_button = Button::new("clear-team")
            .ghost()
            .label("Clear Selection")
            .disabled(selected_team.is_none())
            .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                if let Err(err) = this.controller.clear_team_selection() {
                    this.status_text = format!("{err:#}").into();
                } else {
                    this.refresh_status();
                }
                this.active_league = None;
                this.add_team_form.selected_league = None;
            }));

        // Main column with leagues, divider, teams box, and add-team section
        div()
            .flex()
            .flex_col()
            .gap_4()
            .flex_grow()
            .child(leagues_row)
            .child(div().h(px(1.0)).w_full().bg(cx.theme().border))
            .child(
                div()
                    .bg(cx.theme().list)
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_lg()
                    .p_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div().text_lg().font_semibold().child(
                                    active_league
                                        .clone()
                                        .map(|league| format!("Teams in {league}"))
                                        .unwrap_or_else(|| "Teams".to_string()),
                                ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(selection_summary),
                                    )
                                    .child(clear_button),
                            ),
                    )
                    .child(team_grid),
            )
            .child(self.render_add_team_section(cx, &leagues))
    }

    fn render_team_card(
        &self,
        cx: &mut Context<Self>,
        team_key: &str,
        team_name: &str,
        is_selected: bool,
        idx: usize,
        league: &str,
    ) -> impl IntoElement {
        let handle_click = cx.listener({
            let key = team_key.to_string();
            let league = league.to_string();
            move |this, _event: &MouseDownEvent, _window, cx| {
                if is_selected {
                    if let Err(err) = this.controller.clear_team_selection() {
                        this.status_text = format!("{err:#}").into();
                    }
                } else {
                    if let Err(err) = this.controller.select_team(&league, &key) {
                        this.status_text = format!("{err:#}").into();
                    }
                }
                this.refresh_status();
                cx.notify();
            }
        });

        // Check team flags for conditional actions
        let is_custom = self.controller.is_team_custom(league, team_key);
        let is_modified = self.controller.is_team_modified(league, team_key);

        div()
            .border_1()
            .border_color(if is_selected {
                cx.theme().accent
            } else {
                cx.theme().border
            })
            .rounded_lg()
            .p_3()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handle_click)
            .child(self.render_team_logo(team_key, league, 64.0, cx))
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(cx.theme().foreground)
                    .child(team_name.to_string()),
            )
            .when(is_selected, |this| {
                this.child(
                    div()
                        .w(px(6.0))
                        .h(px(6.0))
                        .rounded_full()
                        .bg(cx.theme().accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().text_xs().text_color(gpui::white()).child("✓")),
                )
            })
            // Action buttons row
            .child(
                div()
                    .flex()
                    .gap_1()
                    .mt_2()
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .bg(cx.theme().muted)
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener({
                                    let league = league.to_string();
                                    let key = team_key.to_string();
                                    move |this, _event: &MouseDownEvent, window, cx| {
                                        this.edit_team_clicked(league.clone(), key.clone(), window, cx);
                                    }
                                }),
                            )
                            .child(self.render_png_icon("assets/icons/edit.png", 14.0, "✏️")),
                    )
                    .when(is_custom, |parent| {
                        parent.child(
                            div()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .bg(cx.theme().muted)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener({
                                        let league = league.to_string();
                                        let key = team_key.to_string();
                                        move |this, _event: &MouseDownEvent, _window, cx| {
                                            this.delete_team_clicked(league.clone(), key.clone(), cx);
                                        }
                                    }),
                                )
                                .child(div().text_xs().child("🗑️")),
                        )
                    })
                    .when(is_modified, |parent| {
                        parent.child(
                            div()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .bg(cx.theme().muted)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener({
                                        let league = league.to_string();
                                        let key = team_key.to_string();
                                        move |this, _event: &MouseDownEvent, _window, cx| {
                                            this.restore_team_clicked(league.clone(), key.clone(), cx);
                                        }
                                    }),
                                )
                                .child(self.render_png_icon("assets/icons/restore.png", 14.0, "↺")),
                        )
                    }),
            )
    }

    fn render_delete_confirmation_dialog(
        &self,
        league: &str,
        team_key: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let team = self.controller.get_team_info(league, team_key);
        let team_name = team.map(|t| t.0).unwrap_or_else(|| team_key.to_string());

        div()
            .absolute()
            .inset_0()
            .bg(gpui::rgba(0x00000099))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_lg()
                    .p_6()
                    .w(px(400.0))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground)
                            .child("Delete Team?"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "Are you sure you want to delete '{}'? This action cannot be undone.",
                                team_name
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .justify_end()
                            .child(
                                Button::new("cancel-delete")
                                    .ghost()
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _event, _window, _cx| {
                                        this.cancel_delete_team();
                                    })),
                            )
                            .child(
                                Button::new("confirm-delete")
                                    .primary()
                                    .label("Delete")
                                    .on_click(cx.listener(|this, _event, window, cx| {
                                        this.confirm_delete_team_action(window, cx);
                                    })),
                            ),
                    ),
            )
    }

    fn render_restore_confirmation_dialog(
        &self,
        league: &str,
        team_key: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let team = self.controller.get_team_info(league, team_key);
        let team_name = team.map(|t| t.0).unwrap_or_else(|| team_key.to_string());

        div()
            .absolute()
            .inset_0()
            .bg(gpui::rgba(0x00000099))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_lg()
                    .p_6()
                    .w(px(400.0))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground)
                            .child("Restore to Default?"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "Are you sure you want to restore '{}' to its default settings? All custom changes will be lost.",
                                team_name
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .justify_end()
                            .child(
                                Button::new("cancel-restore")
                                    .ghost()
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _event, _window, _cx| {
                                        this.cancel_restore_team();
                                    })),
                            )
                            .child(
                                Button::new("confirm-restore")
                                    .primary()
                                    .label("Restore")
                                    .on_click(cx.listener(|this, _event, window, cx| {
                                        this.confirm_restore_team_action(window, cx);
                                    })),
                            ),
                    ),
            )
    }

    fn render_add_team_placeholder(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .border_1()
            .border_dashed()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_3()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                    this.add_team_form.expanded = true;
                    this.add_team_form.mode = EditMode::Add;
                    this.add_team_form.error = None;
                    this.add_team_form.logo_path = None;
                    this.add_team_form.logo_preview = None;

                    // Reset inputs
                    this.add_team_form.team_name_input.update(cx, |state, cx| {
                        state.set_value("", window, cx);
                    });
                    this.add_team_form.variations_input.update(cx, |state, cx| {
                        state.set_value("", window, cx);
                    });
                    this.add_team_form.new_league_input.update(cx, |state, cx| {
                        state.set_value("", window, cx);
                    });

                    // Reset selection
                    this.add_team_form.selected_league = this.active_league.clone();
                    this.add_team_form.use_existing_league = true;

                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(12.0))
                    .h(px(12.0))
                    .rounded_full()
                    .bg(cx.theme().muted)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_2xl()
                            .text_color(cx.theme().muted_foreground)
                            .child("+"),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Add Custom Team"),
            )
    }

    fn submit_team_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let team_name = {
            let value = self.add_team_form.team_name_input.read(cx).value();
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Err("Enter a team name".to_string());
            }
            trimmed.to_string()
        };

        let league_name = if self.add_team_form.use_existing_league {
            self.add_team_form
                .selected_league
                .clone()
                .or_else(|| self.active_league.clone())
                .ok_or_else(|| "Select a league".to_string())?
        } else {
            let value = self.add_team_form.new_league_input.read(cx).value();
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Err("Enter a league name".to_string());
            }
            trimmed.to_string()
        };

        let create_new = !self.add_team_form.use_existing_league;
        let variations_text = self.add_team_form.variations_input.read(cx).value();
        let mut variations: Vec<String> = variations_text
            .lines()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .map(|line| line.to_string())
            .collect();
        if !variations
            .iter()
            .any(|variation| variation.eq_ignore_ascii_case(&team_name))
        {
            variations.insert(0, team_name.clone());
        }

        // Check mode: Add or Edit
        match &self.add_team_form.mode {
            EditMode::Add => {
                // Add new custom team
                self.controller
                    .add_custom_team(
                        league_name.clone(),
                        team_name.clone(),
                        variations,
                        create_new,
                        self.add_team_form.logo_path.clone(),
                    )
                    .map_err(|err| format!("{err:#}"))?;
            }
            EditMode::Edit { league, team_key } => {
                // Update existing team
                self.controller
                    .update_team(
                        league.clone(),
                        team_key.clone(),
                        team_name.clone(),
                        variations,
                        self.add_team_form.logo_path.clone(),
                    )
                    .map_err(|err| format!("{err:#}"))?;
            }
        }

        self.active_league = Some(league_name.clone());
        self.add_team_form.selected_league = Some(league_name.clone());
        self.controller.set_league(Some(league_name));
        self.add_team_form.mode = EditMode::Add; // Reset to Add mode
        self.clear_team_form(window, cx);
        self.refresh_status();
        Ok(())
    }

    fn clear_team_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_team_form.error = None;
        self.add_team_form
            .team_name_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.add_team_form
            .new_league_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.add_team_form
            .variations_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.add_team_form.logo_path = None;
        self.add_team_form.logo_preview = None;
    }

    /// Handler for edit team button click
    fn edit_team_clicked(
        &mut self,
        league: String,
        team_key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Get team data from database
        if let Some(db) = self.controller.team_database() {
            if let Some(team) = db.find_team(&league, &team_key) {
                // Populate form with existing team data
                self.add_team_form.team_name_input.update(cx, |state, cx| {
                    state.set_value(&team.display_name, window, cx);
                });

                // Set variations (join with newlines for multiline input)
                let variations_text = team.variations.join("\n");
                self.add_team_form.variations_input.update(cx, |state, cx| {
                    state.set_value(&variations_text, window, cx);
                });

                // Set mode to Edit
                self.add_team_form.mode = EditMode::Edit {
                    league: league.clone(),
                    team_key: team_key.clone(),
                };

                // Set league (editing existing, so always use existing league)
                self.add_team_form.use_existing_league = true;
                self.add_team_form.selected_league = Some(league.clone());

                // Expand form
                self.add_team_form.expanded = true;

                // Clear any errors
                self.add_team_form.error = None;

                // Note: Logo stays as None - user can choose to update it or leave unchanged
                self.add_team_form.logo_path = None;
                self.add_team_form.logo_preview = None;

                cx.notify();
            }
        }
    }

    /// Handler for delete team button click
    fn delete_team_clicked(&mut self, league: String, team_key: String, cx: &mut Context<Self>) {
        self.confirm_delete_team = Some((league, team_key));
        cx.notify();
    }

    /// Confirm and execute team deletion
    fn confirm_delete_team_action(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some((league, team_key)) = self.confirm_delete_team.clone() {
            if let Err(err) = self.controller.delete_team(league, team_key) {
                self.status_text = format!("Failed to delete team: {err:#}").into();
            }
            self.confirm_delete_team = None;
            self.refresh_status();
            cx.notify();
        }
    }

    /// Cancel delete confirmation
    fn cancel_delete_team(&mut self) {
        self.confirm_delete_team = None;
    }

    /// Handler for restore team button click
    fn restore_team_clicked(&mut self, league: String, team_key: String, cx: &mut Context<Self>) {
        self.confirm_restore_team = Some((league, team_key));
        cx.notify();
    }

    /// Confirm and execute team restoration
    fn confirm_restore_team_action(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some((league, team_key)) = self.confirm_restore_team.clone() {
            if let Err(err) = self.controller.restore_team(league, team_key) {
                self.status_text = format!("Failed to restore team: {err:#}").into();
            }
            self.confirm_restore_team = None;
            self.refresh_status();
            cx.notify();
        }
    }

    /// Cancel restore confirmation
    fn cancel_restore_team(&mut self) {
        self.confirm_restore_team = None;
    }

    fn render_add_team_section(
        &mut self,
        cx: &mut Context<Self>,
        leagues: &[String],
    ) -> impl IntoElement {
        let toggle_label = if self.add_team_form.expanded {
            "Hide form"
        } else {
            "Show form"
        };

        let toggle_button = Button::new("toggle-add-team")
            .ghost()
            .label(toggle_label)
            .on_click(cx.listener(|this, _event: &ClickEvent, window, cx| {
                let was_expanded = this.add_team_form.expanded;
                this.add_team_form.expanded = !was_expanded;

                // When opening the form, reset to Add mode and clear inputs
                if !was_expanded {
                    this.add_team_form.mode = EditMode::Add;
                    // Create fresh input entities to clear them
                    this.add_team_form.team_name_input = cx.new(|cx| InputState::new(window, cx));
                    this.add_team_form.variations_input = cx.new(|cx| InputState::new(window, cx));
                    this.add_team_form.logo_path = None;
                    this.add_team_form.logo_preview = None;
                    this.add_team_form.error = None;
                }
                cx.notify();
            }));

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().text_lg().font_semibold().child("➕ Add Custom Team"))
            .child(toggle_button);

        let mut container_content = div()
            .flex()
            .flex_col()
            .gap_2()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_md()
            .p_3()
            .child(header);

        if self.add_team_form.expanded {
            let league_switch = Switch::new("use-existing-league")
                .label("Add to an existing league")
                .checked(self.add_team_form.use_existing_league)
                .on_click(cx.listener(|this, checked: &bool, _window, _cx| {
                    this.add_team_form.use_existing_league = *checked;
                    if *checked && this.add_team_form.selected_league.is_none() {
                        this.add_team_form.selected_league = this.active_league.clone();
                    }
                }));

            let league_selector = if self.add_team_form.use_existing_league {
                if leagues.is_empty() {
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("No leagues available yet.")
                } else {
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(leagues.iter().enumerate().map(|(idx, league)| {
                            let selected = self
                                .add_team_form
                                .selected_league
                                .as_ref()
                                .map(|current| current == league)
                                .unwrap_or(false);
                            Button::new(("team-form-league", idx))
                                .ghost()
                                .label(league.clone())
                                .selected(selected)
                                .on_click(cx.listener({
                                    let league = league.clone();
                                    move |this, _event: &ClickEvent, _window, _cx| {
                                        this.add_team_form.selected_league = Some(league.clone());
                                    }
                                }))
                        }))
                }
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("New league name"),
                    )
                    .child(Input::new(&self.add_team_form.new_league_input).cleanable(true))
            }
            .into_any_element();

            let team_input = div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Team display name"),
                )
                .child(Input::new(&self.add_team_form.team_name_input).cleanable(true));

            let variations_input = div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Name variations (one per line)"),
                )
                .child(
                    Input::new(&self.add_team_form.variations_input)
                        .cleanable(true)
                        .h(px(140.0)),
                );

            let logo_file_name = self
                .add_team_form
                .logo_path
                .as_ref()
                .and_then(|path| {
                    path.file_name()
                        .map(|name| name.to_string_lossy().to_string())
                })
                .unwrap_or_else(|| "No logo selected".to_string());

            let select_logo_button = Button::new("select-team-logo")
                .ghost()
                .label("Select Logo")
                .on_click(cx.listener(|_this, _event: &ClickEvent, _window, cx| {
                    cx.spawn(|weak: gpui::WeakEntity<MainView>, app: &mut gpui::AsyncApp| {
                        let app = app.clone();
                        async move {
                            if let Some(handle) = rfd::AsyncFileDialog::new()
                                .add_filter("PNG Images", &["png"])
                                .pick_file()
                                .await
                            {
                                let path = handle.path().to_path_buf();
                                let _ = app.update(|app_ctx: &mut App| {
                                    let _ = weak.update(app_ctx, move |this: &mut MainView, cx| {
                                        match this.try_set_logo_preview(&path) {
                                            Ok(()) => {
                                                this.add_team_form.logo_path = Some(path.clone());
                                                this.add_team_form.error = None;
                                                this.status_text = "Team logo updated".into();
                                            }
                                            Err(err) => {
                                                this.add_team_form.logo_path = None;
                                                this.add_team_form.logo_preview = None;
                                                this.add_team_form.error = Some(err);
                                                this.status_text = "Failed to load logo".into();
                                            }
                                        }
                                        cx.notify();
                                    });
                                });
                            }
                        }
                    }).detach();
                }));

            let clear_logo_button = Button::new("clear-team-logo")
                .ghost()
                .label("Clear Logo")
                .disabled(self.add_team_form.logo_path.is_none())
                .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    this.add_team_form.logo_path = None;
                    this.add_team_form.logo_preview = None;
                    this.add_team_form.error = None;
                    this.status_text = "Logo cleared".into();
                    cx.notify();
                }));

            let logo_input = div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Team logo (PNG)"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(select_logo_button)
                        .child(clear_logo_button)
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(logo_file_name),
                        ),
                )
                .child(match &self.add_team_form.logo_preview {
                    Some(preview) => div()
                        .mt_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            img(preview.clone())
                                .object_fit(ObjectFit::Contain)
                                .w(px(80.0))
                                .h(px(80.0)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Preview"),
                        )
                        .into_any_element(),
                    None => div()
                        .mt_2()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("PNG format is required for logos.")
                        .into_any_element(),
                });

            let team_name_filled = {
                let value = self.add_team_form.team_name_input.read(cx).value();
                !value.trim().is_empty()
            };

            let league_ready = if self.add_team_form.use_existing_league {
                self.add_team_form.selected_league.is_some()
            } else {
                let value = self.add_team_form.new_league_input.read(cx).value();
                !value.trim().is_empty()
            };

            let submit_disabled = !(team_name_filled && league_ready);

            let submit_button = Button::new("submit-add-team")
                .primary()
                .label("Add Team")
                .disabled(submit_disabled)
                .on_click(cx.listener(|this, _event: &ClickEvent, window, cx| {
                    match this.submit_team_form(window, cx) {
                        Ok(()) => this.add_team_form.error = None,
                        Err(err) => this.add_team_form.error = Some(err),
                    }
                }));

            let clear_button = Button::new("clear-add-team")
                .ghost()
                .label("Clear")
                .on_click(cx.listener(|this, _event: &ClickEvent, window, cx| {
                    this.clear_team_form(window, cx);
                }));

            let mut form = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(league_switch)
                .child(league_selector)
                .child(team_input)
                .child(variations_input)
                .child(logo_input)
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(submit_button)
                        .child(clear_button),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Tip: include abbreviations and nicknames in the variations list."),
                );

            if let Some(error) = &self.add_team_form.error {
                form = form.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(error.clone()),
                );
            }

            container_content = container_content.child(form);
        }

        // Make the entire container clickable when form is collapsed
        let container = if !self.add_team_form.expanded {
            Button::new("add-team-container")
                .ghost()
                .w_full()
                .child(container_content)
                .on_click(cx.listener(|this, _event: &ClickEvent, _window, _cx| {
                    this.add_team_form.expanded = !this.add_team_form.expanded;
                }))
                .into_any_element()
        } else {
            container_content.into_any_element()
        };

        container
    }

    fn render_detection_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let (region, monitor_index, preview_path, preview_generation) = {
            let state = self.controller.state();
            let guard = state.lock();
            (
                guard.capture_region,
                guard.selected_monitor_index,
                guard.preview_image_path.clone(),
                guard.preview_generation,
            )
        };

        let mut content = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.render_capture_region_card(
                region,
                monitor_index,
                preview_path.clone(),
                preview_generation,
                cx,
            ))
            .child(self.render_detection_settings_card(cx));

        if let Some(selector) = self.render_region_modal(cx) {
            content = content.child(selector);
        }

        content
    }

    fn render_settings_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let auto_updates = {
            let state = self.controller.state();
            let guard = state.lock();
            guard.auto_check_updates
        };

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.render_audio_section(cx))
            .child(self.render_detection_sensitivity_section(cx))
            .child(self.render_language_section(cx))
            .child(self.render_custom_phrases_section(cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_4()
                    .child(
                        div()
                            .flex_grow()
                            .min_w(px(320.0))
                            .child(self.render_update_section(auto_updates, cx)),
                    )
                    .child(
                        div()
                            .flex_grow()
                            .min_w(px(320.0))
                            .child(self.render_diagnostics_section(cx)),
                    ),
            )
    }

    fn render_capture_region_card(
        &mut self,
        region: [u32; 4],
        _monitor_index: usize,
        preview_path: Option<PathBuf>,
        preview_generation: u32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Helper function to create a coordinate input field
        let create_input_field = |idx: usize, label: String, value: u32, cx: &mut Context<Self>| {
            let idx_dec = idx;
            let idx_inc = idx;

            let decrease = Button::new(("region-dec", idx))
                .ghost()
                .w(px(32.0))
                .h(px(32.0))
                .label("−")
                .on_click(cx.listener(move |this, _event: &ClickEvent, _window, _cx| {
                    if let Err(err) = this.controller.adjust_capture_region(idx_dec, -10) {
                        this.status_text = format!("{err:#}").into();
                    } else {
                        this.refresh_status();
                    }
                }));

            let increase = Button::new(("region-inc", idx))
                .ghost()
                .w(px(32.0))
                .h(px(32.0))
                .label("+")
                .on_click(cx.listener(move |this, _event: &ClickEvent, _window, _cx| {
                    if let Err(err) = this.controller.adjust_capture_region(idx_inc, 10) {
                        this.status_text = format!("{err:#}").into();
                    } else {
                        this.refresh_status();
                    }
                }));

            div()
                .flex()
                .flex_col()
                .gap_2()
                .flex_1()
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .text_color(cx.theme().muted_foreground)
                        .child(label),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .px(px(16.0))
                        .py(px(12.0))
                        .rounded_lg()
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().background)
                        .child(
                            div().flex_1().flex().items_center().justify_center().child(
                                div()
                                    .text_xl()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground)
                                    .child(value.to_string()),
                            ),
                        )
                        .child(decrease)
                        .child(increase),
                )
        };

        // Create input fields
        let x_input = create_input_field(0, "X".to_string(), region[0], cx);
        let y_input = create_input_field(1, "Y".to_string(), region[1], cx);
        let width_input = create_input_field(2, "Width".to_string(), region[2], cx);
        let height_input = create_input_field(3, "Height".to_string(), region[3], cx);

        let select_region_button = Button::new("select-region")
            .primary()
            .label("Select Region")
            .flex_1()
            .on_click(cx.listener(|this, _event: &ClickEvent, _window, context| {
                match this.controller.capture_fullscreen_for_selection() {
                    Ok(capture) => {
                        this.region_selection = Some(RegionSelection::from_capture(capture));
                        this.status_text =
                            "Drag on the screenshot to define the capture area.".into();
                    }
                    Err(err) => {
                        this.status_text = format!("{err:#}").into();
                    }
                }
                context.notify();
            }));

        let capture_preview_button = Button::new("capture-preview")
            .ghost()
            .label("Capture Preview")
            .flex_1()
            .on_click(cx.listener(|this, _event: &ClickEvent, _window, context| {
                if let Err(err) = this.controller.capture_preview() {
                    this.status_text = format!("{err:#}").into();
                } else {
                    this.status_text = "Preview updated".into();
                }
                context.notify();
            }));

        let reset_button =
            Button::new("reset-region")
                .ghost()
                .label("Reset")
                .on_click(cx.listener(|this, _event: &ClickEvent, _window, context| {
                    let defaults = [0, 900, 1024, 50];
                    if let Err(err) = this.controller.reset_capture_region(defaults) {
                        this.status_text = format!("{err:#}").into();
                    } else {
                        this.refresh_status();
                    }
                    context.notify();
                }));

        let monitor_dropdown = Select::new(&self.monitor_select)
            .small()
            .placeholder("Choose monitor")
            .menu_width(px(300.0));

        let preview_section = self.render_preview_section(preview_path, preview_generation, cx);

        div()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_xl()
            .p_6()
            .flex()
            .flex_col()
            .gap_5()
            // Header
            .child(
                div().flex().items_center().gap_3().child(
                    div()
                        .text_xl()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("📐 Capture Region"),
                ),
            )
            // Coordinate inputs grid (2x2)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    // First row: X and Y
                    .child(div().flex().gap_4().child(x_input).child(y_input))
                    // Second row: Width and Height
                    .child(div().flex().gap_4().child(width_input).child(height_input)),
            )
            // Action buttons
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(select_region_button)
                    .child(capture_preview_button),
            )
            // Active Monitor section
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .flex_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Active Monitor"),
                            )
                            .child(monitor_dropdown),
                    )
                    .child(reset_button),
            )
            // Preview section
            .child(preview_section)
    }

    fn render_detection_settings_card(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_xl()
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_lg().font_semibold().child("📋 Detection Info"))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Detection sensitivity settings have been moved to the Settings tab."),
            )
    }

    fn render_preview_section(
        &mut self,
        preview_path: Option<PathBuf>,
        preview_generation: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let preview_content = if let Some(path) = preview_path {
            img(path)
                .id(("preview-img", preview_generation))
                .object_fit(ObjectFit::Contain)
                .w_full()
                .h(px(280.0))
                .rounded_lg()
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .h(px(280.0))
                .child(
                    div()
                        .text_3xl()
                        .text_color(cx.theme().muted_foreground.opacity(0.4))
                        .child("🖼️"),
                )
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("Region Preview Area"),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Define a region to see a preview"),
                )
                .into_any_element()
        };

        div()
            .border_2()
            .border_dashed()
            .border_color(cx.theme().border)
            .rounded_lg()
            .bg(cx.theme().background.opacity(0.3))
            .overflow_hidden()
            .child(preview_content)
            .into_any_element()
    }

    fn render_region_modal(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let selection = self.region_selection.as_ref()?;
        let (display_w, display_h) = selection.display_size();
        let primary_color = cx.theme().primary;
        let highlight_color = primary_color.opacity(0.15);
        let border_color = cx.theme().border;
        let overlay_background = cx.theme().background.opacity(0.85);
        let sidebar_background = cx.theme().sidebar;
        let muted_color = cx.theme().muted_foreground;
        let overlay: AnyElement = selection
            .overlay_rect()
            .map(|(x, y, w, h)| {
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .border_2()
                    .border_color(primary_color)
                    .bg(highlight_color)
                    .into_any_element()
            })
            .unwrap_or_else(|| div().into_any_element());

        let view_handle = cx.entity().clone();
        let canvas = div()
            .relative()
            .w(px(display_w))
            .h(px(display_h))
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .overflow_hidden()
            .cursor(CursorStyle::Crosshair)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::region_mouse_down))
            .on_mouse_move(cx.listener(Self::region_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::region_mouse_up))
            .child(
                img(selection.image_path.clone())
                    .object_fit(ObjectFit::Contain)
                    .w(px(display_w))
                    .h(px(display_h)),
            )
            .child(overlay)
            .on_children_prepainted(move |child_bounds, _window, cx| {
                if let Some(bounds) = child_bounds.first().copied() {
                    let handle = view_handle.clone();
                    handle.update(cx, |this, _| {
                        this.region_canvas_bounds = Some(bounds);
                        if let Some(selection) = this.region_selection.as_mut() {
                            selection.ensure_local(bounds);
                        }
                    });
                }
            });

        let apply_button = Button::new("apply-region")
            .primary()
            .label("Apply Selection")
            .on_click(cx.listener(|this, _event: &ClickEvent, _window, context| {
                let mut applied = false;
                if let Some(selection) = this.region_selection.as_ref() {
                    if let Some(region) = selection.logical_rect() {
                        match this.controller.update_capture_region(region) {
                            Ok(()) => {
                                this.refresh_status();
                                applied = true;
                            }
                            Err(err) => this.status_text = format!("{err:#}").into(),
                        }
                    } else {
                        this.status_text =
                            "Drag a rectangle on the screenshot before applying.".into();
                    }
                }
                if applied {
                    this.region_selection = None;
                    this.region_canvas_bounds = None;
                }
                context.notify();
            }));

        let cancel_button = Button::new("cancel-region-selector")
            .ghost()
            .label("Cancel")
            .on_click(cx.listener(|this, _event: &ClickEvent, _window, context| {
                this.region_selection = None;
                this.region_canvas_bounds = None;
                context.notify();
            }));

        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(overlay_background)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_5()
                        .rounded_lg()
                        .border_1()
                        .border_color(border_color)
                        .bg(sidebar_background)
                        .child(div().text_lg().font_semibold().child("📐 Region Selection"))
                        .child(div().text_sm().text_color(muted_color).child(
                            "Drag across the screenshot to capture the exact scoreboard area.",
                        ))
                        .child(canvas)
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(cancel_button)
                                .child(apply_button),
                        ),
                )
                .into_any_element(),
        )
    }

    fn region_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(selection) = self.region_selection.as_mut() {
            selection.start_drag(event.position, self.region_canvas_bounds);
            cx.notify();
        }
    }

    fn region_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(selection) = self.region_selection.as_mut() {
            selection.update_drag(event.position, self.region_canvas_bounds);
            cx.notify();
        }
    }

    fn region_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(selection) = self.region_selection.as_mut() {
            selection.finish_drag(event.position, self.region_canvas_bounds);
            cx.notify();
        }
    }

    fn render_audio_section(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let music_volume = self.music_volume_value(&self.music_volume_slider, cx);
        let ambiance_volume = self.ambiance_volume_value(&self.ambiance_volume_slider, cx);
        let music_length = self.music_length_value(&self.music_length_slider, cx);
        let ambiance_length = self.ambiance_length_value(&self.ambiance_length_slider, cx);

        let slider_row = |label: &str, value: String, slider: Slider| {
            let label_text = label.to_string();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(div().text_sm().font_semibold().child(label_text))
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(value),
                        ),
                )
                .child(slider)
        };

        div()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_lg().font_semibold().child("🔊 Playback & Mix"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("Balance celebration tracks and ambiance timing."),
                    ),
            )
            .child(slider_row(
                "Music volume",
                format!("{:.0}%", music_volume),
                Slider::new(&self.music_volume_slider),
            ))
            .child(slider_row(
                "Ambiance volume",
                format!("{:.0}%", ambiance_volume),
                Slider::new(&self.ambiance_volume_slider),
            ))
            .child(slider_row(
                "Music playback length",
                format!("{:.0}s", music_length),
                Slider::new(&self.music_length_slider),
            ))
            .child(slider_row(
                "Ambiance playback length",
                format!("{:.0}s", ambiance_length),
                Slider::new(&self.ambiance_length_slider),
            ))
    }

    fn render_detection_sensitivity_section(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let ocr_value = self.ocr_threshold_value(&self.ocr_slider, cx);
        let debounce_value = self.debounce_value(&self.debounce_slider, cx);

        let ocr_label = if ocr_value <= 0.5 {
            "Auto (Otsu)".to_string()
        } else {
            format!("{:.0}", ocr_value)
        };

        let debounce_label = format!("{:.1}s", debounce_value / 1000.0);

        let slider_row = |label: &str, value: String, slider: Slider| {
            let label_text = label.to_string();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(div().text_sm().font_semibold().child(label_text))
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(value),
                        ),
                )
                .child(slider)
        };

        div()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_lg()
                    .font_semibold()
                    .child("🎯 Detection Sensitivity"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Adjust sensitivity to match your scoreboard's typography."),
            )
            .child(slider_row(
                "OCR Threshold",
                ocr_label,
                Slider::new(&self.ocr_slider),
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("(Auto Otsu mode below 0.5)"),
            )
            .child(slider_row(
                "Goal Debounce",
                debounce_label,
                Slider::new(&self.debounce_slider),
            ))
    }

    fn render_language_section(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_lg()
                            .font_semibold()
                            .child("🌍 Detection Language"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("Choose language for goal phrase detection."),
                    ),
            )
            .child(Select::new(&self.language_select))
    }

    fn render_custom_phrases_section(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let custom_phrases = self.controller.get_custom_goal_phrases();

        let add_phrase_button =
            Button::new("add-phrase-btn")
                .label("Add Phrase")
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    let input_text = this.custom_phrase_input.read(cx).value().to_string();
                    if !input_text.trim().is_empty() {
                        match this.controller.add_custom_goal_phrase(input_text) {
                            Ok(_) => {
                                this.refresh_status();
                            }
                            Err(err) => {
                                this.status_text = format!("{err:#}").into();
                            }
                        }
                    }
                }));

        div()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_lg()
                            .font_semibold()
                            .child("✏️ Custom Goal Phrases"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("Add phrases in your language for better detection."),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .w_full()
                    .child(Input::new(&self.custom_phrase_input).flex_1())
                    .child(add_phrase_button),
            )
            .child(if custom_phrases.is_empty() {
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("No custom phrases added yet.")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(custom_phrases.iter().enumerate().map(|(idx, phrase)| {
                        let phrase_clone = phrase.clone();
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded_md()
                            .bg(cx.theme().list)
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().foreground)
                                    .child(phrase.clone())
                            )
                            .child(
                                Button::new(("remove-phrase", idx as u32))
                                    .ghost()
                                    .label("Remove")
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _window, _cx| {
                                            if let Err(err) = this
                                                .controller
                                                .remove_custom_goal_phrase(&phrase_clone)
                                            {
                                                this.status_text = format!("{err:#}").into();
                                            } else {
                                                this.refresh_status();
                                            }
                                        },
                                    )),
                            )
                    }))
                    .into_any_element()
            })
    }

    fn render_update_section(
        &mut self,
        auto_updates: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let switch = Switch::new("auto-updates")
            .label("Check for updates on startup")
            .checked(auto_updates)
            .on_click(cx.listener(|this, checked: &bool, _event, _cx| {
                if let Err(err) = this.controller.set_auto_check_updates(*checked) {
                    this.status_text = format!("{err:#}").into();
                } else {
                    this.refresh_status();
                }
            }));

        let manual_check = Button::new("manual-update-check")
            .label("Check for updates now")
            .on_click(cx.listener(|this, _event: &ClickEvent, window, cx| {
                this.controller.check_for_updates();
                this.refresh_status();
            }));

        div()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_semibold().child("🔄 Updates"))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Stay current with the latest detectors and fixes."),
            )
            .child(switch)
            .child(manual_check)
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("Status: {}", self.status_text)),
            )
    }

    fn render_diagnostics_section(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let config_path = self.controller.config_file_path();
        let logs_path = self.controller.logs_directory();

        let config_display = config_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "Unavailable".to_string());
        let logs_display = logs_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "Unavailable".to_string());

        let config_path_for_button = config_path.clone();
        let logs_path_for_button = logs_path.clone();

        let open_logs_button = Button::new("open-logs-folder")
            .ghost()
            .label("Open Logs Folder")
            .on_click(cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                if let Some(path) = logs_path_for_button.clone() {
                    let label = path.display().to_string();
                    match open::that(&path) {
                        Ok(()) => {
                            this.controller
                                .set_status(format!("Opened logs at {}", label));
                            this.refresh_status();
                        }
                        Err(err) => {
                            this.status_text = format!("Failed to open logs: {err:#}").into()
                        }
                    }
                } else {
                    this.status_text = "Log folder unavailable.".into();
                }
                cx.notify();
            }));

        let reveal_config_button = Button::new("reveal-config-file")
            .ghost()
            .label("Reveal Config File")
            .on_click(cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                if let Some(path) = config_path_for_button.clone() {
                    let label = path.display().to_string();
                    match open::that(&path) {
                        Ok(()) => {
                            this.controller
                                .set_status(format!("Opened config {}", label));
                            this.refresh_status();
                        }
                        Err(err) => {
                            this.status_text = format!("Failed to open config: {err:#}").into();
                        }
                    }
                } else {
                    this.status_text = "Config file unavailable.".into();
                }
                cx.notify();
            }));

        div()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_semibold().child("🩺 Diagnostics"))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Quick links for troubleshooting and sharing logs."),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Config file"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().foreground)
                                    .child(config_display),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Logs folder"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().foreground)
                                    .child(logs_display),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(reveal_config_button)
                    .child(open_logs_button),
            )
    }

    fn slider_value(&self, slider: &Entity<SliderState>, cx: &mut Context<Self>) -> f32 {
        let value = slider.read(cx).value().start();
        if value.is_nan() {
            0.0
        } else {
            value
        }
    }

    fn stadium_intensity_value(
        &self,
        slider: &Entity<SliderState>,
        cx: &mut Context<Self>,
    ) -> f32 {
        let value = slider.read(cx).value().start();
        if value.is_nan() {
            let state = self.controller.state();
            let guard = state.lock();
            guard.stadium_intensity * 100.0
        } else {
            value
        }
    }

    fn ocr_threshold_value(&self, slider: &Entity<SliderState>, cx: &mut Context<Self>) -> f32 {
        let value = slider.read(cx).value().start();
        if value.is_nan() {
            let state = self.controller.state();
            let guard = state.lock();
            guard.ocr_threshold as f32
        } else {
            value
        }
    }

    fn debounce_value(&self, slider: &Entity<SliderState>, cx: &mut Context<Self>) -> f32 {
        let value = slider.read(cx).value().start();
        if value.is_nan() {
            let state = self.controller.state();
            let guard = state.lock();
            guard.debounce_ms as f32
        } else {
            value
        }
    }

    fn music_volume_value(&self, slider: &Entity<SliderState>, cx: &mut Context<Self>) -> f32 {
        let value = slider.read(cx).value().start();
        if value.is_nan() {
            let state = self.controller.state();
            let guard = state.lock();
            guard.music_volume * 100.0
        } else {
            value
        }
    }

    fn ambiance_volume_value(&self, slider: &Entity<SliderState>, cx: &mut Context<Self>) -> f32 {
        let value = slider.read(cx).value().start();
        if value.is_nan() {
            let state = self.controller.state();
            let guard = state.lock();
            guard.ambiance_volume * 100.0
        } else {
            value
        }
    }

    fn music_length_value(&self, slider: &Entity<SliderState>, cx: &mut Context<Self>) -> f32 {
        let value = slider.read(cx).value().start();
        if value.is_nan() {
            let state = self.controller.state();
            let guard = state.lock();
            (guard.music_length_ms as f32 / 1000.0).clamp(1.0, 60.0)
        } else {
            value
        }
    }

    fn ambiance_length_value(&self, slider: &Entity<SliderState>, cx: &mut Context<Self>) -> f32 {
        let value = slider.read(cx).value().start();
        if value.is_nan() {
            let state = self.controller.state();
            let guard = state.lock();
            (guard.ambiance_length_ms as f32 / 1000.0).clamp(1.0, 60.0)
        } else {
            value
        }
    }

    fn toggle_music_preview(&mut self) -> Result<(), String> {
        if self.music_preview_playing {
            self.stop_music_preview();
            self.controller.set_status("Music preview stopped");
            self.refresh_status();
            return Ok(());
        }

        let path = self
            .selected_music_path()
            .ok_or_else(|| "Select a music file to preview.".to_string())?;

        self.ensure_music_preview_loaded(&path)?;

        if let Some(preview) = self.music_preview.as_ref() {
            preview.manager.stop();
            preview
                .manager
                .play_sound()
                .map_err(|e| format!("Preview failed: {e}"))?;
            self.music_preview_playing = true;
            self.controller
                .set_status(format!("Previewing {}", preview.path.display()));
            self.refresh_status();
        }

        Ok(())
    }

    fn toggle_ambiance_preview(&mut self) -> Result<(), String> {
        if self.ambiance_preview_playing {
            self.stop_ambiance_preview();
            self.controller.set_status("Ambiance preview stopped");
            self.refresh_status();
            return Ok(());
        }

        let path = {
            let state = self.controller.state();
            let guard = state.lock();
            guard
                .goal_ambiance_path
                .as_ref()
                .map(|p| PathBuf::from(p))
                .ok_or_else(|| "Add a goal cheer sound first to preview.".to_string())?
        };

        self.ensure_ambiance_preview_loaded(&path)?;

        if let Some(preview) = self.ambiance_preview.as_ref() {
            preview.manager.stop();
            preview
                .manager
                .play_sound()
                .map_err(|e| format!("Ambiance preview failed: {e}"))?;
            self.ambiance_preview_playing = true;
            self.controller
                .set_status(format!("Previewing ambiance {}", preview.path.display()));
            self.refresh_status();
        }

        Ok(())
    }

    fn selected_music_path(&self) -> Option<PathBuf> {
        let state = self.controller.state();
        let guard = state.lock();
        guard
            .selected_music_index
            .and_then(|idx| guard.music_list.get(idx))
            .map(|entry| entry.path.clone())
    }

    fn ensure_music_preview_loaded(&mut self, path: &Path) -> Result<(), String> {
        let needs_reload = self
            .music_preview
            .as_ref()
            .map(|preview| preview.path.as_path() != path)
            .unwrap_or(true);
        if !needs_reload {
            return Ok(());
        }

        self.stop_music_preview();
        // Apply offset/window trimming, with optional stadium preprocessing
        let processed_path = {
            let state = self.controller.state();
            let guard = state.lock();
            let stadium_enabled = guard.stadium_effect_enabled;
            let music_length_ms = guard.music_length_ms;
            let start_offset_ms = guard
                .selected_music_index
                .and_then(|idx| guard.goal_music_start_offsets.get(idx).copied())
                .unwrap_or(0);

            if music_length_ms > 0 {
                if stadium_enabled {
                    ensure_stadium_wav_for_window(
                        path,
                        start_offset_ms,
                        music_length_ms,
                        StadiumProfile::GoalMusic,
                        guard.stadium_intensity,
                    )
                    .unwrap_or_else(|_| path.to_path_buf())
                } else {
                    ensure_windowed_wav_for_offset(path, start_offset_ms, music_length_ms)
                        .unwrap_or_else(|_| path.to_path_buf())
                }
            } else {
                path.to_path_buf()
            }
        };

        let data = self.get_or_load_audio_data(&processed_path)?;
        let manager =
            AudioManager::from_preloaded(data).map_err(|e| format!("Preview init failed: {e}"))?;
        self.music_preview = Some(PreviewSound {
            manager,
            path: path.to_path_buf(),
        });
        Ok(())
    }

    fn ensure_ambiance_preview_loaded(&mut self, path: &Path) -> Result<(), String> {
        let needs_reload = self
            .ambiance_preview
            .as_ref()
            .map(|preview| preview.path.as_path() != path)
            .unwrap_or(true);
        if !needs_reload {
            return Ok(());
        }

        self.stop_ambiance_preview();
        // Apply offset/window trimming, with optional stadium preprocessing for ambiance
        let processed_path = {
            let state = self.controller.state();
            let guard = state.lock();
            let stadium_enabled = guard.stadium_effect_enabled;
            let start_offset_ms = guard.ambiance_start_offset_ms;
            let window_ms = guard.ambiance_length_ms;

            if window_ms > 0 {
                if stadium_enabled {
                    ensure_stadium_wav_for_window(
                        path,
                        start_offset_ms,
                        window_ms,
                        StadiumProfile::Ambiance,
                        guard.stadium_intensity,
                    )
                    .unwrap_or_else(|_| path.to_path_buf())
                } else {
                    ensure_windowed_wav_for_offset(path, start_offset_ms, window_ms)
                        .unwrap_or_else(|_| path.to_path_buf())
                }
            } else {
                path.to_path_buf()
            }
        };

        let data = self.get_or_load_audio_data(&processed_path)?;
        let manager =
            AudioManager::from_preloaded(data).map_err(|e| format!("Ambiance init failed: {e}"))?;
        self.ambiance_preview = Some(PreviewSound {
            manager,
            path: path.to_path_buf(),
        });
        Ok(())
    }

    fn get_or_load_audio_data(&mut self, path: &Path) -> Result<Arc<Vec<u8>>, String> {
        if let Some(cache) = &self.cached_audio {
            if cache.path.as_path() == path {
                return Ok(Arc::clone(&cache.data));
            }
        }

        let bytes = fs::read(path)
            .map_err(|e| format!("Failed to read audio file '{}': {e}", path.display()))?;
        let data = Arc::new(bytes);
        self.cached_audio = Some(CachedAudio {
            path: path.to_path_buf(),
            data: Arc::clone(&data),
        });
        Ok(data)
    }

    fn stop_music_preview(&mut self) {
        if let Some(preview) = &self.music_preview {
            preview.manager.stop();
        }
        self.music_preview = None;
        self.music_preview_playing = false;
    }

    fn stop_ambiance_preview(&mut self) {
        if let Some(preview) = &self.ambiance_preview {
            preview.manager.stop();
        }
        self.ambiance_preview = None;
        self.ambiance_preview_playing = false;
    }

    fn render_shortcuts_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        use std::collections::HashMap;

        // Group actions by category
        let mut categories: HashMap<&str, Vec<(ActionId, &str, String)>> = HashMap::new();

        for action_id in ActionId::all() {
            let category = action_id.category();
            let description = action_id.description();
            let keybinding = self
                .hotkey_config
                .get(action_id)
                .map(|kb| kb.format())
                .unwrap_or_else(|| "Not set".to_string());

            categories.entry(category).or_insert_with(Vec::new).push((
                action_id,
                description,
                keybinding,
            ));
        }

        // Order categories
        let category_order = [
            "Monitoring",
            "Music Library",
            "Volume",
            "Navigation",
            "Application",
        ];

        let category_cards: Vec<_> = category_order
            .iter()
            .filter_map(|category_name| {
                categories.get(category_name).map(|actions| {
                    let rows: Vec<_> = actions
                        .iter()
                        .map(|(_, description, keybinding)| {
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_4()
                                .p_3()
                                .rounded_md()
                                .hover(|s| s.bg(cx.theme().accent.opacity(0.05)))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().foreground)
                                        .child(*description),
                                )
                                .child(
                                    div()
                                        .px_3()
                                        .py_1()
                                        .rounded_md()
                                        .bg(cx.theme().muted)
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(cx.theme().primary)
                                        .child(keybinding.clone()),
                                )
                        })
                        .collect();

                    div()
                        .border_1()
                        .border_color(cx.theme().border)
                        .rounded_lg()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .text_lg()
                                .font_semibold()
                                .child(format!("⚡ {}", category_name)),
                        )
                        .child(div().flex().flex_col().gap_1().children(rows))
                })
            })
            .collect();

        let header = div()
            .flex()
            .flex_col()
            .gap_2()
            .pb_4()
            .child(
                div()
                    .text_2xl()
                    .font_bold()
                    .child("⌨️ Keyboard Shortcuts"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        "All available keyboard shortcuts. You can customize these by editing the hotkeys.json config file.",
                    ),
            );

        // Global hotkeys card (work system-wide, even when app is not focused)
        let global_hotkeys = super::global_hotkeys::GlobalHotkeySystem::get_hotkey_descriptions();
        let global_rows: Vec<_> = global_hotkeys
            .iter()
            .map(|(combo, desc)| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .p_3()
                    .rounded_md()
                    .hover(|s| s.bg(cx.theme().accent.opacity(0.05)))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().foreground)
                            .child(*desc),
                    )
                    .child(
                        div()
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .bg(cx.theme().success.opacity(0.15))
                            .border_1()
                            .border_color(cx.theme().success)
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().success)
                            .child(combo.to_string()),
                    )
            })
            .collect();

        let global_card = div()
            .border_1()
            .border_color(cx.theme().success)
            .rounded_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_lg()
                            .font_semibold()
                            .child("🌍 Global Hotkeys"),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(cx.theme().success.opacity(0.15))
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().success)
                            .child("WORKS EVERYWHERE"),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("These shortcuts work system-wide, even when the app is not focused or you're playing in fullscreen."),
            )
            .child(div().flex().flex_col().gap_1().children(global_rows));

        let config_info = div()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child("📁 Configuration File"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!(
                        "Shortcuts are stored in: {}",
                        HotkeyConfig::config_path()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|_| "unknown".to_string())
                    )),
            );

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(header)
            .child(global_card)
            .children(category_cards)
            .child(config_info)
    }

    fn render_help_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let quick_steps = [
            "Add celebration music and ambiance tracks from the Library tab.",
            "Pick your preferred leagues/teams so detections stay relevant.",
            "Capture and preview the goal banner region under Detection.",
            "Start monitoring (or press Cmd+1) before your match kicks off.",
        ];

        let quick_step_rows = quick_steps
            .iter()
            .map(|step| {
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("•"),
                    )
                    .child(div().text_sm().child(*step))
            })
            .collect::<Vec<_>>();

        let quick_start_card = div()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_semibold().child("🚀 Quick Start"))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Follow these steps to get cheers playing in minutes."),
            )
            .child(div().flex().flex_col().gap_2().children(quick_step_rows));

        let shortcuts = [
            ("Cmd + 1", "Start/stop monitoring instantly"),
            ("Cmd + Shift + R", "Capture a new goal region"),
            ("Cmd + K", "Focus the help/search drawer"),
            ("Cmd + Option + ←/→", "Switch tabs"),
        ];

        let shortcut_rows = shortcuts
            .iter()
            .map(|(combo, desc)| {
                div()
                    .flex()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().primary)
                            .child(*combo),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().foreground)
                            .child(*desc),
                    )
            })
            .collect::<Vec<_>>();

        let shortcuts_card = div()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_lg()
                    .font_semibold()
                    .child("⌨️ Keyboard Shortcuts"),
            )
            .child(div().flex().flex_col().gap_2().children(shortcut_rows));

        let troubleshooting_tips = [
            ("Region preview empty?", "Re-run Select Region and ensure screen recording permissions are granted in System Settings."),
            ("Missed detections?", "Adjust OCR Threshold and Debounce settings in the Settings tab under Detection Sensitivity."),
            ("Audio stutters?", "Reduce playback length or lower volume levels in Settings → Playback & Mix."),
            ("Still having issues?", "Check the log files to diagnose problems. Logs contain detailed error messages and detection info."),
        ];

        let troubleshooting_rows = troubleshooting_tips
            .iter()
            .map(|(issue, solution)| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().accent)
                            .child(*issue),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(*solution),
                    )
            })
            .collect::<Vec<_>>();

        let logs_path = self.controller.logs_directory();
        let logs_button = {
            let logs_for_button = logs_path.clone();
            Button::new("help-open-logs")
                .ghost()
                .label("📁 Open Logs Folder")
                .w_full()
                .on_click(cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                    if let Some(path) = logs_for_button.clone() {
                        let label = path.display().to_string();
                        match open::that(&path) {
                            Ok(()) => {
                                this.controller
                                    .set_status(format!("Opened logs at {}", label));
                                this.refresh_status();
                            }
                            Err(err) => {
                                this.status_text = format!("Failed to open logs: {err:#}").into();
                            }
                        }
                    } else {
                        this.status_text = "Log folder unavailable.".into();
                    }
                    cx.notify();
                }))
        };

        let troubleshooting_card = div()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_semibold().child("🧪 Troubleshooting"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(troubleshooting_rows),
            )
            .child(logs_button);

        // Application Info Card
        let app_version = "0.2.4";
        let config_path = self.controller.config_file_path();
        let config_button = {
            let config_for_button = config_path.clone();
            Button::new("help-open-config")
                .ghost()
                .label("⚙️ Open Config Folder")
                .w_full()
                .on_click(cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                    if let Some(path) = config_for_button.as_ref().and_then(|p| p.parent()) {
                        match open::that(path) {
                            Ok(()) => {
                                this.controller
                                    .set_status(format!("Opened config at {}", path.display()));
                                this.refresh_status();
                            }
                            Err(err) => {
                                this.status_text = format!("Failed to open config: {err:#}").into();
                            }
                        }
                    } else {
                        this.status_text = "Config folder unavailable.".into();
                    }
                    cx.notify();
                }))
        };

        let app_info_card = div()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_semibold().child("ℹ️ Application Info"))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Version and configuration details."),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(div().text_sm().font_semibold().child("Version"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().foreground)
                            .child(format!("v{}", app_version)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(div().text_sm().font_semibold().child("App Name"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().foreground)
                            .child("FM Goal Music"),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(if let Some(ref path) = config_path {
                        format!("Config: {}", path.display())
                    } else {
                        "Config location unavailable".to_string()
                    }),
            )
            .child(config_button);

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_4()
                    .child(div().flex_grow().min_w(px(320.0)).child(quick_start_card))
                    .child(div().flex_grow().min_w(px(320.0)).child(shortcuts_card)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_4()
                    .child(
                        div()
                            .flex_grow()
                            .min_w(px(320.0))
                            .child(troubleshooting_card),
                    )
                    .child(div().flex_grow().min_w(px(320.0)).child(app_info_card)),
            )
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.controller.state();
        let guard = state.lock();
        let process_state = guard.process_state;
        let selected_team = guard.selected_team.clone();
        drop(guard);

        let toggle_shortcut = self
            .hotkey_config
            .get(ActionId::ToggleMonitoring)
            .map(|kb| format!(" ({})", kb.format()))
            .unwrap_or_default();

        let control_button = if process_state.is_running() {
            Button::new("stop-detection")
                .text_color(gpui::white())
                .bg(gpui::rgb(0x059669))
                .label(format!("Stop Monitoring{}", toggle_shortcut))
                .w_full()
                .h(px(40.0))
                .on_click(cx.listener(|this, _event: &ClickEvent, _window, _cx| {
                    if let Err(err) = this.controller.stop_monitoring() {
                        this.status_text = format!("{err:#}").into();
                    } else {
                        this.refresh_status();
                    }
                }))
        } else {
            Button::new("start-detection")
                .text_color(gpui::white())
                .bg(gpui::rgb(0x059669))
                .label(format!("Start Monitoring{}", toggle_shortcut))
                .w_full()
                .h(px(40.0))
                .on_click(cx.listener(|this, _event: &ClickEvent, _window, _cx| {
                    if let Err(err) = this.controller.start_monitoring() {
                        this.status_text = format!("{err:#}").into();
                    } else {
                        this.refresh_status();
                    }
                }))
        };

        let team_summary = selected_team
            .map(|team| format!("Watching {}", team.display_name))
            .unwrap_or_else(|| "Watching any team".to_string());

        div()
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().sidebar_foreground)
            .min_w(px(240.0))
            .max_w(px(320.0))
            .flex_shrink()
            .h_full()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                if let Some(image) =
                                    self.get_embedded_png("assets/fmgoalmusic_logo.png")
                                {
                                    img(image)
                                        .w(px(24.0))
                                        .h(px(24.0))
                                        .rounded_full()
                                        .object_fit(ObjectFit::Contain)
                                        .into_any()
                                } else {
                                    div().text_lg().child("🎵").into_any()
                                },
                            )
                            .child(div().text_lg().font_black().child("FM Goal Musics")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("Monitoring: Monitor 1"),
                    ),
            )
            .child(control_button)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(AppTab::ALL.iter().enumerate().map(|(idx, tab)| {
                        let tab_value = *tab;
                        Button::new(("sidebar-tab", idx))
                            .ghost()
                            .selected(self.active_tab == tab_value)
                            .px_3()
                            .py_3()
                            .h(px(40.0))
                            .w_full()
                            .justify_start()
                            .when(self.active_tab == tab_value, |b| b.bg(gpui::rgb(0x252525)))
                            .on_click(cx.listener(
                                move |this, _event: &ClickEvent, _window, _cx| {
                                    this.active_tab = tab_value;
                                },
                            ))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(self.render_tab_icon(tab_value))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .child(tab_value.title()),
                                            ),
                                    ),
                            )
                    })),
            )
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.controller.state();
        let guard = state.lock();
        let region = guard.capture_region;
        drop(guard);

        div()
            .flex()
            .flex_wrap()
            .justify_between()
            .gap_2()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(format!(
                "Capture region: X={}, Y={}, W={}, H={}",
                region[0], region[1], region[2], region[3]
            ))
            .child(
                div().child("Hotkeys: Cmd+1 start/stop · Cmd+Shift+R region selector · Cmd+K help"),
            )
    }
}

impl Render for MainView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.status_text = self.controller.status_message().into();

        let content = match self.active_tab {
            AppTab::Dashboard => self.render_dashboard_tab(cx).into_any_element(),
            AppTab::Library => self.render_library_tab(cx).into_any_element(),
            AppTab::TeamSelection => self.render_team_tab(cx).into_any_element(),
            AppTab::Detection => self.render_detection_tab(cx).into_any_element(),
            AppTab::Settings => self.render_settings_tab(cx).into_any_element(),
            AppTab::Shortcuts => self.render_shortcuts_tab(cx).into_any_element(),
            AppTab::Help => self.render_help_tab(cx).into_any_element(),
        };

        div()
            .track_focus(&self.focus_handle) // Enable focus tracking for keyboard shortcuts
            .key_context("main_view") // Set key context for action dispatch
            // Primary shortcuts
            .on_action(cx.listener(Self::toggle_monitoring))
            .on_action(cx.listener(Self::preview_play_pause))
            .on_action(cx.listener(Self::stop_goal_music))
            // Navigation shortcuts
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::previous_tab))
            .on_action(cx.listener(Self::open_help))
            // Region selector shortcuts
            .on_action(cx.listener(Self::open_region_selector))
            .on_action(cx.listener(Self::capture_preview))
            // Music library shortcuts
            .on_action(cx.listener(Self::add_music_file))
            .on_action(cx.listener(Self::remove_music_file))
            // Volume control shortcuts
            .on_action(cx.listener(Self::increase_volume))
            .on_action(cx.listener(Self::decrease_volume))
            .on_action(cx.listener(Self::increase_ambiance_volume))
            .on_action(cx.listener(Self::decrease_ambiance_volume))
            // Application shortcuts
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::check_for_updates))
            .on_action(cx.listener(Self::quit_app))
            // Manual key handlers for keys that shouldn't be bound globally
            // Space key for preview play/pause (only when not typing)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "space" && !event.keystroke.modifiers.control && !event.keystroke.modifiers.alt && !event.keystroke.modifiers.shift && !event.keystroke.modifiers.platform {
                    if !this.is_any_input_focused(window, cx) && this.active_tab == AppTab::Library {
                        if let Err(err) = this.toggle_music_preview() {
                            this.status_text = err.into();
                        }
                        cx.notify();
                    }
                }
            }))
            .flex()
            .size_full()
            .bg(cx.theme().background)
            .relative()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(cx.theme().primary.opacity(0.03)),
            )
            .text_color(cx.theme().foreground)
            .child(self.render_sidebar(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_grow()
                    .min_w(px(360.0))
                    .h_full()
                    .gap_4()
                    .p_5()
                    .child(
                        div()
                            .pr(px(6.0))
                            .child(content)
                            .scrollable(ScrollbarAxis::Vertical)
                            .flex_grow(),
                    )
                    .child(self.render_footer(cx)),
            )
            // Confirmation dialogs as overlays
            .when_some(self.confirm_delete_team.clone(), |parent, (league, team_key)| {
                parent.child(self.render_delete_confirmation_dialog(&league, &team_key, cx))
            })
            .when_some(self.confirm_restore_team.clone(), |parent, (league, team_key)| {
                parent.child(self.render_restore_confirmation_dialog(&league, &team_key, cx))
            })
    }
}

impl Focusable for MainView {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
