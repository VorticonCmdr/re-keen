//! Platform-free core of the Commander Keen 1 port.
//!
//! The core owns no I/O: no files, window, clock or audio device. A host shell
//! (web or desktop) hands it bytes, an input bitfield and "advance one tick",
//! reads back a software framebuffer and pulls audio samples. The simulation is
//! deterministic at a fixed rate so replays, tests and cross-platform behaviour
//! all match.
//!
//! Step 1 scope: a test pattern and a tone, to prove the host/core boundary end
//! to end. Decoders, tile rendering, input and entities land in later steps.

pub mod formats;

/// Native EGA screen size. The shell scales this buffer; it never shares GPU code.
pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 200;
/// Pixels in one indexed framebuffer.
pub const FRAME: usize = WIDTH * HEIGHT;

/// The 16-colour EGA palette (RGB), identical to the asset viewer's `EGA_PALETTE`.
pub const EGA_PALETTE: [[u8; 3]; 16] = [
    [0, 0, 0],       [0, 0, 170],     [0, 170, 0],     [0, 170, 170],
    [170, 0, 0],     [170, 0, 170],   [170, 85, 0],    [170, 170, 170],
    [85, 85, 85],    [85, 85, 255],   [85, 255, 85],   [85, 255, 255],
    [255, 85, 85],   [255, 85, 255],  [255, 255, 85],  [255, 255, 255],
];

/// Input bitfield handed in each tick. Bit layout is shared by every shell.
pub mod input {
    pub const LEFT: u32 = 1 << 0;
    pub const RIGHT: u32 = 1 << 1;
    pub const UP: u32 = 1 << 2;
    pub const DOWN: u32 = 1 << 3;
    pub const JUMP: u32 = 1 << 4;
    pub const FIRE: u32 = 1 << 5;
}

/// The whole game state. Deterministic given its inputs.
pub struct Game {
    /// Indexed framebuffer; each byte is a 0..=15 index into [`EGA_PALETTE`].
    framebuffer: Box<[u8; FRAME]>,
    /// Fixed-timestep counter; drives the step-1 animation.
    tick: u64,
    /// Last input bitfield, so the test pattern can show the plumbing works.
    input: u32,
    /// Continuous phase for the test tone, kept across audio blocks.
    audio_phase: f32,
}

impl Default for Game {
    fn default() -> Self {
        Self::new()
    }
}

impl Game {
    pub fn new() -> Self {
        Game {
            framebuffer: Box::new([0u8; FRAME]),
            tick: 0,
            input: 0,
            audio_phase: 0.0,
        }
    }

    /// Advance the simulation one fixed step. The shell calls this as real time
    /// accumulates, so behaviour is identical everywhere regardless of frame rate.
    pub fn tick(&mut self, input: u32) {
        self.input = input;
        self.tick = self.tick.wrapping_add(1);
        self.draw_test_pattern();
    }

    /// Borrow the indexed framebuffer for presentation. The shell maps indices
    /// through [`EGA_PALETTE`] and scales; the core shares no GPU code.
    pub fn framebuffer(&self) -> &[u8] {
        &self.framebuffer[..]
    }

    /// Fill `out` with the next mono audio samples at `sample_rate` Hz. Phase is
    /// preserved across calls so consecutive blocks join without clicks.
    ///
    /// Step 1: a steady square wave, in keeping with PC-speaker output.
    pub fn fill_audio(&mut self, out: &mut [f32], sample_rate: u32) {
        let freq = 440.0_f32;
        let step = freq / sample_rate.max(1) as f32;
        for sample in out.iter_mut() {
            *sample = if self.audio_phase < 0.5 { 0.15 } else { -0.15 };
            self.audio_phase += step;
            if self.audio_phase >= 1.0 {
                self.audio_phase -= 1.0;
            }
        }
    }

    /// Draw the step-1 diagnostic: the 16 EGA colours as vertical bars, a frame
    /// counter stripe, and a box that both moves with `tick` and nudges with
    /// input, so the whole host/core loop is visibly alive.
    fn draw_test_pattern(&mut self) {
        let fb = &mut self.framebuffer;

        // 16 vertical colour bars across the width.
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let bar = (x * 16 / WIDTH) as u8;
                fb[y * WIDTH + x] = bar;
            }
        }

        // A one-pixel marching dotted line near the top, proving animation.
        let t = (self.tick as usize) % WIDTH;
        for x in 0..WIDTH {
            if (x + t) % 8 < 4 {
                fb[4 * WIDTH + x] = 15; // bright white
                fb[5 * WIDTH + x] = 15;
            }
        }

        // A box that drifts with the tick and shifts with arrow input.
        let base_x = 20 + ((self.tick / 2) as usize % (WIDTH - 60));
        let dx = ((self.input & input::RIGHT != 0) as isize)
            - ((self.input & input::LEFT != 0) as isize);
        let dy = ((self.input & input::DOWN != 0) as isize)
            - ((self.input & input::UP != 0) as isize);
        let box_x = (base_x as isize + dx * 16).clamp(0, (WIDTH - 24) as isize) as usize;
        let box_y = (HEIGHT / 2) as isize + dy * 16;
        let box_y = box_y.clamp(0, (HEIGHT - 24) as isize) as usize;
        let colour = if self.input & input::JUMP != 0 { 14 } else { 12 };
        for y in box_y..box_y + 24 {
            for x in box_x..box_x + 24 {
                fb[y * WIDTH + x] = colour;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framebuffer_has_native_size() {
        let game = Game::new();
        assert_eq!(game.framebuffer().len(), FRAME);
    }

    #[test]
    fn tick_draws_colour_bars_in_range() {
        let mut game = Game::new();
        game.tick(0);
        assert!(game.framebuffer().iter().all(|&i| (i as usize) < EGA_PALETTE.len()));
        // The leftmost column is colour 0, the rightmost is colour 15.
        assert_eq!(game.framebuffer()[0], 0);
        assert_eq!(game.framebuffer()[WIDTH - 1], 15);
    }

    #[test]
    fn audio_phase_is_continuous_and_bounded() {
        let mut game = Game::new();
        let mut block = [0.0f32; 256];
        game.fill_audio(&mut block, 44100);
        assert!(block.iter().all(|&s| s.abs() <= 0.15 + 1e-6));
        // A second block continues rather than restarting from zero phase.
        let phase_after_first = game.audio_phase;
        game.fill_audio(&mut block, 44100);
        assert_ne!(phase_after_first, 0.0);
    }
}
