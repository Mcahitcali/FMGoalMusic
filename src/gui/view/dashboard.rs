use super::*;

impl MainView {
    pub(super) fn render_dashboard_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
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
}
