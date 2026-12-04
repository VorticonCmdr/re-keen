//! Platform-free core of the Commander Keen 1 port.
//!
//! The core owns no I/O: no files, window, clock or audio device. A host shell
//! (web or desktop) hands it bytes, an input bitfield and "advance one tick",
//! reads back a software framebuffer and pulls audio samples. The simulation is
//! deterministic at a fixed rate so replays, tests and cross-platform behaviour
//! all match.
//!
//! Steps so far: a test pattern and tone prove the boundary (step 1); the
//! decoders live in [`formats`] (step 2); the tiles, sprites and tile-info load
//! and a playable Keen walks, jumps, collides and collects items in a scrolling
//! level ([`world`]).

mod finale;
pub mod formats;
mod front;
pub mod screens;
pub mod ui;
pub mod world;

use formats::{
    find_tile_info, read_graphics, read_level, read_sounds, unpack_pklite, Graphics, Level, Sound,
    TileInfo,
};
use std::collections::HashMap;
use screens::{ds, HighScores, Strings, TextDoc};
use world::{Inventory, LevelResult, Rng, World};

/// One EGA tile is 16x16 pixels.
pub const TILE: usize = 16;

/// Native EGA screen size. The shell scales this buffer; it never shares GPU code.
pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 200;
/// Pixels in one indexed framebuffer.
pub const FRAME: usize = WIDTH * HEIGHT;
/// The most extra columns [`Game::render_view`] draws on each side of the
/// original 320-pixel picture (widescreen).
pub const MAX_EXTRA: usize = 160;

/// Lives Keen starts with. The game goes on while lives >= 0, so this is the
/// number of extra tries (KEEN1.EXE new-game setup).
const START_LIVES: i32 = 4;
/// Raygun charges at the start of a game.
const START_AMMO: u32 = 0;
/// PIT input clock (Hz) and the divisor KEEN1.EXE programs: one game tic is
/// 8192 clock periods, 145.65 Hz. The host ticks at 60 Hz.
const PIT_HZ: u32 = 1_193_182;
const TIC_PERIOD_AT_60HZ: u32 = 8192 * 60;
/// An extra life every this many points.
const EXTRA_LIFE_EVERY: u32 = 20000;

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
    /// Open the status screen (Space in the original layout).
    pub const STATUS: u32 = 1 << 6;
    /// The pogo stick (Alt in the original layout); FIRE presses jump and pogo.
    pub const POGO: u32 = 1 << 7;
}

/// A typed key, for menus, prompts, name entry, hotkeys and cheats. The
/// shells send these besides the input bitfield.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A printable character (Space is `b' '`).
    Char(u8),
    Enter,
    Escape,
    Backspace,
    PageUp,
    PageDown,
    F1,
    F2,
    F5,
}

impl Key {
    /// Map a key name as browsers give it in `KeyboardEvent.key` ("a", " ",
    /// "Enter", "Escape", "F1", ...). Letters are lower-cased.
    pub fn from_name(name: &str) -> Option<Key> {
        Some(match name {
            "Enter" => Key::Enter,
            "Escape" | "Esc" => Key::Escape,
            "Backspace" => Key::Backspace,
            "PageUp" => Key::PageUp,
            "PageDown" => Key::PageDown,
            "F1" => Key::F1,
            "F2" => Key::F2,
            "F5" => Key::F5,
            _ => {
                let mut chars = name.chars();
                let c = chars.next()?;
                if chars.next().is_some() || !c.is_ascii() || (c as u8) < 0x20 {
                    return None;
                }
                Key::Char(c as u8)
            }
        })
    }
}

/// A palette fade between two screens (`FUN_6d44` out, `FUN_6d00` in).
enum Fade {
    Out { frozen: Vec<u8>, vbls: u32, next: Box<Mode> },
    In { vbls: u32 },
}

/// What the core is currently doing.
enum Mode {
    /// No level loaded yet; draws the diagnostic test pattern.
    Boot,
    /// The intro, attract loop, menu, text viewer, high scores and game over.
    Front(front::Screen),
    /// A prompt window over the screen it came from.
    Popup(Box<front::Popup>),
    /// The ending.
    Finale(Box<finale::Finale>),
    /// A level is loaded; renders the scrolling tile map.
    Playing,
    /// The status screen over the paused game; any key closes it.
    Status,
    /// The "Keens Left" window over the map (at game start and after each
    /// death): closes after a moment or on a key, then waits for release.
    KeensLeft { timer: u32, released: bool },
    /// A Yorp statue's message (`FUN_255a`); only Enter closes it.
    Statue,
    /// The ship's "missing parts" window (`FUN_abc2`, code 0x14).
    Ship { pressed: bool },
    /// A map teleporter (`FUN_abc2`, codes with bit 0x20) or the arrival
    /// after level 13's teleporter: 16 animation frames on the source cell,
    /// Keen moves, 16 frames on the destination, then wait for release.
    Teleport { stage: u8, frame: u32, src: Option<usize>, dst: usize },
}

/// The map teleporters (`DS:2896`): cell and whether it stands on ice.
const TELEPORTERS: [(i32, i32, bool); 3] = [(28, 6, true), (36, 5, true), (62, 37, false)];

/// The whole game state. Deterministic given its inputs.
pub struct Game {
    /// Host-provided file bytes, keyed by upper-case name (the core does no I/O).
    files: HashMap<String, Vec<u8>>,
    /// Decoded tile set and sprites, once [`Game::begin`] succeeds.
    graphics: Option<Graphics>,
    /// The current level's planes (mutable: collected items are cleared).
    level: Option<Level>,
    /// Per-tile collision/behaviour from the executable.
    tileinfo: Vec<TileInfo>,
    /// Gameplay state (player, physics).
    world: Option<World>,
    /// Running score and whether the whole game has been completed.
    score: u32,
    exit_reached: bool,
    /// Overworld progress: whether we are on the map, which level is open
    /// (0 = none/map) and which of levels 1..=16 are finished.
    on_map: bool,
    current_level: u8,
    levels_done: [bool; 17],
    /// Ship parts, pogo, keycards and raygun charges.
    inv: Inventory,
    won: bool,
    /// The original's random generators (table read from KEEN1.EXE).
    rng: Rng,
    /// PIT tics (145.65 Hz) elapsed: the global animation clock.
    tics: u32,
    /// Sub-tic remainder of the 60 Hz host clock, in PIT periods * 60.
    pit_acc: u32,
    /// Tics accumulated toward the next 6-tic game frame.
    frame_acc: u32,
    /// Inputs pressed since the last game frame, so short taps are not lost.
    latch: u32,
    /// Keen fell out of the level: the world waits for the sound to end.
    hold_for_sound: bool,
    /// Tile animation: the first tile of each tile's animation group.
    anim_start: Vec<u16>,
    /// Strings from the executable's data segment.
    strings: Strings,
    /// Text files, reflowed when first shown.
    docs: Vec<(front::Doc, TextDoc)>,
    /// The high-score table (SCORES.CK1).
    scores: HighScores,
    /// LEVEL90, the backdrop of the title screens.
    level90: Option<Level>,
    /// A palette fade in progress.
    fade: Option<Fade>,
    /// Keys typed since the last tick, and the characters held (for cheats).
    key_queue: Vec<Key>,
    held: [bool; 128],
    /// Files the game wrote (SCORES.CK1, SAVEDn.CK1) for the shell to keep.
    writes: Vec<(String, Vec<u8>)>,
    /// The player chose to quit to DOS.
    quit: bool,
    /// F2: PC-speaker sound on or off.
    sound_on: bool,
    /// G+O+D: no deaths, and no collision on the map.
    god: bool,
    /// The intro runs once per start.
    intro_done: bool,
    /// The current screen is running under a fade-in.
    fading_in: bool,
    /// Keen's jump/pogo base sprite, kept across levels (see `World::keen_base`).
    keen_base: i32,
    /// LEVEL80/LEVEL81 and FINALE.CK1 for the ending, decoded once.
    finale_levels: Vec<(String, Level)>,
    finale_picture: Option<Vec<u8>>,
    /// Vertical retraces (70 Hz) elapsed, for UI timing, in host ticks * 70.
    vbl_acc: u32,
    /// Tics spent in the current modal window.
    modal_tics: u32,
    /// Remaining lives, and whether the game is over (0 lives).
    lives: i32,
    game_over: bool,
    /// PC-speaker effects and the one currently playing.
    sounds: Vec<Sound>,
    active_sound: Option<usize>,
    active_priority: u8,
    snd_samples: u64,
    snd_phase: f32,
    /// Camera position in pixels (top-left of the viewport within the map).
    camera_x: i32,
    camera_y: i32,
    mode: Mode,
    /// Score at which the next extra life is awarded.
    next_extra: u32,
    /// Keen's map position and the map camera (units), kept while he is in a level.
    map_return: Option<(i32, i32, i32, i32)>,
    /// Ticks the status screen has been open (its opening animation).
    status_ticks: u32,
    /// Indexed framebuffer; each byte is a 0..=15 index into [`EGA_PALETTE`].
    framebuffer: Box<[u8; FRAME]>,
    /// The presented picture from [`Game::render_view`], possibly wider.
    view: Vec<u8>,
    /// The camera and sprites before the last game frame, for smooth motion,
    /// and whether they belong to the same scene as the current ones.
    prev_cam: (i32, i32),
    prev_draw: Vec<(usize, u16, i32, i32)>,
    interp_valid: bool,
    /// Tiles beyond each side of the original screen where creatures wake
    /// (see [`Game::set_view_margin`]).
    view_margin: i32,
    /// Fixed-timestep counter; drives the step-1 animation.
    tick: u64,
    /// Last input bitfield.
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
            files: HashMap::new(),
            graphics: None,
            level: None,
            tileinfo: Vec::new(),
            world: None,
            score: 0,
            exit_reached: false,
            on_map: false,
            current_level: 0,
            levels_done: [false; 17],
            inv: Inventory { ammo: START_AMMO, ..Inventory::default() },
            won: false,
            rng: Rng::with_table([0; 256]),
            tics: 0,
            pit_acc: 0,
            frame_acc: 0,
            latch: 0,
            hold_for_sound: false,
            anim_start: Vec::new(),
            strings: Strings::default(),
            docs: Vec::new(),
            scores: HighScores::default(),
            level90: None,
            fade: None,
            key_queue: Vec::new(),
            held: [false; 128],
            writes: Vec::new(),
            quit: false,
            sound_on: true,
            god: false,
            intro_done: false,
            fading_in: false,
            keen_base: 0,
            finale_levels: Vec::new(),
            finale_picture: None,
            vbl_acc: 0,
            modal_tics: 0,
            lives: START_LIVES,
            game_over: false,
            sounds: Vec::new(),
            active_sound: None,
            active_priority: 0,
            snd_samples: 0,
            snd_phase: 0.0,
            camera_x: 0,
            camera_y: 0,
            mode: Mode::Boot,
            next_extra: EXTRA_LIFE_EVERY,
            map_return: None,
            status_ticks: 0,

            framebuffer: Box::new([0u8; FRAME]),
            view: Vec::new(),
            prev_cam: (0, 0),
            prev_draw: Vec::new(),
            interp_valid: false,
            view_margin: 0,
            tick: 0,
            input: 0,
            audio_phase: 0.0,
        }
    }

    /// Hand the core a file's bytes. The host does the I/O; the core keeps them
    /// until [`Game::begin`] decodes them. Names are stored upper-cased.
    pub fn load_file(&mut self, name: &str, bytes: &[u8]) {
        self.files.insert(name.to_ascii_uppercase(), bytes.to_vec());
    }

    fn file(&self, name: &str) -> Result<&[u8], String> {
        self.files
            .get(name)
            .map(Vec::as_slice)
            .ok_or_else(|| format!("Missing {name}"))
    }

    /// Decode graphics (EGAHEAD/EGALATCH/EGASPRIT) and the tile-info from the
    /// executable (KEEN1.EXE), then start on the overworld map (LEVEL80),
    /// falling back to LEVEL01 as a single level if there is no map.
    /// Decode graphics, tile-info and sounds from the loaded files. Idempotent;
    /// shared by [`Game::begin`] and [`Game::load_save`].
    fn decode_assets(&mut self) -> Result<(), String> {
        let graphics = read_graphics(
            self.file("EGAHEAD.CK1")?,
            self.file("EGALATCH.CK1")?,
            self.file("EGASPRIT.CK1")?,
        )
        .map_err(|e| e.to_string())?;

        // Tile collision/behaviour lives in the unpacked executable.
        let exe = unpack_pklite(self.file("KEEN1.EXE")?).map_err(|e| e.to_string())?;
        let tileinfo = find_tile_info(&exe.image, graphics.tiles.len())
            .ok_or("Could not locate tile info in KEEN1.EXE")?;
        self.rng = Rng::from_image(&exe.image);
        self.anim_start = anim_groups(&tileinfo);
        self.strings = Strings::find(&exe.image);
        self.scores = self
            .file("SCORES.CK1")
            .ok()
            .and_then(HighScores::parse)
            .unwrap_or_else(|| HighScores::default_table(&self.strings));

        // Sound effects are optional: without SOUNDS.CK1 the game is silent.
        let sounds = self
            .file("SOUNDS.CK1")
            .ok()
            .and_then(|b| read_sounds(b).ok())
            .unwrap_or_default();

        self.graphics = Some(graphics);
        self.tileinfo = tileinfo;
        self.sounds = sounds;
        self.active_sound = None;
        self.active_priority = 0;
        Ok(())
    }

    /// Decode assets and show the title screen. The shell calls this at
    /// startup; pressing Space from the title calls [`begin`].
    pub fn title(&mut self) -> Result<(), String> {
        self.decode_assets()?;
        self.quit = false;
        self.fade = None;
        self.start_front();
        Ok(())
    }

    pub fn begin(&mut self) -> Result<(), String> {
        self.decode_assets()?;
        self.score = 0;
        self.exit_reached = false;
        self.levels_done = [false; 17];
        self.inv = Inventory { ammo: START_AMMO, ..Inventory::default() };
        self.won = false;
        self.lives = START_LIVES;
        self.next_extra = EXTRA_LIFE_EVERY;
        self.map_return = None;
        self.game_over = false;
        self.mode = Mode::Playing;

        if self.open_map().is_err() {
            self.enter_level(1)?;
        } else {
            self.show_keens_left();
        }
        Ok(())
    }

    /// Load the overworld map (LEVEL80) and stand Keen on it.
    fn open_map(&mut self) -> Result<(), String> {
        let mut level = read_level(self.file("LEVEL80.CK1")?).map_err(|e| e.to_string())?;
        mark_done_levels(&mut level, &self.levels_done);
        let graphics = self.graphics.as_ref().ok_or("graphics not loaded")?;
        // Keen stays where he entered the last level from, and so does the camera.
        if !self.on_map {
            if let Some(w) = self.world.as_ref() {
                self.keen_base = w.keen_base();
            }
        }
        let mut world = World::new_map(&level, graphics, self.tics, self.map_return);
        world.view_margin = self.view_margin;
        world.god = self.god;
        self.level = Some(level);
        self.world = Some(world);
        self.on_map = true;
        self.current_level = 0;
        self.sync_camera();
        self.interp_valid = false;
        Ok(())
    }

    /// Load level `n` (1..=16) as a platforming level.
    fn enter_level(&mut self, n: u8) -> Result<(), String> {
        let name = format!("LEVEL{n:02}.CK1");
        let level = read_level(self.file(&name)?).map_err(|e| e.to_string())?;
        let graphics = self.graphics.as_ref().ok_or("graphics not loaded")?;
        let mut keen_prev = (0, 0);
        if self.on_map {
            if let Some(w) = self.world.as_ref() {
                let k = w.keen();
                keen_prev = (k.x, k.y);
                self.map_return = Some((k.x, k.y, w.scroll_x, w.scroll_y));
            }
        }
        let mut world = World::new_level(&level, graphics, n, keen_prev, self.tics);
        world.view_margin = self.view_margin;
        world.set_keen_base(self.keen_base);
        world.god = self.god;
        self.level = Some(level);
        self.world = Some(world);
        self.on_map = false;
        self.current_level = n;
        self.inv.keys = [false; 4];
        self.sync_camera();
        self.interp_valid = false;
        Ok(())
    }

    /// Leave the current level alive: mark it done (unless it was left by
    /// level 13's teleporter) and return to the map. Leaving a level alive
    /// with all four ship parts wins the game (the original starts its finale
    /// here); finishing every level does not.
    fn return_to_map(&mut self, result: LevelResult) {
        let n = self.current_level as usize;
        if result == LevelResult::Done && (1..self.levels_done.len()).contains(&n) {
            self.levels_done[n] = true;
        }
        if result == LevelResult::Teleport {
            // FUN_89c1: arrive at the teleporter at (62,37), camera 9x3 tiles
            // up-left of Keen, unclamped.
            let (x, y) = (62 << 12, 37 << 12);
            self.map_return = Some((x, y, x - 0x9000, y - 0x3000));
            self.play_sound("TELEPORTSND");
        }
        self.inv.keys = [false; 4];
        let _ = self.open_map();
        if result == LevelResult::Teleport {
            self.modal_tics = 0;
            self.mode = Mode::Teleport { stage: 1, frame: 0, src: None, dst: 2 };
        }
        if self.inv.parts.iter().all(|&p| p) {
            self.won = true;
            self.exit_reached = true;
            self.start_finale();
        }
    }

    /// Keen died in a level: lose a life and go back to the map, where he
    /// entered from. The ship part found in that level is lost again and the
    /// keycards are cleared. Below zero lives the game is over.
    fn die_to_map(&mut self) {
        // Levels 3, 4, 8 and 16 hold the parts (pickup behaviours 12, 11, 13, 14).
        let part = match self.current_level {
            3 => Some(1),
            4 => Some(0),
            8 => Some(2),
            16 => Some(3),
            _ => None,
        };
        if let Some(i) = part {
            self.inv.parts[i] = false;
        }
        self.inv.keys = [false; 4];
        self.lives -= 1;
        if self.lives < 0 {
            self.end_game();
            return;
        }
        if self.open_map().is_ok() {
            self.show_keens_left();
        }
    }

    /// Copy the world's camera (units) into the pixel camera used for drawing.
    fn sync_camera(&mut self) {
        if let Some(w) = self.world.as_ref() {
            let (x, y) = w.camera();
            self.camera_x = x;
            self.camera_y = y;
        }
    }

    /// Open the "Keens Left" window over the map.
    fn show_keens_left(&mut self) {
        self.mode = Mode::KeensLeft { timer: 0, released: false };
        self.play_sound("keensleft");
    }

    /// Add points, awarding an extra life at every 20000.
    fn add_score(&mut self, points: u32) {
        self.score += points;
        while self.score >= self.next_extra {
            self.next_extra += EXTRA_LIFE_EVERY;
            self.lives += 1;
            self.play_sound("EXTRAMANSND");
        }
    }

    /// Advance the simulation one fixed step. The shell calls this as real time
    /// accumulates, so behaviour is identical everywhere regardless of frame rate.
    pub fn tick(&mut self, input: u32) {
        let prev = self.input;
        self.input = input;
        self.tick = self.tick.wrapping_add(1);
        self.pit_acc += PIT_HZ;
        let new_tics = self.pit_acc / TIC_PERIOD_AT_60HZ;
        self.pit_acc %= TIC_PERIOD_AT_60HZ;
        self.tics = self.tics.wrapping_add(new_tics);
        self.vbl_acc += 70;
        let new_vbls = self.vbl_acc / 60;
        self.vbl_acc %= 60;
        let keys = std::mem::take(&mut self.key_queue);
        if let Some(fade) = self.fade.take() {
            self.fade_tick(fade, input, new_tics, new_vbls);
            return;
        }
        self.mode_tick(input, prev, new_tics, new_vbls, &keys);
    }

    /// Run a fade: out from the frozen last frame, then in over the next
    /// screen, which keeps running underneath.
    fn fade_tick(&mut self, fade: Fade, input: u32, tics: u32, vbls: u32) {
        match fade {
            Fade::Out { frozen, vbls: v, next } => {
                let v = v + vbls;
                self.framebuffer.copy_from_slice(&frozen);
                // Full, 8 retraces, darker, 8, darker still, 8, black.
                let level = match v {
                    0..=7 => 3,
                    8..=15 => 2,
                    16..=23 => 1,
                    _ => 0,
                };
                screens::fade(&mut self.framebuffer[..], level);
                if v >= 24 {
                    self.mode = *next;
                    self.fade = Some(Fade::In { vbls: 0 });
                } else {
                    self.fade = Some(Fade::Out { frozen, vbls: v, next });
                }
            }
            Fade::In { vbls: v } => {
                // A retrace, black for 8, dim for 8, then full.
                let v = v + vbls;
                self.fading_in = true;
                self.mode_tick(input, input, tics, vbls, &[]);
                self.fading_in = false;
                screens::fade(&mut self.framebuffer[..], match v {
                    0..=8 => 0,
                    9..=16 => 1,
                    _ => 3,
                });
                if v < 17 && self.fade.is_none() {
                    self.fade = Some(Fade::In { vbls: v });
                }
            }
        }
    }

    /// Fade the current frame out, then switch to `next` and fade it in.
    fn fade_to(&mut self, next: Mode) {
        self.fade = Some(Fade::Out { frozen: self.snapshot(), vbls: 0, next: Box::new(next) });
    }

    fn mode_tick(&mut self, input: u32, prev: u32, new_tics: u32, new_vbls: u32, keys: &[Key]) {
        if !matches!(self.mode, Mode::Playing) || self.game_over {
            self.interp_valid = false;
        }
        match self.mode {
            Mode::Boot => self.draw_test_pattern(),
            Mode::Front(_) => {
                let Mode::Front(screen) = std::mem::replace(&mut self.mode, Mode::Boot) else { unreachable!() };
                self.front_tick(screen, input, prev, new_tics, new_vbls, keys);
            }
            Mode::Finale(_) => {
                let Mode::Finale(f) = std::mem::replace(&mut self.mode, Mode::Boot) else { unreachable!() };
                self.finale_tick(f, new_tics, new_vbls);
            }
            Mode::Popup(_) => {
                let Mode::Popup(p) = std::mem::replace(&mut self.mode, Mode::Boot) else { unreachable!() };
                self.popup_tick(p, input, prev, new_vbls, keys);
            }
            Mode::Status => {
                self.status_ticks += 1;
                self.render_level();
                self.draw_status();
                let pressed = input & !prev;
                if self.status_ticks > 1 && pressed != 0 {
                    self.mode = Mode::Playing;
                }
            }
            Mode::KeensLeft { timer, released } => {
                self.render_level();
                self.draw_keens_left(timer);
                // After the fade-in the original waits up to 60 retraces
                // (about 0.86 s) or a key, then for every key to be released.
                if self.fading_in {
                    self.mode = Mode::KeensLeft { timer: 0, released: false };
                    return;
                }
                let pressed = input & !prev != 0;
                let done = released || timer >= 51 || pressed;
                self.mode = if done && input == 0 {
                    Mode::Playing
                } else {
                    Mode::KeensLeft { timer: timer + 1, released: done }
                };
            }
            Mode::Statue => {
                self.render_level();
                self.draw_statue();
                if input & !prev & input::STATUS != 0 {
                    self.mode = Mode::Playing;
                }
            }
            Mode::Ship { pressed } => {
                self.modal_tics += new_tics;
                self.render_level();
                let ready = self.draw_ship();
                let buttons = input & (input::JUMP | input::POGO | input::FIRE | input::STATUS);
                // FUN_af2b: wait for a key or button, then for its release.
                let pressed = pressed || (ready && input & !prev != 0);
                let released = pressed && buttons == 0;
                self.mode = if released { Mode::Playing } else { Mode::Ship { pressed } };
            }
            Mode::Teleport { stage, frame, src, dst } => {
                self.modal_tics += new_tics;
                self.mode = self.teleport_step(stage, frame, src, dst, input);
                self.render_level();
            }
            Mode::Playing => {
                if !self.game_over && self.hotkeys(keys) {
                    return;
                }
                let god_keys = self.held[b'g' as usize] && self.held[b'o' as usize] && self.held[b'd' as usize];
                if (input & input::STATUS != 0) && (prev & input::STATUS == 0) && !self.game_over && !god_keys {
                    self.status_ticks = 0;
                    self.mode = Mode::Status;
                    self.render_level();
                    return;
                }
                // At game over the world freezes until the shell restarts it.
                if !self.game_over {
                    self.latch |= input & !prev;
                    self.frame_acc += new_tics;
                    // One game frame per 6 tics: 24.27 frames a second.
                    if self.frame_acc >= world::FRAME_TICS as u32 {
                        self.frame_acc -= world::FRAME_TICS as u32;
                        let bits = input | self.latch;
                        self.latch = 0;
                        self.step_world(bits);
                    }
                }
                self.render_level();
            }
        }
    }

    /// Hotkeys and cheats on the map and in levels (`FUN_0c6e`, `FUN_1210`).
    /// Returns true if one opened a window.
    fn hotkeys(&mut self, keys: &[Key]) -> bool {
        let shift = self.camera_x.rem_euclid(16);
        let held = |c: u8| self.held[c as usize];
        if keys.contains(&Key::F1) {
            self.render_level();
            self.open_help(Mode::Playing);
            return true;
        }
        if keys.contains(&Key::F2) {
            self.render_level();
            self.open_popup(front::Prompt::Sound, &[ds::SOUND_YN], 13, 1, shift, Mode::Playing);
            return true;
        }
        if keys.contains(&Key::Escape) {
            self.render_level();
            self.open_popup(front::Prompt::QuitDosOrTitle, &[ds::QUIT_DOS_OR, ds::QUIT_TITLE], 20, 2, shift, Mode::Playing);
            return true;
        }
        if keys.contains(&Key::F5) {
            self.render_level();
            if self.on_map {
                self.open_popup(front::Prompt::SaveWhich, &ds::SAVE_WHICH, 20, 3, shift, Mode::Playing);
            } else {
                self.open_popup(front::Prompt::Message, &ds::SAVE_ONLY_MAP, 22, 3, shift, Mode::Playing);
            }
            return true;
        }
        let pressed_now = |c: u8| keys.contains(&Key::Char(c));
        if held(b'c') && held(b't') && held(b' ') && (pressed_now(b'c') || pressed_now(b't') || pressed_now(b' ')) {
            self.inv.pogo = true;
            self.inv.keys = [true; 4];
            self.inv.ammo = 100;
            self.render_level();
            self.open_popup(front::Prompt::Cheat, &ds::CHEAT, 26, 4, shift, Mode::Playing);
            return true;
        }
        if held(b'g') && held(b'o') && held(b'd') && (pressed_now(b'g') || pressed_now(b'o') || pressed_now(b'd')) {
            self.god = !self.god;
            if let Some(w) = self.world.as_mut() {
                w.god = self.god;
            }
            self.render_level();
            let msg = if self.god { ds::GOD_ON } else { ds::GOD_OFF };
            self.open_popup(front::Prompt::Message, &[msg], 20, 1, shift, Mode::Playing);
            return true;
        }
        false
    }

    /// Run one game frame and apply its events to score, sound and flow.
    fn step_world(&mut self, input: u32) {
        // Remember this frame's picture so the next one can be blended in.
        if let Some(w) = self.world.as_ref() {
            self.prev_draw = w.draw_list_slots();
            self.prev_cam = (self.camera_x, self.camera_y);
            self.interp_valid = true;
        }
        if self.hold_for_sound {
            // Keen fell out of the level: wait for the plummet sound to end.
            if self.active_sound.is_some() {
                return;
            }
            self.hold_for_sound = false;
        }
        let events = {
            let (Some(world), Some(level)) = (self.world.as_mut(), self.level.as_mut()) else {
                return;
            };
            world.step(input, level, &self.tileinfo, &mut self.inv, &mut self.rng)
        };
        self.sync_camera();
        for name in &events.sounds {
            self.play_sound(name);
        }
        for &points in &events.points {
            self.add_score(points);
        }
        if events.wait_for_sound {
            self.hold_for_sound = true;
        }
        if events.statue {
            self.mode = Mode::Statue;
        }
        match events.result {
            Some(LevelResult::Died) => {
                self.die_to_map();
                return;
            }
            Some(r) => {
                self.return_to_map(r);
                return;
            }
            None => {}
        }
        if let Some(code) = events.map_code {
            self.map_code(code);
        }
    }

    /// Keen pressed a button on an info cell of the map (`FUN_abc2`).
    fn map_code(&mut self, code: u16) {
        if code == 0x14 {
            self.modal_tics = 0;
            self.mode = Mode::Ship { pressed: false };
            return;
        }
        if code & 0x20 != 0 {
            let src = ((code >> 2) & 3) as usize;
            let dst = (code & 3) as usize;
            if (1..=3).contains(&src) && (1..=3).contains(&dst) {
                self.play_sound("TELEPORTSND");
                self.modal_tics = 0;
                self.mode = Mode::Teleport { stage: 0, frame: 0, src: Some(src - 1), dst: dst - 1 };
            }
            return;
        }
        let n = (code & 0xff) as u8;
        if (1..=16).contains(&n) && !self.levels_done[n as usize] {
            self.play_sound("WLDENTERSND");
            let _ = self.enter_level(n); // a missing file just leaves us on the map
        }
    }

    /// Start a named PC-speaker effect, unless a higher-priority one is playing.
    fn play_sound(&mut self, name: &str) {
        if !self.sound_on {
            return;
        }
        if let Some(idx) = self.sounds.iter().position(|s| s.name == name) {
            let priority = self.sounds[idx].priority;
            if self.active_sound.is_none() || priority >= self.active_priority {
                self.active_sound = Some(idx);
                self.active_priority = priority;
                self.snd_samples = 0;
                self.snd_phase = 0.0;
            }
        }
    }

    /// Draw the visible tiles, the sprites (Keen last) and the tiles drawn over
    /// sprites (sliding doors, the exit door).
    fn render_level(&mut self) {
        let sprites = self.world.as_ref().map(|w| w.draw_list_slots()).unwrap_or_default();
        let mut fb = std::mem::replace(&mut self.framebuffer, Box::new([0u8; FRAME]));
        self.draw_scene(&mut fb[..], WIDTH, (self.camera_x, self.camera_y), &sprites);
        self.framebuffer = fb;
    }

    /// Draw the level seen from `cam` (px) into `buf`, `stride` pixels wide:
    /// tiles, then `sprites` (Keen last), then the tiles drawn over sprites.
    fn draw_scene(&self, buf: &mut [u8], stride: usize, cam: (i32, i32), sprites: &[(usize, u16, i32, i32)]) {
        let (Some(graphics), Some(level)) = (self.graphics.as_ref(), self.level.as_ref()) else { return };
        let clock = self.world.as_ref().map_or(self.tics, |w| w.tic);
        let tiles = Tiles { graphics, info: &self.tileinfo, anim_start: &self.anim_start, frame: ((clock >> 4) & 3) as usize };
        tiles.draw_level(buf, stride, level, cam.0, cam.1);
        let Some(world) = self.world.as_ref() else { return };
        for &(_, sprite, x, y) in sprites {
            if let Some(s) = graphics.sprites.get(sprite as usize) {
                blit_sprite_in(buf, stride, s, x - cam.0, y - cam.1);
            }
        }
        for &(tile, x, y) in world.overlays() {
            tiles.draw_tile(buf, stride, tile as usize, x - cam.0, y - cam.1);
        }
    }

    /// Compose the picture to present, `WIDTH + 2 * extra` pixels wide (read
    /// it with [`Game::view`]); returns that width. The game itself always
    /// runs on the original 320x200 screen, and this only changes what is
    /// shown:
    ///
    /// - `extra` columns (at most [`MAX_EXTRA`]) on each side show more of
    ///   the level or map around the original picture (widescreen). Front
    ///   screens and fades get black sides.
    /// - `smooth` blends the camera and sprites from the previous game frame
    ///   to the current one, so motion runs at the display rate instead of
    ///   the game's 24 frames a second. `sub_tick` (0..1) is how far the
    ///   host is into the next 60 Hz tick, for displays faster than 60 Hz.
    pub fn render_view(&mut self, extra: usize, smooth: bool, sub_tick: f32) -> usize {
        let extra = extra.min(MAX_EXTRA);
        let width = WIDTH + 2 * extra;
        let mut view = std::mem::take(&mut self.view);
        view.clear();
        view.resize(width * HEIGHT, 0);
        let over_level = self.fade.is_none()
            && self.world.is_some()
            && match &self.mode {
                Mode::Playing | Mode::Status | Mode::KeensLeft { .. } | Mode::Statue | Mode::Ship { .. } | Mode::Teleport { .. } => true,
                Mode::Popup(p) => p.over_level(),
                _ => false,
            };
        let playing = matches!(self.mode, Mode::Playing);
        let blend = over_level && playing && smooth && self.interp_valid;
        if over_level && (extra > 0 || blend) {
            let mut cam = (self.camera_x, self.camera_y);
            let mut sprites = self.world.as_ref().map(|w| w.draw_list_slots()).unwrap_or_default();
            if blend {
                // Tics into the current game frame, out of FRAME_TICS.
                let per_tick = PIT_HZ as f32 / TIC_PERIOD_AT_60HZ as f32;
                let tics = self.frame_acc as f32
                    + self.pit_acc as f32 / TIC_PERIOD_AT_60HZ as f32
                    + sub_tick.clamp(0.0, 1.0) * per_tick;
                let a = (tics / world::FRAME_TICS as f32).clamp(0.0, 1.0);
                // Jumps (teleports, a reused object slot) are not blended.
                let lerp = |p: i32, c: i32, limit: i32| {
                    if (c - p).abs() > limit { c } else { p + ((c - p) as f32 * a).round() as i32 }
                };
                cam = (lerp(self.prev_cam.0, cam.0, 64), lerp(self.prev_cam.1, cam.1, 64));
                for s in sprites.iter_mut() {
                    if let Some(p) = self.prev_draw.iter().find(|p| p.0 == s.0) {
                        s.2 = lerp(p.2, s.2, 32);
                        s.3 = lerp(p.3, s.3, 32);
                    }
                }
            }
            self.draw_scene(&mut view, width, (cam.0 - extra as i32, cam.1), &sprites);
            if !playing {
                // Windows over the level live only in the original picture.
                copy_into(&mut view, width, extra, &self.framebuffer[..]);
            }
        } else {
            copy_into(&mut view, width, extra, &self.framebuffer[..]);
        }
        self.view = view;
        width
    }

    /// Let creatures wake up (and stay awake) `tiles` further beyond each
    /// side of the original screen, at most `MAX_EXTRA / 16`, so a widescreen
    /// view shows them moving. This changes the game: 0, the default, is the
    /// original behaviour, which recorded play and the replays rely on.
    pub fn set_view_margin(&mut self, tiles: u32) {
        self.view_margin = tiles.min((MAX_EXTRA / TILE) as u32) as i32;
        if let Some(w) = self.world.as_mut() {
            w.view_margin = self.view_margin;
        }
    }

    /// Tiles needed to cover `extra` widescreen pixels on each side.
    pub fn margin_for(extra: usize) -> u32 {
        extra.min(MAX_EXTRA).div_ceil(TILE) as u32
    }

    /// The picture composed by the last [`Game::render_view`].
    pub fn view(&self) -> &[u8] {
        &self.view
    }

    /// Borrow the indexed framebuffer for presentation. The shell maps indices
    /// through [`EGA_PALETTE`] and scales; the core shares no GPU code.
    pub fn framebuffer(&self) -> &[u8] {
        &self.framebuffer[..]
    }

    /// The running score.
    pub fn score(&self) -> u32 {
        self.score
    }

    /// Whether the whole game has been completed (every level finished).
    pub fn exit_reached(&self) -> bool {
        self.exit_reached
    }

    /// Whether the player is on the overworld map (vs. inside a level).
    pub fn on_map(&self) -> bool {
        self.on_map
    }

    /// Whether the title screen is showing.
    pub fn on_title(&self) -> bool {
        matches!(self.mode, Mode::Front(front::Screen::Intro { .. } | front::Screen::Attract { .. }))
    }

    /// Whether the main menu (New Game / Story / Help) is showing.
    pub fn on_menu(&self) -> bool {
        matches!(self.mode, Mode::Front(front::Screen::Menu(_)))
    }

    /// Whether the status screen is showing.
    pub fn on_status(&self) -> bool {
        matches!(self.mode, Mode::Status)
    }

    /// Whether the "Keens Left" window is showing.
    pub fn on_keens_left(&self) -> bool {
        matches!(self.mode, Mode::KeensLeft { .. })
    }

    /// Whether the story screen is showing.
    pub fn on_viewer(&self) -> bool {
        matches!(self.mode, Mode::Front(front::Screen::Viewer { .. }))
    }

    /// A key went down (the shells also keep sending the input bitfield).
    pub fn key_down(&mut self, key: Key) {
        if let Key::Char(c) = key {
            self.held[(c.to_ascii_lowercase() & 0x7f) as usize] = true;
        }
        self.key_queue.push(key);
    }

    /// A key went up.
    pub fn key_up(&mut self, key: Key) {
        if let Key::Char(c) = key {
            self.held[(c.to_ascii_lowercase() & 0x7f) as usize] = false;
        }
    }

    /// Files written since the last call (SCORES.CK1, SAVEDn.CK1), for the
    /// shell to store. The core keeps its own copy too.
    pub fn take_writes(&mut self) -> Vec<(String, Vec<u8>)> {
        std::mem::take(&mut self.writes)
    }

    fn write_file(&mut self, name: &str, bytes: Vec<u8>) {
        self.files.insert(name.to_string(), bytes.clone());
        self.writes.push((name.to_string(), bytes));
    }

    /// The player chose to quit to DOS (the shell may close).
    pub fn quit_requested(&self) -> bool {
        self.quit
    }

    /// Whether the help screen is showing.
    pub fn on_help(&self) -> bool {
        matches!(self.mode, Mode::Front(front::Screen::Viewer { doc: front::Doc::Help, .. }))
    }

    /// The level currently being played (1..=16), or 0 on the map.
    pub fn current_level(&self) -> u32 {
        self.current_level as u32
    }

    /// How many of the 16 levels are finished.
    pub fn levels_done(&self) -> u32 {
        self.levels_done[1..=16].iter().filter(|&&d| d).count() as u32
    }

    /// How many of the four ship parts have been collected.
    pub fn parts(&self) -> u32 {
        self.inv.parts.iter().filter(|&&p| p).count() as u32
    }

    /// Whether the player owns the pogo stick.
    pub fn has_pogo(&self) -> bool {
        self.inv.pogo
    }

    /// Whether the pogo stick is currently bouncing.
    pub fn pogo_active(&self) -> bool {
        !self.on_map
            && self.world.as_ref().is_some_and(|w| matches!(w.keen().think, world::Think::KeenPogoAir | world::Think::KeenPogoGround))
    }

    /// How many keycards are held (reset on each new level).
    pub fn keys(&self) -> u32 {
        self.inv.keys.iter().filter(|&&k| k).count() as u32
    }

    /// Whether all four ship parts have been collected (the game is won).
    pub fn won(&self) -> bool {
        self.won
    }

    /// Remaining lives.
    pub fn lives(&self) -> i32 {
        self.lives
    }

    /// Whether the game is over (out of lives).
    pub fn game_over(&self) -> bool {
        self.game_over
    }

    /// Restart the whole game from the map with everything reset. Re-decodes
    /// from the already-loaded files; errors leave the current state untouched.
    pub fn restart(&mut self) -> Result<(), String> {
        self.begin()
    }

    /// Serialize to the 92-byte Keen 1-3 saved-game format (SAVEDx.CKy).
    pub fn save(&self) -> Vec<u8> {
        fn p16(b: &mut [u8], o: usize, v: u16) {
            b[o..o + 2].copy_from_slice(&v.to_le_bytes());
        }
        fn pi16(b: &mut [u8], o: usize, v: i16) {
            b[o..o + 2].copy_from_slice(&v.to_le_bytes());
        }
        fn pi32(b: &mut [u8], o: usize, v: i32) {
            b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        }
        let flag = |x: bool| if x { 1u16 } else { 0 };

        let mut b = vec![0u8; 92];
        // A dump of KEEN1.EXE's globals from DS:a8fa: the parts from pickup
        // behaviours 11, 13 and 14, the pogo, the part from behaviour 12, then
        // the four keycards.
        let inv = &self.inv;
        p16(&mut b, 0, flag(inv.parts[0]));
        p16(&mut b, 2, flag(inv.parts[2]));
        p16(&mut b, 4, flag(inv.parts[3]));
        p16(&mut b, 6, flag(inv.pogo));
        p16(&mut b, 8, flag(inv.parts[1]));
        for (k, &key) in inv.keys.iter().enumerate() {
            p16(&mut b, 10 + k * 2, flag(key));
        }
        // Level completion (16 levels).
        for i in 0..16 {
            p16(&mut b, 18 + i * 2, flag(self.levels_done[i + 1]));
        }
        pi16(&mut b, 50, self.lives as i16);
        p16(&mut b, 52, self.ammo() as u16);
        pi32(&mut b, 54, self.score as i32);
        // World-map position and camera (256 units per pixel).
        let (mx, my, cx, cy) = if self.on_map {
            self.world.as_ref().map(|w| (w.keen().x, w.keen().y, w.scroll_x, w.scroll_y)).unwrap_or_default()
        } else {
            self.map_return.unwrap_or_default()
        };
        pi32(&mut b, 58, mx);
        pi32(&mut b, 62, my);
        pi32(&mut b, 66, cx);
        pi32(&mut b, 70, cy);
        // 74..92: episode-2 city flags, unused in Keen 1 (left zero).
        b
    }

    /// Restore from a 92-byte saved game, returning to the map. Re-decodes
    /// assets from the loaded files, so it works before or after [`begin`].
    pub fn load_save(&mut self, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() < 92 {
            return Err("saved game is too small".into());
        }
        self.decode_assets()?;
        fn r16(b: &[u8], o: usize) -> u16 {
            u16::from_le_bytes([b[o], b[o + 1]])
        }
        fn ri16(b: &[u8], o: usize) -> i16 {
            i16::from_le_bytes([b[o], b[o + 1]])
        }
        fn ri32(b: &[u8], o: usize) -> i32 {
            i32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
        }

        let inv = &mut self.inv;
        inv.parts[0] = r16(bytes, 0) != 0;
        inv.parts[2] = r16(bytes, 2) != 0;
        inv.parts[3] = r16(bytes, 4) != 0;
        inv.pogo = r16(bytes, 6) != 0;
        inv.parts[1] = r16(bytes, 8) != 0;
        for (k, key) in inv.keys.iter_mut().enumerate() {
            *key = r16(bytes, 10 + k * 2) != 0;
        }
        for i in 0..16 {
            self.levels_done[i + 1] = r16(bytes, 18 + i * 2) != 0;
        }
        self.lives = ri16(bytes, 50) as i32;
        self.inv.ammo = r16(bytes, 52) as u32;
        self.score = ri32(bytes, 54) as u32;
        self.next_extra = (self.score / EXTRA_LIFE_EVERY + 1) * EXTRA_LIFE_EVERY;
        self.won = false;
        self.game_over = self.lives < 0;
        self.exit_reached = false;
        self.mode = Mode::Playing;
        // Resume on the map at the saved position.
        let (mx, my) = (ri32(bytes, 58), ri32(bytes, 62));
        self.map_return = if mx != 0 || my != 0 { Some((mx, my, ri32(bytes, 66), ri32(bytes, 70))) } else { None };
        self.open_map()?;
        Ok(())
    }

    /// The EGA border (overscan) colour as a palette index: cyan, as in all
    /// of the original's palette tables, flashing yellow after a Vorticon dies.
    pub fn border(&self) -> u8 {
        match self.mode {
            Mode::Boot => 0,
            Mode::Playing => self.world.as_ref().and_then(|w| w.border()).unwrap_or(3),
            _ => 3,
        }
    }

    /// Remaining raygun charges.
    pub fn ammo(&self) -> u32 {
        self.inv.ammo
    }

    /// Development hook: collect all ship parts and play the ending.
    pub fn warp_finale(&mut self) {
        self.inv.parts = [true; 4];
        self.won = true;
        self.start_finale();
    }

    /// Development hook for tools such as a play-through bot: the running
    /// simulation, to clone and try inputs on.
    #[doc(hidden)]
    pub fn sim(&self) -> Option<(&World, &Level, &[formats::TileInfo], &world::Inventory, &world::Rng)> {
        Some((self.world.as_ref()?, self.level.as_ref()?, &self.tileinfo, &self.inv, &self.rng))
    }

    /// Development hook: start level `n` (1..=16) directly, from the map.
    pub fn warp(&mut self, n: u8) -> Result<(), String> {
        if !self.on_map {
            self.open_map()?;
        }
        self.mode = Mode::Playing;
        self.enter_level(n)
    }

    /// Debug: [keen_x, keen_y, camera_x, camera_y] in pixels.
    pub fn debug_state(&self) -> Vec<f32> {
        let (px, py) = self.world.as_ref().map(|w| (w.keen().x as f32 / 256.0, w.keen().y as f32 / 256.0)).unwrap_or((0.0, 0.0));
        vec![px, py, self.camera_x as f32, self.camera_y as f32]
    }

    /// Fill `out` with the next mono audio samples at `sample_rate` Hz. In the
    /// boot screen this is a steady test tone; in play it synthesizes the
    /// currently-triggered PC-speaker effect (or silence between effects).
    pub fn fill_audio(&mut self, out: &mut [f32], sample_rate: u32) {
        match self.mode {
            Mode::Boot => {
                let step = 440.0_f32 / sample_rate.max(1) as f32;
                for sample in out.iter_mut() {
                    *sample = if self.audio_phase < 0.5 { 0.15 } else { -0.15 };
                    self.audio_phase += step;
                    if self.audio_phase >= 1.0 {
                        self.audio_phase -= 1.0;
                    }
                }
            }
            _ => self.fill_sfx(out, sample_rate),
        }
    }

    /// Synthesize the active PC-speaker effect: each frequency divisor is held
    /// for 1/`rate` s and turned into a square wave (1193181/divisor Hz), 0 is
    /// silence. Matches the viewer's `soundSamples`.
    fn fill_sfx(&mut self, out: &mut [f32], sample_rate: u32) {
        let Game { sounds, active_sound, active_priority, snd_samples, snd_phase, .. } = self;
        let sr = sample_rate.max(1);
        for sample in out.iter_mut() {
            let Some(idx) = *active_sound else {
                *sample = 0.0;
                continue;
            };
            let sound = &sounds[idx];
            let di = (*snd_samples * sound.rate as u64 / sr as u64) as usize;
            if di >= sound.divisors.len() {
                *active_sound = None;
                *active_priority = 0;
                *sample = 0.0;
                continue;
            }
            let divisor = sound.divisors[di];
            if divisor == 0 {
                *snd_phase = 0.0;
                *sample = 0.0;
            } else {
                *snd_phase = (*snd_phase + 1_193_181.0 / divisor as f32 / sr as f32) % 1.0;
                *sample = if *snd_phase < 0.5 { 0.2 } else { -0.2 };
            }
            *snd_samples += 1;
        }
    }

    /// Draw the step-1 diagnostic: the 16 EGA colours as vertical bars, a frame
    /// counter stripe, and a box that both moves with `tick` and nudges with
    /// input, so the whole host/core loop is visibly alive.
    /// Render the title screen using the real Keen font.
    /// A canvas over the framebuffer for window overlays, shifted by the fine
    /// x scroll the way the original's in-game windows are.
    fn canvas(&mut self) -> Option<ui::Canvas<'_>> {
        let g = self.graphics.as_ref()?;
        Some(ui::Canvas { fb: &mut self.framebuffer[..], g, shift: self.camera_x.rem_euclid(16) })
    }

    /// The status screen (`FUN_0e5a`): score, next extra life, lives, ship
    /// parts, raygun charges, pogo and keycards, in a zoom-opening window.
    fn draw_status(&mut self) {
        let step = self.status_ticks as usize;
        let (score, next, lives, parts) = (self.score, self.next_extra, self.lives, self.inv.parts);
        let (pogo, keys, ammo) = (self.inv.pogo, self.inv.keys, self.ammo());
        let rows: Vec<String> = ds::STATUS_ROWS.iter().map(|&o| self.strings.get(o).trim_end_matches('\n').to_string()).collect();
        let Some(mut c) = self.canvas() else { return };
        if !c.zoom_frame(28, 13, step) {
            return;
        }
        let g = c.g;
        let grey = 0xa0;
        c.text(10, 6, &rows[0], true);
        c.number_right(19, 7, score as i64);
        c.glyph(22, 7, grey);
        c.number_right(35, 7, next as i64);
        c.text(10, 8, &rows[1], true);
        for row in 9..=11 {
            c.glyph(24, row, grey);
        }
        if let Some(keen) = g.sprites.first() {
            for i in 0..lives.clamp(0, 6) {
                c.sprite(keen, 11 + 2 * i, 72);
            }
        }
        for (i, have) in parts.iter().enumerate() {
            let tile = if *have { 0x1c0 } else { 0x141 } + i;
            c.tile(26 + 3 * i as i32, 76, tile);
        }
        c.text(10, 12, &rows[2], true);
        for row in 13..=15 {
            c.glyph(18, row, grey);
            c.glyph(25, row, grey);
        }
        c.tile(13, 108, 0x19e);
        if pogo {
            c.tile(21, 116, 0x19f);
        }
        let key_spots = [(29, 107), (33, 107), (29, 125), (33, 125)];
        for (k, (col, y)) in key_spots.iter().enumerate() {
            if keys[k] {
                c.tile(*col, *y, 0x1a8 + k);
            }
        }
        c.text(10, 16, &rows[3], true);
        c.glyph(25, 16, grey);
        c.number_right(13 + ammo.to_string().len() as i32 - 1, 17, ammo as i64);
        c.glyph(18, 17, grey);
        c.glyph(25, 17, grey);
        c.text(10, 18, &rows[4], true);
    }

    /// Advance a teleporter sequence; each animation frame lasts one game
    /// frame (6 tics), the tile stepping every second frame.
    fn teleport_step(&mut self, stage: u8, frame: u32, src: Option<usize>, dst: usize, input: u32) -> Mode {
        if stage == 2 {
            let held = input & (input::JUMP | input::POGO | input::FIRE) != 0;
            return if held { Mode::Teleport { stage, frame, src, dst } } else { Mode::Playing };
        }
        if self.modal_tics < world::FRAME_TICS as u32 {
            return Mode::Teleport { stage, frame, src, dst };
        }
        self.modal_tics -= world::FRAME_TICS as u32;
        let cell = if stage == 0 { src.unwrap_or(dst) } else { dst };
        let (x, y, ice) = TELEPORTERS[cell];
        let (anim, rest) = if ice { (0x156, 99) } else { (0x152, 0x145) };
        if let Some(level) = self.level.as_mut() {
            let i = y as usize * level.width + x as usize;
            if i < level.tiles.len() {
                level.tiles[i] = if frame < 16 { anim + ((frame / 2) & 3) as u16 } else { rest };
            }
        }
        if frame < 16 {
            return Mode::Teleport { stage, frame: frame + 1, src, dst };
        }
        if stage == 0 {
            let (dx, dy, _) = TELEPORTERS[dst];
            let (kx, ky) = (dx << 12, dy << 12);
            if let Some(w) = self.world.as_mut() {
                w.place_keen(kx, ky, kx - 0x9000, ky - 0x3000);
            }
            self.map_return = Some((kx, ky, kx - 0x9000, ky - 0x3000));
            self.sync_camera();
            return Mode::Teleport { stage: 1, frame: 0, src, dst };
        }
        Mode::Teleport { stage: 2, frame, src, dst }
    }

    /// A Yorp statue's message window: 21x10 interior, lines from column 14.
    fn draw_statue(&mut self) {
        let level = self.current_level;
        let lines: Vec<String> = ds::STATUES
            .iter()
            .find(|(l, _, _)| *l == level)
            .map(|&(_, off, n)| self.strings.run(off, n).iter().map(|l| l.trim_end_matches('\n').to_string()).collect())
            .unwrap_or_default();
        let prompt = self.strings.get(ds::PRESS_ENTER);
        let Some(mut c) = self.canvas() else { return };
        c.centred_frame(21, 10);
        for (i, line) in lines.iter().enumerate() {
            c.text(14, 7 + i as i32, line, false);
        }
        c.text(24 - prompt.len() as i32 / 2, 16, &prompt, false);
    }

    /// The ship's window: zooms open to 20x8, shows the missing parts, then
    /// a spinning cursor after the prompt. Returns true once it waits for a key.
    fn draw_ship(&mut self) -> bool {
        let tics = self.modal_tics as usize;
        let parts = self.inv.parts;
        let text: Vec<String> = ds::SHIP.iter().map(|&o| self.strings.get(o)).collect();
        let Some(mut c) = self.canvas() else { return false };
        if !c.zoom_frame(20, 8, tics) {
            return false;
        }
        if let [msg, go, press, key] = &text[..] {
            let mut row = 8;
            for (i, part) in format!("{msg}{go}{press}{key}").split('\n').enumerate() {
                row = 8 + i as i32;
                c.text(14, row, part, false);
            }
            let open = ui::zoom_steps(20, 8).len();
            if tics >= open + 15 {
                let col = 14 + (press.len() + key.len()) as i32;
                c.glyph(col, row, 9 + ((tics - open - 15) / 6 % 5) as u8);
            }
        }
        // Missing parts by pickup behaviour 11, 12, 13, 14 (tiles 0x141-0x144).
        let mut col = 17;
        for (i, have) in parts.iter().enumerate() {
            if !have {
                c.tile(col, 88, 0x141 + i);
                col += 4;
            }
        }
        tics >= ui::zoom_steps(20, 8).len() + 15
    }

    /// The "Keens Left" window (`FUN_8fbc`): one little map Keen per life.
    fn draw_keens_left(&mut self, timer: u32) {
        let lives = self.lives;
        let label = self.strings.get(ds::KEENS_LEFT);
        let Some(mut c) = self.canvas() else { return };
        if !c.zoom_frame(16, 4, timer as usize) {
            return;
        }
        c.text(16, 10, &label, false);
        let g = c.g;
        if let Some(keen) = g.sprites.iter().find(|s| s.name == "MAPKEEND1") {
            for i in 0..lives.clamp(0, 6) {
                c.sprite(keen, 17 + 2 * i, 91);
            }
        }
    }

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

/// Stamp the done marker over every finished level's entrance on the world
/// map and remove the entrance (KEEN1.EXE `FUN_8110` + the loop in `FUN_7cb6`).
/// An entrance is the first cell of its code (low 15 bits) in row-major order;
/// if the cell to its right has the same code it is a 2x2 building, which
/// also clears that level's gate cells (bit 15 set).
/// Everything needed to draw animated tiles.
pub(crate) struct Tiles<'a> {
    graphics: &'a Graphics,
    info: &'a [TileInfo],
    anim_start: &'a [u16],
    /// The global animation step, `(tics >> 4) & 3` (FUN_12f2/b4f2): every
    /// animated tile runs the same 4-step clock at its own phase in its group.
    frame: usize,
}

impl Tiles<'_> {
    fn animate(&self, tile: usize) -> usize {
        let start = self.anim_start.get(tile).copied().unwrap_or(tile as u16) as usize;
        let n = self.info.get(start).map_or(1, |t| t.frames.max(1) as usize);
        if n < 2 {
            return tile;
        }
        start + (tile - start + self.frame) % n
    }

    /// Fill the screen with the level's tiles seen from camera (px); black
    /// outside the level.
    fn draw_level(&self, fb: &mut [u8], stride: usize, level: &Level, cam_x: i32, cam_y: i32) {
        let (w, h) = (level.width as i32, level.height as i32);
        for sy in 0..fb.len() / stride {
            let wy = cam_y + sy as i32;
            let cy = wy.div_euclid(TILE as i32);
            let row = &mut fb[sy * stride..(sy + 1) * stride];
            if cy < 0 || cy >= h {
                row.fill(0);
                continue;
            }
            let py = wy.rem_euclid(TILE as i32) as usize;
            for (sx, px) in row.iter_mut().enumerate() {
                let wx = cam_x + sx as i32;
                let cx = wx.div_euclid(TILE as i32);
                *px = if cx < 0 || cx >= w {
                    0
                } else {
                    let index = self.animate(level.tiles[(cy * w + cx) as usize] as usize);
                    self.graphics.tiles.get(index).map_or(0, |t| t[py * TILE + wx.rem_euclid(TILE as i32) as usize])
                };
            }
        }
    }

    /// Draw one (animated) tile opaquely at screen position (x, y).
    fn draw_tile(&self, fb: &mut [u8], stride: usize, tile: usize, x: i32, y: i32) {
        let Some(t) = self.graphics.tiles.get(self.animate(tile)) else { return };
        let height = fb.len() / stride;
        for ty in 0..TILE as i32 {
            for tx in 0..TILE as i32 {
                let (px, py) = (x + tx, y + ty);
                if px >= 0 && py >= 0 && (px as usize) < stride && (py as usize) < height {
                    fb[py as usize * stride + px as usize] = t[(ty * TILE as i32 + tx) as usize];
                }
            }
        }
    }
}

/// `FUN_12f2`: walk the tiles in order; a tile with `frames = n` starts a
/// group of n tiles. Returns each tile's group start.
fn anim_groups(info: &[TileInfo]) -> Vec<u16> {
    let mut start = vec![0u16; info.len()];
    let mut t = 0;
    while t < info.len() {
        let n = (info[t].frames.max(1) as usize).min(info.len() - t);
        for s in &mut start[t..t + n] {
            *s = t as u16;
        }
        t += n;
    }
    start
}

fn mark_done_levels(map: &mut Level, done: &[bool; 17]) {
    let w = map.width;
    let mut first: [Option<(usize, usize, bool)>; 17] = [None; 17];
    for y in 0..map.height {
        let mut x = 0;
        while x < w {
            let code = (map.objects[y * w + x] & 0x7fff) as usize;
            if (1..=16).contains(&code) && first[code].is_none() {
                let wide = x + 1 < w && (map.objects[y * w + x + 1] & 0x7fff) as usize == code;
                first[code] = Some((x, y, wide));
                if wide {
                    x += 1;
                }
            }
            x += 1;
        }
    }
    for (code, entry) in first.iter().enumerate() {
        let Some((x, y, wide)) = *entry else { continue };
        if !done[code] {
            continue;
        }
        if wide && y + 1 < map.height {
            for (i, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                let at = (y + dy) * w + x + dx;
                map.objects[at] = 0;
                map.tiles[at] = 0x4e + i as u16;
            }
        } else {
            map.objects[y * w + x] = 0;
            map.tiles[y * w + x] = 0x4d;
        }
    }
}

/// Copy the 320x200 picture into `view` (`width` wide) at column `x`.
fn copy_into(view: &mut [u8], width: usize, x: usize, picture: &[u8]) {
    for (y, row) in picture.chunks(WIDTH).enumerate() {
        view[y * width + x..y * width + x + WIDTH].copy_from_slice(row);
    }
}

/// Composite a masked sprite onto the framebuffer at screen pixel (x, y).
pub(crate) fn blit_sprite(fb: &mut [u8], sprite: &formats::Sprite, x: i32, y: i32) {
    blit_sprite_in(fb, WIDTH, sprite, x, y);
}

/// [`blit_sprite`] into a buffer `stride` pixels wide.
fn blit_sprite_in(fb: &mut [u8], stride: usize, sprite: &formats::Sprite, x: i32, y: i32) {
    let height = (fb.len() / stride) as i32;
    for row in 0..sprite.height as i32 {
        let dy = y + row;
        if dy < 0 || dy >= height {
            continue;
        }
        for col in 0..sprite.width as i32 {
            let dx = x + col;
            if dx < 0 || dx >= stride as i32 {
                continue;
            }
            let idx = row as usize * sprite.width + col as usize;
            if sprite.mask.get(idx).copied().unwrap_or(true) {
                continue; // transparent pixel keeps the background
            }
            fb[dy as usize * stride + dx as usize] = sprite.pixels[idx];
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

    fn game_file(name: &str) -> Option<Vec<u8>> {
        std::fs::read(format!("{}/../game/{name}", env!("CARGO_MANIFEST_DIR"))).ok()
    }

    #[test]
    fn starts_on_map_then_enters_and_leaves_a_level() {
        if game_file("KEEN1.EXE").is_none() {
            eprintln!("skipping: game/ not present");
            return;
        }
        let mut game = Game::new();
        for name in ["EGAHEAD.CK1", "EGALATCH.CK1", "EGASPRIT.CK1", "KEEN1.EXE", "LEVEL80.CK1", "LEVEL01.CK1"] {
            game.load_file(name, &game_file(name).unwrap());
        }
        game.begin().expect("begin");
        assert!(game.on_map(), "the game opens on the overworld map");
        assert_eq!(game.current_level(), 0);
        assert_eq!(game.lives(), START_LIVES);
        assert!(!game.game_over());

        game.enter_level(1).expect("enter level 1");
        assert!(!game.on_map());
        assert_eq!(game.current_level(), 1);
        game.tick(0); // a level frame renders without panicking
        assert!(game.framebuffer().iter().any(|&i| i != 0));

        game.return_to_map(LevelResult::Done);
        assert!(game.on_map());
        assert_eq!(game.levels_done(), 1, "the finished level is recorded");

        game.restart().expect("restart");
        assert!(game.on_map());
        assert_eq!(game.levels_done(), 0, "restart clears progress");
        assert_eq!(game.lives(), START_LIVES);
    }

    #[test]
    fn render_view_widens_and_blends_without_changing_the_game() {
        if game_file("KEEN1.EXE").is_none() {
            eprintln!("skipping: game/ not present");
            return;
        }
        let mut game = Game::new();
        for name in ["EGAHEAD.CK1", "EGALATCH.CK1", "EGASPRIT.CK1", "KEEN1.EXE", "LEVEL80.CK1", "LEVEL01.CK1"] {
            game.load_file(name, &game_file(name).unwrap());
        }
        game.begin().expect("begin");
        game.enter_level(1).expect("enter level 1");
        game.mode = Mode::Playing;
        game.tick(0);

        // Plain: the view is the framebuffer.
        assert_eq!(game.render_view(0, false, 0.0), WIDTH);
        assert_eq!(game.view(), game.framebuffer());

        // Widescreen: the middle is the original picture, the sides are drawn.
        let extra = 40;
        let width = game.render_view(extra, false, 0.0);
        assert_eq!(width, WIDTH + 2 * extra);
        let view = game.view().to_vec();
        for y in 0..HEIGHT {
            assert_eq!(&view[y * width + extra..y * width + extra + WIDTH], &game.framebuffer()[y * WIDTH..(y + 1) * WIDTH]);
        }
        assert_eq!(game.render_view(10_000, false, 0.0), WIDTH + 2 * MAX_EXTRA, "extra is capped");

        // Smooth: Keen is drawn between his last two positions; the game
        // state is the same whether or not the view blends.
        let mut plain = Game::new();
        for name in ["EGAHEAD.CK1", "EGALATCH.CK1", "EGASPRIT.CK1", "KEEN1.EXE", "LEVEL80.CK1", "LEVEL01.CK1"] {
            plain.load_file(name, &game_file(name).unwrap());
        }
        plain.begin().unwrap();
        plain.enter_level(1).unwrap();
        plain.mode = Mode::Playing;
        plain.tick(0);
        let mut blended_somewhere = false;
        for _ in 0..60 {
            game.tick(input::RIGHT);
            plain.tick(input::RIGHT);
            game.render_view(0, true, 0.5);
            assert_eq!(game.framebuffer(), plain.framebuffer(), "blending never touches the game");
            if game.view() != game.framebuffer() {
                blended_somewhere = true;
            }
            let keen = game.world.as_ref().unwrap().draw_list_slots().into_iter().find(|s| s.0 == 0).unwrap();
            if let Some(prev) = game.prev_draw.iter().find(|s| s.0 == 0) {
                if game.interp_valid {
                    let lo = prev.2.min(keen.2);
                    let hi = prev.2.max(keen.2);
                    assert!(hi - lo <= 32, "Keen moves a few pixels a frame");
                }
            }
        }
        assert!(blended_somewhere, "walking right shows in-between pictures");

        // Front screens keep black sides.
        game.mode = Mode::Boot;
        game.tick(0);
        let width = game.render_view(extra, true, 0.0);
        assert!(game.view().chunks(width).all(|row| row[..extra].iter().all(|&c| c == 0)));
    }

    #[test]
    fn new_game_starts_on_the_map_with_the_original_rules() {
        if game_file("KEEN1.EXE").is_none() {
            eprintln!("skipping: game/ not present");
            return;
        }
        let mut game = Game::new();
        for name in ["EGAHEAD.CK1", "EGALATCH.CK1", "EGASPRIT.CK1", "KEEN1.EXE", "LEVEL80.CK1", "LEVEL03.CK1"] {
            game.load_file(name, &game_file(name).unwrap());
        }
        game.title().expect("title");
        game.tick(input::JUMP); // a key skips the intro to the menu
        (0..60).for_each(|_| game.tick(0));
        assert!(game.on_menu());
        game.tick(input::STATUS); // NEW GAME starts straight away: no difficulty select
        // The menu fades out (24 retraces) and the map in (17), Keens Left on it.
        (0..40).for_each(|_| game.tick(0));
        assert!(game.on_map());
        assert!(game.on_keens_left(), "the Keens Left window opens over the map");
        assert_eq!((game.lives(), game.ammo(), game.score()), (4, 0, 0));
        // It closes on a key, once every key is released.
        game.tick(0);
        game.tick(input::JUMP);
        game.tick(0);
        assert!(!game.on_keens_left());

        // Score: a ship part is worth 10000; every 20000 gives an extra life.
        game.add_score(10_000);
        game.add_score(10_000);
        assert_eq!(game.lives(), 5, "20000 points give an extra life");
        game.add_score(19_999);
        assert_eq!(game.lives(), 5);
        game.add_score(1);
        assert_eq!(game.lives(), 6, "and again at 40000");

        // Dying in level 3 takes back its ship part and returns Keen to the map
        // at the spot he entered from.
        let start = game.world.as_ref().map(|w| (w.keen().x, w.keen().y)).unwrap();
        game.enter_level(3).expect("level 3");
        game.inv.parts[1] = true;
        game.inv.keys[0] = true;
        game.die_to_map();
        assert!(game.on_map());
        assert!(!game.inv.parts[1], "the level's part is lost again");
        assert!(!game.inv.keys[0]);
        assert_eq!(game.lives(), 5);
        assert_eq!(game.levels_done(), 0, "a death does not finish the level");
        let back = game.world.as_ref().map(|w| (w.keen().x, w.keen().y)).unwrap();
        assert_eq!(back, start, "Keen is back where he entered");

        // The game goes on at zero lives and ends below zero.
        game.lives = 0;
        game.enter_level(3).unwrap();
        game.die_to_map();
        assert!(game.game_over());

        // Leaving a level alive with all four parts wins.
        game.restart().unwrap();
        game.enter_level(3).unwrap();
        game.inv.parts = [true; 4];
        game.return_to_map(LevelResult::Done);
        assert!(game.won());
    }

    #[test]
    fn finished_levels_get_done_markers_and_lose_their_gates() {
        let Some(bytes) = game_file("LEVEL80.CK1") else { return };
        let mut map = read_level(&bytes).unwrap();
        let w = map.width;
        // Level 1's building: entrance code 1 with gate cells 0x8001 at (22,39),(22,40).
        assert_eq!(map.objects[39 * w + 22], 0x8001);
        let mut done = [false; 17];
        done[1] = true;
        mark_done_levels(&mut map, &done);
        assert_eq!(map.objects[39 * w + 22], 0, "the gate is gone");
        assert_eq!(map.objects[40 * w + 22], 0);
        assert!(!map.objects.iter().any(|&v| v & 0x7fff == 1), "level 1 can't be entered again");
        assert_eq!(map.tiles[39 * w + 21..39 * w + 23], [0x4e, 0x4f]);
        assert_eq!(map.tiles[40 * w + 21..40 * w + 23], [0x50, 0x51]);
        // Level 7's gate stays until level 7 is done.
        assert_eq!(map.objects[10 * w + 27], 0x8007);
    }

    #[test]
    fn status_screen_opens_and_closes() {
        if game_file("KEEN1.EXE").is_none() {
            eprintln!("skipping: game/ not present");
            return;
        }
        let mut game = Game::new();
        for name in ["EGAHEAD.CK1", "EGALATCH.CK1", "EGASPRIT.CK1", "KEEN1.EXE", "LEVEL80.CK1"] {
            game.load_file(name, &game_file(name).unwrap());
        }
        game.begin().unwrap();
        game.mode = Mode::Playing;
        game.tick(input::STATUS);
        assert!(game.on_status());
        for _ in 0..30 {
            game.tick(0); // let the window zoom open
        }
        assert!(game.on_status());
        game.tick(input::JUMP);
        assert!(!game.on_status(), "any key closes the status screen");
    }

    #[test]
    fn front_end_runs_intro_menu_and_viewers() {
        if game_file("KEEN1.EXE").is_none() {
            return;
        }
        let mut game = Game::new();
        for name in ["EGAHEAD.CK1", "EGALATCH.CK1", "EGASPRIT.CK1", "KEEN1.EXE", "LEVEL80.CK1", "LEVEL90.CK1", "STORYTXT.CK1", "HELPTEXT.CK1"] {
            game.load_file(name, &game_file(name).unwrap());
        }
        let run = |g: &mut Game, bits: u32, n: usize| (0..n).for_each(|_| g.tick(bits));
        game.title().expect("title");
        assert!(game.on_title(), "the intro runs first");
        run(&mut game, 0, 30);
        game.tick(input::JUMP); // a key skips to the menu
        run(&mut game, 0, 60);
        assert!(game.on_menu());
        // Story is the third item.
        for _ in 0..2 {
            game.tick(input::DOWN);
            run(&mut game, 0, 20);
        }
        game.tick(input::STATUS);
        run(&mut game, 0, 60);
        assert!(game.on_viewer(), "Story opens the text viewer");
        game.key_down(Key::Escape);
        run(&mut game, 0, 60);
        assert!(game.on_menu(), "Esc returns to the menu");
        game.key_down(Key::F1);
        game.tick(0);
        assert!(game.on_help(), "F1 opens the help text");
        game.key_down(Key::Escape);
        run(&mut game, 0, 20);
        assert!(game.on_menu());
    }

    fn map_game() -> Option<Game> {
        game_file("KEEN1.EXE")?;
        let mut game = Game::new();
        for name in ["EGAHEAD.CK1", "EGALATCH.CK1", "EGASPRIT.CK1", "KEEN1.EXE", "LEVEL80.CK1", "SOUNDS.CK1"] {
            game.load_file(name, &game_file(name).unwrap());
        }
        game.begin().unwrap();
        game.mode = Mode::Playing;
        Some(game)
    }

    fn all_files_game() -> Option<Game> {
        game_file("KEEN1.EXE")?;
        let mut game = Game::new();
        for e in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../game")).ok()? {
            let e = e.ok()?;
            let name = e.file_name().to_string_lossy().to_uppercase();
            if name.ends_with(".CK1") || name == "KEEN1.EXE" {
                game.load_file(&name, &std::fs::read(e.path()).ok()?);
            }
        }
        Some(game)
    }

    #[test]
    fn the_finale_plays_through_to_the_end_text() {
        let Some(mut game) = all_files_game() else { return };
        game.begin().unwrap();
        game.warp_finale();
        let mut ticks = 0;
        while !game.on_viewer() && ticks < 9000 {
            game.tick(0);
            ticks += 1;
        }
        assert!(game.on_viewer(), "ENDTEXT follows the finale");
        // About 2 minutes, as in the original.
        assert!((7000..8500).contains(&ticks), "finale took {ticks} ticks");
    }

    #[test]
    fn a_ranked_score_takes_a_name_and_writes_the_table() {
        let Some(mut game) = all_files_game() else { return };
        game.begin().unwrap();
        game.score = 123_456;
        game.end_game();
        (0..30).for_each(|_| game.tick(0));
        for c in b"Ada" {
            game.key_down(Key::Char(*c));
            game.tick(0);
        }
        game.key_down(Key::Enter);
        game.tick(0);
        let writes = game.take_writes();
        let (name, bytes) = writes.iter().find(|(n, _)| n == "SCORES.CK1").expect("scores written");
        assert_eq!(name, "SCORES.CK1");
        let table = HighScores::parse(bytes).unwrap();
        assert_eq!((table.entries[0].score, table.entries[0].name.as_str()), (123_456, "ADA"));
    }

    #[test]
    fn map_teleporters_move_keen_between_their_ends() {
        let Some(mut game) = map_game() else { return };
        // Stand on the teleporter at (28,6) and press a button.
        game.world.as_mut().unwrap().place_keen(28 << 12, 6 << 12, 20 << 12, 3 << 12);
        let mut saw_teleport = false;
        for t in 0..400 {
            game.tick(if t < 10 { input::JUMP } else { 0 });
            saw_teleport |= matches!(game.mode, Mode::Teleport { .. });
        }
        assert!(saw_teleport);
        assert!(matches!(game.mode, Mode::Playing));
        let k = game.world.as_ref().unwrap().keen();
        assert_eq!((k.x >> 12, k.y >> 12), (36, 5), "arrives at the other end");
    }

    #[test]
    fn the_ship_shows_its_window_until_a_key() {
        let Some(mut game) = map_game() else { return };
        game.world.as_mut().unwrap().place_keen(11 << 12, 39 << 12, 2 << 12, 34 << 12);
        game.tick(input::JUMP);
        for _ in 0..10 {
            game.tick(input::JUMP);
        }
        assert!(matches!(game.mode, Mode::Ship { .. }));
        game.tick(0);
        for _ in 0..60 {
            game.tick(0);
        }
        assert!(matches!(game.mode, Mode::Ship { .. }), "waits for a key");
        game.tick(input::STATUS);
        game.tick(0);
        assert!(matches!(game.mode, Mode::Playing));
    }

    #[test]
    fn game_text_is_read_from_the_executable() {
        let Some(exe) = game_file("KEEN1.EXE") else { return };
        let t = Strings::find(&formats::unpack_pklite(&exe).unwrap().image);
        // Statue lines are padded to 20 characters (one original line has 21).
        for (_, off, n) in ds::STATUES {
            assert!(t.run(off, n).iter().all(|l| (20..=21).contains(&l.trim_end_matches('\n').len())));
        }
        assert_eq!(t.get(ds::PRESS_ENTER).len(), 12);
        assert_eq!(t.get(ds::SHIP[0]).matches('\n').count(), 6, "message, 5 blank rows");
        assert_eq!(t.get(ds::SHIP[3]).len(), 4);
        assert_eq!(t.run(ds::MENU[0], 7).len(), 7);
        assert!(t.run(ds::MENU[0], 7).iter().all(|l| l.starts_with("   ")), "menu items are indented");
    }

    #[test]
    fn every_level_runs_with_scripted_input() {
        if game_file("KEEN1.EXE").is_none() {
            return;
        }
        let mut game = Game::new();
        let mut names = vec!["EGAHEAD.CK1".to_string(), "EGALATCH.CK1".into(), "EGASPRIT.CK1".into(), "KEEN1.EXE".into(), "LEVEL80.CK1".into(), "SOUNDS.CK1".into()];
        names.extend((1..=16).map(|n| format!("LEVEL{n:02}.CK1")));
        for name in &names {
            game.load_file(name, &game_file(name).unwrap());
        }
        game.begin().unwrap();
        let script = [input::RIGHT, input::RIGHT | input::JUMP, input::LEFT, input::POGO, input::FIRE, 0, input::RIGHT | input::POGO];
        for n in 1..=16u8 {
            game.mode = Mode::Playing;
            game.game_over = false;
            game.lives = 9;
            game.inv.pogo = true;
            game.inv.ammo = 50;
            game.enter_level(n).unwrap();
            for t in 0..400usize {
                game.tick(script[(t / 90) % script.len()]);
                if game.on_map() {
                    break;
                }
            }
        }
        // The map too.
        game.open_map().unwrap();
        game.mode = Mode::Playing;
        for t in 0..600usize {
            game.tick([input::RIGHT, input::DOWN, input::LEFT, input::UP][(t / 200) % 4]);
        }
    }

    #[test]
    fn save_round_trips_through_the_documented_format() {
        if game_file("KEEN1.EXE").is_none() {
            return;
        }
        let mut game = Game::new();
        for name in ["EGAHEAD.CK1", "EGALATCH.CK1", "EGASPRIT.CK1", "KEEN1.EXE", "LEVEL80.CK1", "LEVEL01.CK1"] {
            game.load_file(name, &game_file(name).unwrap());
        }
        game.begin().unwrap();
        // Set a distinctive state.
        game.inv.parts = [true, false, true, false]; // battery + vacuum
        game.inv.pogo = true;
        game.inv.keys = [false, true, false, false];
        game.levels_done[3] = true;
        game.levels_done[7] = true;
        game.lives = 2;
        game.inv.ammo = 9;
        game.score = 12345;

        let bytes = game.save();
        assert_eq!(bytes.len(), 92);
        // Documented offsets: battery@0, vacuum@2, joystick@4, pogo@6, whiskey@8.
        let flag = |o: usize| u16::from_le_bytes([bytes[o], bytes[o + 1]]);
        assert_eq!((flag(0), flag(2), flag(4), flag(6), flag(8)), (1, 1, 0, 1, 0));
        assert_eq!(i32::from_le_bytes([bytes[54], bytes[55], bytes[56], bytes[57]]), 12345);

        let mut restored = Game::new();
        for name in ["EGAHEAD.CK1", "EGALATCH.CK1", "EGASPRIT.CK1", "KEEN1.EXE", "LEVEL80.CK1"] {
            restored.load_file(name, &game_file(name).unwrap());
        }
        restored.load_save(&bytes).unwrap();
        assert!(restored.on_map());
        assert_eq!(restored.parts(), 2);
        assert!(restored.has_pogo());
        assert_eq!(restored.keys(), 1);
        assert_eq!(restored.levels_done(), 2);
        assert_eq!(restored.lives(), 2);
        assert_eq!(restored.ammo(), 9);
        assert_eq!(restored.score(), 12345);
    }

    #[test]
    fn ship_parts_and_pogo_exist_in_the_levels() {
        use formats::{find_tile_info, read_level, unpack_pklite};
        if game_file("KEEN1.EXE").is_none() {
            return;
        }
        let info = find_tile_info(&unpack_pklite(&game_file("KEEN1.EXE").unwrap()).unwrap().image, 611).unwrap();
        let mut seen = std::collections::BTreeSet::new();
        for n in 1..=16 {
            let Some(bytes) = game_file(&format!("LEVEL{n:02}.CK1")) else { continue };
            let level = read_level(&bytes).unwrap();
            for &t in &level.tiles {
                if let Some(ti) = info.get(t as usize) {
                    seen.insert(ti.behaviour);
                }
            }
        }
        // Behaviours 11..=14 are the four ship parts; 16 is the pogo.
        for part in 11..=14 {
            assert!(seen.contains(&part), "ship part behaviour {part} must appear in some level");
        }
        assert!(seen.contains(&16), "the pogo (behaviour 16) must appear in some level");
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
