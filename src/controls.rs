use super::*;
use layout::{BG, FIELD, LINE, MUTED, TEXT};
pub fn place(ui: &mut Ui, r: Rect, w: impl Widget) -> Response {
    ui.new_child(
        UiBuilder::new()
            .max_rect(r)
            .layout(Layout::centered_and_justified(Direction::TopDown)),
    )
    .add(w)
}
fn ease(x: f64) -> f32 {
    1. - (1. - x.clamp(0., 1.) as f32).powi(3)
}
// Both helpers follow the animation time of the style. Zero turns them off.
// Repaints stop as soon as the movement ends.
fn moving(ctx: &Context) {
    eframe::SMOOTH.store(true, std::sync::atomic::Ordering::Relaxed);
    ctx.request_repaint();
}
/// Eased 0 to 1 after `key` changed or the element came back on screen.
pub fn enter(ctx: &Context, id: Id, key: u64) -> f32 {
    let time = ctx.style().animation_time as f64 * 1.5;
    if time <= 0. {
        return 1.;
    }
    let (now, pass) = (ctx.input(|i| i.time), ctx.cumulative_pass_nr());
    let start = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_insert_with(id, || (key, now, pass));
        if state.0 != key || state.2 + 1 < pass {
            (state.0, state.1) = (key, now);
        }
        state.2 = pass;
        state.1
    });
    let x = (now - start) / time;
    if x < 1. {
        moving(ctx);
    }
    ease(x)
}
/// Eased movement to `target`. Starts at the target when first shown.
pub fn glide(ctx: &Context, id: Id, target: f32) -> f32 {
    let time = ctx.style().animation_time as f64 * 1.4;
    if time <= 0. {
        return target;
    }
    let (now, pass) = (ctx.input(|i| i.time), ctx.cumulative_pass_nr());
    let (value, x) = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_insert_with(id, || (target, target, now - time, pass));
        if state.3 + 1 < pass {
            *state = (target, target, now - time, pass);
        }
        let value = |s: &(f32, f32, f64, u64)| s.0 + (s.1 - s.0) * ease((now - s.2) / time);
        if state.1 != target {
            *state = (value(state), target, now, pass);
        }
        state.3 = pass;
        (value(state), (now - state.2) / time)
    });
    if x < 1. {
        moving(ctx);
    }
    value
}
#[test]
fn motion_starts_ends_and_can_be_off() {
    let ctx = Context::default();
    let id = Id::new("motion");
    let run = |time: f64, target: f32, key: u64| {
        let mut out = (0., 0.);
        let _ = ctx.run(
            RawInput {
                time: Some(time),
                ..Default::default()
            },
            |ctx| out = (glide(ctx, id, target), enter(ctx, id.with(1), key)),
        );
        out
    };
    ctx.style_mut(|s| s.animation_time = 0.1);
    assert_eq!(run(0., 2., 7), (2., 0.));
    assert_eq!(run(1., 2., 7), (2., 1.));
    // A new target starts from the current place and arrives exactly.
    assert_eq!(run(1.01, 5., 8), (2., 0.));
    let (x, t) = run(1.05, 5., 8);
    assert!(x > 2. && x < 5. && t > 0. && t < 1.);
    assert_eq!(run(2., 5., 8), (5., 1.));
    ctx.style_mut(|s| s.animation_time = 0.);
    assert_eq!(run(2.01, 9., 9), (9., 1.));
}
// egui switches button colours in one step. Blend them from the last frame's state.
fn soften(ui: &mut Ui) -> f32 {
    let id = ui.next_auto_id();
    let last = ui.ctx().read_response(id);
    let on = |f: fn(&Response) -> bool| ui.is_enabled() && last.as_ref().is_some_and(f);
    let (over, down) = (on(|r| r.hovered()), on(|r| r.is_pointer_button_down_on()));
    let over = ui.ctx().animate_bool(id.with("over"), over);
    let down = ui.ctx().animate_bool(id.with("down"), down);
    let w = &mut ui.visuals_mut().widgets;
    let mix = |a: Color32, b: Color32, c: Color32| a.lerp_to_gamma(b, over).lerp_to_gamma(c, down);
    let fill = mix(w.inactive.weak_bg_fill, w.hovered.weak_bg_fill, w.active.weak_bg_fill);
    let line = mix(w.inactive.bg_stroke.color, w.hovered.bg_stroke.color, w.active.bg_stroke.color);
    for state in [&mut w.inactive, &mut w.hovered, &mut w.active] {
        state.weak_bg_fill = fill;
        state.bg_stroke.color = line;
    }
    down
}
// Buttons share the same radius and hover colors in forms, settings and tools.
pub fn choice(ui: &mut Ui, rect: Rect, label: &str, active: bool) -> Response {
    button(ui, rect, label, active, false)
}
pub fn button(ui: &mut Ui, rect: Rect, label: &str, active: bool, primary: bool) -> Response {
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::centered_and_justified(Direction::TopDown)),
    );
    if active && child.is_enabled() {
        let w = &mut child.visuals_mut().widgets;
        for (state, color) in [
            (&mut w.inactive, TEXT),
            (&mut w.hovered, Color32::from_rgb(227, 227, 233)),
            (&mut w.active, Color32::from_rgb(207, 207, 215)),
        ] {
            state.weak_bg_fill = if primary {
                layout::green().lerp_to_gamma(BG, (247. - color.r() as f32) * 0.004)
            } else {
                color
            };
            state.bg_stroke = Stroke::NONE;
        }
    }
    let ink = if !child.is_enabled() {
        TEXT
    } else if active {
        BG
    } else {
        TEXT
    };
    let text = RichText::new(label)
        .font(font(if compact(ui) { 12.5 } else { 14. }, true))
        .color(ink);
    let down = soften(&mut child);
    child.set_max_size(rect.size());
    // Pressing sinks the button by a pixel.
    let response = child.add(Button::new(text).truncate().min_size(rect.size() - Vec2::splat(2. * down)));
    if ui
        .painter()
        .layout_no_wrap(
            label.to_owned(),
            font(if compact(ui) { 12.5 } else { 14. }, true),
            ink,
        )
        .size()
        .x
        > rect.width() - 18.
    {
        tooltip(&response, label);
    }
    response
}

// The cursor can jump between controls in a single frame when the window is idle.
// Require dwell on this specific target, even when egui has no velocity samples.
pub fn tooltip(response: &Response, text: &str) {
    // During its first sizing pass the tooltip may briefly cover its own anchor.
    if !response.hovered()
        && !(response.is_tooltip_open()
            && response
                .ctx
                .pointer_hover_pos()
                .is_some_and(|p| response.interact_rect.contains(p)))
    {
        return;
    }
    let ctx = &response.ctx;
    let (now, moved) = ctx.input(|i| {
        (
            i.time,
            i.pointer.delta() != Vec2::ZERO || i.pointer.any_down(),
        )
    });
    let pass = ctx.cumulative_pass_nr();
    let target = response.id.with(text);
    let elapsed = ctx.data_mut(|d| {
        let state =
            d.get_temp_mut_or_insert_with(Id::new("last-tooltip-target"), || (target, pass, now));
        if moved || state.0 != target || state.1 + 1 < pass {
            *state = (target, pass, now);
        }
        state.1 = pass;
        now - state.2
    });
    let wait = ctx.style().interaction.tooltip_delay as f64 - elapsed;
    if wait > 0. {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
    } else {
        response.clone().on_hover_text(text);
    }
}
pub fn single_line(
    ui: &Ui,
    value: &str,
    f: FontId,
    color: Color32,
    width: f32,
) -> std::sync::Arc<Galley> {
    let mut job = eframe::egui::text::LayoutJob::simple_singleline(value.into(), f, color);
    job.wrap.max_width = width.max(1.);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.painter().layout_job(job)
}

pub fn compact(ui: &Ui) -> bool {
    ui.ctx().input(|i| i.screen_rect().width() < 580.)
}
pub fn font(px: f32, bold: bool) -> FontId {
    FontId::new(
        px,
        if bold {
            FontFamily::Name("bold".into())
        } else {
            FontFamily::Proportional
        },
    )
}
pub fn width(ui: &Ui) -> f32 {
    (ui.available_width() * 0.52).min(340.)
}
fn exact(ui: &mut Ui, h: f32) -> Rect {
    let gap = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.;
    let r = ui.allocate_space(vec2(ui.available_width(), h)).1;
    ui.spacing_mut().item_spacing.y = gap;
    r
}
pub fn row(ui: &mut Ui, label: &str, hint: &str, control: f32, strong: bool) -> (Rect, Rect) {
    let small = compact(ui);
    let area = (ui.available_width() - control - if small { 7. } else { 14. }).max(24.);
    let title = ui.painter().layout(
        label.into(),
        font(if small { 13. } else { 14. }, strong),
        TEXT,
        area,
    );
    let sub = ui.painter().layout(
        hint.into(),
        font(if small { 12. } else { 13. }, false),
        MUTED,
        area,
    );
    let gap = if small { 1. } else { 4. };
    let h = title.size().y
        + if hint.is_empty() {
            0.
        } else {
            sub.size().y + gap
        };
    let r = exact(
        ui,
        if small {
            36_f32.max(h + 10.)
        } else {
            60_f32.max(h + 16.)
        },
    );
    let pos = r.left_center() - vec2(0., h / 2.);
    if !hint.is_empty() {
        ui.painter()
            .galley(pos + vec2(0., title.size().y + gap), sub, MUTED);
    }
    ui.painter().galley(pos, title, TEXT);
    if !label.is_empty() {
        ui.painter()
            .hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0_f32, LINE));
    }
    (
        r,
        Rect::from_center_size(
            r.right_center() - vec2(control / 2., 0.),
            vec2(control, if small { 29. } else { 38. }),
        ),
    )
}
/// All checkboxes share the same mark, focus ring and keyboard behaviour.
/// The row, including its label, is one click target.
pub fn checkbox(ui: &mut Ui, value: &mut bool, label: &str) -> Response {
    let small = compact(ui);
    let offset = if small { 27. } else { 31. };
    let width = ui.available_width();
    let text = ui.painter().layout(
        label.into(),
        font(if small { 13. } else { 14. }, true),
        TEXT,
        (width - offset).max(1.),
    );
    let height = ui.spacing().interact_size.y.max(text.size().y + 6.);
    let (row, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let center = row.left_center() + vec2(if small { 9. } else { 10. }, 0.);
    ui.painter().galley(
        row.left_center() + vec2(offset, -text.size().y / 2.),
        text,
        TEXT,
    );
    check_mark(ui, response, center, value, label)
}

/// Compact selection column. The neighboring name or destination stays independently clickable.
pub fn checkbox_at(ui: &mut Ui, rect: Rect, value: &mut bool, label: &str) -> Response {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    let (_, response) = child.allocate_exact_size(rect.size(), Sense::click());
    check_mark(&child, response, rect.center(), value, label)
}

fn check_mark(
    ui: &Ui,
    mut response: Response,
    center: Pos2,
    value: &mut bool,
    label: &str,
) -> Response {
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *value, label));
    let hover = ui
        .ctx()
        .animate_bool(response.id.with("hover"), response.hovered());
    let side = if compact(ui) { 18. } else { 20. };
    let square = Rect::from_center_size(center, Vec2::splat(side));
    let p = ui.painter();
    let border = Color32::from_rgb(87, 87, 98).lerp_to_gamma(layout::green(), hover);
    let fill = if *value {
        layout::green().lerp_to_gamma(layout::bright(), hover)
    } else {
        FIELD.lerp_to_gamma(Color32::from_rgb(36, 41, 43), hover)
    };
    let fill = if response.is_pointer_button_down_on() {
        fill.lerp_to_gamma(BG, 0.17)
    } else {
        fill
    };
    p.rect(
        square,
        5,
        fill,
        if *value {
            Stroke::NONE
        } else {
            Stroke::new(1.2_f32, border)
        },
        StrokeKind::Inside,
    );
    if *value {
        let points = [
            center + vec2(-0.25, 0.) * side,
            center + vec2(-0.065, 0.18) * side,
            center + vec2(0.26, -0.19) * side,
        ];
        let stroke = Stroke::new(side * 0.12, BG);
        p.add(Shape::line(points.to_vec(), stroke));
        for point in points {
            p.circle_filled(point, stroke.width * 0.5, BG);
        }
    }
    if response.has_focus() && !response.hovered() {
        p.rect_stroke(
            square.expand(2.),
            7,
            Stroke::new(1.0_f32, MUTED),
            StrokeKind::Outside,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn switch(ui: &mut Ui, value: &mut bool, label: &str) -> bool {
    setting(ui, value, label, "", false)
}
pub fn setting(ui: &mut Ui, value: &mut bool, label: &str, hint: &str, bold: bool) -> bool {
    let (r, area) = row(ui, label, hint, 34., bold);
    let mut res = ui
        .interact(r, ui.id().with(("switch", label)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if res.clicked() {
        *value = !*value;
        res.mark_changed()
    }
    res.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *value, label));
    let t = glide(ui.ctx(), res.id.with("enabled"), f32::from(u8::from(*value)));
    let track = Rect::from_center_size(area.center(), vec2(34., 20.));
    let over = ui.ctx().animate_bool(res.id.with("over"), res.hovered());
    let off = Color32::from_rgb(65, 65, 73).lerp_to_gamma(Color32::from_rgb(89, 89, 99), over);
    let on = layout::green().lerp_to_gamma(layout::bright(), over);
    ui.painter()
        .rect_filled(track, 10, off.lerp_to_gamma(on, t));
    // The knob stretches while it travels.
    let stretch = 3. * (1. - (2. * t - 1.).powi(2));
    ui.painter().rect_filled(
        Rect::from_center_size(
            track.left_center() + vec2(10. + 14. * t, 0.),
            vec2(14. + 2. * stretch, 14. - stretch * 0.5),
        ),
        7,
        BG,
    );
    if res.has_focus() && !res.hovered() {
        ui.painter().rect_stroke(
            track.expand(2.),
            12,
            Stroke::new(1.0_f32, MUTED),
            StrokeKind::Outside,
        );
    }
    res.changed()
}
pub fn tabs(ui: &mut Ui, key: &str, selected: &mut usize, labels: &[&str]) -> bool {
    let small = compact(ui);
    let pad = if small { 3. } else { 4. };
    let frame = exact(ui, if small { 30. } else { 40. });
    ui.painter()
        .rect_filled(frame, if small { 7 } else { 10 }, FIELD);
    let r = frame.shrink(pad);
    let w = (r.width() + 2.) / labels.len() as f32;
    let mut changed = false;
    // One pill slides behind the labels. An unknown value has no pill.
    let rounding = if small { 6 } else { 8 };
    let at = (*selected < labels.len())
        .then(|| glide(ui.ctx(), ui.id().with((key, "pill")), *selected as f32));
    if let Some(at) = at {
        ui.painter().rect_filled(
            Rect::from_min_size(r.min + vec2(at * w, 0.), vec2(w - 2., r.height())),
            rounding,
            TEXT,
        );
    }
    for (i, s) in labels.iter().enumerate() {
        let b = Rect::from_min_size(r.min + vec2(i as f32 * w, 0.), vec2(w - 2., r.height()));
        let resp = ui
            .interact(b, ui.id().with((key, i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() && *selected != i {
            *selected = i;
            changed = true
        }
        let on = *selected == i;
        let hover = ui.ctx().animate_bool(resp.id.with("hover"), resp.hovered());
        // How much of the pill is under this label.
        let cover = at.map_or(0., |at| (1. - (at - i as f32).abs()).max(0.));
        ui.painter().rect_filled(
            b,
            rounding,
            Color32::from_rgb(42, 42, 49).gamma_multiply(hover * (1. - cover)),
        );
        if resp.has_focus() && !on && !resp.hovered() {
            ui.painter()
                .rect_stroke(b, 6, Stroke::new(1.0_f32, MUTED), StrokeKind::Inside);
        }
        let size = if small { 12. } else { 13.5 };
        let f = font(size, true);
        let width = ui
            .painter()
            .layout_no_wrap(s.to_string(), f.clone(), TEXT)
            .size()
            .x;
        let f = font(size * ((b.width() - 3.) / width).min(1.), true);
        ui.painter().text(
            b.center(),
            Align2::CENTER_CENTER,
            *s,
            f,
            Color32::from_rgb(197, 197, 206).lerp_to_gamma(BG, cover),
        );
    }
    changed
}
pub fn hint(ui: &mut Ui, s: &str) {
    ui.add_space(if compact(ui) { 6. } else { 10. });
    ui.add(
        Label::new(
            RichText::new(s)
                .color(MUTED)
                .size(if compact(ui) { 12. } else { 13. }),
        )
        .wrap(),
    );
}
pub fn number<N: emath::Numeric>(ui: &mut Ui, label: &str, v: &mut N, min: N, max: N) {
    scaled_number(ui, label, v, min, max, 1)
}
pub fn scaled_number<N: emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    v: &mut N,
    min: N,
    max: N,
    scale: i32,
) {
    let small = compact(ui);
    let (_, area) = row(
        ui,
        label,
        "",
        (ui.available_width() * 0.60).min(435.),
        false,
    );
    let (n, gap) = if small { (55., 6.) } else { (67., 10.) };
    let bar = Rect::from_min_max(area.min, area.max - vec2(n + gap, 0.));
    let num = Rect::from_min_max(pos2(area.right() - n, area.top()), area.max);
    let response = ui
        .interact(bar, ui.id().with(("range", label)), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::PointingHand);
    let from = min.to_f64();
    let to = max.to_f64();
    let rail = bar.shrink2(vec2(7., 0.));
    if let Some(pos) = response.interact_pointer_pos() {
        let t = ((pos.x - rail.left()) / rail.width()).clamp(0., 1.);
        *v = N::from_f64((from + (to - from) * t as f64).round())
    }
    if response.has_focus() {
        let step = ui.input(|i| {
            i.num_presses(Key::ArrowRight) as f64 - i.num_presses(Key::ArrowLeft) as f64
        });
        *v = N::from_f64((v.to_f64() + step).clamp(from, to));
    }
    let t = ((v.to_f64() - from) / (to - from)).clamp(0., 1.) as f32;
    let x = rail.left() + rail.width() * t;
    let over = ui.ctx().animate_bool(
        response.id.with("focus"),
        response.hovered() || response.dragged(),
    );
    let bg = Rect::from_center_size(bar.center(), vec2(bar.width(), 4. + over));
    ui.painter()
        .rect_filled(bg, 4, Color32::from_rgb(55, 55, 62));
    ui.painter().rect_filled(
        Rect::from_min_max(bg.min, pos2(x, bg.bottom())),
        4,
        layout::green(),
    );
    ui.painter()
        .circle_filled(pos2(x, bar.center().y), 5.5 + over * 1.5, TEXT);
    let value = DragValue::new(v)
        .range(min..=max)
        .update_while_editing(false);
    let value = if scale == 100 {
        value
            .custom_formatter(|n, _| format!("{:.2}", n / 100.))
            .custom_parser(|s| s.replace(',', ".").parse::<f64>().ok().map(|n| n * 100.))
    } else {
        value
    };
    place(ui, num, value);
}
pub use super::popup::combo;
pub fn dropdown(ui: &mut Ui, id: &str, label: &str, v: &mut String, choices: &[(String, String)]) {
    let (_, r) = row(ui, label, "", width(ui), false);
    combo(ui, r, id, label, v, choices)
}
