use super::*;
use crate::gui::global_hotkeys::GlobalHotkeySystem;

impl MainView {
    pub(super) fn render_shortcuts_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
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
        let global_hotkeys = GlobalHotkeySystem::get_hotkey_descriptions();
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
}
