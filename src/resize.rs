//! Window sizes of both layouts and the edges that change them.
//!
//! GhostTools draws its own frame, so Windows finds no border to grab. The hook below
//! reports one. Windows then runs the resize itself, with its own cursors, limits
//! and snapping, and every step is drawn before the next one starts.
use super::*;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
    },
};

/// An edge is being dragged. Nothing is written to disk until it is released.
pub static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Width of the edge that can be grabbed, in points.
pub const EDGE: i32 = 6;
/// The bottom right corner is easier to grab. The other corners have buttons near.
pub const CORNER: i32 = 16;

/// Below this width a free window shows the small layout.
pub const NARROW: f32 = 580.;

/// Smallest and largest window. Compact stays one narrow column that fits beside
/// a game. Expanded always has room for two columns of tools. A free window has
/// any size and picks its layout by width.
pub fn limits(compact: bool, free: bool) -> (Vec2, Vec2) {
    if free {
        (vec2(476., 300.), Vec2::INFINITY)
    } else if compact {
        (vec2(476., 300.), vec2(560., 760.))
    } else {
        (vec2(820., 480.), Vec2::INFINITY)
    }
}
pub fn fit(compact: bool, free: bool, size: impl Into<Vec2>) -> Vec2 {
    let (min, max) = limits(compact, free);
    size.into().max(min).min(max)
}
/// Which edge or corner of a window the point is on. None is the inside.
fn edge(size: (i32, i32), x: i32, y: i32, grip: i32) -> Option<u32> {
    let side = |v, len| {
        if v < grip {
            0
        } else if v >= len - grip {
            2
        } else {
            1
        }
    };
    Some(match (side(x, size.0), side(y, size.1)) {
        (0, 0) => HTTOPLEFT,
        (1, 0) => HTTOP,
        (2, 0) => HTTOPRIGHT,
        (0, 1) => HTLEFT,
        (2, 1) => HTRIGHT,
        (0, 2) => HTBOTTOMLEFT,
        (1, 2) => HTBOTTOM,
        (2, 2) => HTBOTTOMRIGHT,
        _ => return None,
    })
}
struct Hooked {
    ctx: Context,
    /// The window has no caption style, see `draws_below_caption`.
    bare: bool,
}
/// winit gives a window without decorations the caption style and hides the title
/// bar by covering it. Older Intel OpenGL drivers still leave room for it, so the
/// picture ends up lower than the places that react to the mouse. Without the
/// style there is no offset, but Windows also skips its minimize animation.
pub fn draws_below_caption(vendor: &str) -> bool {
    vendor.contains("Intel")
}
/// Position and size of a maximized window. Without a caption Windows would cover
/// the taskbar. One free line keeps a hidden taskbar reachable.
fn maximized(work: RECT, monitor: RECT) -> (POINT, POINT) {
    let at = POINT {
        x: work.left - monitor.left,
        y: work.top - monitor.top,
    };
    let (w, h) = (work.right - work.left, work.bottom - work.top);
    let full = w == monitor.right - monitor.left && h == monitor.bottom - monitor.top;
    (at, POINT { x: w, y: h - i32::from(full) })
}
unsafe extern "system" fn hook(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    unsafe {
        let hooked = data as *mut Hooked;
        match msg {
            // winit sets the style again with every change of the window.
            WM_STYLECHANGING if (*hooked).bare && w as i32 == GWL_STYLE => {
                (*(l as *mut STYLESTRUCT)).styleNew &= !WS_CAPTION;
            }
            WM_GETMINMAXINFO if (*hooked).bare => {
                let result = DefSubclassProc(h, msg, w, l);
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..std::mem::zeroed()
                };
                if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut info) != 0 {
                    let limits = &mut *(l as *mut MINMAXINFO);
                    (limits.ptMaxPosition, limits.ptMaxSize) = maximized(info.rcWork, info.rcMonitor);
                }
                return result;
            }
            WM_NCHITTEST if IsZoomed(h) == 0 => {
                let mut r = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                GetWindowRect(h, &mut r);
                // Signed: a monitor to the left has negative coordinates.
                let (x, y) = (l as i16 as i32, (l >> 16) as i16 as i32);
                let grip = EDGE * GetDpiForWindow(h) as i32 / 96;
                let size = (r.right - r.left, r.bottom - r.top);
                let corner = CORNER * grip / EDGE;
                if x >= r.right - corner && y >= r.bottom - corner {
                    return HTBOTTOMRIGHT as LRESULT;
                }
                if let Some(hit) = edge(size, x - r.left, y - r.top, grip) {
                    return hit as LRESULT;
                }
            }
            // Windows may only propose sizes during a drag and apply the last one
            // on release. Applying each one draws it before the next arrives.
            WM_SIZING => {
                let r = *(l as *const RECT);
                SetWindowPos(
                    h,
                    std::ptr::null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            WM_ENTERSIZEMOVE => ACTIVE.store(true, SeqCst),
            WM_EXITSIZEMOVE => {
                ACTIVE.store(false, SeqCst);
                // One more frame saves the final size and position.
                (*hooked).ctx.request_repaint();
            }
            WM_NCDESTROY => {
                ACTIVE.store(false, SeqCst);
                RemoveWindowSubclass(h, Some(hook), id);
                drop(Box::from_raw(hooked));
            }
            _ => {}
        }
        DefSubclassProc(h, msg, w, l)
    }
}
/// Makes the edges of the window draggable. Call it on the window's own thread.
pub fn attach(hwnd: isize, ctx: &Context, bare: bool) {
    let ctx = ctx.clone();
    let data = Box::into_raw(Box::new(Hooked { ctx, bare }));
    let h = hwnd as HWND;
    unsafe {
        if SetWindowSubclass(h, Some(hook), 1, data as usize) == 0 {
            drop(Box::from_raw(data));
            return;
        }
        if bare {
            // The hook takes the caption out of the style that is set here.
            SetWindowLongW(h, GWL_STYLE, GetWindowLongW(h, GWL_STYLE));
            let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(h, std::ptr::null_mut(), 0, 0, 0, 0, keep | SWP_FRAMECHANGED);
        }
    }
}
impl App {
    /// The corner to drag. The page itself fades in when the width changes the layout.
    pub(super) fn free_window(&self, ctx: &Context) {
        let p = ctx.layer_painter(LayerId::new(eframe::egui::Order::Foreground, Id::new("free")));
        let screen = ctx.input(|i| i.screen_rect());
        if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            return;
        }
        let at = screen.max - vec2(4., 4.);
        for d in [4., 8.] {
            p.line_segment(
                [at - vec2(d, 0.), at - vec2(0., d)],
                Stroke::new(1.0_f32, Color32::from_rgb(92, 92, 102)),
            );
        }
    }
    /// Hands the limits to Windows after a mode or scale change.
    pub(super) fn limit_window(&mut self, ctx: &Context) {
        let now = (self.p.compact, self.p.free_size, ctx.pixels_per_point());
        if self.limits == Some(now) {
            return;
        }
        self.limits = Some(now);
        let (min, max) = limits(self.p.compact, self.p.free_size);
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(min));
        ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(max));
        // Maximizing would leave Compact stuck at its limit in a corner.
        ctx.send_viewport_cmd(ViewportCommand::EnableButtons {
            close: true,
            minimized: true,
            maximize: !self.p.compact || self.p.free_size,
        });
    }
}

#[test]
fn both_modes_keep_their_purpose() {
    let (_, compact) = limits(true, false);
    let (expanded, _) = limits(false, false);
    assert!(compact.x < 580. && expanded.x > compact.x);
    // Old or damaged preferences are brought back into range.
    assert_eq!(fit(false, false, [476., 300.]), expanded);
    assert_eq!(fit(false, false, [1300., 900.]), vec2(1300., 900.));
    assert_eq!(fit(true, false, [2000., 2000.]), compact);
    // A free window keeps the sizes between them.
    assert_eq!(fit(false, true, [700., 420.]), vec2(700., 420.));
    assert_eq!(fit(true, true, [100., 100.]), vec2(476., 300.));
}
#[test]
fn maximized_window_leaves_the_taskbar() {
    let rect = |left, top, right, bottom| RECT { left, top, right, bottom };
    let place = |work, monitor| {
        let (at, size) = maximized(work, monitor);
        (at.x, at.y, size.x, size.y)
    };
    let screen = rect(0, 0, 1366, 768);
    assert_eq!(place(rect(0, 0, 1366, 728), screen), (0, 0, 1366, 728));
    // A taskbar on the left of a monitor that is left of the main one.
    let side = rect(-1920, 0, 0, 1080);
    assert_eq!(place(rect(-1860, 0, 0, 1080), side), (60, 0, 1860, 1080));
    assert_eq!(place(screen, screen), (0, 0, 1366, 767));
    assert!(draws_below_caption("Intel") && !draws_below_caption("NVIDIA Corporation"));
}
#[test]
fn every_edge_and_corner_can_be_grabbed() {
    for (x, y, hit) in [
        (0, 0, Some(HTTOPLEFT)),
        (50, 5, Some(HTTOP)),
        (99, 0, Some(HTTOPRIGHT)),
        (5, 40, Some(HTLEFT)),
        (94, 40, Some(HTRIGHT)),
        (0, 79, Some(HTBOTTOMLEFT)),
        (50, 74, Some(HTBOTTOM)),
        (99, 79, Some(HTBOTTOMRIGHT)),
        (6, 6, None),
        (93, 73, None),
    ] {
        assert_eq!(edge((100, 80), x, y, 6), hit, "{x} {y}");
    }
}
