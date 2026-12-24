//! Internet speed test, shared by both apps. It downloads from the closest of
//! several public test files and uploads to Cloudflare's public endpoint.
use crate::engine::{self, Result};
use eframe::egui::{
    Align2, Color32, FontFamily, FontId, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui,
    lerp, pos2, vec2,
};
use std::{
    f32::consts::PI,
    io::{Read, Write},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
    },
    thread,
    time::{Duration, Instant},
};

const CLOUDFLARE: &str = "https://speed.cloudflare.com";
// Files that these hosts publish for speed tests. Cloudflare locks out large
// downloads after a few tests, so it is only the last resort.
const FILES: [&str; 9] = [
    "https://proof.ovh.net/files/1Gb.dat",
    "https://proof.ovh.us/files/1Gb.dat",
    "https://proof.ovh.ca/files/1Gb.dat",
    "https://fsn1-speed.hetzner.com/1GB.bin",
    "https://nbg1-speed.hetzner.com/1GB.bin",
    "https://hel1-speed.hetzner.com/1GB.bin",
    "https://ash-speed.hetzner.com/1GB.bin",
    "https://hil-speed.hetzner.com/1GB.bin",
    "https://sin-speed.hetzner.com/1GB.bin",
];
const DOWN: u64 = 150_000_000;
const UP: u64 = 50_000_000;
const LENGTH: Duration = Duration::from_secs(7);
const STEP: Duration = Duration::from_millis(100);
const NULL: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

const TEXT: Color32 = Color32::from_rgb(247, 247, 250);
const MUTED: Color32 = Color32::from_rgb(182, 182, 191);
const LINE: Color32 = Color32::from_rgb(40, 40, 46);
const FIELD: Color32 = Color32::from_rgb(25, 25, 29);
const RED: Color32 = Color32::from_rgb(255, 116, 126);
const BLUE: Color32 = Color32::from_rgb(133, 188, 255);

#[derive(Clone, Default)]
struct State {
    running: bool,
    /// Ping in ms, download and upload in Mbps.
    values: [Option<f64>; 3],
    /// Speed every 0.1 s, download and upload.
    samples: [Vec<f32>; 2],
    error: String,
}
#[derive(Default)]
pub struct Test {
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
    needle: f32,
}

fn curl(args: &[&str]) -> Result<Command> {
    let mut command = engine::hidden(Command::new(crate::split::system_curl_tar()?.0));
    command
        .args(["-q", "-sS", "--proto", "=https", "--connect-timeout", "4"])
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Ok(command)
}

/// The latency of every file server that answers, the closest first.
fn closest() -> Vec<(f64, String)> {
    let show = "%{http_code} %{time_pretransfer} %{time_starttransfer} %{url_effective}\n";
    // One curl for each file. The curl in older Windows 10 has no -Z.
    let probes: Vec<_> = FILES
        .iter()
        .filter_map(|file| curl(&["-m", "4", "-r", "0-0", "-w", show, "-o", NULL, file]).ok()?.spawn().ok())
        .collect();
    let out: Vec<_> = probes.into_iter().filter_map(|p| p.wait_with_output().ok()).collect();
    servers(&out.iter().map(|o| String::from_utf8_lossy(&o.stdout)).collect::<String>())
}
fn servers(out: &str) -> Vec<(f64, String)> {
    let mut found: Vec<(f64, String)> = out
        .lines()
        .filter_map(|line| {
            let v: Vec<&str> = line.split_whitespace().collect();
            let ["206", sent, first, url] = v[..] else {
                return None;
            };
            let wait = first.parse::<f64>().ok()? - sent.parse::<f64>().ok()?;
            Some((wait * 1000., url.to_owned()))
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
}

/// Four connections, split between the closest server of each host. One host
/// alone can have a slow route to somebody's provider and halve the result.
fn mix(files: &[(f64, String)]) -> Vec<String> {
    let near = |host: &str| files.iter().find(|f| f.1.contains(host)).map(|f| f.1.clone());
    let urls: Vec<String> = [near("ovh"), near("hetzner")].into_iter().flatten().collect();
    urls.iter().cycle().take(if urls.is_empty() { 0 } else { 4 }).cloned().collect()
}

/// The first request also opens the connection, so only the later ones count.
fn ping(out: &str) -> Option<f64> {
    out.split_whitespace()
        .skip(1)
        .filter_map(|v| v.parse::<f64>().ok())
        .filter(|v| *v > 0.)
        .reduce(f64::min)
        .map(|v| v * 1000.)
}
fn measure_ping() -> Result<f64> {
    let url = format!("{CLOUDFLARE}/__down?bytes=0");
    let mut args = vec!["-m", "5", "--fail", "-w", "%{time_starttransfer}\n"];
    for _ in 0..7 {
        args.extend(["-o", NULL, &url]);
    }
    let out = curl(&args)?.output().map_err(engine::err)?;
    ping(&String::from_utf8_lossy(&out.stdout))
        .ok_or_else(|| String::from_utf8_lossy(&out.stderr).trim().to_owned())
}

/// Mbps between two moments. The first second is the connection speeding up and,
/// for uploads, the system filling its buffers. Short transfers count whole.
fn average(marks: &[(f64, u64)]) -> Option<f64> {
    let last = marks.last()?;
    let first = if last.0 > 2. {
        marks.iter().find(|m| m.0 >= 1.)?
    } else {
        marks.first()?
    };
    let (time, bytes) = (last.0 - first.0, last.1 - first.1);
    (time > 0. && bytes > 0).then(|| bytes as f64 * 8. / 1e6 / time)
}

/// Runs every curl at once, counts what goes through the pipes and reports the
/// speed live. It works as long as one of them does.
fn transfer(
    commands: Vec<Command>,
    upload: bool,
    cancel: &AtomicBool,
    mut live: impl FnMut(f32),
) -> Result<f64> {
    let bytes = Arc::new(AtomicU64::new(0));
    let mut children = Vec::new();
    for mut command in commands {
        if upload {
            command.stdin(Stdio::piped());
        }
        let mut child = command.spawn().map_err(|e| format!("curl: {e}"))?;
        let count = bytes.clone();
        let mut buffer = vec![0; 1 << 16];
        if let Some(mut pipe) = child.stdin.take() {
            thread::spawn(move || {
                while pipe.write_all(&buffer).is_ok() {
                    if count.fetch_add(buffer.len() as u64, SeqCst) >= UP {
                        break;
                    }
                }
            });
        } else if let Some(mut pipe) = child.stdout.take() {
            thread::spawn(move || {
                while let Ok(n @ 1..) = pipe.read(&mut buffer) {
                    count.fetch_add(n as u64, SeqCst);
                }
            });
        }
        children.push(child);
    }
    let limit = if upload { UP } else { DOWN };
    let begun = Instant::now();
    let mut start = None;
    let mut marks: Vec<(f64, u64)> = Vec::new();
    let mut ended = false;
    while !ended {
        thread::sleep(STEP);
        ended = children.iter_mut().all(|c| !matches!(c.try_wait(), Ok(None)));
        let now = bytes.load(SeqCst);
        if now > 0 {
            let start = *start.get_or_insert_with(Instant::now);
            marks.push((start.elapsed().as_secs_f64(), now));
            // Half a second is steady enough to watch.
            let from = marks[marks.len().saturating_sub(6)];
            if let Some(v) = average(&[from, (start.elapsed().as_secs_f64(), now)]) {
                live(v as f32);
            }
            ended |= start.elapsed() > LENGTH || now >= limit;
        }
        ended |= cancel.load(SeqCst) || (now == 0 && begun.elapsed() > LENGTH);
    }
    let failed = children
        .iter_mut()
        .all(|c| matches!(c.try_wait(), Ok(Some(status)) if !status.success()));
    for child in &mut children {
        let _ = child.kill();
        let _ = child.wait();
    }
    if cancel.load(SeqCst) {
        return Err("cancelled".into());
    }
    if failed {
        let mut error = String::new();
        if let Some(mut pipe) = children.pop().and_then(|c| c.stderr) {
            let _ = pipe.read_to_string(&mut error);
        }
        return Err(error.lines().next().unwrap_or("curl").trim().to_owned());
    }
    average(&marks).ok_or_else(|| "timeout".into())
}

fn run(state: &Mutex<State>, cancel: &AtomicBool) {
    let set = |i: usize, v: Result<f64>| {
        let mut s = state.lock().unwrap();
        match v {
            Ok(v) => s.values[i] = Some(v),
            Err(e) => s.error = e,
        }
    };
    let (latency, files) = thread::scope(|s| {
        let files = s.spawn(closest);
        (measure_ping(), files.join().unwrap_or_default())
    });
    let latency = latency.or_else(|e| files.first().map(|f| f.0).ok_or(e));
    if cancel.load(SeqCst) {
        return;
    }
    let online = latency.is_ok();
    set(0, latency);
    if !online {
        return;
    }
    let mut result = Err(String::new());
    let first = mix(&files);
    let mut others = files;
    others.retain(|f| !first.contains(&f.1));
    for urls in [first, mix(&others), vec![format!("{CLOUDFLARE}/__down?bytes=50000000")]] {
        if urls.is_empty() {
            continue;
        }
        state.lock().unwrap().samples[0].clear();
        let commands = urls.iter().map(|url| curl(&["--fail", "-m", "15", url])).collect::<Result<_>>();
        result = commands.and_then(|c| {
            transfer(c, false, cancel, |v| {
                state.lock().unwrap().samples[0].push(v)
            })
        });
        if result.is_ok() || cancel.load(SeqCst) {
            break;
        }
    }
    if cancel.load(SeqCst) {
        return;
    }
    set(1, result);
    let url = format!("{CLOUDFLARE}/__up");
    let args = ["--fail", "-m", "15", "-o", NULL, "-X", "POST", "-H", "Expect:", "-T", "-", &url];
    let result = curl(&args).and_then(|c| {
        transfer(vec![c], true, cancel, |v| {
            state.lock().unwrap().samples[1].push(v)
        })
    });
    if !cancel.load(SeqCst) {
        set(2, result);
    }
}

/// Position on the dial, 0 to 1. Slow and fast lines both get room.
const DIAL: [f32; 9] = [0., 5., 10., 25., 50., 100., 250., 500., 1000.];
fn dial(v: f32) -> f32 {
    let i = DIAL.iter().rposition(|d| *d <= v).unwrap_or(0).min(DIAL.len() - 2);
    ((i as f32 + (v - DIAL[i]) / (DIAL[i + 1] - DIAL[i])) / (DIAL.len() - 1) as f32).clamp(0., 1.)
}
fn number(v: f64) -> String {
    if v >= 100. {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}
fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
fn polar(c: Pos2, r: f32, angle: f32) -> Pos2 {
    c + vec2(angle.cos(), angle.sin()) * r
}

struct Dial<'a> {
    phase: usize,
    running: bool,
    value: f32,
    label: &'a str,
    number: String,
    unit: &'a str,
    tint: Color32,
}
fn draw_dial(p: &Painter, rect: Rect, d: Dial, time: f32) {
    let c = rect.center() + vec2(0., rect.height() * 0.05);
    let r = rect.width() / 2. - 3.;
    let angle = |f: f32| lerp(0.75 * PI..=2.25 * PI, f);
    let level = dial(d.value);
    p.circle_filled(c, r * 0.8, FIELD);
    if d.running && d.phase == 0 {
        // The ping goes out in rings.
        for i in 0..3 {
            let f = (time * 0.8 + i as f32 / 3.).fract();
            let ring = d.tint.gamma_multiply((1. - f) * 0.6);
            p.circle_stroke(c, r * (0.42 + 0.38 * f), Stroke::new(1.5_f32, ring));
        }
    } else if d.running {
        // Data falls in while downloading and flies out while uploading.
        for i in 0..44 {
            let seed = i as f32 * 0.618_034;
            let f = (time * (0.35 + 0.9 * level) * (0.7 + 0.6 * (seed * 7.3).fract()) + seed).fract();
            let far = if d.phase == 1 { 1. - f } else { f };
            let a = i as f32 * 2.399_963 + 0.25 * time;
            let glow = (f * PI).sin();
            let from = polar(c, r * (0.5 + 0.29 * far), a);
            let to = polar(c, r * (0.5 + 0.29 * far + 0.045), a);
            p.line_segment([from, to], Stroke::new(1.6_f32, d.tint.gamma_multiply(glow * 0.8)));
        }
    }
    let ticks = 60;
    for i in 0..=ticks {
        let f = i as f32 / ticks as f32;
        let on = f <= level && d.value > 0.;
        let main = i % 15 == 0;
        let color = if on {
            d.tint.lerp_to_gamma(Color32::WHITE, 0.35 * (f / level.max(0.01)).powi(6))
        } else {
            LINE
        };
        let inner = r * if on { 0.86 } else if main { 0.88 } else { 0.91 };
        let width = (r * 0.026).max(1.6);
        p.line_segment([polar(c, inner, angle(f)), polar(c, r, angle(f))], Stroke::new(width, color));
    }
    if d.value > 0. {
        let tip = polar(c, r * 0.8, angle(level));
        p.circle_filled(tip, r * 0.055, d.tint.gamma_multiply(0.25));
        p.circle_filled(tip, r * 0.028, Color32::WHITE);
    }
    p.text(c - vec2(0., r * 0.33), Align2::CENTER_CENTER, d.label, FontId::proportional((r * 0.125).max(11.)), MUTED);
    p.text(c, Align2::CENTER_CENTER, d.number, bold(r * 0.35), TEXT);
    p.text(c + vec2(0., r * 0.3), Align2::CENTER_CENTER, d.unit, bold((r * 0.125).max(11.)), d.tint);
}

fn draw_graph(p: &Painter, rect: Rect, samples: &[Vec<f32>; 2], live: Option<usize>, tints: [Color32; 2]) {
    p.rect_filled(rect, 10, FIELD);
    let inner = rect.shrink2(vec2(10., 9.));
    for i in 0..=3 {
        let y = lerp(inner.y_range().min..=inner.y_range().max, i as f32 / 3.);
        p.hline(inner.x_range(), y, Stroke::new(1.0_f32, LINE.gamma_multiply(0.7)));
    }
    let top = samples.iter().flatten().fold(1_f32, |a, b| a.max(*b)) * 1.08;
    let half = inner.width() / 2.;
    for (n, list) in samples.iter().enumerate() {
        if list.len() < 2 {
            continue;
        }
        let left = inner.left() + n as f32 * half;
        // A running half fills at its real pace, a finished one uses all its room.
        let full = if live == Some(n) { list.len().max(70) } else { list.len() } - 1;
        let points: Vec<Pos2> = list
            .iter()
            .enumerate()
            .map(|(i, v)| {
                pos2(left + (half - 3.) * i as f32 / full as f32, inner.bottom() - inner.height() * v / top)
            })
            .collect();
        let mut mesh = Mesh::default();
        for (i, point) in points.iter().enumerate() {
            let strength = 0.08 + 0.4 * (inner.bottom() - point.y) / inner.height();
            mesh.colored_vertex(*point, tints[n].gamma_multiply(strength));
            mesh.colored_vertex(pos2(point.x, inner.bottom()), tints[n].gamma_multiply(0.02));
            if i > 0 {
                let k = i as u32 * 2;
                mesh.add_triangle(k - 2, k - 1, k);
                mesh.add_triangle(k - 1, k, k + 1);
            }
        }
        p.add(Shape::mesh(mesh));
        let tip = *points.last().unwrap();
        p.add(Shape::line(points, Stroke::new(2.0_f32, tints[n])));
        if live == Some(n) {
            p.circle_filled(tip, 6., tints[n].gamma_multiply(0.3));
            p.circle_filled(tip, 3., Color32::WHITE);
        }
    }
}

impl Test {
    fn start(&mut self) {
        // A new flag, so a cancelled run can never continue into this one.
        self.cancel = Default::default();
        self.state = Arc::new(Mutex::new(State {
            running: true,
            ..Default::default()
        }));
        let (state, cancel) = (self.state.clone(), self.cancel.clone());
        thread::spawn(move || {
            run(&state, &cancel);
            state.lock().unwrap().running = false;
        });
    }
    pub fn stop(&mut self) {
        self.cancel.store(true, SeqCst);
        self.state.lock().unwrap().running = false;
    }
    /// Example values for the interface tests, which never touch the network.
    pub fn demo(&mut self, running: bool) {
        let wave = |top: f32, n: usize| -> Vec<f32> {
            (0..n)
                .map(|i| {
                    let x = i as f32;
                    top * (1. - (-x / 6.).exp()) * (0.93 + 0.05 * (x * 0.5).sin() + 0.03 * (x * 1.7).cos())
                })
                .collect()
        };
        *self.state.lock().unwrap() = State {
            running,
            values: [Some(18.), (!running).then_some(94.2), (!running).then_some(21.7)],
            samples: [wave(94., if running { 48 } else { 70 }), if running { vec![] } else { wave(22., 70) }],
            error: String::new(),
        };
        self.needle = 94.2;
    }
    /// `button` draws the main button in the style of the calling app.
    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, button: impl Fn(&mut Ui, &str) -> bool) {
        let t = |cs: &'static str, en_text: &'static str| if en { en_text } else { cs };
        let state = self.state.lock().unwrap().clone();
        let tints = [Color32::from_rgb(240, 185, 119), accent, BLUE];
        let names = ["Ping", t("Stahování", "Download"), t("Odesílání", "Upload")];
        let phase: usize = if !state.running {
            1
        } else if state.values[0].is_none() {
            0
        } else if state.values[1].is_none() {
            1
        } else {
            2
        };
        let target = if state.running {
            phase.checked_sub(1).and_then(|n| state.samples[n].last().copied())
        } else {
            state.values[1].map(|v| v as f32)
        }
        .unwrap_or(0.);
        let still = ui.style().animation_time == 0.;
        let step = ui.input(|i| i.stable_dt).min(0.1);
        self.needle += (target - self.needle) * if still { 1. } else { 1. - (-7. * step).exp() };
        if (target - self.needle).abs() < 0.05 {
            self.needle = target;
        }

        let width = ui.available_width();
        let small = width < 460.;
        let size = if small { 146. } else { (width * 0.4).clamp(200., 270.) };
        let (rect, _) = ui.allocate_exact_size(vec2(width, size), Sense::hover());
        let gauge = Rect::from_min_size(rect.min, vec2(size, size));
        let time = if still { 0.3 } else { ui.input(|i| i.time) as f32 };
        draw_dial(
            ui.painter(),
            gauge,
            Dial {
                phase,
                running: state.running,
                value: self.needle,
                label: names[phase],
                number: if state.running && phase == 0 {
                    "…".into()
                } else {
                    number(self.needle as f64)
                },
                unit: if phase == 0 { "ms" } else { "Mbps" },
                tint: tints[phase],
            },
            time,
        );

        let gap = if small { 12. } else { 22. };
        let side = Rect::from_min_max(pos2(gauge.right() + gap, rect.top()), rect.max);
        let cells = if small { 58. } else { 74. };
        let graph = Rect::from_min_max(side.min, side.max - vec2(0., cells));
        let live = (state.running && phase > 0).then(|| phase - 1);
        draw_graph(ui.painter(), graph, &state.samples, live, [accent, BLUE]);
        let p = ui.painter();
        let w = side.width() / 3.;
        for i in 0..3 {
            let x = side.left() + w * i as f32;
            let y = graph.bottom() + if small { 12. } else { 18. };
            let active = state.running && i == phase;
            let on = if active { 0.55 + 0.45 * (time * 5.).sin() } else { 1. };
            let done = state.values[i].is_some();
            let color = if active || done { tints[i].gamma_multiply(on) } else { LINE };
            p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(w - 10., 3.)), 2, color);
            let label = FontId::proportional(if small { 10. } else { 13. });
            p.text(pos2(x, y + 9.), Align2::LEFT_TOP, names[i], label.clone(), MUTED);
            let value = match state.values[i] {
                Some(v) if i == 0 => format!("{v:.0}"),
                Some(v) => number(v),
                None => "–".into(),
            };
            let y = y + if small { 23. } else { 27. };
            let r = p.text(pos2(x, y), Align2::LEFT_TOP, value, bold(if small { 16. } else { 23. }), TEXT);
            if !small {
                let unit = if i == 0 { "ms" } else { "Mbps" };
                p.text(r.right_bottom() + vec2(5., -3.), Align2::LEFT_BOTTOM, unit, label, MUTED);
            }
        }
        ui.add_space(if small { 6. } else { 14. });

        let (line, _) = ui.allocate_exact_size(vec2(width, 20.), Sense::hover());
        let p = ui.painter().with_clip_rect(line);
        let font = FontId::proportional(if small { 12. } else { 13.5 });
        if !state.error.is_empty() {
            let text = if state.error.contains("429") {
                t("Server má teď moc testů. Zkus to za chvíli.", "The test server is busy. Try again in a while.")
            } else if state.values[0].is_none() {
                t("Nejde se připojit k internetu.", "Cannot reach the internet.")
            } else {
                t("Část testu se nepovedla. Zkus to znovu.", "Part of the test failed. Try again.")
            };
            p.text(line.left_center(), Align2::LEFT_CENTER, text, font, RED);
        } else if let ([Some(ping), Some(down), Some(up)], false) = (state.values, state.running) {
            // What the line is good for.
            let mut x = line.left();
            for (ok, text) in [
                (down >= 25., t("4K video", "4K video")),
                (ping <= 60. && down >= 5., t("Online hry", "Online games")),
                (up >= 8., t("Streamování", "Streaming")),
            ] {
                let color = if ok { accent } else { MUTED.gamma_multiply(0.5) };
                p.circle_filled(pos2(x + 4., line.center().y), 3.5, color);
                let ink = if ok { TEXT } else { MUTED.gamma_multiply(0.6) };
                let r = p.text(pos2(x + 13., line.center().y), Align2::LEFT_CENTER, text, font.clone(), ink);
                x = r.right() + 16.;
            }
            if !small {
                let minutes = (10. * 8000. / down / 60.).ceil();
                let text = if en {
                    format!("A 10 GB game takes {minutes:.0} min")
                } else {
                    format!("Hra o 10 GB: {minutes:.0} min")
                };
                p.text(line.right_center(), Align2::RIGHT_CENTER, text, font, MUTED);
            }
        } else {
            let text = t("Jeden test přenese až 200 MB.", "One test uses up to 200 MB.");
            p.text(line.left_center(), Align2::LEFT_CENTER, text, font, MUTED);
        }
        ui.add_space(if small { 2. } else { 8. });
        if state.running {
            if button(ui, t("Zrušit", "Cancel")) {
                self.stop();
            }
        } else if button(ui, t("Spustit test", "Start test")) {
            self.start();
        }
        if self.state.lock().unwrap().running {
            ui.ctx().request_repaint_after(if still { STEP } else { Duration::ZERO });
        } else if self.needle != target {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_curl_numbers() {
        assert_eq!(ping("0.300\n0.040\n0.032\n").map(f64::round), Some(32.));
        assert_eq!(ping("0.300\n"), None);
        let list = servers("206 0.10 0.15 https://a\n000 0 0 https://b\n206 0.30 0.32 https://c\n");
        assert_eq!(list.iter().map(|s| s.1.as_str()).collect::<Vec<_>>(), ["https://c", "https://a"]);
    }
    #[test]
    fn mixes_the_closest_hosts() {
        let files = |l: &[&str]| l.iter().map(|u| (1., u.to_string())).collect::<Vec<_>>();
        assert_eq!(mix(&files(&["a.hetzner", "b.hetzner", "c.ovh"])), ["c.ovh", "a.hetzner", "c.ovh", "a.hetzner"]);
        assert_eq!(mix(&files(&["a.ovh"])).len(), 4);
        assert!(mix(&[]).is_empty());
    }
    #[test]
    fn averages_without_the_start() {
        // 1 MB in the first second, then 10 MB/s.
        let marks: Vec<_> = (0..=40).map(|i| (i as f64 / 10., if i < 10 { i * 100_000 } else { (i - 9) * 1_000_000 })).collect();
        assert_eq!(average(&marks).map(f64::round), Some(80.));
        assert_eq!(average(&[(0., 5)]), None);
        assert_eq!(average(&[]), None);
    }
    #[test]
    fn dial_spreads_slow_and_fast() {
        assert_eq!((dial(0.), dial(50.), dial(1000.), dial(9000.)), (0., 0.5, 1., 1.));
        assert!(DIAL.windows(2).all(|d| dial(d[0]) < dial(d[1])));
    }
    #[test]
    #[ignore = "uses the internet"]
    fn measures_this_connection() {
        println!("{:?}", closest());
        let (state, cancel) = (Mutex::new(State::default()), AtomicBool::new(false));
        run(&state, &cancel);
        let s = state.lock().unwrap();
        println!("{:?} {} samples {} {}", s.values, s.error, s.samples[0].len(), s.samples[1].len());
        assert!(s.values.iter().all(|v| v.is_some_and(|v| v > 0.)));
    }
}
