use super::*;

impl MainView {
    fn render_tab_icon(&self, tab: AppTab) -> AnyElement {
        match tab {
            AppTab::Dashboard => self.render_png_icon("assets/icons/dashboard.png", 18.0, "🏟️"),
            AppTab::Library => self.render_png_icon("assets/icons/library.png", 18.0, "🎵"),
            AppTab::TeamSelection => self.render_png_icon("assets/icons/team.png", 18.0, "⚽"),
            AppTab::Detection => self.render_png_icon("assets/icons/detection.png", 18.0, "🛰"),
            AppTab::Settings => self.render_png_icon("assets/icons/settings.png", 18.0, "⚙️"),
            AppTab::Shortcuts => self.render_png_icon("assets/icons/keyboard.png", 18.0, "⌨️"),
            AppTab::Help => self.render_png_icon("assets/icons/help.png", 18.0, "ℹ️"),
        }
    }

    pub(super) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.controller.state();
        let guard = state.lock();
        let process_state = guard.process_state;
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
                                    .child(div().flex().flex_col().gap_0().child(
                                        div().text_sm().font_semibold().child(tab_value.title()),
                                    )),
                            )
                    })),
            )
    }
}
