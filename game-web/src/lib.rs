//! wasm-bindgen wrapper: the thin web shell boundary around `game-core`.
//!
//! The browser (`src/game.js`) drives the loop with `requestAnimationFrame`,
//! blits the framebuffer with `putImageData`, and pulls audio for an
//! `AudioWorklet`. `present` composes the picture (widescreen, smooth motion)
//! and converts it to RGBA in a buffer that lives in wasm linear memory, so JS
//! can view it zero-copy via `frame_ptr`/`frame_len`.

use game_core::{Game, Key, EGA_PALETTE, HEIGHT, MAX_EXTRA, WIDTH};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct WebGame {
    game: Game,
    /// RGBA output, refreshed by `present`. Sized for the widest picture up
    /// front, so its address never changes.
    rgba: Vec<u8>,
    /// Files the game wrote, waiting for the page to store them.
    writes: Vec<(String, Vec<u8>)>,
}

#[wasm_bindgen]
impl WebGame {
    #[wasm_bindgen(constructor)]
    pub fn new() -> WebGame {
        WebGame {
            game: Game::new(),
            rgba: vec![0u8; (WIDTH + 2 * MAX_EXTRA) * HEIGHT * 4],
            writes: Vec::new(),
        }
    }

    pub fn width(&self) -> usize {
        WIDTH
    }

    pub fn height(&self) -> usize {
        HEIGHT
    }

    /// Hand the core a game file's bytes (the host does the file I/O).
    pub fn load_file(&mut self, name: &str, bytes: &[u8]) {
        self.game.load_file(name, bytes);
    }

    /// Decode the loaded graphics and first level and start playing. Throws
    /// (rejects) with a message if a required file is missing or fails to decode.
    pub fn begin(&mut self) -> Result<(), String> {
        self.game.begin()
    }

    /// The running score.
    pub fn score(&self) -> u32 {
        self.game.score()
    }

    /// Whether the player has reached the level exit.
    pub fn exit_reached(&self) -> bool {
        self.game.exit_reached()
    }

    /// Remaining raygun ammo.
    pub fn ammo(&self) -> u32 {
        self.game.ammo()
    }

    /// Decode assets and show the title screen.
    pub fn title(&mut self) -> Result<(), String> {
        self.game.title()
    }

    /// Whether the title screen is showing.
    pub fn on_title(&self) -> bool {
        self.game.on_title()
    }

    /// Whether the main menu (New Game / Story / Help) is showing.
    pub fn on_menu(&self) -> bool {
        self.game.on_menu()
    }

    /// The EGA border colour as CSS `#rrggbb` (it flashes after a Vorticon dies).
    pub fn border_css(&self) -> String {
        let [r, g, b] = game_core::EGA_PALETTE[self.game.border() as usize & 15];
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    /// Whether the status screen is showing.
    pub fn on_status(&self) -> bool {
        self.game.on_status()
    }

    /// Whether the "Keens Left" window is showing.
    pub fn on_keens_left(&self) -> bool {
        self.game.on_keens_left()
    }

    /// Whether a text viewer (story, help, previews, ending) is showing.
    pub fn on_viewer(&self) -> bool {
        self.game.on_viewer()
    }

    /// A key went down or up; `name` is `KeyboardEvent.key`. Returns whether
    /// the core uses the key (the page then suppresses the browser default).
    pub fn key_event(&mut self, name: &str, down: bool) -> bool {
        let Some(key) = Key::from_name(name) else { return false };
        if down {
            self.game.key_down(key);
        } else {
            self.game.key_up(key);
        }
        true
    }

    /// Collect the files written since the last call; returns how many.
    /// Read them with `write_name`/`write_bytes`.
    pub fn take_writes(&mut self) -> usize {
        self.writes = self.game.take_writes();
        self.writes.len()
    }

    pub fn write_name(&self, i: usize) -> String {
        self.writes.get(i).map(|w| w.0.clone()).unwrap_or_default()
    }

    pub fn write_bytes(&self, i: usize) -> Vec<u8> {
        self.writes.get(i).map(|w| w.1.clone()).unwrap_or_default()
    }

    /// The player chose "Quit to DOS".
    pub fn quit_requested(&self) -> bool {
        self.game.quit_requested()
    }

    /// Whether the help screen is showing.
    pub fn on_help(&self) -> bool {
        self.game.on_help()
    }

    /// Whether the player is on the overworld map.
    pub fn on_map(&self) -> bool {
        self.game.on_map()
    }

    /// The level currently being played (1..=16), or 0 on the map.
    pub fn current_level(&self) -> u32 {
        self.game.current_level()
    }

    /// How many of the 16 levels are finished.
    pub fn levels_done(&self) -> u32 {
        self.game.levels_done()
    }

    /// How many of the four ship parts have been collected.
    pub fn parts(&self) -> u32 {
        self.game.parts()
    }

    /// Whether the player owns the pogo stick.
    pub fn has_pogo(&self) -> bool {
        self.game.has_pogo()
    }

    /// Whether the pogo is currently bouncing.
    pub fn pogo_active(&self) -> bool {
        self.game.pogo_active()
    }

    /// Whether all four ship parts have been collected (the game is won).
    pub fn won(&self) -> bool {
        self.game.won()
    }

    /// Remaining lives.
    pub fn lives(&self) -> i32 {
        self.game.lives()
    }

    /// Whether the game is over (out of lives).
    pub fn game_over(&self) -> bool {
        self.game.game_over()
    }

    /// Restart the game from the map with everything reset.
    pub fn restart(&mut self) -> Result<(), String> {
        self.game.restart()
    }

    /// Serialize to the 92-byte Keen saved-game format.
    pub fn save(&self) -> Vec<u8> {
        self.game.save()
    }

    /// Restore from a 92-byte saved game.
    pub fn load_save(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.game.load_save(bytes)
    }

    /// Debug: player world x/y and camera x/y, as [px, py, camx, camy].
    pub fn debug_state(&self) -> Vec<f32> {
        self.game.debug_state()
    }

    /// Advance one fixed step with the host's input bitfield.
    pub fn tick(&mut self, input: u32) {
        self.game.tick(input);
    }

    /// Compose the picture to show and expand it to RGBA at `frame_ptr`.
    /// `extra` columns per side widen the view (capped at `max_extra`),
    /// `smooth` blends motion between game frames, and `sub_tick` (0..1) is
    /// how far the page is into the next tick. Returns the picture's width;
    /// it is always `height` rows tall.
    pub fn present(&mut self, extra: usize, smooth: bool, sub_tick: f32) -> usize {
        let width = self.game.render_view(extra, smooth, sub_tick);
        for (pixel, &index) in self.game.view().iter().enumerate() {
            let [r, g, b] = EGA_PALETTE[(index & 0x0f) as usize];
            let o = pixel * 4;
            self.rgba[o] = r;
            self.rgba[o + 1] = g;
            self.rgba[o + 2] = b;
            self.rgba[o + 3] = 255;
        }
        width
    }

    /// The most extra columns `present` adds on each side.
    pub fn max_extra(&self) -> usize {
        MAX_EXTRA
    }

    /// Wake creatures in the widescreen sides too: `extra` is the number of
    /// columns `present` adds per side (0 restores the original behaviour).
    pub fn set_wake_extra(&mut self, extra: usize) {
        self.game.set_view_margin(Game::margin_for(extra));
    }

    /// Start level `n` (1..=16) straight away, from the map (play-testing).
    pub fn warp(&mut self, n: u8) -> Result<(), String> {
        self.game.warp(n)
    }

    /// Pointer to the RGBA buffer inside wasm memory. JS wraps it in a
    /// `Uint8ClampedArray` over `memory.buffer` for `putImageData`.
    pub fn frame_ptr(&self) -> *const u8 {
        self.rgba.as_ptr()
    }

    pub fn frame_len(&self) -> usize {
        self.rgba.len()
    }

    /// Generate the next `frames` mono audio samples at `sample_rate` Hz.
    /// Returned as a `Float32Array` the shell hands to its `AudioWorklet`.
    pub fn fill_audio(&mut self, frames: usize, sample_rate: u32) -> Vec<f32> {
        let mut out = vec![0.0f32; frames];
        self.game.fill_audio(&mut out, sample_rate);
        out
    }
}

impl Default for WebGame {
    fn default() -> Self {
        Self::new()
    }
}
