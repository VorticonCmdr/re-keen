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

pub mod formats;
pub mod world;

use formats::{
    find_tile_info, read_graphics, read_level, read_sounds, unpack_pklite, Graphics, Level, Sound,
    TileInfo,
};
use std::collections::HashMap;
use world::World;

/// One EGA tile is 16x16 pixels.
pub const TILE: usize = 16;

/// Native EGA screen size. The shell scales this buffer; it never shares GPU code.
pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 200;
/// Pixels in one indexed framebuffer.
pub const FRAME: usize = WIDTH * HEIGHT;

/// Lives Keen starts the game with. (Approximate; the original's exact value
/// lives in KEEN1.EXE and can be reverse-engineered later.)
const START_LIVES: i32 = 4;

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

/// What the core is currently doing.
enum Mode {
    /// No level loaded yet; draws the diagnostic test pattern.
    Boot,
    /// The title screen; waits for the start button.
    Title,
    /// The main menu (New Game / Story / Help); Up/Down choose, Space selects.
    Menu,
    /// The difficulty select; Up/Down choose, Space/Jump confirms.
    Difficulty,
    /// The story screen; any key returns to the menu.
    Story,
    /// The help/controls screen; any key returns to the menu.
    Help,
    /// A level is loaded; renders the scrolling tile map.
    Playing,
}

/// The rows of the main menu, in display order.
#[derive(Clone, Copy)]
enum MenuItem {
    NewGame,
    Story,
    Help,
}

impl MenuItem {
    const ALL: [MenuItem; 3] = [MenuItem::NewGame, MenuItem::Story, MenuItem::Help];
    fn label(self) -> &'static str {
        match self {
            MenuItem::NewGame => "NEW GAME",
            MenuItem::Story => "STORY",
            MenuItem::Help => "HELP",
        }
    }
}

/// The three skill levels offered on the menu, after the original. The level
/// geometry is identical; difficulty sets how many lives Keen starts with.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Difficulty {
    Easy,
    Normal,
    Hard,
}

impl Difficulty {
    /// The three menu options, in display order.
    const ALL: [Difficulty; 3] = [Difficulty::Easy, Difficulty::Normal, Difficulty::Hard];

    fn label(self) -> &'static str {
        match self {
            Difficulty::Easy => "EASY",
            Difficulty::Normal => "NORMAL",
            Difficulty::Hard => "HARD",
        }
    }

    /// Starting lives: an easier game grants more second chances.
    fn starting_lives(self) -> i32 {
        match self {
            Difficulty::Easy => 5,
            Difficulty::Normal => 4,
            Difficulty::Hard => 3,
        }
    }
}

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
    /// (0 = none/map), which of levels 1..=16 are finished, and ammo carried
    /// between levels.
    on_map: bool,
    current_level: u8,
    levels_done: [bool; 17],
    carry_ammo: u32,
    /// Inventory carried through the whole game: the four ship parts (joystick,
    /// battery, vacuum, whiskey), raygun, pogo, and the four keycards.
    parts: [bool; 4],
    has_raygun: bool,
    has_pogo: bool,
    keys: [bool; 4],
    won: bool,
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
    /// Chosen skill level (set from the menu).
    difficulty: Difficulty,
    /// Highlighted row on the main menu (0..=2).
    menu_index: usize,
    /// Highlighted row on the difficulty select (0..=2).
    diff_index: usize,
    /// Indexed framebuffer; each byte is a 0..=15 index into [`EGA_PALETTE`].
    framebuffer: Box<[u8; FRAME]>,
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
            carry_ammo: 5,
            parts: [false; 4],
            has_raygun: false,
            has_pogo: false,
            keys: [false; 4],
            won: false,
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
            difficulty: Difficulty::Normal,
            menu_index: 0, // default highlight on NEW GAME
            diff_index: 1, // default highlight on NORMAL

            framebuffer: Box::new([0u8; FRAME]),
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
        self.mode = Mode::Title;
        Ok(())
    }

    pub fn begin(&mut self) -> Result<(), String> {
        self.decode_assets()?;
        self.score = 0;
        self.exit_reached = false;
        self.levels_done = [false; 17];
        self.carry_ammo = 5;
        self.parts = [false; 4];
        self.has_raygun = false;
        self.has_pogo = false;
        self.keys = [false; 4];
        self.won = false;
        self.lives = self.difficulty.starting_lives();
        self.game_over = false;
        self.mode = Mode::Playing;

        if self.open_map().is_err() {
            self.enter_level(1)?;
        }
        Ok(())
    }

    /// Load the overworld map (LEVEL80) and stand Keen on it.
    fn open_map(&mut self) -> Result<(), String> {
        let level = read_level(self.file("LEVEL80.CK1")?).map_err(|e| e.to_string())?;
        let graphics = self.graphics.as_ref().ok_or("graphics not loaded")?;
        let world = World::new_map(&level, graphics);
        self.level = Some(level);
        self.world = Some(world);
        self.on_map = true;
        self.current_level = 0;
        Ok(())
    }

    /// Load level `n` (1..=16) as a platforming level, carrying ammo in.
    fn enter_level(&mut self, n: u8) -> Result<(), String> {
        let name = format!("LEVEL{n:02}.CK1");
        let level = read_level(self.file(&name)?).map_err(|e| e.to_string())?;
        let graphics = self.graphics.as_ref().ok_or("graphics not loaded")?;
        let mut world = World::new(&level, graphics);
        world.set_ammo(self.carry_ammo);
        if self.has_pogo {
            world.grant_pogo();
        }
        self.level = Some(level);
        self.world = Some(world);
        self.on_map = false;
        self.current_level = n;
        self.keys = [false; 4]; // keycards are per-level in Keen 1
        Ok(())
    }

    /// Finish the current level: carry ammo out, mark it done, and return to the
    /// map. When every level is done the whole game is complete.
    fn return_to_map(&mut self) {
        if let Some(w) = self.world.as_ref() {
            self.carry_ammo = w.ammo();
        }
        let n = self.current_level as usize;
        if (1..self.levels_done.len()).contains(&n) {
            self.levels_done[n] = true;
        }
        let _ = self.open_map();
        if self.levels_done[1..=16].iter().all(|&d| d) {
            self.exit_reached = true;
        }
    }

    /// Advance the simulation one fixed step. The shell calls this as real time
    /// accumulates, so behaviour is identical everywhere regardless of frame rate.
    pub fn tick(&mut self, input: u32) {
        let prev = self.input;
        self.input = input;
        self.tick = self.tick.wrapping_add(1);
        match self.mode {
            Mode::Boot => self.draw_test_pattern(),
            Mode::Title => {
                self.draw_title();
                // Space/Jump advances to the main menu.
                if (input & input::JUMP != 0) && (prev & input::JUMP == 0) {
                    self.mode = Mode::Menu;
                }
            }
            Mode::Menu => {
                let rising = |bit: u32| (input & bit != 0) && (prev & bit == 0);
                let n = MenuItem::ALL.len();
                if rising(input::UP) {
                    self.menu_index = (self.menu_index + n - 1) % n;
                }
                if rising(input::DOWN) {
                    self.menu_index = (self.menu_index + 1) % n;
                }
                if rising(input::JUMP) || rising(input::FIRE) {
                    match MenuItem::ALL[self.menu_index] {
                        MenuItem::NewGame => {
                            self.diff_index = self.difficulty as usize;
                            self.mode = Mode::Difficulty;
                        }
                        MenuItem::Story => self.mode = Mode::Story,
                        MenuItem::Help => self.mode = Mode::Help,
                    }
                } else {
                    self.draw_menu();
                }
            }
            Mode::Difficulty => {
                let rising = |bit: u32| (input & bit != 0) && (prev & bit == 0);
                let n = Difficulty::ALL.len();
                if rising(input::UP) {
                    self.diff_index = (self.diff_index + n - 1) % n;
                }
                if rising(input::DOWN) {
                    self.diff_index = (self.diff_index + 1) % n;
                }
                if rising(input::JUMP) || rising(input::FIRE) {
                    self.difficulty = Difficulty::ALL[self.diff_index];
                    let _ = self.begin();
                } else {
                    self.draw_difficulty();
                }
            }
            Mode::Story | Mode::Help => {
                let rising = |bit: u32| (input & bit != 0) && (prev & bit == 0);
                if rising(input::JUMP) || rising(input::FIRE) {
                    self.mode = Mode::Menu;
                } else if matches!(self.mode, Mode::Story) {
                    self.draw_story();
                } else {
                    self.draw_help();
                }
            }
            Mode::Playing => {
                // At game over the world freezes until the shell restarts it.
                if !self.game_over {
                    self.step_world(input);
                    // Hold the camera still during the death leap so Keen is
                    // seen tumbling off the bottom of the frozen view.
                    let dying = self.world.as_ref().is_some_and(|w| w.is_dying());
                    if !dying {
                        self.follow_camera();
                    }
                }
                self.render_level();
            }
        }
    }

    /// Step gameplay and apply what the player touched to the level/score/sound.
    fn step_world(&mut self, input: u32) {
        let keys = self.keys;
        let events;
        {
            let (Some(world), Some(level)) = (self.world.as_mut(), self.level.as_mut()) else {
                return;
            };
            events = world.step(input, level, &self.tileinfo, keys);
            // Remove collected tiles while we hold the level.
            for item in events.picked_up.iter().take(events.picked_count).flatten() {
                level.tiles[item.0] = 0;
            }
            // Clear the tiles of any keycard door that just opened.
            for door in events.opened_doors.iter().take(events.opened_count).flatten() {
                level.tiles[*door] = 0;
            }
        }

        if events.opened_count > 0 {
            self.play_sound("DOOROPENSND");
        }
        if events.jumped {
            self.play_sound("KEENJUMPSND");
        }
        if events.fired {
            self.play_sound("KEENFIRESND");
        }
        if events.hit_enemy {
            self.play_sound("YORPBOPSND");
        } else if events.hit_wall {
            self.play_sound("SHOTHIT");
        }
        if events.death_started {
            self.play_sound("KEENDIESND"); // at the start of the death leap
        }
        if events.died {
            // Fired when the death leap finishes: now the life is lost.
            self.lives -= 1;
            if self.lives <= 0 {
                self.lives = 0;
                self.game_over = true;
            }
        }

        // Apply pickups to score and inventory while still in the level.
        for item in events.picked_up.iter().take(events.picked_count).flatten() {
            let behaviour = item.1;
            self.score += match behaviour {
                6 => 500,
                7 => 100,
                8 => 200,
                9 => 1000,
                10 => 5000,
                _ => 0,
            };
            match behaviour {
                11..=14 => self.parts[(behaviour - 11) as usize] = true, // ship parts
                15 => self.has_raygun = true, // ammo is added in World
                16 => {
                    self.has_pogo = true;
                    if let Some(w) = self.world.as_mut() {
                        w.grant_pogo();
                    }
                }
                18..=21 => self.keys[(behaviour - 18) as usize] = true,
                _ => {}
            }
            self.play_sound(match behaviour {
                6..=10 => "GOTBONUSSND",
                11..=14 => "GOTPARTSND",
                18..=21 => "GETCARDSND",
                _ => "GOTITEMSND",
            });
        }
        // Collecting all four ship parts wins the game.
        if self.parts.iter().all(|&p| p) {
            self.won = true;
        }

        // Screen transitions happen after pickups are banked.
        if events.reached_exit {
            self.play_sound("LVLDONESND");
            self.return_to_map();
        }
        if let Some(n) = events.enter_level {
            self.play_sound("GOINDOORSND");
            let _ = self.enter_level(n); // a missing file just leaves us on the map
        }
    }

    /// Start a named PC-speaker effect, unless a higher-priority one is playing.
    fn play_sound(&mut self, name: &str) {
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

    /// Centre the camera on the player, clamped to the map bounds.
    fn follow_camera(&mut self) {
        let (Some(world), Some(level)) = (self.world.as_ref(), self.level.as_ref()) else { return };
        let p = &world.player;
        let cx = (p.x + p.w / 2.0) as i32 - WIDTH as i32 / 2;
        let cy = (p.y + p.h / 2.0) as i32 - HEIGHT as i32 / 2;
        let max_x = (level.width * TILE).saturating_sub(WIDTH) as i32;
        let max_y = (level.height * TILE).saturating_sub(HEIGHT) as i32;
        self.camera_x = cx.clamp(0, max_x);
        self.camera_y = cy.clamp(0, max_y);
    }

    /// Blit the visible tiles, then composite the player sprite over them.
    fn render_level(&mut self) {
        // Animated tiles cycle through a run of 2 or 4 consecutive frames a few
        // times a second; the map stores the run's base tile.
        let anim = (self.tick / 8) as usize;
        let Game { graphics, level, world, framebuffer, camera_x, camera_y, tileinfo, .. } = self;
        let (Some(graphics), Some(level)) = (graphics.as_ref(), level.as_ref()) else { return };
        let fb = &mut framebuffer[..];
        fb.fill(0);

        let (cam_x, cam_y) = (*camera_x, *camera_y);
        let width = level.width as i32;
        let height = level.height as i32;
        for sy in 0..HEIGHT {
            let world_y = cam_y + sy as i32;
            let cell_y = world_y / TILE as i32;
            if cell_y < 0 || cell_y >= height {
                continue;
            }
            let py = (world_y % TILE as i32) as usize;
            for sx in 0..WIDTH {
                let world_x = cam_x + sx as i32;
                let cell_x = world_x / TILE as i32;
                if cell_x < 0 || cell_x >= width {
                    continue;
                }
                let mut index = level.tiles[(cell_y * width + cell_x) as usize] as usize;
                if let Some(ti) = tileinfo.get(index) {
                    if ti.frames >= 2 {
                        index += anim % ti.frames as usize;
                    }
                }
                let Some(tile) = graphics.tiles.get(index) else { continue };
                let px = (world_x % TILE as i32) as usize;
                fb[sy * WIDTH + sx] = tile[py * TILE + px];
            }
        }

        // Composite enemies, then the player sprite, over the tiles.
        if let Some(world) = world.as_ref() {
            for actor in world.actors() {
                if let Some(sprite) = graphics.sprite(&actor.sprite_name()) {
                    let (sx, sy) = actor.sprite_pos();
                    blit_sprite(fb, sprite, sx as i32 - cam_x, sy as i32 - cam_y);
                }
            }
            if let Some(sprite) = graphics.sprite(&world.sprite_name()) {
                let (sx, sy) = world.sprite_pos();
                blit_sprite(fb, sprite, sx as i32 - cam_x, sy as i32 - cam_y);
            }
            if let Some(sprite) = graphics.sprite("KEENSHOT") {
                for shot in world.shots() {
                    blit_sprite(fb, sprite, shot.x as i32 - 4 - cam_x, shot.y as i32 - 2 - cam_y);
                }
            }
            // Tank bolts: the real TANKSHOT sprite, or a red bar if it is absent.
            let tankshot = graphics.sprite("TANKSHOT");
            for shot in world.enemy_shots() {
                let (bx, by) = (shot.x as i32 - cam_x, shot.y as i32 - cam_y);
                if let Some(sprite) = tankshot {
                    blit_sprite(fb, sprite, bx, by);
                } else {
                    for dy in 0..shot.h as i32 {
                        for dx in 0..shot.w as i32 {
                            let (px, py) = (bx + dx, by + dy);
                            if px >= 0 && py >= 0 && (px as usize) < WIDTH && (py as usize) < HEIGHT {
                                fb[py as usize * WIDTH + px as usize] = 12;
                            }
                        }
                    }
                }
            }
        }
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
        matches!(self.mode, Mode::Title)
    }

    /// Whether the main menu (New Game / Story / Help) is showing.
    pub fn on_menu(&self) -> bool {
        matches!(self.mode, Mode::Menu)
    }

    /// Whether the difficulty select is showing.
    pub fn on_difficulty(&self) -> bool {
        matches!(self.mode, Mode::Difficulty)
    }

    /// Whether the story screen is showing.
    pub fn on_story(&self) -> bool {
        matches!(self.mode, Mode::Story)
    }

    /// Whether the help screen is showing.
    pub fn on_help(&self) -> bool {
        matches!(self.mode, Mode::Help)
    }

    /// The highlighted/chosen difficulty label ("EASY"/"NORMAL"/"HARD").
    pub fn difficulty(&self) -> &'static str {
        let shown = if self.on_difficulty() {
            Difficulty::ALL[self.diff_index]
        } else {
            self.difficulty
        };
        shown.label()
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
        self.parts.iter().filter(|&&p| p).count() as u32
    }

    /// Whether the player owns the pogo stick.
    pub fn has_pogo(&self) -> bool {
        self.has_pogo
    }

    /// Whether the pogo stick is currently bouncing.
    pub fn pogo_active(&self) -> bool {
        !self.on_map && self.world.as_ref().map(|w| w.pogo_active()).unwrap_or(false)
    }

    /// How many keycards are held (reset on each new level).
    pub fn keys(&self) -> u32 {
        self.keys.iter().filter(|&&k| k).count() as u32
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
        // Possession: battery, vacuum, joystick, pogo, whiskey, then four keys.
        p16(&mut b, 0, flag(self.parts[1]));
        p16(&mut b, 2, flag(self.parts[2]));
        p16(&mut b, 4, flag(self.parts[0]));
        p16(&mut b, 6, flag(self.has_pogo));
        p16(&mut b, 8, flag(self.parts[3]));
        for k in 0..4 {
            p16(&mut b, 10 + k * 2, flag(self.keys[k]));
        }
        // Level completion (16 levels).
        for i in 0..16 {
            p16(&mut b, 18 + i * 2, flag(self.levels_done[i + 1]));
        }
        pi16(&mut b, 50, self.lives as i16);
        p16(&mut b, 52, self.ammo() as u16);
        pi32(&mut b, 54, self.score as i32);
        // World-map position (256 units per pixel) when on the map.
        let (mx, my) = if self.on_map {
            self.world.as_ref().map(|w| (w.player.x, w.player.y)).unwrap_or((0.0, 0.0))
        } else {
            (0.0, 0.0)
        };
        pi32(&mut b, 58, (mx * 256.0) as i32);
        pi32(&mut b, 62, (my * 256.0) as i32);
        pi32(&mut b, 66, self.camera_x * 256);
        pi32(&mut b, 70, self.camera_y * 256);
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

        self.parts[1] = r16(bytes, 0) != 0;
        self.parts[2] = r16(bytes, 2) != 0;
        self.parts[0] = r16(bytes, 4) != 0;
        self.has_pogo = r16(bytes, 6) != 0;
        self.parts[3] = r16(bytes, 8) != 0;
        for k in 0..4 {
            self.keys[k] = r16(bytes, 10 + k * 2) != 0;
        }
        for i in 0..16 {
            self.levels_done[i + 1] = r16(bytes, 18 + i * 2) != 0;
        }
        self.lives = ri16(bytes, 50) as i32;
        self.carry_ammo = r16(bytes, 52) as u32;
        self.score = ri32(bytes, 54) as u32;
        self.has_raygun = false; // not represented in the format
        self.won = self.parts.iter().all(|&p| p);
        self.game_over = self.lives <= 0;
        self.exit_reached = self.levels_done[1..=16].iter().all(|&d| d);
        self.mode = Mode::Playing;

        // Resume on the map at the saved position.
        self.open_map()?;
        let mx = ri32(bytes, 58) as f32 / 256.0;
        let my = ri32(bytes, 62) as f32 / 256.0;
        if mx != 0.0 || my != 0.0 {
            if let Some(w) = self.world.as_mut() {
                w.player.x = mx;
                w.player.y = my;
            }
        }
        self.camera_x = ri32(bytes, 66) / 256;
        self.camera_y = ri32(bytes, 70) / 256;
        Ok(())
    }

    /// Remaining raygun ammo (carried between levels).
    pub fn ammo(&self) -> u32 {
        if self.on_map {
            self.carry_ammo
        } else {
            self.world.as_ref().map(|w| w.ammo()).unwrap_or(self.carry_ammo)
        }
    }

    /// Debug: [player_x, player_y, camera_x, camera_y].
    pub fn debug_state(&self) -> Vec<f32> {
        let (px, py) = self
            .world
            .as_ref()
            .map(|w| (w.player.x, w.player.y))
            .unwrap_or((0.0, 0.0));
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
            // Silence on every non-playing screen.
            Mode::Title | Mode::Menu | Mode::Difficulty | Mode::Story | Mode::Help => out.fill(0.0),
            Mode::Playing => self.fill_sfx(out, sample_rate),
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
    fn draw_title(&mut self) {
        // Blue background.
        for b in self.framebuffer.iter_mut() {
            *b = 1;
        }
        let Some(graphics) = self.graphics.as_ref() else { return };
        let fonts = &graphics.fonts;
        let fb: &mut [u8] = &mut self.framebuffer[..];
        let centered = |text: &str, scale: i32| (WIDTH as i32 - text.len() as i32 * 8 * scale) / 2;

        let title = "COMMANDER KEEN";
        draw_text(fb, fonts, centered(title, 2), 36, title, 2, Some(15));
        let sub = "MAROONED ON MARS";
        draw_text(fb, fonts, centered(sub, 1), 64, sub, 1, Some(14));
        let start = "PRESS SPACE TO START";
        draw_text(fb, fonts, centered(start, 1), 112, start, 1, Some(15));
        let keys = "ARROWS MOVE   SPACE JUMP   CTRL FIRE";
        draw_text(fb, fonts, centered(keys, 1), 140, keys, 1, Some(7));
    }

    /// A vertical list of highlighted options with a '>' pointer, shared by the
    /// main menu and the difficulty select.
    fn draw_option_screen(&mut self, header: &str, labels: &[&'static str], index: usize, hint: &str) {
        for b in self.framebuffer.iter_mut() {
            *b = 1; // blue background, like the title
        }
        let Some(graphics) = self.graphics.as_ref() else { return };
        let fonts = &graphics.fonts;
        let fb: &mut [u8] = &mut self.framebuffer[..];
        let centered = |text: &str, scale: i32| (WIDTH as i32 - text.len() as i32 * 8 * scale) / 2;

        let title = "COMMANDER KEEN";
        draw_text(fb, fonts, centered(title, 2), 24, title, 2, Some(15));
        draw_text(fb, fonts, centered(header, 1), 64, header, 1, Some(14));

        for (i, label) in labels.iter().enumerate() {
            let y = 92 + i as i32 * 16;
            let x = centered(label, 1);
            let selected = i == index;
            draw_text(fb, fonts, x, y, label, 1, Some(if selected { 15 } else { 7 }));
            if selected {
                draw_text(fb, fonts, x - 16, y, ">", 1, Some(14));
            }
        }

        draw_text(fb, fonts, centered(hint, 1), 164, hint, 1, Some(7));
    }

    fn draw_menu(&mut self) {
        let labels: Vec<&'static str> = MenuItem::ALL.iter().map(|m| m.label()).collect();
        self.draw_option_screen("MAROONED ON MARS", &labels, self.menu_index, "UP DOWN CHOOSE   SPACE SELECT");
    }

    fn draw_difficulty(&mut self) {
        let labels: Vec<&'static str> = Difficulty::ALL.iter().map(|d| d.label()).collect();
        self.draw_option_screen("SELECT DIFFICULTY", &labels, self.diff_index, "UP DOWN CHOOSE   SPACE START");
    }

    /// Render a full-screen page of centred text lines over the blue backdrop.
    fn draw_page(&mut self, header: &str, lines: &[&str]) {
        for b in self.framebuffer.iter_mut() {
            *b = 1;
        }
        let Some(graphics) = self.graphics.as_ref() else { return };
        let fonts = &graphics.fonts;
        let fb: &mut [u8] = &mut self.framebuffer[..];
        let centered = |text: &str| (WIDTH as i32 - text.len() as i32 * 8) / 2;

        draw_text(fb, fonts, centered(header), 12, header, 1, Some(15));
        let mut y = 34;
        for line in lines {
            draw_text(fb, fonts, centered(line), y, line, 1, Some(14));
            y += 11;
        }
        let back = "PRESS SPACE TO RETURN";
        draw_text(fb, fonts, centered(back), 190, back, 1, Some(7));
    }

    fn draw_story(&mut self) {
        self.draw_page(
            "THE STORY",
            &[
                "BILLY BLAZE, EIGHT-YEAR-OLD",
                "GENIUS, BUILDS A STARSHIP FROM",
                "SOUP CANS AND RUBBER CEMENT,",
                "DONS HIS FOOTBALL HELMET, AND",
                "BECOMES COMMANDER KEEN -",
                "DEFENDER OF THE EARTH.",
                "",
                "WHILE KEEN EXPLORES MARS, THE",
                "VORTICONS STEAL FOUR PARTS OF",
                "HIS SHIP AND HIDE THEM IN THEIR",
                "CITIES. GET ALL FOUR BACK TO",
                "FLY HOME - BEFORE THE SITTER",
                "WAKES UP!",
            ],
        );
    }

    fn draw_help(&mut self) {
        self.draw_page(
            "HOW TO PLAY",
            &[
                "ARROWS    WALK AND CLIMB",
                "SPACE     JUMP",
                "CTRL      FIRE RAYGUN",
                "DOWN+SPACE  POGO - ONCE FOUND",
                "",
                "COLLECT ALL FOUR SHIP PARTS.",
                "GRAB KEYCARDS TO OPEN DOORS.",
                "STUN OR DODGE THE MARTIANS -",
                "THE ROBOTS CANNOT BE HURT.",
                "ON THE MAP, PRESS UP TO ENTER",
                "A CITY.",
            ],
        );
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

/// Composite a masked sprite onto the framebuffer at screen pixel (x, y).
/// Draw `text` with the Keen font at (`x`, `y`), scaled by `scale`. Glyph index
/// 0 is transparent; `color` overrides the glyph colour when given.
fn draw_text(fb: &mut [u8], fonts: &[Vec<u8>], x: i32, y: i32, text: &str, scale: i32, color: Option<u8>) {
    let mut cx = x;
    for ch in text.bytes() {
        if let Some(glyph) = fonts.get(ch as usize) {
            for gy in 0..8usize {
                for gx in 0..8usize {
                    let px = glyph.get(gy * 8 + gx).copied().unwrap_or(0);
                    if px == 0 {
                        continue;
                    }
                    let c = color.unwrap_or(px);
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let ox = cx + gx as i32 * scale + sx;
                            let oy = y + gy as i32 * scale + sy;
                            if ox >= 0 && oy >= 0 && (ox as usize) < WIDTH && (oy as usize) < HEIGHT {
                                fb[oy as usize * WIDTH + ox as usize] = c;
                            }
                        }
                    }
                }
            }
        }
        cx += 8 * scale;
    }
}

fn blit_sprite(fb: &mut [u8], sprite: &formats::Sprite, x: i32, y: i32) {
    for row in 0..sprite.height as i32 {
        let dy = y + row;
        if dy < 0 || dy >= HEIGHT as i32 {
            continue;
        }
        for col in 0..sprite.width as i32 {
            let dx = x + col;
            if dx < 0 || dx >= WIDTH as i32 {
                continue;
            }
            let idx = row as usize * sprite.width + col as usize;
            if sprite.mask.get(idx).copied().unwrap_or(true) {
                continue; // transparent pixel keeps the background
            }
            fb[dy as usize * WIDTH + dx as usize] = sprite.pixels[idx];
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

        game.return_to_map();
        assert!(game.on_map());
        assert_eq!(game.levels_done(), 1, "the finished level is recorded");

        game.restart().expect("restart");
        assert!(game.on_map());
        assert_eq!(game.levels_done(), 0, "restart clears progress");
        assert_eq!(game.lives(), START_LIVES);
    }

    #[test]
    fn menu_picks_difficulty_and_sets_lives() {
        if game_file("KEEN1.EXE").is_none() {
            eprintln!("skipping: game/ not present");
            return;
        }
        let mut game = Game::new();
        for name in ["EGAHEAD.CK1", "EGALATCH.CK1", "EGASPRIT.CK1", "KEEN1.EXE", "LEVEL80.CK1", "LEVEL01.CK1"] {
            game.load_file(name, &game_file(name).unwrap());
        }
        game.title().expect("title");
        assert!(game.on_title());

        // Space opens the main menu (NEW GAME highlighted first).
        game.tick(input::JUMP);
        assert!(game.on_menu(), "Space opens the main menu");
        // Selecting NEW GAME opens the difficulty select (default NORMAL).
        game.tick(0);
        game.tick(input::JUMP);
        assert!(game.on_difficulty(), "NEW GAME opens the difficulty select");
        assert_eq!(game.difficulty(), "NORMAL");

        // Up wraps to EASY; two Downs land on HARD. (A release between presses
        // is needed for the rising-edge detection.)
        game.tick(0);
        game.tick(input::UP);
        assert_eq!(game.difficulty(), "EASY");
        game.tick(0);
        game.tick(input::DOWN);
        game.tick(0);
        game.tick(input::DOWN);
        assert_eq!(game.difficulty(), "HARD");

        // Confirm: the game begins on the map with Hard's three lives.
        game.tick(0);
        game.tick(input::JUMP);
        assert!(game.on_map(), "confirming starts the game");
        assert!(!game.on_difficulty());
        assert_eq!(game.lives(), 3, "Hard starts with three lives");
    }

    #[test]
    fn story_and_help_screens_open_and_return() {
        if game_file("KEEN1.EXE").is_none() {
            eprintln!("skipping: game/ not present");
            return;
        }
        let mut game = Game::new();
        for name in ["EGAHEAD.CK1", "EGALATCH.CK1", "EGASPRIT.CK1", "KEEN1.EXE", "LEVEL80.CK1", "LEVEL01.CK1"] {
            game.load_file(name, &game_file(name).unwrap());
        }
        game.title().expect("title");
        game.tick(input::JUMP); // -> main menu (NEW GAME)
        assert!(game.on_menu());

        // Down to STORY, select it, then return with Space.
        game.tick(0);
        game.tick(input::DOWN);
        game.tick(0);
        game.tick(input::JUMP);
        assert!(game.on_story(), "STORY opens the story screen");
        assert!(game.framebuffer().iter().any(|&i| i != 0 && i != 1), "story text is drawn");
        game.tick(0);
        game.tick(input::JUMP);
        assert!(game.on_menu(), "Space returns from the story to the menu");

        // From STORY (still highlighted), one Down reaches HELP; select it.
        game.tick(0);
        game.tick(input::DOWN);
        game.tick(0);
        game.tick(input::JUMP);
        assert!(game.on_help(), "HELP opens the help screen");
        game.tick(0);
        game.tick(input::FIRE);
        assert!(game.on_menu(), "a key returns from help to the menu");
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
        game.parts = [true, false, true, false]; // joystick + vacuum
        game.has_pogo = true;
        game.keys = [false, true, false, false];
        game.levels_done[3] = true;
        game.levels_done[7] = true;
        game.lives = 2;
        game.carry_ammo = 9;
        game.score = 12345;

        let bytes = game.save();
        assert_eq!(bytes.len(), 92);
        // Documented offsets: joystick@4, pogo@6, battery@0, score@54.
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 1, "joystick flag");
        assert_eq!(u16::from_le_bytes([bytes[6], bytes[7]]), 1, "pogo flag");
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), 0, "no battery");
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
