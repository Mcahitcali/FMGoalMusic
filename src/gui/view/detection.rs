use super::*;

pub(super) struct RegionSelection {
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
    pub(super) fn from_capture(capture: RegionCapture) -> Self {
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

impl MainView {
    pub(super) fn render_detection_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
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
}
