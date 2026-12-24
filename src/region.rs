use super::*;

#[derive(Clone, Copy)]
enum Drag {
    Pan(Vec2),
    Move(Rect),
    Corner(Pos2),
}
#[derive(Default)]
pub(super) struct View {
    zoom: f32,
    offset: Vec2,
    drag: Option<(Pos2, Drag)>,
}
fn pixels(uv: Rect, size: Vec2) -> Rect {
    let at = |p: Pos2| (p.to_vec2() * size).round().to_pos2();
    Rect::from_min_max(at(uv.min), at(uv.max))
}
fn normalized(r: Rect, size: Vec2) -> Rect {
    Rect::from_min_max(
        (r.min.to_vec2() / size).to_pos2(),
        (r.max.to_vec2() / size).to_pos2(),
    )
}
fn moved(r: Rect, d: Vec2, size: Vec2) -> Rect {
    let xy = (r.min.to_vec2() + d.round()).clamp(Vec2::ZERO, size - r.size());
    Rect::from_min_size(xy.to_pos2(), r.size())
}
fn resized(anchor: Pos2, b: Pos2, size: Vec2) -> Rect {
    let b = b.to_vec2().round().clamp(Vec2::ZERO, size).to_pos2();
    let mut r = Rect::from_two_pos(anchor, b);
    for i in 0..2 {
        if r.min[i] == r.max[i] {
            if r.max[i] < size[i] {
                r.max[i] += 1.;
            } else {
                r.min[i] -= 1.;
            }
        }
    }
    r
}
impl View {
    fn zoom_to(&mut self, anchor: Vec2, factor: f32, max: f32) {
        let old = self.zoom.max(1.);
        self.zoom = (old * factor).clamp(1., max.max(1.));
        self.offset = anchor - (anchor - self.offset) * (self.zoom / old);
    }
    fn rect(&mut self, area: Rect, base: Vec2) -> Rect {
        self.zoom = self.zoom.max(1.);
        let size = base * self.zoom;
        let edge = ((size - area.size()) * 0.5).max(Vec2::ZERO);
        self.offset = self.offset.clamp(-edge, edge);
        Rect::from_center_size(area.center() + self.offset, size)
    }
}
impl Still {
    pub(super) fn select(&mut self, ui: &mut Ui, en: bool, height: f32, large: bool) -> bool {
        let t = |a, b| tr(en, a, b);
        let full = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
        let size = self.tex.size_vec2();
        let width = ui.available_width();
        let area = ui.allocate_space(vec2(width, height.max(50.))).1;
        let response = ui.interact(area, ui.id().with("region"), Sense::drag());
        let bar = ui.allocate_space(vec2(width, 29.)).1;
        let cell = |x, w| Rect::from_min_size(bar.min + vec2(x, 0.), vec2(w, bar.height()));
        let view = &mut self.view;
        let fit = (area.width() / size.x).min(area.height() / size.y);
        let base = size * fit;
        let max = (12. / fit).max(1.);
        view.zoom = view.zoom.clamp(1., max);
        let current = view.rect(area, base);
        let minus = controls::choice(ui, cell(0., 32.), "−", false).clicked();
        let fit_all = controls::choice(
            ui,
            cell(37., 73.),
            &format!("{:.0}%", view.zoom * 100.),
            false,
        )
        .on_hover_text(t("Zobrazit celý obrázek", "Fit image"))
        .clicked();
        let plus = controls::choice(ui, cell(115., 32.), "+", false).clicked();
        let reset = controls::choice(
            ui,
            cell(153., (width - 153.) * 0.44),
            t("Celý", "All"),
            false,
        )
        .on_hover_text(t("Vybrat celý snímek", "Select entire image"))
        .clicked();
        let open = controls::choice(
            ui,
            bar.with_min_x(bar.left() + 159. + (width - 153.) * 0.44),
            if large {
                t("Hotovo", "Done")
            } else {
                t("Upravit", "Edit")
            },
            true,
        )
        .clicked();
        let scroll = if response.hovered() {
            ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y))
        } else {
            0.
        };
        if reset || fit_all {
            *view = Default::default();
            if reset {
                self.uv = full;
            }
        } else if plus || minus {
            let target = current.min + self.uv.center().to_vec2() * current.size();
            if plus && self.uv != full && view.zoom <= 1.001 {
                view.offset -= target - area.center();
            }
            view.zoom_to(Vec2::ZERO, if plus { 1.6 } else { 0.625 }, max);
        } else if scroll != 0. && view.drag.is_none() {
            view.zoom_to(
                response.hover_pos().unwrap_or(area.center()) - area.center(),
                (scroll * 0.006).exp(),
                max,
            );
        }
        let mut image = view.rect(area, base);
        let to_screen = |rect| emath::RectTransform::from_to(full, rect).transform_rect(self.uv);
        let selected = to_screen(image);
        let corners = [
            selected.left_top(),
            selected.right_top(),
            selected.right_bottom(),
            selected.left_bottom(),
        ];
        let hit = |pos: Pos2| {
            corners
                .iter()
                .enumerate()
                .filter(|(_, c)| self.uv != full && c.distance(pos) <= 8.)
                .min_by(|(_, a), (_, b)| a.distance(pos).total_cmp(&b.distance(pos)))
                .map(|(i, _)| i)
        };
        let pointer = ui.input(|i| i.pointer.interact_pos());
        if let Some(pos) = response.hover_pos() {
            let cursor = if matches!(view.drag, Some((_, Drag::Pan(_)))) {
                CursorIcon::Grabbing
            } else if let Some(i) = hit(pos) {
                if i % 2 == 0 {
                    CursorIcon::ResizeNwSe
                } else {
                    CursorIcon::ResizeNeSw
                }
            } else if self.uv != full && selected.contains(pos) {
                CursorIcon::Move
            } else {
                CursorIcon::Crosshair
            };
            ui.ctx().set_cursor_icon(cursor);
        }
        let pix = |p: Pos2| {
            ((p - image.min) / image.size() * size)
                .clamp(Vec2::ZERO, size)
                .round()
                .to_pos2()
        };
        if response.drag_started()
            && let Some(a) = ui.input(|i| i.pointer.press_origin())
        {
            let pan = ui.input(|i| {
                i.pointer.secondary_down() || i.pointer.middle_down() || i.key_down(Key::Space)
            });
            let original = pixels(self.uv, size);
            let mode = if pan {
                Drag::Pan(view.offset)
            } else if let Some(i) = hit(a) {
                Drag::Corner(pix(corners[(i + 2) % 4]))
            } else if self.uv != full && selected.contains(a) && !ui.input(|i| i.modifiers.shift) {
                Drag::Move(original)
            } else {
                Drag::Corner(pix(a))
            };
            view.drag = Some((a, mode));
        }
        if let Some((origin, drag)) = view.drag
            && let Some(p) = pointer
        {
            match drag {
                Drag::Pan(start) => view.offset = start + (p - origin),
                Drag::Move(r) => {
                    self.uv = normalized(moved(r, (p - origin) / image.size() * size, size), size)
                }
                Drag::Corner(anchor) => self.uv = normalized(resized(anchor, pix(p), size), size),
            }
        }
        if !ui.input(|i| i.pointer.any_down()) {
            view.drag = None;
        }
        if (response.hovered() || large) && !ui.ctx().wants_keyboard_input() && view.drag.is_none()
        {
            let d = ui.input_mut(|i| {
                let mut d = Vec2::ZERO;
                for (key, step) in [
                    (Key::ArrowLeft, vec2(-1., 0.)),
                    (Key::ArrowRight, vec2(1., 0.)),
                    (Key::ArrowUp, vec2(0., -1.)),
                    (Key::ArrowDown, vec2(0., 1.)),
                ] {
                    if i.consume_key(Modifiers::NONE, key) {
                        d += step;
                    }
                }
                d
            });
            if d != Vec2::ZERO {
                self.uv = normalized(moved(pixels(self.uv, size), d, size), size);
            }
        }
        image = view.rect(area, base);
        let p = ui.painter_at(area);
        p.rect_filled(area, 6, Color32::from_rgb(6, 7, 9));
        let visible = image.intersect(area);
        let uv = emath::RectTransform::from_to(image, full).transform_rect(visible);
        p.image(self.tex.id(), visible, uv, Color32::WHITE);
        if self.uv != full {
            let s = emath::RectTransform::from_to(full, image).transform_rect(self.uv);
            let mask = Color32::from_black_alpha(135);
            for part in [
                image.with_max_y(s.top()),
                image.with_min_y(s.bottom()),
                Rect::from_min_max(pos2(image.left(), s.top()), s.left_bottom()),
                Rect::from_min_max(s.right_top(), pos2(image.right(), s.bottom())),
            ] {
                if part.is_positive() {
                    p.rect_filled(part, 0, mask);
                }
            }
            p.rect_stroke(s, 1, Stroke::new(1.5_f32, green()), StrokeKind::Inside);
            for c in [
                s.left_top(),
                s.right_top(),
                s.left_bottom(),
                s.right_bottom(),
            ] {
                p.circle(c, 3.5, green(), Stroke::new(1.0_f32, layout::BG));
            }
        }
        open
    }
}

impl Panel {
    pub fn editor(&mut self, ctx: &Context, en: bool) -> bool {
        let Some(original) = self.editing else {
            return false;
        };
        let Some(still) = (if self.mode == 2 {
            self.file.as_mut()
        } else {
            self.still.as_mut()
        }) else {
            self.editing = None;
            return false;
        };
        let mut cancel = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut done = false;
        let t = |a, b| tr(en, a, b);
        CentralPanel::default().frame(Frame::new().fill(layout::BG).inner_margin(10)).show(ctx,|ui|{
            ui.spacing_mut().item_spacing=vec2(6.,6.);
            let width=ui.available_width();
            let header=ui.allocate_space(vec2(width,28.)).1;
            let back=header.with_max_x(header.left()+78.);
            cancel|=controls::choice(ui,back,t("Zrušit","Cancel"),false).clicked();
            let hint=if width<620.{t("Kolečko přiblíží • Pravé tlačítko posouvá","Scroll to zoom • Right-drag to pan")}else{t("Kolečko přiblíží • Pravé tlačítko posouvá • Šipky posunou výběr o pixel","Scroll to zoom • Right-drag to pan • Arrow keys move the selection by 1 px")};
            ui.painter().text(header.left_center()+vec2(90.,0.),Align2::LEFT_CENTER,hint,controls::font(12.,false),MUTED);
            let h=ui.available_height()-75.;
            done=still.select(ui,en,h,true);
            let size=still.tex.size_vec2();
            let r=pixels(still.uv,size);
            let mut values=[r.left() as i32,r.top() as i32,r.width() as i32,r.height() as i32];
            let line=ui.allocate_space(vec2(width,32.)).1;
            let step=(width+6.)/4.;
            for (i,key) in ["X","Y",t("Šířka","Width"),t("Výška","Height")].iter().enumerate(){
                let item=Rect::from_min_size(line.min+vec2(i as f32*step,0.),vec2(step-6.,32.));
                ui.painter().text(item.left_center(),Align2::LEFT_CENTER,*key,controls::font(12.,true),MUTED);
                let a=i%2;
                let range=if i<2{0..=size[a] as i32-values[i+2]}else{1..=size[a] as i32-values[a]};
                controls::place(ui,item.with_min_x(item.left()+if i<2{19.}else{46.}),DragValue::new(&mut values[i]).range(range).speed(1.));
            }
            still.uv=normalized(Rect::from_min_size(pos2(values[0] as _,values[1] as _),vec2(values[2] as _,values[3] as _)),size);
        });
        if cancel || done {
            if cancel {
                still.uv = original;
            }
            still.view = Default::default();
            self.editing = None;
            if original != still.uv {
                self.clear();
            }
            ctx.request_repaint();
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zoom_and_clamp() {
        let area = Rect::from_min_size(pos2(10., 10.), vec2(320., 180.));
        let mut v = View::default();
        let base = area.size();
        let a = pos2(230., 60.);
        let before = (a - v.rect(area, base).min) / base;
        v.zoom_to(a - area.center(), 4., 48.);
        let r = v.rect(area, base);
        assert_eq!(before, (a - r.min) / r.size());
        v.offset = vec2(9999., -10000.);
        let r = v.rect(area, base);
        assert_eq!(r.left(), area.left());
        assert_eq!(r.bottom(), area.bottom());
    }
    #[test]
    fn selection_at_edges() {
        let size = vec2(3840., 2160.);
        let last = resized(size.to_pos2(), size.to_pos2(), size);
        assert_eq!(last.size(), Vec2::splat(1.));
        assert_eq!(pixels(normalized(last, size), size), last);
        let sel = resized(pos2(110., 65.), pos2(2., 3.), size);
        assert_eq!(moved(sel, vec2(-900., -800.), size).min, Pos2::ZERO);
        assert_eq!(moved(sel, size, size).max, size.to_pos2());
        assert_eq!(moved(sel, vec2(1., 0.), size).left(), 3.);
    }
}

#[test]
fn edit_zoomed_crop_without_window() {
    use eframe::egui::Event as E;
    let ctx = Context::default();
    layout::theme(&ctx);
    let mut image = image::RgbImage::new(800, 400);
    image.put_pixel(300, 150, image::Rgb([7, 83, 161]));
    let mut still = Still::new(
        &ctx,
        image,
        RECT {
            left: -800,
            top: 0,
            right: 0,
            bottom: 400,
        },
    );
    still.view.zoom = 2.;
    let frame = |still: &mut Still, events| {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 260.))),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    still.select(ui, true, 200., true);
                });
            },
        );
    };
    let drag = |s: &mut Still, a, b, button| {
        let event = |pos, pressed| E::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Default::default(),
        };
        frame(s, vec![E::PointerMoved(a)]);
        frame(s, vec![event(a, true)]);
        frame(s, vec![E::PointerMoved(b)]);
        frame(s, vec![event(b, false)]);
    };
    frame(&mut still, vec![]);
    drag(
        &mut still,
        pos2(100., 50.),
        pos2(230., 110.),
        PointerButton::Primary,
    );
    let crop = still.crop();
    assert_eq!(crop.dimensions(), (130, 60));
    assert_eq!(crop.get_pixel(0, 0).0, [7, 83, 161]);
    assert_eq!(portion(still.screen, still.uv).left, -500);
    let old = still.uv;
    drag(
        &mut still,
        pos2(185., 80.),
        pos2(205., 90.),
        PointerButton::Secondary,
    );
    assert_eq!(old, still.uv);
    assert_eq!(still.view.offset, vec2(20., 10.));
    drag(
        &mut still,
        pos2(250., 120.),
        pos2(270., 130.),
        PointerButton::Primary,
    );
    assert_eq!(still.crop().dimensions(), (150, 70));
    drag(
        &mut still,
        pos2(200., 80.),
        pos2(201., 82.),
        PointerButton::Primary,
    );
    let r = portion(still.screen, still.uv);
    assert_eq!((r.left, r.top), (-499, 152));
}
