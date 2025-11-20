use super::*;

impl MainView {
    pub(super) fn render_help_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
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
}
