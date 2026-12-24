use super::*;
use layout::{BG, FIELD, green, LINE, MUTED, TEXT, tr};

const WORDS: [&str; 10] = [
    "Vítej",
    "Welcome",
    "Bienvenue",
    "Willkommen",
    "Bienvenido",
    "Benvenuto",
    "Vitaj",
    "Welkom",
    "Välkommen",
    "Bem-vindo",
];
/// Seconds that one word stays.
const TURN: f64 = 2.5;
/// The word and its opacity. Every language is shown once, then the first one
/// stays, so the window comes to rest.
pub fn greeting(seconds: f64, en: bool) -> (&'static str, f32) {
    let turn = (seconds.max(0.) / TURN) as usize;
    let last = turn >= WORDS.len();
    let slot = if last { 0 } else { turn };
    let word = WORDS[if en && slot < 2 { 1 - slot } else { slot }];
    let t = seconds.max(0.) - turn as f64 * TURN;
    // 0.2 s in and 0.15 s out. The way out starts slowly.
    let fade_in = if turn > WORDS.len() { 1. } else { (t / 0.2).min(1.) };
    let fade_out = if last { 0. } else { ((t - TURN + 0.15) / 0.15).clamp(0., 1.) };
    let shown = (1. - (1. - fade_in).powi(3)) * (1. - fade_out.powi(3));
    (word, shown as f32)
}
/// Draws again only while a word changes.
fn greeting_repaint(ctx: &Context, age: f64) {
    if ctx.style().animation_time <= 0. || age > (WORDS.len() as f64 + 1.) * TURN {
        return;
    }
    let t = age.max(0.) % TURN;
    if t < 0.2 || t > TURN - 0.15 {
        eframe::SMOOTH.store(true, SeqCst);
        ctx.request_repaint();
    } else {
        ctx.request_repaint_after(Duration::from_secs_f64(TURN - 0.15 - t));
    }
}
#[derive(Default)]
pub struct Guide {
    pub open: bool,
    pub step: usize,
    pub started: Option<f64>,
    last_scroll: f64,
}
impl Guide {
    pub fn start(&mut self) {
        *self = Self {
            open: true,
            last_scroll: -1.,
            ..Default::default()
        }
    }
}
impl App {
    fn end_guide(&mut self) {
        self.guide.open = false;
        self.p.toured = true;
        let notice = std::mem::take(&mut self.notice);
        self.go("tools");
        self.notice = notice;
        self.a.ctx.request_repaint();
    }
    pub fn guide_ui(&mut self, ctx: &Context) {
        let en = self.p.en;
        let t = |cs, eng| tr(en, cs, eng);
        let now = ctx.input(|i| i.time);
        let start = *self.guide.started.get_or_insert(now);
        let age = now - start;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.end_guide();
            return;
        }
        let (scroll, left, right) = ctx.input(|i| {
            (
                i.raw_scroll_delta.y,
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
            )
        });
        let wheel = scroll.abs() > 0.5 && now - self.guide.last_scroll > 0.38;
        if scroll.abs() > 0.5 {
            self.guide.last_scroll = now;
        }
        if left || (wheel && scroll > 0.) {
            self.guide.step = self.guide.step.saturating_sub(1)
        }
        if right || (wheel && scroll < 0.) {
            self.guide.step = (self.guide.step + 1).min(3)
        }
        let step = self.guide.step;
        if step == 0 {
            greeting_repaint(ctx, age);
        }
        CentralPanel::default().frame(Frame::new().fill(BG)).show(ctx,|ui|{
            let full=ui.max_rect();
            let small=full.height()<430.||full.width()<580.;
            let pad=if small{16.}else{28.};
            let bar=if small{47.}else{65.};
            let body_w=(full.width()-2.*pad).min(640.);
            let center=full.center();
            let header=full.with_max_y(bar);
            let drag=ui.interact(header.with_max_x(full.right()-209.),ui.id().with("drag-guide"),Sense::drag());
            if drag.drag_started(){ctx.send_viewport_cmd(ViewportCommand::StartDrag)}
            let p=ui.painter().clone();
            self.brand_label(&p,pos2(pad+if small{11.}else{14.},bar/2.),small,false);
            let skip=Rect::from_center_size(pos2(full.right()-pad-44.,bar/2.),vec2(88.,30.));
            if controls::choice(ui,skip,t("Přeskočit","Skip"),false).clicked(){self.end_guide();return}
            let lang=Rect::from_center_size(skip.left_center()-vec2(34.,0.),vec2(50.,30.));
            if controls::choice(ui,lang,if en{"CS"}else{"EN"},false).clicked(){self.p.en=!en;self.items=catalog(!en);}
            let footer_y=full.bottom()-pad-if small{17.}else{22.};
            let foot=Rect::from_center_size(pos2(center.x,footer_y),vec2(body_w,if small{34.}else{44.}));
            let area=Rect::from_min_max(pos2(foot.left(),bar),pos2(foot.right(),foot.top()-8.));
            let cy=area.center().y;
            // Each step fades in. The header and the buttons stay still.
            let mut p=p;
            p.multiply_opacity(0.25+0.75*controls::enter(ctx,ui.id().with("step"),step as u64));
            let title=|label:&str,y:f32|{
                p.text(pos2(center.x,y),Align2::CENTER_CENTER,label,controls::font(if small{22.}else{32.},true),TEXT);
            };
            let description=|label:&str,y:f32|{
                let mut job=eframe::egui::text::LayoutJob::simple(label.into(),controls::font(if small{13.}else{16.},false),MUTED,body_w-14.);
                job.halign=Align::Center;
                let galley=p.layout_job(job);
                p.galley(pos2(center.x,y),galley,MUTED);
            };
            if step==0{
                greeting_art(&p,pos2(center.x,cy-if small{40.}else{65.}),age,en,small);
                title(t("Začínáme s GhostTools","Meet GhostTools"),cy+if small{12.}else{20.});
                description(t("Otoč kolečkem nebo klikni na Další. Ukážeme ti nástroje, klipy a klávesové zkratky.","Scroll to learn how to find a tool, save a clip and set up shortcuts."),cy+if small{34.}else{54.});
            }else if step<3{
                let shortcut=&self.p.record.keys[2];
                let clip=if shortcut.is_empty() || shortcut.chars().count()>23 {
                    t("Při zapnutém klipování uložíš poslední sekundy do Knihovny.","With clipping on, save the last seconds to Library.").to_owned()
                }else if en {
                    format!("With clipping on, {shortcut} saves the last seconds to Library.")
                }else{
                    format!("Při zapnutém klipování uložíš poslední sekundy do Knihovny zkratkou {shortcut}.")
                };
                let rows=if step==1{
                    [( "glass",t("Najdi nástroj","Find a tool"),t("Stiskni Ctrl + K a zkus napsat „překlad“.","Press Ctrl + K and try typing “translate”.")),
                     ("favorites",t("Ulož si oblíbené","Keep favorites close"),t("Hvězdička přidá nástroj do Oblíbených vlevo.","Click the star to add a tool to Favorites on the left."))]
                }else{
                    [("capture",t("Nahrávání","Recording"),t("Spusť a zastav záznam. Červený čas ukazuje délku.","Start and stop a recording. The red timer shows its length.")),
                    ("clipping",t("Klipování","Clipping"),clip.as_str())]
                };
                let gap=if small{8.}else{12.};
                let h=if small{61.}else{88.};
                let top=cy-h-gap/2.+if small{17.}else{25.};
                title(if step==1{t("Nástroje po ruce","Tools at your fingertips")}else{t("Dva způsoby záznamu","Two ways to capture")},top-if small{25.}else{43.});
                for (i,(icon,name,hint)) in rows.into_iter().enumerate(){
                    let rect=Rect::from_min_size(pos2(area.left(),top+(h+gap)*i as f32),vec2(body_w,h));
                    p.rect(rect,12,FIELD,Stroke::new(1.0_f32,LINE),StrokeKind::Inside);
                    self.icon(&p,icon,rect.left_center()+vec2(26.,0.),22.,green());
                    let x=rect.left()+50.;
                    let note=p.layout(hint.into(),controls::font(if small{12.5}else{15.},false),MUTED,body_w-60.);
                    let y=rect.center().y-(note.size().y+21.)/2.;
                    p.text(pos2(x,y),Align2::LEFT_TOP,name,controls::font(if small{14.}else{16.},true),TEXT);
                    p.galley(pos2(x,y+21.),note,MUTED);
                }
            }else{
                let top=cy-if small{87.}else{130.};
                title(t("Připrav si GhostTools","Make GhostTools yours"),top+14.);
                description(t("Zkratky změníš v Nastavení → Zkratky. Křížkem GhostTools schováš do oznamovací oblasti.","Edit shortcuts in Settings → Keybinds. Closing the window keeps GhostTools in the system tray."),top+if small{34.}else{44.});
                let mut options=ui.new_child(UiBuilder::new().max_rect(area.with_min_y(top+if small{75.}else{112.})));
                options.multiply_opacity(p.opacity());
                options.spacing_mut().item_spacing.y=4.;
                self.startup_option(&mut options);
                controls::checkbox(&mut options,&mut self.p.greeting,t("Uvítací okno po startu Windows","Welcome window when Windows starts"));
            }
            let w=if small{111.}else{142.};
            if step>0&&controls::choice(ui,foot.with_max_x(foot.left()+w),t("Zpět","Back"),false).clicked(){self.guide.step-=1;}
            let next=if step==3{t("Začít","Get started")}else{t("Další","Next")};
            if controls::button(ui,foot.with_min_x(foot.right()-w),next,true,true).clicked(){
                if step==3{self.end_guide();return}
                self.guide.step+=1;
            }
            for i in 0..4{
                let c=foot.center()+vec2((i as f32-1.5)*22.,0.);
                ui.painter().circle_filled(c,3.5,Color32::from_gray(76));
                if ui.interact(Rect::from_center_size(c,vec2(21.,30.)),ui.id().with(("step",i)),Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked(){self.guide.step=i;}
            }
            let at=controls::glide(ctx,ui.id().with("dot"),step as f32);
            let at=foot.center()+vec2(controls::snap(ctx,(at-1.5)*22.),0.);
            ui.painter().rect_filled(Rect::from_center_size(at,vec2(17.,7.)),4,green());
        });
    }
}
fn greeting_art(p: &Painter, at: Pos2, age: f64, en: bool, small: bool) {
    let (word, shown) = if p.ctx().style().animation_time > 0. {
        greeting(age, en)
    } else {
        (greeting(1., en).0, 1.)
    };
    let size = if small { 43. } else { 70. };
    for n in (1..=15).rev() {
        let radius = if small { 4.0 } else { 7.0 } * n as f32;
        p.circle_filled(at, radius, green().gamma_multiply(0.005));
    }
    p.text(
        at,
        Align2::CENTER_CENTER,
        word,
        FontId::new(size, FontFamily::Name("display".into())),
        green().gamma_multiply(shown),
    );
}
impl App {
    fn end_hello(&mut self, hide: bool) {
        self.hello = false;
        self.go("tools");
        if hide && self.tray.is_some() {
            self.a.visible(false);
        }
        self.a.ctx.request_repaint();
    }
    /// The window that greets the user when Windows starts GhostTools.
    pub fn hello_ui(&mut self, ctx: &Context) {
        let en = self.p.en;
        let t = |cs, eng| tr(en, cs, eng);
        let age = ctx.input(|i| i.time);
        greeting_repaint(ctx, age);
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            return self.end_hello(true);
        }
        if ctx.input(|i| i.key_pressed(Key::Enter)) {
            return self.end_hello(false);
        }
        CentralPanel::default().frame(Frame::new().fill(BG)).show(ctx, |ui| {
            let full = ui.max_rect();
            let small = full.height() < 430. || full.width() < 580.;
            let pad = if small { 16. } else { 28. };
            let bar = if small { 47. } else { 65. };
            let center = full.center();
            let drag = ui.interact(full.with_max_y(bar).with_max_x(full.right() - 60.), ui.id().with("drag-hello"), Sense::drag());
            if drag.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag)
            }
            let p = ui.painter().clone();
            self.brand_label(&p, pos2(pad + if small { 11. } else { 14. }, bar / 2.), small, false);
            let close = Rect::from_center_size(pos2(full.right() - pad - 15., bar / 2.), vec2(32., 30.));
            let resp = ui
                .interact(close, ui.id().with("hello-close"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let over = controls::hover(ctx, resp.id, resp.hovered());
            p.rect_filled(close, 7, Color32::from_rgb(183, 34, 52).gamma_multiply(over));
            self.icon(&p, "hide", close.center(), if small { 19. } else { 15. }, TEXT);
            if resp.clicked() {
                return self.end_hello(true);
            }
            let footer_y = full.bottom() - pad - if small { 17. } else { 22. };
            let body_w = (full.width() - 2. * pad).min(640.);
            let foot = Rect::from_center_size(pos2(center.x, footer_y), vec2(body_w, if small { 34. } else { 44. }));
            let cy = (bar + foot.top()) / 2.;
            greeting_art(&p, pos2(center.x, cy - if small { 30. } else { 55. }), age, en, small);
            p.text(
                pos2(center.x, cy + if small { 22. } else { 30. }),
                Align2::CENTER_CENTER,
                t("GhostTools je připraven", "GhostTools is ready"),
                controls::font(if small { 20. } else { 30. }, true),
                TEXT,
            );
            let replay = self.a.hub.view().replay;
            let key = &self.p.record.keys[2];
            let note = if replay && !key.is_empty() && key.chars().count() < 24 {
                if en {
                    format!("Clipping is on. {key} saves the last seconds.")
                } else {
                    format!("Klipování běží. Zkratka {key} uloží poslední sekundy.")
                }
            } else {
                t("Běží vedle hodin a zkratky jsou připravené.", "Running next to the clock. Your shortcuts are ready.").to_owned()
            };
            p.text(
                pos2(center.x, cy + if small { 46. } else { 64. }),
                Align2::CENTER_CENTER,
                note,
                controls::font(if small { 12.5 } else { 15. }, false),
                MUTED,
            );
            let w = if small { 111. } else { 142. };
            let mut keep = self.p.greeting;
            let mut opt = ui.new_child(UiBuilder::new().max_rect(foot.with_max_x(foot.right() - w - 8.)).layout(Layout::left_to_right(Align::Center)));
            controls::checkbox(&mut opt, &mut keep, t("Ukázat při startu", "Show at startup"));
            self.p.greeting = keep;
            if controls::button(ui, foot.with_min_x(foot.right() - w), t("Pokračovat", "Continue"), true, true).clicked() {
                self.end_hello(false);
            }
        });
    }
}
#[test]
fn greets_once_in_every_language() {
    assert_eq!(greeting(1., false), ("Vítej", 1.));
    assert_eq!(greeting(1., true), ("Welcome", 1.));
    assert_eq!(greeting(3.5, false), ("Welcome", 1.));
    assert_eq!(greeting(26., false), ("Vítej", 1.));
    assert_eq!(greeting(90., false), ("Vítej", 1.));
    // Words change only while nothing is visible.
    for i in 1..=10 {
        assert!(greeting(i as f64 * 2.5 - 0.001, false).1 < 0.05);
        assert!(greeting(i as f64 * 2.5 + 0.001, false).1 < 0.05);
    }
}
