//! The mini player window: when it opens by itself, its shape, and its place.
//!
//! A `Rect` is what the user sees of the window, in physical pixels. Sizes are
//! kept in CSS pixels, so they survive a change of the display scale.

use serde::{Deserialize, Serialize};

pub const SETTING: &str = "mini.window.v1";

const COMPACT_HEIGHT: f64 = 132.0;
/// Height of the compact shape while lyrics, queue or playlists are open.
const PANEL_HEIGHT: f64 = 460.0;
const COMPACT_WIDTH: (f64, f64) = (420.0, 760.0);
const SQUARE_SIDE: (f64, f64) = (280.0, 600.0);
/// What the window system enforces while the user drags an edge.
pub const MIN_SIZE: (f64, f64) = (SQUARE_SIDE.0, COMPACT_HEIGHT);
/// Distance to the edges of the screen on the first start.
const MARGIN: f64 = 16.0;

/// What to do with the mini player after the main window changed.
#[derive(Debug, PartialEq, Eq)]
pub enum MiniAction {
    Open,
    Close,
    Keep,
}

/// `automatic`: the open one appeared because the main window was minimized.
/// One the user opened stays until the user closes it.
pub fn next(minimized: bool, open: bool, automatic: bool) -> MiniAction {
    match (minimized, open) {
        (true, false) => MiniAction::Open,
        (false, true) if automatic => MiniAction::Close,
        _ => MiniAction::Keep,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shape {
    #[default]
    Compact,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    fn right(&self) -> i32 {
        self.x.saturating_add(self.width)
    }

    fn bottom(&self) -> i32 {
        self.y.saturating_add(self.height)
    }

    fn shared_area(&self, other: &Rect) -> i64 {
        let width = i64::from(self.right().min(other.right())) - i64::from(self.x.max(other.x));
        let height = i64::from(self.bottom().min(other.bottom())) - i64::from(self.y.max(other.y));
        width.max(0) * height.max(0)
    }
}

/// The part of a screen the taskbar leaves free.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub area: Rect,
    pub scale: f64,
}

/// What is remembered between starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    pub shape: Shape,
    compact: f64,
    square: f64,
    /// Top left corner without an open panel.
    at: Option<(i32, i32)>,
}

impl Default for Stored {
    fn default() -> Self {
        Self {
            shape: Shape::Compact,
            compact: 520.0,
            square: 340.0,
            at: None,
        }
    }
}

impl Stored {
    /// Anything unreadable gives the defaults.
    pub fn read(raw: Option<String>) -> Self {
        let mut stored: Self = raw
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        stored.compact = stored.compact.clamp(COMPACT_WIDTH.0, COMPACT_WIDTH.1);
        stored.square = stored.square.clamp(SQUARE_SIDE.0, SQUARE_SIDE.1);
        stored
    }

    fn size(&self, scale: f64) -> (i32, i32) {
        let (width, height) = match self.shape {
            Shape::Compact => (self.compact, COMPACT_HEIGHT),
            Shape::Square => (self.square, self.square),
        };
        (px(width, scale), px(height, scale))
    }

    fn rect_at(&self, (x, y): (i32, i32), scale: f64) -> Rect {
        let (width, height) = self.size(scale);
        Rect {
            x,
            y,
            width,
            height,
        }
    }
}

fn px(css: f64, scale: f64) -> i32 {
    (css * scale).round() as i32
}

/// The screen that shows most of `rect`, if any shows some of it.
pub fn screen_of(rect: &Rect, screens: &[Screen]) -> Option<Screen> {
    screens
        .iter()
        .map(|screen| (screen.area.shared_area(rect), screen))
        .filter(|(area, _)| *area > 0)
        .max_by_key(|(area, _)| *area)
        .map(|(_, screen)| *screen)
}

/// `rect` moved as little as needed to be all on the screen.
pub fn inside(rect: Rect, area: &Rect) -> Rect {
    Rect {
        x: rect.x.min(area.right() - rect.width).max(area.x),
        y: rect.y.min(area.bottom() - rect.height).max(area.y),
        ..rect
    }
}

/// Another size with the corner nearest to the edge of the screen kept in place.
fn resized(rect: Rect, (width, height): (i32, i32), area: &Rect) -> Rect {
    let right = rect.x - area.x > area.right() - rect.right();
    let below = rect.y - area.y > area.bottom() - rect.bottom();
    Rect {
        x: if right { rect.right() - width } else { rect.x },
        y: if below {
            rect.bottom() - height
        } else {
            rect.y
        },
        width,
        height,
    }
}

/// Another size after the user dragged an edge: the edge that was left alone
/// stays where it is.
fn snapped(now: Rect, last: &Rect, (width, height): (i32, i32)) -> Rect {
    let from_left = now.x != last.x && now.right() == last.right();
    let from_top = now.y != last.y && now.bottom() == last.bottom();
    Rect {
        x: if from_left {
            now.right() - width
        } else {
            now.x
        },
        y: if from_top {
            now.bottom() - height
        } else {
            now.y
        },
        width,
        height,
    }
}

/// The mini player window as it is now.
#[derive(Debug, Default)]
pub struct Window {
    pub stored: Stored,
    /// Where it was put, or where the user left it.
    last: Rect,
    /// The scale `last` was made for.
    scale: f64,
    panel: bool,
    /// How far the panel reaches above the player, in CSS pixels.
    above: f64,
}

impl Window {
    pub fn new(stored: Stored) -> Self {
        Self {
            stored,
            ..Self::default()
        }
    }

    /// Where a new window goes. `home` is the screen of the main window.
    pub fn open(&mut self, screens: &[Screen], home: Screen) -> Rect {
        self.panel = false;
        self.above = 0.0;
        let known = self.stored.at.and_then(|at| {
            screens
                .iter()
                .map(|screen| (self.stored.rect_at(at, screen.scale), screen))
                .map(|(rect, screen)| (screen.area.shared_area(&rect), rect, screen))
                .filter(|(area, ..)| *area > 0)
                .max_by_key(|(area, ..)| *area)
                .map(|(_, rect, screen)| inside(rect, &screen.area))
        });
        self.last = known.unwrap_or_else(|| {
            let (width, height) = self.stored.size(home.scale);
            let margin = px(MARGIN, home.scale);
            let corner = Rect {
                x: home.area.right() - width - margin,
                y: home.area.bottom() - height - margin,
                width,
                height,
            };
            inside(corner, &home.area)
        });
        self.scale = screen_of(&self.last, screens).unwrap_or(home).scale;
        self.last
    }

    /// The scale `now` has its size from: the text size of Windows can change
    /// without the window changing.
    fn scale_of(&self, now: Rect, screen: &Screen) -> f64 {
        if now == self.last {
            self.scale
        } else {
            screen.scale
        }
    }

    /// The window without its panel.
    fn base(&self, now: Rect, scale: f64) -> Rect {
        let y = now.y.saturating_add(px(self.above, scale));
        Rect {
            width: now.width,
            ..self.stored.rect_at((now.x, y), scale)
        }
    }

    fn has_room_for_panel(&self) -> bool {
        self.panel && self.stored.shape == Shape::Compact
    }

    /// `base` with the panel, on the side where there is room.
    fn with_panel(&mut self, base: Rect, screen: &Screen) -> Rect {
        self.above = 0.0;
        if !self.has_room_for_panel() {
            return base;
        }
        let height = px(PANEL_HEIGHT, screen.scale).min(screen.area.height);
        let mut y = base.y;
        if y + height > screen.area.bottom() {
            y = (base.bottom() - height).max(screen.area.y).min(base.y);
            self.above = f64::from(base.y - y) / screen.scale;
        }
        Rect { y, height, ..base }
    }

    /// The open panel is above the player.
    pub fn is_above(&self) -> bool {
        self.above > 0.0
    }

    /// Whether a panel opened now would be above the player.
    pub fn opens_above(&self, now: Rect, screen: &Screen) -> bool {
        let mut open = Self {
            stored: self.stored.clone(),
            panel: true,
            above: 0.0,
            last: now,
            scale: screen.scale,
        };
        let base = self.base(now, self.scale_of(now, screen));
        open.with_panel(inside(base, &screen.area), screen);
        open.above > 0.0
    }

    pub fn set_panel(&mut self, open: bool, now: Rect, screen: &Screen) -> Rect {
        if open == self.panel {
            return now;
        }
        // A change by the user may not have been noticed yet.
        let now = self.settle(now, screen).unwrap_or(now);
        let base = self.base(now, screen.scale);
        self.panel = open;
        self.fit(base, screen)
    }

    /// `base` in the size for this screen, all of it in there, with the panel.
    fn fit(&mut self, base: Rect, screen: &Screen) -> Rect {
        let base = resized(base, self.stored.size(screen.scale), &screen.area);
        let base = inside(base, &screen.area);
        self.stored.at = Some((base.x, base.y));
        self.scale = screen.scale;
        self.last = self.with_panel(base, screen);
        self.last
    }

    pub fn set_shape(&mut self, shape: Shape, now: Rect, screen: &Screen) -> Rect {
        if shape == self.stored.shape {
            return now;
        }
        let now = self.settle(now, screen).unwrap_or(now);
        let base = self.base(now, screen.scale);
        self.stored.shape = shape;
        self.fit(base, screen)
    }

    /// The window stopped moving. `None` if it is where Iwaks put it. Otherwise
    /// the user moved it: the place stays, the size becomes one its shape allows.
    pub fn settle(&mut self, now: Rect, screen: &Screen) -> Option<Rect> {
        let scale = screen.scale;
        if now == self.last {
            if scale == self.scale {
                return None;
            }
            let base = self.base(now, self.scale);
            return Some(self.fit(base, screen));
        }
        let width = f64::from(now.width) / scale;
        match self.stored.shape {
            Shape::Compact => {
                self.stored.compact = width.clamp(COMPACT_WIDTH.0, COMPACT_WIDTH.1);
            }
            Shape::Square => {
                // The side the user dragged decides.
                let height = f64::from(now.height) / scale;
                let old = self.stored.square;
                let side = if (width - old).abs() >= (height - old).abs() {
                    width
                } else {
                    height
                };
                self.stored.square = side.clamp(SQUARE_SIDE.0, SQUARE_SIDE.1);
            }
        }
        let mut size = self.stored.size(scale);
        if self.has_room_for_panel() {
            size.1 = px(PANEL_HEIGHT, scale).min(screen.area.height);
        }
        self.last = snapped(now, &self.last, size);
        if scale != self.scale {
            // Windows resized it as well, and maybe out of the screen.
            self.last = inside(self.last, &screen.area);
        }
        self.scale = scale;
        let base = self.base(self.last, scale);
        self.stored.at = Some((base.x, base.y));
        Some(self.last)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    /// The user's screen: 168%, taskbar below.
    const LAPTOP: Screen = Screen {
        area: rect(0, 0, 2880, 1720),
        scale: 1.6875,
    };
    const LEFT: Screen = Screen {
        area: rect(-1920, -200, 1920, 1040),
        scale: 1.0,
    };

    fn window(shape: Shape) -> Window {
        Window::new(Stored {
            shape,
            ..Stored::default()
        })
    }

    #[test]
    fn only_an_automatic_mini_player_closes_by_itself() {
        assert_eq!(next(true, false, false), MiniAction::Open);
        assert_eq!(next(true, true, false), MiniAction::Keep);
        assert_eq!(next(false, true, true), MiniAction::Close);
        assert_eq!(next(false, true, false), MiniAction::Keep, "opened by hand");
        assert_eq!(next(false, false, false), MiniAction::Keep);
    }

    #[test]
    fn the_first_one_is_compact_at_the_lower_right() {
        let at = window(Shape::Compact).open(&[LAPTOP, LEFT], LAPTOP);
        assert_eq!((at.width, at.height), (878, 223));
        assert_eq!((at.right(), at.bottom()), (2880 - 27, 1720 - 27));
    }

    #[test]
    fn it_opens_where_it_was_left_on_any_screen() {
        for (screen, place) in [(LAPTOP, (300, 200)), (LEFT, (-1500, -100))] {
            let mut w = window(Shape::Compact);
            let first = w.open(&[LAPTOP, LEFT], LAPTOP);
            let size = w.stored.size(screen.scale);
            let moved = rect(place.0, place.1, size.0, size.1);
            assert_ne!(first, moved);
            assert_eq!(w.settle(moved, &screen), Some(moved));
            let raw = serde_json::to_string(&w.stored).unwrap();
            let mut again = Window::new(Stored::read(Some(raw)));
            assert_eq!(again.open(&[LAPTOP, LEFT], LAPTOP), moved);
        }
    }

    #[test]
    fn a_screen_that_is_gone_or_smaller_does_not_hide_it() {
        let mut w = window(Shape::Compact);
        w.stored.at = Some((-1500, 100));
        assert_eq!(
            w.open(&[LAPTOP], LAPTOP),
            window(Shape::Compact).open(&[LAPTOP], LAPTOP)
        );
        w.stored.at = Some((2800, 1700));
        let at = w.open(&[LAPTOP], LAPTOP);
        assert_eq!((at.right(), at.bottom()), (2880, 1720));
        w.stored.at = Some((i32::MAX, i32::MIN));
        let at = w.open(&[LAPTOP], LAPTOP);
        assert_eq!(
            LAPTOP.area.shared_area(&at),
            i64::from(at.width * at.height)
        );
    }

    #[test]
    fn a_panel_grows_where_there_is_room_and_leaves_no_trace() {
        for (y, above) in [(0, false), (400, false), (1700 - 223, true)] {
            let mut w = window(Shape::Compact);
            let start = rect(100, y, 878, 223);
            let mut now = start;
            for _ in 0..5 {
                assert_eq!(w.opens_above(now, &LAPTOP), above, "{y}");
                now = w.set_panel(true, now, &LAPTOP);
                assert_eq!(now.height, 776);
                assert_eq!(
                    if above { now.bottom() } else { now.y },
                    if above { start.bottom() } else { y }
                );
                assert!(now.y >= 0 && now.bottom() <= LAPTOP.area.bottom());
                assert_eq!(w.settle(now, &LAPTOP), None);
                now = w.set_panel(false, now, &LAPTOP);
                assert_eq!(now, start);
            }
        }
    }

    #[test]
    fn a_screen_too_low_for_the_panel_still_shows_all_of_it() {
        let low = Screen {
            area: rect(0, 0, 1000, 420),
            scale: 1.0,
        };
        let mut w = window(Shape::Compact);
        let start = rect(0, 150, 520, 132);
        let open = w.set_panel(true, start, &low);
        assert_eq!((open.y, open.height), (0, 420));
        assert_eq!(w.set_panel(false, open, &low), start);
    }

    #[test]
    fn moving_it_with_an_open_panel_moves_the_player() {
        let mut w = window(Shape::Compact);
        let open = w.set_panel(true, rect(100, 1400, 878, 223), &LAPTOP);
        let moved = Rect {
            x: 500,
            y: open.y - 200,
            ..open
        };
        w.settle(moved, &LAPTOP);
        let closed = w.set_panel(false, moved, &LAPTOP);
        assert_eq!(closed, rect(500, 1200, 878, 223));
        assert_eq!(w.stored.at, Some((500, 1200)));
    }

    #[test]
    fn a_player_dragged_below_the_screen_comes_back_when_the_panel_closes() {
        let mut w = window(Shape::Compact);
        let open = w.set_panel(true, rect(100, 1400, 878, 223), &LAPTOP);
        let low = Rect {
            y: 1700 - (open.height - 223),
            ..open
        };
        assert_eq!(w.settle(low, &LAPTOP), Some(low));
        let closed = w.set_panel(false, low, &LAPTOP);
        assert_eq!(closed, rect(100, 1720 - 223, 878, 223));
    }

    #[test]
    fn a_new_width_counts_at_once() {
        let start = rect(100, 100, 878, 223);
        let wide = Rect {
            width: 1200,
            ..start
        };
        for shape in [None, Some(Shape::Square)] {
            let mut w = window(Shape::Compact);
            w.settle(start, &LAPTOP);
            match shape {
                None => assert_eq!(w.set_panel(true, wide, &LAPTOP).width, 1200),
                Some(shape) => {
                    let square = w.set_shape(shape, wide, &LAPTOP);
                    let back = w.set_shape(Shape::Compact, square, &LAPTOP);
                    assert_eq!(back.width, 1200);
                }
            }
        }
    }

    #[test]
    fn a_window_that_grew_with_the_screen_scale_stays_on_the_screen() {
        let large = Screen {
            scale: 2.0,
            ..LAPTOP
        };
        let mut w = window(Shape::Compact);
        let at = w.open(&[LAPTOP], LAPTOP);
        let grown = Rect {
            width: 1040,
            height: 264,
            ..at
        };
        let now = w.settle(grown, &large).unwrap();
        assert_eq!((now.right(), now.bottom()), (2880, 1720));
        assert_eq!((now.width, now.height), (1040, 264));
    }

    #[test]
    fn another_text_size_changes_the_window_but_not_its_size_in_css_pixels() {
        let large = Screen {
            scale: 2.25,
            ..LAPTOP
        };
        for panel in [false, true] {
            let mut w = window(Shape::Compact);
            let mut now = w.open(&[LAPTOP], LAPTOP);
            now = w.set_panel(panel, now, &LAPTOP);
            now = w.settle(now, &large).unwrap();
            assert_eq!(now.width, 1170);
            assert_eq!(now.height, if panel { 1035 } else { 297 });
            assert!(now.right() <= 2880 && now.bottom() <= 1720);
            assert_eq!(w.settle(now, &large), None);
            assert_eq!(w.stored.compact, 520.0);
            now = w.set_panel(false, now, &large);
            assert_eq!((now.width, now.height), (1170, 297));
        }
    }

    #[test]
    fn the_nearest_corner_stays_when_the_shape_changes() {
        let (w, h) = (878, 223);
        for (right, below) in [(false, false), (true, false), (false, true), (true, true)] {
            let x = if right { 2880 - w - 20 } else { 20 };
            let y = if below { 1720 - h - 20 } else { 20 };
            let start = rect(x, y, w, h);
            let mut win = window(Shape::Compact);
            let square = win.set_shape(Shape::Square, start, &LAPTOP);
            assert_eq!((square.width, square.height), (574, 574));
            assert_eq!(
                if right { square.right() } else { square.x },
                if right { start.right() } else { x }
            );
            assert_eq!(
                if below { square.bottom() } else { square.y },
                if below { start.bottom() } else { y }
            );
            assert_eq!(win.set_shape(Shape::Compact, square, &LAPTOP), start);
        }
    }

    #[test]
    fn an_open_panel_only_changes_the_size_of_the_compact_shape() {
        let mut w = window(Shape::Compact);
        let start = rect(1900, 1400, 878, 223);
        let open = w.set_panel(true, start, &LAPTOP);
        let square = w.set_shape(Shape::Square, open, &LAPTOP);
        assert_eq!(square.height, 574);
        assert_eq!(square.bottom(), start.bottom());
        let back = w.set_shape(Shape::Compact, square, &LAPTOP);
        assert_eq!(back, open);
        assert_eq!(w.set_panel(false, back, &LAPTOP), start);
    }

    #[test]
    fn sizes_stay_in_range_and_square_stays_square() {
        let settle = |w: &mut Window, x, y, width, height| {
            w.settle(rect(x, y, width, height), &LAPTOP).unwrap()
        };
        let mut w = window(Shape::Compact);
        let now = settle(&mut w, 50, 50, 3000, 900);
        assert_eq!(now, rect(50, 50, 1283, 223), "dragged far to the right");
        let now = settle(&mut w, 933, -50, 400, 323);
        assert_eq!(now, rect(1333 - 709, 50, 709, 223), "from the upper left");

        let mut w = window(Shape::Square);
        let mut size = |width, height| {
            let now = settle(&mut w, 50, 50, width, height);
            (now.width, now.height)
        };
        assert_eq!(size(700, 574), (700, 700));
        assert_eq!(size(700, 600), (600, 600));
        assert_eq!(size(9000, 600), (1013, 1013));
        assert_eq!(size(100, 1013), (473, 473));
    }
    #[test]
    fn moving_to_a_screen_with_another_scale_keeps_the_size_in_css_pixels() {
        let mut w = window(Shape::Compact);
        let there = w.settle(rect(-1800, 0, 521, 133), &LEFT).unwrap();
        assert_eq!((there.width, there.height), (521, 132));
        assert_eq!(screen_of(&there, &[LAPTOP, LEFT]), Some(LEFT));
        assert_eq!(screen_of(&rect(9000, 0, 10, 10), &[LAPTOP, LEFT]), None);
    }

    #[test]
    fn a_damaged_setting_gives_the_defaults() {
        for raw in ["", "{", "[1]", r#"{"shape":"round"}"#, r#"{"at":"x"}"#] {
            assert_eq!(Stored::read(Some(raw.into())), Stored::default(), "{raw}");
        }
        assert_eq!(Stored::read(None), Stored::default());
        let wide = Stored::read(Some(
            r#"{"shape":"square","compact":9e9,"square":-4}"#.into(),
        ));
        assert_eq!(
            (wide.shape, wide.compact, wide.square),
            (Shape::Square, 760.0, 280.0)
        );
    }
}
