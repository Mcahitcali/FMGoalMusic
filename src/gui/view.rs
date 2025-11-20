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
    button::{Button, ButtonVariants},
    input::{Input, InputState},
    scroll::ScrollbarAxis,
    select::{Select, SelectEvent, SelectItem, SelectState},
    slider::{Slider, SliderEvent, SliderState},
    switch::Switch,
    ActiveTheme, Disableable, IndexPath, Selectable, Sizable, StyledExt,
};

use super::actions::*;
use super::controller::{GuiController, RegionCapture};
use super::hotkeys::{ActionId, HotkeyConfig};
use super::state::AppTab;
use crate::audio::AudioManager;
use crate::stadium_audio::{
    ensure_stadium_wav_for_window, ensure_windowed_wav_for_offset, StadiumProfile,
    MAX_STADIUM_WINDOW_MS,
};
use crate::state::{MusicEntry, ProcessState};
mod dashboard;
mod detection;
mod help;
mod library;
mod settings;
mod shortcuts;
mod sidebar;
mod team;

use detection::RegionSelection;
use library::{CachedAudio, PreviewSound};
use team::{AddTeamForm, EditMode};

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
    team_being_hovered: Option<(String, String)>, // (league, team_key)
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
        if self
            .add_team_form
            .team_name_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            return true;
        }
        if self
            .add_team_form
            .new_league_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            return true;
        }
        if self
            .add_team_form
            .variations_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            return true;
        }

        // Check other inputs
        if self
            .custom_phrase_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            return true;
        }
        if self
            .goal_offset_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            return true;
        }
        if self
            .ambiance_offset_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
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
        cx.spawn(
            |weak: gpui::WeakEntity<MainView>, app: &mut gpui::AsyncApp| {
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
                                    this.status_text =
                                        format!("Failed to add music: {err:#}").into();
                                } else {
                                    this.status_text = format!("Added: {}", path.display()).into();
                                    this.active_tab = AppTab::Library; // Switch to library tab
                                }
                                cx.notify();
                            });
                        });
                    }
                }
            },
        )
        .detach();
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
                if event.keystroke.key == "space"
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.alt
                    && !event.keystroke.modifiers.shift
                    && !event.keystroke.modifiers.platform
                {
                    if !this.is_any_input_focused(window, cx) && this.active_tab == AppTab::Library
                    {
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
            .when_some(
                self.confirm_delete_team.clone(),
                |parent, (league, team_key)| {
                    parent.child(self.render_delete_confirmation_dialog(&league, &team_key, cx))
                },
            )
            .when_some(
                self.confirm_restore_team.clone(),
                |parent, (league, team_key)| {
                    parent.child(self.render_restore_confirmation_dialog(&league, &team_key, cx))
                },
            )
    }
}

impl Focusable for MainView {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
