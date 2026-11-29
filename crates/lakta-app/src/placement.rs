//! Where the search window goes: on the monitor with the mouse cursor,
//! centred, with its top edge at a fifth of the work area's height.

/// A rectangle in physical (screen) pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }

    /// Squared distance from the point to the nearest point of the rectangle.
    fn distance_squared(&self, (x, y): (i32, i32)) -> i64 {
        let dx = (self.x - x).max(0).max(x - (self.x + self.width - 1));
        let dy = (self.y - y).max(0).max(y - (self.y + self.height - 1));
        i64::from(dx) * i64::from(dx) + i64::from(dy) * i64::from(dy)
    }
}

/// The index of the monitor under `cursor`, or the nearest one when the
/// cursor is between monitors. `None` when there are no monitors.
pub fn monitor_under(cursor: (i32, i32), monitors: &[Rect]) -> Option<usize> {
    monitors
        .iter()
        .enumerate()
        .min_by_key(|(_, monitor)| {
            if monitor.contains(cursor) {
                0
            } else {
                monitor.distance_squared(cursor)
            }
        })
        .map(|(index, _)| index)
}

/// The window's top-left corner inside `work`, for a window of
/// `width` x `height`: centred, top edge a fifth of the way down, and always
/// kept fully on the work area when it fits.
pub fn window_position(work: Rect, width: i32, height: i32) -> (i32, i32) {
    let x = work.x + (work.width - width) / 2;
    let y = work.y + work.height / 5;
    let lowest = work.y + work.height - height;
    (x.max(work.x), y.min(lowest).max(work.y))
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

    #[test]
    fn the_window_is_centred_with_its_top_at_a_fifth() {
        let work = rect(0, 0, 1920, 1040);

        assert_eq!(window_position(work, 880, 560), (520, 208));
    }

    #[test]
    fn a_work_area_with_an_offset_moves_the_window_with_it() {
        // A second monitor to the left, and a taskbar along the top.
        let work = rect(-1920, 40, 1920, 1000);

        assert_eq!(window_position(work, 880, 560), (-1400, 240));
    }

    #[test]
    fn a_short_work_area_keeps_the_window_on_screen() {
        let work = rect(0, 0, 1280, 600);

        assert_eq!(window_position(work, 880, 560), (200, 40));
    }

    #[test]
    fn a_window_bigger_than_the_work_area_sits_at_its_corner() {
        let work = rect(100, 50, 500, 300);

        assert_eq!(window_position(work, 880, 560), (100, 50));
    }

    #[test]
    fn the_monitor_with_the_cursor_wins() {
        let monitors = [rect(0, 0, 1920, 1080), rect(1920, 0, 1280, 1024)];

        assert_eq!(monitor_under((100, 100), &monitors), Some(0));
        assert_eq!(monitor_under((2000, 500), &monitors), Some(1));
        assert_eq!(monitor_under((1919, 0), &monitors), Some(0));
        assert_eq!(monitor_under((1920, 0), &monitors), Some(1));
    }

    #[test]
    fn a_cursor_between_monitors_picks_the_nearest() {
        let monitors = [rect(0, 0, 1000, 1000), rect(1100, 0, 1000, 1000)];

        assert_eq!(monitor_under((1030, 500), &monitors), Some(0));
        assert_eq!(monitor_under((1080, 500), &monitors), Some(1));
    }

    #[test]
    fn no_monitors_means_no_answer() {
        assert_eq!(monitor_under((0, 0), &[]), None);
    }
}
