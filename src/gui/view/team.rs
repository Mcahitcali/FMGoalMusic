use super::*;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum EditMode {
    Add,
    Edit { league: String, team_key: String },
}

pub(super) struct AddTeamForm {
    pub(super) mode: EditMode,
    pub(super) expanded: bool,
    pub(super) use_existing_league: bool,
    pub(super) selected_league: Option<String>,
    pub(super) error: Option<String>,
    pub(super) team_name_input: Entity<InputState>,
    pub(super) new_league_input: Entity<InputState>,
    pub(super) variations_input: Entity<InputState>,
    pub(super) logo_path: Option<PathBuf>,
    pub(super) logo_preview: Option<Arc<GpuiImage>>,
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

    pub(super) fn render_team_logo(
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

    pub(super) fn render_team_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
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
            .on_click(cx.listener(|this, _event: &ClickEvent, _window, _cx| {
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
        _idx: usize,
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
                                        this.edit_team_clicked(
                                            league.clone(),
                                            key.clone(),
                                            window,
                                            cx,
                                        );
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
                                            this.delete_team_clicked(
                                                league.clone(),
                                                key.clone(),
                                                cx,
                                            );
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
                                            this.restore_team_clicked(
                                                league.clone(),
                                                key.clone(),
                                                cx,
                                            );
                                        }
                                    }),
                                )
                                .child(self.render_png_icon("assets/icons/restore.png", 14.0, "↺")),
                        )
                    }),
            )
    }

    pub(super) fn render_delete_confirmation_dialog(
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

    pub(super) fn render_restore_confirmation_dialog(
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
                    cx.spawn(
                        |weak: gpui::WeakEntity<MainView>, app: &mut gpui::AsyncApp| {
                            let app = app.clone();
                            async move {
                                if let Some(handle) = rfd::AsyncFileDialog::new()
                                    .add_filter("PNG Images", &["png"])
                                    .pick_file()
                                    .await
                                {
                                    let path = handle.path().to_path_buf();
                                    let _ = app.update(|app_ctx: &mut App| {
                                        let _ =
                                            weak.update(app_ctx, move |this: &mut MainView, cx| {
                                                match this.try_set_logo_preview(&path) {
                                                    Ok(()) => {
                                                        this.add_team_form.logo_path =
                                                            Some(path.clone());
                                                        this.add_team_form.error = None;
                                                        this.status_text =
                                                            "Team logo updated".into();
                                                    }
                                                    Err(err) => {
                                                        this.add_team_form.logo_path = None;
                                                        this.add_team_form.logo_preview = None;
                                                        this.add_team_form.error = Some(err);
                                                        this.status_text =
                                                            "Failed to load logo".into();
                                                    }
                                                }
                                                cx.notify();
                                            });
                                    });
                                }
                            }
                        },
                    )
                    .detach();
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
}
