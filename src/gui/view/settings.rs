use super::*;

impl MainView {
    pub(super) fn render_settings_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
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
                                    .child(phrase.clone()),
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
            .on_click(cx.listener(|this, _event: &ClickEvent, _window, _cx| {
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

    fn stadium_intensity_value(&self, slider: &Entity<SliderState>, cx: &mut Context<Self>) -> f32 {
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
}
