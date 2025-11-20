use super::*;

pub(super) struct PreviewSound {
    manager: AudioManager,
    path: PathBuf,
}

pub(super) struct CachedAudio {
    path: PathBuf,
    data: Arc<Vec<u8>>,
}

impl MainView {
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

    pub(super) fn render_library_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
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
        let intensity_pct = self.stadium_intensity_slider.read(cx).value().start();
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
                        cx.spawn(
                            |weak: gpui::WeakEntity<MainView>, app: &mut gpui::AsyncApp| {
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
                                            let _ = weak.update(
                                                app_ctx,
                                                move |this: &mut MainView, cx| {
                                                    if let Err(err) =
                                                        this.controller.add_music_file(path)
                                                    {
                                                        this.status_text =
                                                            format!("{err:#}").into();
                                                    } else {
                                                        this.refresh_status();
                                                    }
                                                    cx.notify();
                                                },
                                            );
                                        });
                                    }
                                }
                            },
                        )
                        .detach();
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
                        cx.spawn(
                            |weak: gpui::WeakEntity<MainView>, app: &mut gpui::AsyncApp| {
                                let app = app.clone();
                                async move {
                                    if let Some(handle) = rfd::AsyncFileDialog::new()
                                        .add_filter("Audio", &["wav"])
                                        .pick_file()
                                        .await
                                    {
                                        let path = handle.path().to_path_buf();
                                        let _ = app.update(|app_ctx: &mut App| {
                                            let _ = weak.update(
                                                app_ctx,
                                                move |this: &mut MainView, cx| {
                                                    if let Err(err) = this
                                                        .controller
                                                        .set_goal_ambiance_path(Some(path))
                                                    {
                                                        this.status_text =
                                                            format!("{err:#}").into();
                                                    } else {
                                                        this.refresh_status();
                                                    }
                                                    cx.notify();
                                                },
                                            );
                                        });
                                    }
                                }
                            },
                        )
                        .detach();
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
                                .child(Input::new(&self.ambiance_offset_input).w(px(72.0)))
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
                                                if let Some(mut ms) = Self::parse_mmss_to_ms(&raw) {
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
            return Some(
                mins.saturating_mul(60_000)
                    .saturating_add(secs.saturating_mul(1_000)),
            );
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
                let duration_ms = self.get_audio_duration_ms(entry.path.to_str().unwrap_or(""));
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
                        .child(Input::new(&self.goal_offset_input).w(px(72.0)))
                        .child(
                            Button::new("goal-offset-apply")
                                .ghost()
                                .label("Set")
                                .on_click(cx.listener(
                                    move |this, _event: &ClickEvent, _window, cx| {
                                        if let Some(idx) = idx_opt {
                                            let raw =
                                                this.goal_offset_input.read(cx).value().to_string();
                                            if let Some(mut ms) = Self::parse_mmss_to_ms(&raw) {
                                                let max_by_track = this
                                                    .get_audio_duration_ms(
                                                        track_path.to_str().unwrap_or(""),
                                                    )
                                                    .unwrap_or(MAX_STADIUM_WINDOW_MS);
                                                let max_ms =
                                                    max_by_track.min(MAX_STADIUM_WINDOW_MS);
                                                if ms > max_ms {
                                                    ms = max_ms;
                                                }
                                                if let Err(err) = this
                                                    .controller
                                                    .set_goal_music_start_offset(idx, ms)
                                                {
                                                    this.status_text = format!("{err:#}").into();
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

    pub(super) fn toggle_music_preview(&mut self) -> Result<(), String> {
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

    pub(super) fn toggle_ambiance_preview(&mut self) -> Result<(), String> {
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
}
