//! Responsive boxes, solved by Taffy before anything is drawn. egui then paints
//! into finished rectangles, so a new window size never needs a second pass.
use eframe::egui::{Rect, Vec2, pos2, vec2};
use taffy::prelude::*;

fn solve(size: Vec2, root: Style, children: Vec<Style>) -> Vec<Rect> {
    let mut tree = TaffyTree::<()>::new();
    tree.disable_rounding();
    let area = Size {
        width: length(size.x),
        height: length(size.y),
    };
    let boxes = (|| {
        let nodes = children
            .into_iter()
            .map(|style| tree.new_leaf(style))
            .collect::<Result<Vec<_>, _>>()?;
        let root = tree.new_with_children(Style { size: area, ..root }, &nodes)?;
        tree.compute_layout(root, Size::MAX_CONTENT)?;
        nodes.iter().map(|&n| tree.layout(n).copied()).collect::<Result<Vec<_>, _>>()
    })();
    // The tree is built right above, so every node in it exists.
    boxes
        .expect("valid layout tree")
        .iter()
        .map(|l| {
            Rect::from_min_size(
                pos2(l.location.x as f32, l.location.y as f32),
                vec2(l.size.width as f32, l.size.height as f32),
            )
        })
        .collect()
}
/// Width of the sidebar. It takes a share of the window between two limits.
pub fn sidebar(window: Vec2, small: bool) -> f32 {
    let (min, max) = if small { (129., 129.) } else { (140., 189.) };
    let side = Style {
        size: Size {
            width: percent(0.193f32),
            height: percent(1f32),
        },
        min_size: Size {
            width: length(min),
            height: auto(),
        },
        max_size: Size {
            width: length(max),
            height: auto(),
        },
        flex_shrink: 0.,
        ..Default::default()
    };
    let page = Style {
        flex_grow: 1.,
        ..Default::default()
    };
    let root = Style {
        display: Display::Flex,
        ..Default::default()
    };
    solve(window, root, vec![side, page])[0].width()
}
/// Equal columns of at least `min` points that fill `width`, `max` at most.
/// The rectangles give the horizontal position and width of each column.
pub fn columns(width: f32, min: f32, gap: f32, max: usize) -> Vec<Rect> {
    let share = (width - gap * (max - 1) as f32) / max as f32;
    // A track is never wider than the page, even when the page is below `min`.
    let track = min.max(share).min(width).max(1.);
    let root = Style {
        display: Display::Grid,
        grid_template_columns: vec![repeat(
            RepetitionCount::AutoFill,
            vec![minmax(length(track), fr(1f32))],
        )],
        grid_auto_rows: vec![length(1f32)],
        gap: Size {
            width: length(gap),
            height: length(0f32),
        },
        ..Default::default()
    };
    let mut cells = solve(vec2(width.max(1.), 1.), root, vec![Style::default(); max]);
    cells.retain(|r| r.top() < 0.5);
    cells
}

#[test]
fn boxes_follow_every_window_width() {
    assert_eq!(sidebar(vec2(476., 300.), true), 129.);
    assert_eq!(sidebar(vec2(2000., 900.), false), 189.);
    let mut last = sidebar(vec2(700., 480.), false);
    for w in 700..1400 {
        let now = sidebar(vec2(w as f32, 480.), false);
        // No jumps: one more point of window is at most one of sidebar.
        assert!((0. ..=1.).contains(&(now - last)), "{w}: {last} {now}");
        last = now;
    }
    for (width, min, max, count) in [
        (301., 302., 4, 1),
        (611., 302., 4, 1),
        (612., 302., 4, 2),
        (922., 302., 4, 3),
        (3000., 302., 4, 4),
        (3000., 302., 2, 2),
        (200., 0., 4, 4),
    ] {
        let cells = columns(width, min, 8., max);
        assert_eq!(cells.len(), count, "{width}");
        assert_eq!(cells[0].left(), 0.);
        assert!((cells[count - 1].right() - width).abs() < 0.1, "{cells:?}");
        for pair in cells.windows(2) {
            assert!((pair[1].left() - pair[0].right() - 8.).abs() < 0.1);
            assert!((pair[1].width() - pair[0].width()).abs() < 0.1);
        }
    }
}
