//! Text-mode style overlays drawn the way KEEN1.EXE draws them: 8x8 font glyphs
//! copied opaquely into 8-pixel columns, framed windows built from glyphs 1..8,
//! and 16x16 tiles or sprites placed by column and pixel row.
//!
//! Coordinates follow the original: x is a text column where column 4 is the
//! left edge of the screen (`screen_x = (col - 4) * 8`), y is a text row
//! (`row * 8`) or, for tiles and sprites, a pixel row. See
//! `docs/keen1-re-notes.md` ("Screen coordinates for text/bitmaps").

use crate::formats::{Graphics, Sprite};
use crate::{HEIGHT, WIDTH};

/// A framebuffer plus the graphics to draw overlays with. `shift` moves every
/// overlay left by that many pixels: in a level the original draws windows
/// relative to the tile-aligned buffer, so they move with the fine x scroll.
pub struct Canvas<'a> {
    pub fb: &'a mut [u8],
    pub g: &'a Graphics,
    pub shift: i32,
}

impl Canvas<'_> {
    /// Screen x of a text column.
    pub fn col_x(&self, col: i32) -> i32 {
        (col - 4) * 8 - self.shift
    }

    fn put(&mut self, x: i32, y: i32, c: u8) {
        if x >= 0 && y >= 0 && (x as usize) < WIDTH && (y as usize) < HEIGHT {
            self.fb[y as usize * WIDTH + x as usize] = c;
        }
    }

    /// Copy one 8x8 glyph opaquely at text cell (`col`, `row`).
    pub fn glyph(&mut self, col: i32, row: i32, ch: u8) {
        let x = self.col_x(col);
        self.glyph_px(x, row * 8, ch);
    }

    /// Copy one 8x8 glyph opaquely at a pixel position.
    pub fn glyph_px(&mut self, x: i32, y: i32, ch: u8) {
        let g = self.g;
        let Some(pixels) = g.fonts.get(ch as usize) else { return };
        for gy in 0..8i32 {
            for gx in 0..8i32 {
                self.put(x + gx, y + gy, pixels[(gy * 8 + gx) as usize]);
            }
        }
    }

    /// Print a string from text cell (`col`, `row`). `'\n'` starts the next row
    /// at `col`. With `red`, glyphs are offset by 0x80: the font's red-on-grey half.
    pub fn text(&mut self, col: i32, row: i32, s: &str, red: bool) {
        self.print(col, col, row, s.as_bytes(), red);
    }

    /// `FUN_637b`/`FUN_a360`: print bytes from cell (`col`, `row`) with left
    /// margin `margin`; returns the cursor after the last character.
    pub fn print(&mut self, margin: i32, col: i32, row: i32, s: &[u8], red: bool) -> (i32, i32) {
        let (mut c, mut r) = (col, row);
        for &b in s {
            match b {
                b'\n' => {
                    c = margin;
                    r += 1;
                }
                b'\r' => c = margin,
                _ => {
                    self.glyph(c, r, if red { b.wrapping_add(0x80) } else { b });
                    c += 1;
                }
            }
        }
        (c, r)
    }

    /// Print a number so that its last digit lands in column `end_col`.
    pub fn number_right(&mut self, end_col: i32, row: i32, n: i64) {
        let s = n.to_string();
        self.text(end_col + 1 - s.len() as i32, row, &s, false);
    }

    /// A framed window from (`x1`,`y1`) to (`x2`,`y2`) in text cells, borders
    /// included, with a white interior (the original's `FUN_5fb6`).
    pub fn frame(&mut self, x1: i32, y1: i32, x2: i32, y2: i32) {
        for row in y1..=y2 {
            for col in x1..=x2 {
                let ch = match (row == y1, row == y2, col == x1, col == x2) {
                    (true, _, true, _) => 1,
                    (true, _, _, true) => 3,
                    (true, _, _, _) => 2,
                    (_, true, true, _) => 6,
                    (_, true, _, true) => 8,
                    (_, true, _, _) => 7,
                    (_, _, true, _) => 4,
                    (_, _, _, true) => 5,
                    _ => b' ',
                };
                self.glyph(col, row, ch);
            }
        }
    }

    /// Draw a window centred on cell (23, 11) with a `w` x `h` interior;
    /// returns its rectangle.
    pub fn centred_frame(&mut self, w: i32, h: i32) -> (i32, i32, i32, i32) {
        let r = centred(w, h);
        self.frame(r.0, r.1, r.2, r.3);
        r
    }

    /// Draw step `step` of a centred window's zoom-open animation. Returns
    /// true once the window has reached its full size.
    pub fn zoom_frame(&mut self, w: i32, h: i32, step: usize) -> bool {
        let steps = zoom_steps(w, h);
        let (cw, ch) = steps[step.min(steps.len() - 1)];
        self.centred_frame(cw, ch);
        step + 1 >= steps.len()
    }

    /// Draw a 16x16 tile opaquely at text column `col`, pixel row `y`.
    pub fn tile(&mut self, col: i32, y: i32, index: usize) {
        let g = self.g;
        let Some(t) = g.tiles.get(index) else { return };
        let x = self.col_x(col);
        for ty in 0..16i32 {
            for tx in 0..16i32 {
                self.put(x + tx, y + ty, t[(ty * 16 + tx) as usize]);
            }
        }
    }

    /// Draw bitmap `n` (EGAHEAD's table, opaque) at text column `col`, pixel row `y`.
    pub fn bitmap(&mut self, col: i32, y: i32, n: usize) {
        let g = self.g;
        let Some(b) = g.bitmaps.get(n) else { return };
        let x = self.col_x(col);
        for by in 0..b.height as i32 {
            for bx in 0..b.width as i32 {
                self.put(x + bx, y + by, b.pixels[(by * b.width as i32 + bx) as usize]);
            }
        }
    }

    /// Draw a sprite (masked) at text column `col`, pixel row `y`.
    pub fn sprite(&mut self, s: &Sprite, col: i32, y: i32) {
        let x = self.col_x(col);
        crate::blit_sprite(self.fb, s, x, y);
    }
}

/// The text-cell rectangle of a window centred on cell (23, 11) with an
/// interior of `w` x `h` cells (the original's `FUN_60e6`).
pub fn centred(w: i32, h: i32) -> (i32, i32, i32, i32) {
    let x1 = 23 - w / 2;
    let y1 = 11 - h / 2;
    (x1, y1, x1 + w + 1, y1 + h + 1)
}

/// The sizes of the "zoom-open" animation (`FUN_6165`): boxes grow by 2 in
/// both dimensions per step (only the other one once a dimension is <= 2)
/// until they reach `w` x `h`. The original draws one per vertical retrace.
pub fn zoom_steps(w: i32, h: i32) -> Vec<(i32, i32)> {
    let mut steps = vec![(w, h)];
    let (mut cw, mut ch) = (w, h);
    while cw > 2 || ch > 2 {
        if cw > 2 {
            cw -= 2;
        }
        if ch > 2 {
            ch -= 2;
        }
        steps.push((cw, ch));
    }
    steps.reverse();
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centred_window_matches_the_status_screen() {
        // FUN_6165(28, 13) is the status window: cols 9..38, rows 5..19.
        assert_eq!(centred(28, 13), (9, 5, 38, 19));
        // The Keens Left window (16, 4): cols 15..32, rows 9..14.
        assert_eq!(centred(16, 4), (15, 9, 32, 14));
    }

    #[test]
    fn zoom_grows_to_full_size() {
        let steps = zoom_steps(28, 13);
        assert_eq!(*steps.last().unwrap(), (28, 13));
        let (w0, h0) = steps[0];
        assert!(w0 <= 2 && h0 <= 2, "starts from a tiny box, got {w0}x{h0}");
    }
}
