use super::AppHandle;
use ghosttools::engine::Result;
use serde::{Deserialize, Serialize};
use std::{
    sync::atomic::{AtomicBool, AtomicU16, Ordering::SeqCst},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Default)]
pub struct Session {
    pub picking: bool,
    pub running: bool,
    pub countdown: u64,
    pub done: u64,
    pub tab: usize,
    pub confirm_clear: bool,
    /// Waiting for a new stop key.
    pub binding: bool,
    pub status: String,
}
impl Session {
    pub fn active(&self) -> bool {
        self.picking || self.running
    }
}
pub static ACTIVE: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
#[derive(Deserialize, Clone, Copy, Serialize, PartialEq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
    pub delay: u32,
    /// Button for this step. `None` uses the plan button.
    #[serde(default)]
    pub button: Option<Button>,
}
#[derive(Deserialize, Clone, Copy, Serialize, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
}
impl Button {
    pub fn parse(v: &str) -> Self {
        match v {
            "right" => Self::Right,
            "middle" => Self::Middle,
            _ => Self::Left,
        }
    }
    /// The next button when the user selects the step button again.
    pub fn toggle(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Middle,
            Self::Middle => Self::Left,
        }
    }
    pub fn label(self, en: bool) -> &'static str {
        match self {
            Self::Left => "L",
            Self::Right => if en { "R" } else { "P" },
            Self::Middle => "M",
        }
    }
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Plan {
    pub points: Vec<Point>,
    pub button: String,
    pub interval: u32,
    pub cycles: u32,
    pub countdown: u32,
    pub double: bool,
    /// Key that stops clicking. Escape always works too.
    #[serde(default = "default_stop")]
    pub stop: String,
}
pub fn default_stop() -> String {
    "F6".into()
}
static STOP: AtomicU16 = AtomicU16::new(VK_F6);
impl Plan {
    fn validate(&self) -> Result<()> {
        if self.points.len() > 100
            || !(30..=60000).contains(&self.interval)
            || self.points.iter().any(|p| !(30..=60000).contains(&p.delay))
            || self.cycles > 10000
            || !(1..=15).contains(&self.countdown)
            || !matches!(self.button.as_str(), "left" | "right" | "middle")
        {
            return Err("invalid".into());
        }
        Ok(())
    }
    /// Button for one step: the point button, else the plan button.
    pub fn button_for(&self, point: Option<Point>) -> Button {
        point.and_then(|p| p.button).unwrap_or_else(|| Button::parse(&self.button))
    }
    fn step(&self, i: u64) -> (Option<Point>, u32) {
        let point = self
            .points
            .get((i % self.points.len().max(1) as u64) as usize)
            .copied();
        (point, point.map_or(self.interval, |p| p.delay))
    }
    pub fn total(&self) -> u64 {
        self.cycles as u64 * self.points.len().max(1) as u64
    }
}
fn held(key: u16) -> bool {
    unsafe { GetAsyncKeyState(key as i32) < 0 }
}
/// True while the user holds a key that ends clicking.
pub fn stop_held() -> bool {
    held(VK_ESCAPE) || held(STOP.load(SeqCst))
}
/// Code of a key that can stop clicking. F7 adds points and Escape always stops.
pub fn stop_key(name: &str) -> Option<u16> {
    super::capture::vk(name).ok().filter(|k| *k != VK_F7 && *k != VK_ESCAPE)
}
fn stopped() -> bool {
    CANCEL.load(SeqCst) || stop_held()
}
fn pause(ms: u32) -> bool {
    let end = Instant::now() + Duration::from_millis(ms as u64);
    while !stopped() {
        let remaining = end.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return true;
        }
        thread::sleep(remaining.min(Duration::from_millis(12)));
    }
    false
}
fn cursor() -> Result<POINT> {
    let mut p = POINT::default();
    if unsafe { GetCursorPos(&mut p) } == 0 {
        return Err("cursor".into());
    }
    Ok(p)
}
fn click(point: Option<Point>, button: Button) -> Result<()> {
    let target = match point {
        Some(p) => POINT { x: p.x, y: p.y },
        None => cursor()?,
    };
    unsafe {
        if MonitorFromPoint(target, MONITOR_DEFAULTTONULL).is_null() {
            return Err("screen".into());
        }
        let mut pid = 0;
        GetWindowThreadProcessId(GetAncestor(WindowFromPoint(target), GA_ROOT), &mut pid);
        if pid == std::process::id() {
            return Err("self".into());
        }
        if point.is_some() && SetCursorPos(target.x, target.y) == 0 {
            return Err("cursor".into());
        }
        let now = cursor()?;
        if now.x != target.x || now.y != target.y {
            return Err("screen".into());
        }
        if stopped() {
            return Ok(());
        }
        let (a, b) = match button {
            Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            Button::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        };
        let pair = [a, b].map(|flags| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        });
        let sent = SendInput(2, pair.as_ptr(), size_of::<INPUT>() as i32);
        if sent == 1 {
            SendInput(1, &pair[1], size_of::<INPUT>() as i32);
        }
        if sent != 2 {
            return Err("blocked".into());
        }
    }
    Ok(())
}
/// The app may be hidden behind the clicked window, so the way out stays on screen.
fn notice(seconds: u32, stop: &str, en: bool) -> String {
    match (seconds, en) {
        (0, false) => format!("Autoklikr běží  ·  zastaví ho {stop} nebo Esc"),
        (0, true) => format!("Auto clicker is on  ·  {stop} or Esc stops it"),
        (n, false) => format!("Klikání začne za {n} s  ·  zruší ho {stop} nebo Esc"),
        (n, true) => format!("Clicking starts in {n} s  ·  {stop} or Esc cancels"),
    }
}
fn screen(p: POINT) -> Option<RECT> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as _,
        ..Default::default()
    };
    let monitor = unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTOPRIMARY) };
    (unsafe { GetMonitorInfoW(monitor, &mut info) } != 0).then_some(info.rcMonitor)
}
fn run(app: &AppHandle, p: &Plan, en: bool, stop: &str) -> Result<()> {
    let mut banner = super::overlay::Banner::new();
    let at = match p.points.first() {
        Some(p) => POINT { x: p.x, y: p.y },
        None => cursor()?,
    };
    let area = screen(at);
    let mut show = |n| {
        if let Some(area) = area {
            banner.show(&notice(n, stop, en), 3, area, true);
        }
    };
    for n in (1..=p.countdown).rev() {
        show(n);
        let _ = app.emit("click-count", n);
        if !pause(1000) {
            return Ok(());
        }
    }
    show(0);
    let _ = app.emit("click-count", 0);
    let total = p.total();
    let mut i = 0;
    while !stopped() && (total == 0 || i < total) {
        let (pt, delay) = p.step(i);
        let button = p.button_for(pt);
        click(pt, button)?;
        if p.double && pause(65) {
            click(pt, button)?;
        }
        i += 1;
        let _ = app.emit("click-progress", i);
        if i != total && !pause(delay) {
            break;
        }
    }
    Ok(())
}
fn collect(app: &AppHandle, max: usize, en: bool, stop: &str) -> Result<()> {
    let mut hud = super::point_hud::Hud::new();
    let mut flash = None::<Instant>;
    let mut before = held(VK_F7);
    let mut left = max;
    while !stopped() && left > 0 {
        let key = held(VK_F7);
        let p = cursor()?;
        if key && !before {
            app.emit("click-point", (p.x, p.y)).map_err(|_| "cursor")?;
            left -= 1;
            flash = Some(Instant::now());
        }
        hud.update(
            p,
            100 - left,
            flash.is_some_and(|t| t.elapsed() < Duration::from_millis(480)),
            en,
            stop,
        );
        before = key;
        thread::sleep(Duration::from_millis(13));
    }
    Ok(())
}
pub fn click_start(app: AppHandle, plan: Plan, pick: bool, en: bool) -> Result<()> {
    plan.validate()?;
    if ACTIVE.swap(true, SeqCst) {
        return Err("active".into());
    }
    CANCEL.store(false, SeqCst);
    STOP.store(stop_key(&plan.stop).unwrap_or(VK_F6), SeqCst);
    let stop = if stop_key(&plan.stop).is_some() { plan.stop.clone() } else { default_stop() };
    thread::spawn(move || {
        let result = if pick {
            collect(&app, 100 - plan.points.len(), en, &stop)
        } else {
            run(&app, &plan, en, &stop)
        };
        ACTIVE.store(false, SeqCst);
        let _ = app.emit("click-end", result.err().unwrap_or_default());
    });
    Ok(())
}
pub fn click_stop() {
    CANCEL.store(true, SeqCst)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordered_plan_without_mouse_input() {
        let mut p = Plan {
            points: vec![],
            button: "left".into(),
            interval: 150,
            cycles: 2,
            countdown: 3,
            double: false,
            stop: default_stop(),
        };
        assert!(p.validate().is_ok());
        assert_eq!(p.step(0).1, 150);
        p.points = vec![
            Point {
                x: -500,
                y: 9,
                delay: 125,
                button: None,
            },
            Point {
                x: 300,
                y: 4,
                delay: 600,
                button: None,
            },
        ];
        assert_eq!(
            (0..p.total())
                .map(|i| {
                    let (q, t) = p.step(i);
                    (q.unwrap().x, t)
                })
                .collect::<Vec<_>>(),
            [(-500, 125), (300, 600), (-500, 125), (300, 600)]
        );
        p.cycles = 0;
        assert_eq!(p.total(), 0);
        p.points[1].delay = 0;
        assert!(p.validate().is_err());
    }
    #[test]
    fn stop_key_is_checked_and_old_plans_keep_f6() {
        assert_eq!(stop_key("F6"), Some(VK_F6));
        assert_eq!(stop_key("Q"), Some(b'Q' as u16));
        for bad in ["F7", "Escape", "", "nonsense"] {
            assert_eq!(stop_key(bad), None, "{bad}");
        }
        let old = r#"{"points":[],"button":"left","interval":100,"cycles":0,"countdown":3,"double":false}"#;
        assert_eq!(serde_json::from_str::<Plan>(old).unwrap().stop, "F6");
    }
    #[test]
    fn notice_names_the_chosen_key() {
        for en in [false, true] {
            for n in [0, 3] {
                let text = notice(n, "F9", en);
                assert!(text.contains("F9") && text.contains("Esc"), "{text}");
            }
        }
    }
    #[test]
    #[ignore = "Shows a window for a moment"]
    fn notice_never_catches_the_clicks() {
        let area = screen(POINT { x: 0, y: 0 }).unwrap();
        let at = POINT { x: (area.left + area.right) / 2, y: area.top + 34 };
        let under = unsafe { WindowFromPoint(at) };
        let mut banner = super::super::overlay::Banner::new();
        banner.show(&notice(0, "Ctrl", true), 3, area, true);
        let title: Vec<u16> = notice(0, "Ctrl", true).encode_utf16().chain([0]).collect();
        let h = unsafe { FindWindowW(windows_sys::w!("GhostToolsBanner"), title.as_ptr()) };
        let mut r = RECT::default();
        unsafe { GetWindowRect(h, &mut r) };
        assert!(!h.is_null() && r.left < at.x && at.x < r.right && r.top < at.y && at.y < r.bottom);
        assert_eq!(unsafe { WindowFromPoint(at) }, under);
        drop(banner);
        assert_eq!(unsafe { IsWindow(h) }, 0);
    }
    #[test]
    #[ignore = "Presses F24 for a moment"]
    fn chosen_key_stops_a_running_plan() {
        let press = |flags| unsafe {
            let input = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT { wVk: VK_F24, dwFlags: flags, ..Default::default() },
                },
            };
            assert_eq!(SendInput(1, &input, size_of::<INPUT>() as i32), 1);
        };
        STOP.store(stop_key("F24").unwrap(), SeqCst);
        assert!(pause(50));
        let start = Instant::now();
        let waiting = thread::spawn(|| pause(3000));
        thread::sleep(Duration::from_millis(100));
        press(0);
        let finished = waiting.join().unwrap();
        press(KEYEVENTF_KEYUP);
        STOP.store(VK_F6, SeqCst);
        assert!(!finished && start.elapsed() < Duration::from_millis(1000));
    }
    #[test]
    fn each_step_can_pick_its_own_button() {
        let mut p = Plan {
            points: vec![None, Some(Button::Right), None]
                .into_iter()
                .map(|b| Point {
                    x: 1,
                    y: 2,
                    delay: 100,
                    button: b,
                })
                .collect(),
            button: "left".into(),
            interval: 100,
            cycles: 0,
            countdown: 3,
            double: false,
            stop: default_stop(),
        };
        assert_eq!(p.button_for(p.step(0).0), Button::Left);
        assert_eq!(p.button_for(p.step(1).0), Button::Right);
        assert_eq!(p.button_for(None), Button::Left);
        p.button = "right".into();
        assert_eq!(p.button_for(p.step(0).0), Button::Right);
        assert_eq!(p.button_for(p.step(1).0), Button::Right);
        p.points[2].button = Some(Button::Left);
        assert_eq!(p.button_for(p.step(2).0), Button::Left);
        assert_eq!(Button::Right.toggle(), Button::Middle);
        assert_eq!(Button::Left.toggle(), Button::Right);
    }
}
