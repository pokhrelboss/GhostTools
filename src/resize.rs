//! Window sizes of both layouts and the edges that change them.
//!
//! GhostTools draws its own frame, so Windows finds no border to grab. The hook below
//! reports one. Windows then runs the resize itself, with its own cursors, limits
//! and snapping, and every step is drawn before the next one starts.
use super::*;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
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
unsafe extern "system" fn hook(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    unsafe {
        match msg {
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
                (*(data as *const Context)).request_repaint();
            }
            WM_NCDESTROY => {
                ACTIVE.store(false, SeqCst);
                RemoveWindowSubclass(h, Some(hook), id);
                drop(Box::from_raw(data as *mut Context));
            }
            _ => {}
        }
        DefSubclassProc(h, msg, w, l)
    }
}
/// Makes the edges of the window draggable. Call it on the window's own thread.
pub fn attach(hwnd: isize, ctx: &Context) {
    let data = Box::into_raw(Box::new(ctx.clone()));
    unsafe {
        if SetWindowSubclass(hwnd as _, Some(hook), 1, data as usize) == 0 {
            drop(Box::from_raw(data));
        }
    }
}
impl App {
    /// The corner to drag, and a short fade when the width changes the layout.
    pub(super) fn free_window(&self, ctx: &Context) {
        let p = ctx.layer_painter(LayerId::new(eframe::egui::Order::Foreground, Id::new("free")));
        let screen = ctx.input(|i| i.screen_rect());
        let on = ctx.animate_bool_with_time(
            Id::new("free-layout"),
            self.p.compact,
            ctx.style().animation_time * 1.4,
        );
        let cover = if self.p.compact { 1. - on } else { on };
        if cover > 0. {
            p.rect_filled(screen, 0, layout::BG.gamma_multiply(cover * 0.5));
        }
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
