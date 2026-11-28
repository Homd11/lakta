//! Splitting tall or oversized images into screen-shaped tiles for OCR.
//!
//! Windows OCR loses text unpredictably on tall images (a probe found 1 of 3
//! lines on a 1080x3500 image) and rejects images over its maximum size.
//! Screen-shaped tiles are where it's reliable.

/// A rectangle of the image, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Minimum overlap between neighbouring tiles, so no text line is cut.
pub const MIN_OVERLAP: u32 = 200;

/// Tall images shorter than this are read whole (small snips are fine).
const TALL_MIN_HEIGHT: u32 = 2000;

/// Tiles of a tall image are at least this high.
const MIN_TALL_TILE: u32 = 1600;

/// The tiles to OCR for an image of `width` x `height`.
///
/// Only tall images (over 2:1 and over 2000 px) are cut into screen-shaped
/// tiles: the probe found OCR losing lines only on those. Tiles span the
/// full width, so words are never cut. Wide images are cut only when they
/// exceed the engine's maximum, in the widest tiles allowed, because
/// vertical cuts slice words in half. A normal screenshot is one tile.
pub fn tile_plan(width: u32, height: u32, max_dimension: u32) -> Vec<Tile> {
    let tall = height > width.saturating_mul(2) && height > TALL_MIN_HEIGHT;
    let tile_height = if tall {
        (width.saturating_mul(3) / 2).max(MIN_TALL_TILE)
    } else {
        height
    }
    .min(max_dimension)
    .min(height)
    .max(1);
    let tile_width = width.min(max_dimension).max(1);

    let mut tiles = Vec::new();
    for y in starts(height, tile_height) {
        for x in starts(width, tile_width) {
            tiles.push(Tile {
                x,
                y,
                width: tile_width,
                height: tile_height,
            });
        }
    }
    tiles
}

/// Start offsets of tiles of length `tile` covering `0..total`, with
/// neighbours overlapping by at least MIN_OVERLAP (or 15%).
fn starts(total: u32, tile: u32) -> Vec<u32> {
    if total <= tile {
        return vec![0];
    }
    let overlap = (tile * 15 / 100).max(MIN_OVERLAP).min(tile / 2);
    let step = tile - overlap;
    let mut starts = Vec::new();
    let mut start = 0;
    while start + tile < total {
        starts.push(start);
        start += step;
    }
    starts.push(total - tile);
    starts
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: u32 = 10_000;

    fn whole(width: u32, height: u32) -> Vec<Tile> {
        vec![Tile {
            x: 0,
            y: 0,
            width,
            height,
        }]
    }

    /// Checks every tile is in bounds and under the maximum, every pixel is
    /// covered, and neighbours overlap by at least MIN_OVERLAP.
    fn assert_valid_plan(width: u32, height: u32, tiles: &[Tile]) {
        assert!(!tiles.is_empty());
        for tile in tiles {
            assert!(
                tile.x + tile.width <= width && tile.y + tile.height <= height,
                "{tile:?} out of bounds"
            );
            assert!(tile.width <= MAX && tile.height <= MAX, "{tile:?} over max");
        }
        for (axis_len, starts_and_sizes) in [
            (
                width,
                tiles.iter().map(|t| (t.x, t.width)).collect::<Vec<_>>(),
            ),
            (
                height,
                tiles.iter().map(|t| (t.y, t.height)).collect::<Vec<_>>(),
            ),
        ] {
            let mut spans = starts_and_sizes;
            spans.sort_unstable();
            spans.dedup();
            assert_eq!(spans[0].0, 0, "first tile must start at 0");
            for pair in spans.windows(2) {
                let (end_of_first, start_of_next) = (pair[0].0 + pair[0].1, pair[1].0);
                assert!(
                    end_of_first >= start_of_next + MIN_OVERLAP,
                    "gap or small overlap between {:?} and {:?}",
                    pair[0],
                    pair[1]
                );
            }
            let last = spans[spans.len() - 1];
            assert_eq!(last.0 + last.1, axis_len, "last tile must reach the edge");
        }
    }

    #[test]
    fn normal_screenshots_are_one_tile() {
        assert_eq!(tile_plan(1920, 1080, MAX), whole(1920, 1080));
        assert_eq!(tile_plan(5120, 1440, MAX), whole(5120, 1440));
        assert_eq!(tile_plan(1080, 2160, MAX), whole(1080, 2160));
    }

    #[test]
    fn a_snip_of_one_wide_line_is_one_tile() {
        // Cutting it would slice words in half.
        assert_eq!(tile_plan(1400, 200, MAX), whole(1400, 200));
    }

    #[test]
    fn a_short_narrow_snip_is_one_tile() {
        assert_eq!(tile_plan(300, 1200, MAX), whole(300, 1200));
    }

    #[test]
    fn wide_images_over_the_maximum_use_the_widest_tiles_allowed() {
        let tiles = tile_plan(12_000, 2000, MAX);

        assert!(tiles.iter().all(|t| t.width == MAX), "{tiles:?}");
    }

    #[test]
    fn tall_tiles_are_at_least_1600_px_high() {
        let tiles = tile_plan(400, 2500, MAX);

        assert!(tiles.iter().all(|t| t.height == 1600), "{tiles:?}");
        assert_valid_plan(400, 2500, &tiles);
    }

    #[test]
    fn tall_images_become_overlapping_screen_shaped_tiles() {
        let tiles = tile_plan(1080, 3500, MAX);

        assert!(tiles.len() >= 2);
        assert!(
            tiles
                .iter()
                .all(|t| t.width == 1080 && t.height <= 1080 * 3 / 2)
        );
        assert_valid_plan(1080, 3500, &tiles);
    }

    #[test]
    fn wide_images_tile_along_their_width() {
        let tiles = tile_plan(12_000, 2000, MAX);

        assert!(tiles.iter().all(|t| t.height == 2000 && t.y == 0));
        assert_valid_plan(12_000, 2000, &tiles);
    }

    #[test]
    fn images_over_the_maximum_on_both_sides_become_a_grid() {
        let tiles = tile_plan(15_000, 12_000, MAX);

        assert!(tiles.len() >= 4);
        assert_valid_plan(15_000, 12_000, &tiles);
    }

    #[test]
    fn plans_are_valid_for_many_shapes() {
        for (w, h) in [
            (1080, 2400),
            (1080, 9000),
            (1920, 6000),
            (800, 30_000),
            (11_000, 900),
        ] {
            assert_valid_plan(w, h, &tile_plan(w, h, MAX));
        }
    }
}
