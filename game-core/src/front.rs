//! The presentation modes around the game (KEEN1.EXE `FUN_9088` and
//! friends): the intro, the attract loop of title, credits and high scores,
//! the main menu, the text viewer, previews, game over with name entry, and
//! the small prompt windows. Coordinates and timings are the original's (see
//! the presentation section of `docs/keen1-re-notes.md`); UI delays count
//! vertical retraces at 70 Hz, game timers PIT tics at 145.65 Hz.

use crate::formats::read_level;
use crate::screens::{decode_picture, ds, ScoreEntry, TextDoc};
use crate::ui::{self, Canvas};
use crate::{input, Game, Key, Mode, Tiles, FRAME};

/// Camera positions (px) of the screens drawn over LEVEL90.
const CAM_INTRO: (i32, i32) = (1664, 32);
const CAM_TITLE: (i32, i32) = (32, 32);
const CAM_CREDITS: (i32, i32) = (1008, 28);
const CAM_SCORES: (i32, i32) = (1344, 32);
const CAM_STORY: (i32, i32) = (672, 32);

/// Bitmap numbers in EGAHEAD's table.
mod bmp {
    pub const TITLE: usize = 0;
    pub const IDLOGO: usize = 1;
    pub const F1HELP: usize = 2;
    pub const HIGHSCOR: usize = 3;
    pub const NAME: usize = 4;
    pub const SCORE: usize = 5;
    pub const PARTS: usize = 6;
    pub const GAMEOVER: usize = 7;
    pub const AN: usize = 8;
    pub const PRESENT: usize = 9;
    pub const APOGEE: usize = 10;
    pub const OFAN: usize = 15;
    pub const PRODUCT: usize = 16;
    pub const IDSOFT: usize = 17;
}

/// An attract-loop page lasts 2400 tics (16.5 s).
const PAGE_TICS: u32 = 2400;

/// Which text file the viewer shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Doc {
    Story,
    Help,
    Previews,
    End,
}

impl Doc {
    pub(crate) fn file(self) -> &'static str {
        match self {
            Doc::Story => "STORYTXT.CK1",
            Doc::Help => "HELPTEXT.CK1",
            Doc::Previews => "PREVIEWS.CK1",
            Doc::End => "ENDTEXT.CK1",
        }
    }

    /// The frame's top and bottom rows.
    fn rows(self) -> (i32, i32) {
        match self {
            Doc::Story => (0, 16),
            Doc::Help => (1, 20),
            Doc::Previews | Doc::End => (0, 22),
        }
    }
}

pub(crate) struct MenuState {
    pub sel: usize,
    /// Cursor offset in pixels while it slides to the next row.
    slide: i32,
    dir: i32,
    /// Retraces since the window started opening (zoom, cursor spin).
    vbls: u32,
    /// Retraces Up/Down has been held after a move (auto-repeat).
    held: u32,
}

impl MenuState {
    pub(crate) fn new() -> MenuState {
        MenuState { sel: 0, slide: 0, dir: 0, vbls: 0, held: 0 }
    }
}

pub(crate) struct GameOverState {
    rank: Option<usize>,
    under: Vec<u8>,
    vbls: u32,
    name: String,
    released: bool,
}

pub(crate) enum Screen {
    Intro { frame: u32, acc: u32 },
    Attract { page: u8, tics: u32 },
    Menu(MenuState),
    Viewer { doc: Doc, first: usize, vbls: u32, acc: u32, under: Option<Vec<u8>>, back: Box<Mode>, exiting: bool },
    Credits,
    Scores { tics: u32, to_title: bool },
    Previews { stage: u8, vbls: u32, picture: Vec<u8> },
    GameOver(GameOverState),
}

/// What a prompt window does with the answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Prompt {
    /// Any key or button closes it.
    Message,
    /// The cheat message; the status screen follows if Space is held.
    Cheat,
    QuitYesNo,
    QuitDosOrTitle,
    Sound,
    SaveWhich,
    SaveExists(u8),
    LoadWhich,
}

pub(crate) struct Popup {
    kind: Prompt,
    w: i32,
    h: i32,
    text: Vec<u8>,
    shift: i32,
    under: Vec<u8>,
    vbls: u32,
    back: Box<Mode>,
}

impl Popup {
    /// Whether the window sits over a level or the map (not a front screen).
    pub(crate) fn over_level(&self) -> bool {
        matches!(*self.back, Mode::Playing)
    }
}

impl Game {
    fn has_key(keys: &[Key], k: Key) -> bool {
        keys.contains(&k)
    }

    /// Any key or button newly pressed.
    fn any_press(input: u32, prev: u32, keys: &[Key]) -> bool {
        input & !prev != 0 || !keys.is_empty()
    }

    fn strings_run(&self, offs: &[u16]) -> Vec<u8> {
        offs.iter().flat_map(|&o| self.strings.bytes(o).to_vec()).collect()
    }

    /// A canvas with no fine scroll (the front screens are tile aligned).
    fn canvas0(&mut self) -> Option<Canvas<'_>> {
        let g = self.graphics.as_ref()?;
        Some(Canvas { fb: &mut self.framebuffer[..], g, shift: 0 })
    }

    pub(crate) fn snapshot(&self) -> Vec<u8> {
        self.framebuffer.to_vec()
    }

    fn restore(&mut self, frame: &[u8]) {
        if frame.len() == FRAME {
            self.framebuffer.copy_from_slice(frame);
        }
    }

    fn level90(&mut self) -> Option<crate::formats::Level> {
        if self.level90.is_none() {
            self.level90 = read_level(self.file("LEVEL90.CK1").ok()?).ok();
        }
        self.level90.clone()
    }

    /// Draw LEVEL90 (or `level`) seen from `cam` (px).
    fn backdrop_of(&mut self, level: &crate::formats::Level, cam: (i32, i32)) {
        let frame = ((self.tics >> 4) & 3) as usize;
        let Game { graphics, framebuffer, tileinfo, anim_start, .. } = self;
        let Some(graphics) = graphics.as_ref() else { return };
        let tiles = Tiles { graphics, info: tileinfo, anim_start, frame };
        tiles.draw_level(&mut framebuffer[..], crate::WIDTH, level, cam.0, cam.1);
    }

    fn backdrop(&mut self, cam: (i32, i32)) {
        match self.level90() {
            Some(level) => self.backdrop_of(&level, cam),
            None => self.framebuffer.fill(1),
        }
    }

    pub(crate) fn draw_title_page(&mut self) {
        self.backdrop(CAM_TITLE);
        let Some(mut c) = self.canvas0() else { return };
        c.bitmap(8, 1, bmp::TITLE);
        c.bitmap(16, 182, bmp::F1HELP);
    }

    fn draw_credits_page(&mut self) {
        self.backdrop(CAM_CREDITS);
        let text = self.strings_run(&ds::CREDITS);
        let Some(mut c) = self.canvas0() else { return };
        c.bitmap(17, 23, bmp::IDLOGO);
        c.print(7, 7, 9, &text, true);
    }

    /// The high-score table (`FUN_9885`) over LEVEL90, with each entry's
    /// parts written into the level's tiles.
    fn draw_scores_page(&mut self) {
        let Some(mut level) = self.level90() else { return };
        let (tx, ty) = (CAM_SCORES.0 / 16, CAM_SCORES.1 / 16);
        for (i, e) in self.scores.entries.iter().enumerate() {
            let row = ty as usize + 4 + i;
            for (k, base) in [0xdd, 0xed, 0xf1, 0xf5].iter().enumerate() {
                let col = tx as usize + 14 + k;
                if e.parts[k] && row < level.height && col < level.width {
                    level.tiles[row * level.width + col] = base + (i % 4) as u16;
                }
            }
        }
        self.backdrop_of(&level, CAM_SCORES);
        let entries = self.scores.entries.clone();
        let Some(mut c) = self.canvas0() else { return };
        c.bitmap(15, 7, bmp::HIGHSCOR);
        c.bitmap(9, 44, bmp::NAME);
        c.bitmap(23, 44, bmp::SCORE);
        c.bitmap(33, 44, bmp::PARTS);
        for (i, e) in entries.iter().enumerate() {
            let row = 8 + 2 * i as i32;
            c.text(9, row, &e.name, true);
            let s = e.score.to_string();
            c.text(29 - s.len() as i32, row, &s, true);
        }
    }

    // --- the front-end screens -------------------------------------------------

    /// Start the title sequence: the intro once per run, then the attract loop.
    pub(crate) fn start_front(&mut self) {
        self.mode = if self.intro_done {
            Mode::Front(Screen::Attract { page: 0, tics: 0 })
        } else {
            self.intro_done = true;
            Mode::Front(Screen::Intro { frame: 0, acc: 0 })
        };
    }

    pub(crate) fn open_menu(&mut self, fade: bool) {
        let menu = Mode::Front(Screen::Menu(MenuState::new()));
        if fade {
            self.fade_to(menu);
        } else {
            self.mode = menu;
        }
    }

    fn open_viewer(&mut self, doc: Doc, back: Mode, under: Option<Vec<u8>>) -> Mode {
        if !self.docs.iter().any(|(d, _)| *d == doc) {
            if let Ok(bytes) = self.file(doc.file()) {
                let t = TextDoc::new(bytes);
                self.docs.push((doc, t));
            }
        }
        Mode::Front(Screen::Viewer { doc, first: 0, vbls: 0, acc: 0, under, back: Box::new(back), exiting: false })
    }

    /// F1 from the title, the menu, the map or a level: the help viewer over
    /// the current screen.
    pub(crate) fn open_help(&mut self, back: Mode) {
        let under = self.snapshot();
        self.mode = self.open_viewer(Doc::Help, back, Some(under));
    }

    /// The ending's text viewer, then the high scores.
    pub(crate) fn open_end_text(&mut self) -> Mode {
        let scores = Mode::Front(Screen::GameOver(self.game_over_state()));
        self.open_viewer(Doc::End, scores, None)
    }

    pub(crate) fn front_tick(&mut self, mut screen: Screen, input: u32, prev: u32, tics: u32, vbls: u32, keys: &[Key]) {
        let press = Self::any_press(input, prev, keys);
        let mut leave_viewer = false;
        if Self::has_key(keys, Key::F1) && matches!(screen, Screen::Attract { .. } | Screen::Menu(_)) {
            self.draw_front(&mut screen);
            self.open_help(Mode::Front(screen));
            return;
        }
        if Self::has_key(keys, Key::F2) && matches!(screen, Screen::Attract { .. } | Screen::Menu(_)) {
            self.draw_front(&mut screen);
            self.open_popup(Prompt::Sound, &[ds::SOUND_YN], 13, 1, 0, Mode::Front(screen));
            return;
        }
        match &mut screen {
            Screen::Intro { frame, acc } => {
                *acc += tics;
                while *acc >= 6 {
                    *acc -= 6;
                    *frame += 1;
                }
                if press {
                    self.draw_front(&mut screen);
                    self.open_menu(true);
                    return;
                }
                if *frame >= 300 {
                    self.draw_front(&mut screen);
                    self.fade_to(Mode::Front(Screen::Attract { page: 0, tics: 0 }));
                    return;
                }
            }
            Screen::Attract { page, tics: t } => {
                *t += tics;
                if press {
                    let on_title = *page == 0;
                    self.draw_front(&mut screen);
                    self.open_menu(!on_title);
                    return;
                }
                if *t >= PAGE_TICS {
                    let next = (*page + 1) % 3;
                    self.draw_front(&mut screen);
                    self.fade_to(Mode::Front(Screen::Attract { page: next, tics: 0 }));
                    return;
                }
            }
            Screen::Menu(m) => {
                if let Some(next) = self.menu_step(m, input, prev, vbls, keys) {
                    self.draw_front(&mut screen);
                    match next {
                        MenuAction::Fade(mode) => self.fade_to(mode),
                        MenuAction::Now(mode) => self.mode = mode,
                        MenuAction::NewGame => {
                            // Fade the menu out, then the map in under Keens Left.
                            let frozen = self.snapshot();
                            if self.begin().is_ok() {
                                let next = std::mem::replace(&mut self.mode, Mode::Boot);
                                self.fade = Some(crate::Fade::Out { frozen, vbls: 0, next: Box::new(next) });
                            }
                        }
                        MenuAction::Popup(kind, offs, w, h) => {
                            // The cursor is erased while a prompt is open.
                            if let (Screen::Menu(m), Some(mut c)) = (&screen, self.graphics.as_ref().map(|g| Canvas { fb: &mut self.framebuffer[..], g, shift: 0 })) {
                                c.glyph(16, 7 + m.sel as i32, b' ');
                            }
                            self.open_popup(kind, &offs, w, h, 0, Mode::Front(screen));
                        }
                    }
                    return;
                }
            }
            Screen::Viewer { doc, first, vbls: v, acc, exiting, .. } => {
                *v += vbls;
                let (top, bottom) = doc.rows();
                let visible = (bottom - top - 1) as usize;
                let lines = self.docs.iter().find(|(d, _)| d == doc).map_or(0, |(_, t)| t.line_count());
                let last = lines.saturating_sub(visible);
                let buttons = input & (input::JUMP | input::POGO | input::FIRE);
                // Esc is a typed key, so it counts even during the first 8 retraces.
                if Self::has_key(keys, Key::Escape) {
                    *exiting = true;
                }
                if *exiting {
                    leave_viewer = buttons == 0;
                } else if *v >= 8 {
                    if buttons & !prev != 0 {
                        *exiting = true;
                    }
                    *acc += vbls;
                    let step = *acc / 2;
                    *acc %= 2;
                    if input & input::DOWN != 0 {
                        *first = (*first + step as usize).min(last);
                    } else if input & input::UP != 0 {
                        *first = first.saturating_sub(step as usize);
                    } else {
                        *acc = 0;
                    }
                    if Self::has_key(keys, Key::PageDown) {
                        *first = (*first + visible - 1).min(last);
                    }
                    if Self::has_key(keys, Key::PageUp) {
                        *first = first.saturating_sub(visible - 1);
                    }
                }
            }
            Screen::Credits => {
                if press {
                    self.draw_front(&mut screen);
                    self.open_menu(true);
                    return;
                }
            }
            Screen::Scores { tics: t, to_title } => {
                *t += tics;
                if press || (*to_title && *t >= PAGE_TICS) {
                    let to_title = *to_title;
                    self.draw_front(&mut screen);
                    if to_title {
                        self.fade_to(Mode::Front(Screen::Attract { page: 0, tics: 0 }));
                    } else {
                        self.open_menu(true);
                    }
                    return;
                }
            }
            Screen::Previews { stage, vbls: v, .. } => {
                *v += vbls;
                if *stage < 2 && *v >= 300 {
                    let next = *stage + 1;
                    self.draw_front(&mut screen);
                    if next == 1 {
                        let picture = self.file("PREVIEW3.CK1").ok().and_then(decode_picture).unwrap_or_default();
                        self.fade_to(Mode::Front(Screen::Previews { stage: 1, vbls: 0, picture }));
                    } else {
                        // The previews text follows without a fade.
                        self.mode = self.open_viewer(Doc::Previews, Mode::Front(Screen::Menu(MenuState::new())), None);
                    }
                    return;
                }
            }
            Screen::GameOver(g) => {
                if let Some(next) = self.game_over_step(g, input, prev, vbls, keys) {
                    self.draw_front(&mut screen);
                    self.fade_to(next);
                    return;
                }
            }
        }
        if leave_viewer {
            let Screen::Viewer { back, under, doc, .. } = screen else { unreachable!() };
            if let Some(u) = under {
                self.restore(&u);
            }
            match *back {
                // Back to the menu or the attract loop with a fade.
                Mode::Front(s @ (Screen::Menu(_) | Screen::Attract { .. })) if doc != Doc::Help => self.fade_to(Mode::Front(s)),
                back @ Mode::Front(Screen::GameOver(_)) => self.fade_to(back),
                other => self.mode = other,
            }
            return;
        }
        self.draw_front(&mut screen);
        self.mode = Mode::Front(screen);
    }


    /// Render a front screen from its state.
    pub(crate) fn draw_front(&mut self, screen: &mut Screen) {
        match screen {
            Screen::Intro { frame, .. } => {
                self.backdrop(CAM_INTRO);
                let frame = *frame as i32;
                let Some(mut c) = self.canvas0() else { return };
                if frame > 30 {
                    let y = 200 - (frame - 30);
                    if y >= 56 {
                        c.bitmap(16, y, bmp::APOGEE);
                    } else {
                        c.bitmap(22, 45, bmp::AN);
                        c.bitmap(16, 55, bmp::APOGEE);
                        c.bitmap(18, 87, bmp::PRESENT);
                        c.bitmap(21, 99, bmp::OFAN);
                        c.bitmap(19, 114, bmp::PRODUCT);
                        c.bitmap(19, 159, bmp::IDSOFT);
                    }
                }
            }
            Screen::Attract { page, .. } => match page {
                0 => self.draw_title_page(),
                1 => self.draw_credits_page(),
                _ => self.draw_scores_page(),
            },
            Screen::Menu(m) => self.draw_menu(m),
            Screen::Viewer { doc, first, under, .. } => {
                match (*doc, under.as_ref()) {
                    (_, Some(u)) => {
                        let u = u.clone();
                        self.restore(&u);
                    }
                    (Doc::Story, None) => self.backdrop(CAM_STORY),
                    _ => self.framebuffer.fill(0),
                }
                let (doc, first) = (*doc, *first);
                let Some(text) = self.docs.iter().find(|(d, _)| *d == doc).map(|(_, t)| t.clone()) else { return };
                let strings = self.strings.clone();
                let (top, bottom) = doc.rows();
                let Some(mut c) = self.canvas0() else { return };
                text.draw(&mut c, &strings, first, top, bottom);
            }
            Screen::Credits => self.draw_credits_page(),
            Screen::Scores { .. } => self.draw_scores_page(),
            Screen::Previews { stage, picture, .. } => {
                if picture.is_empty() && *stage == 0 {
                    *picture = self.file("PREVIEW2.CK1").ok().and_then(decode_picture).unwrap_or_default();
                }
                if picture.len() == FRAME {
                    self.framebuffer.copy_from_slice(picture);
                } else {
                    self.framebuffer.fill(0);
                }
            }
            Screen::GameOver(g) => self.draw_game_over(g),
        }
    }

    // --- the main menu (FUN_92c4) ---------------------------------------------

    fn draw_menu(&mut self, m: &MenuState) {
        self.draw_title_page();
        let text = self.strings_run(&ds::MENU);
        let hint = self.strings_run(&[ds::USE_THE, ds::ARROWS]);
        let Some(mut c) = self.canvas0() else { return };
        if !c.zoom_frame(18, 10, m.vbls as usize) {
            return;
        }
        let (col, row) = c.print(15, 15, 7, &text, false);
        c.print(15, col, row, &hint, false);
        let y = (7 + m.sel as i32) * 8 + m.slide;
        let x = c.col_x(16);
        c.glyph_px(x, y, 9 + ((m.vbls / 6) % 3) as u8);
    }

    fn menu_step(&mut self, m: &mut MenuState, input: u32, prev: u32, vbls: u32, keys: &[Key]) -> Option<MenuAction> {
        m.vbls += vbls;
        if (m.vbls as usize) < ui::zoom_steps(18, 10).len() {
            return None;
        }
        // The cursor slides one pixel per retrace to the next row.
        if m.dir != 0 {
            m.slide += m.dir * vbls as i32;
            if m.slide.abs() >= 8 {
                m.sel = (m.sel as i32 + m.dir) as usize;
                m.slide = 0;
                m.dir = 0;
                m.held = 0;
            }
            return None;
        }
        let up = input & input::UP != 0;
        let down = input & input::DOWN != 0;
        if up || down {
            let fresh = input & !prev & (input::UP | input::DOWN) != 0;
            m.held += vbls;
            if fresh || m.held >= 20 {
                m.held = 0;
                match (up, m.sel) {
                    (true, 0) => m.sel = 6,
                    (false, 6) => m.sel = 0,
                    (true, _) => m.dir = -1,
                    (false, _) => m.dir = 1,
                }
            }
        } else {
            m.held = 0;
        }
        if Self::has_key(keys, Key::Escape) {
            return Some(MenuAction::Popup(Prompt::QuitYesNo, vec![ds::QUIT_YN], 12, 1));
        }
        let select = input & !prev & (input::STATUS | input::JUMP | input::FIRE) != 0 || Self::has_key(keys, Key::Enter);
        if !select {
            return None;
        }
        Some(match m.sel {
            0 => MenuAction::NewGame,
            1 => MenuAction::Popup(Prompt::LoadWhich, ds::LOAD_WHICH.to_vec(), 25, 2),
            2 => {
                let viewer = self.open_viewer(Doc::Story, Mode::Front(Screen::Menu(MenuState::new())), None);
                MenuAction::Fade(viewer)
            }
            3 => MenuAction::Fade(Mode::Front(Screen::Credits)),
            4 => MenuAction::Fade(Mode::Front(Screen::Scores { tics: 0, to_title: false })),
            5 => MenuAction::Fade(Mode::Front(Screen::Previews { stage: 0, vbls: 0, picture: Vec::new() })),
            _ => MenuAction::Fade(Mode::Front(Screen::Attract { page: 0, tics: 0 })),
        })
    }

    // --- game over and name entry (FUN_8b87) -----------------------------------

    pub(crate) fn game_over_state(&self) -> GameOverState {
        GameOverState { rank: self.scores.rank(self.score), under: self.snapshot(), vbls: 0, name: String::new(), released: false }
    }

    /// End the game: the game-over sequence, then the high scores and the title.
    pub(crate) fn end_game(&mut self) {
        self.game_over = true;
        // FUN_8b87 snaps the scroll to whole tiles before drawing.
        self.camera_x &= !15;
        self.camera_y &= !15;
        self.render_level();
        self.mode = Mode::Front(Screen::GameOver(self.game_over_state()));
        self.play_sound("GAMEOVERSND");
    }

    fn game_over_step(&mut self, g: &mut GameOverState, input: u32, prev: u32, vbls: u32, keys: &[Key]) -> Option<Mode> {
        g.vbls += vbls;
        let scores = Mode::Front(Screen::Scores { tics: 0, to_title: true });
        match g.rank {
            None => {
                // Wait for the buttons to be released, then 360 retraces or a key.
                if !g.released {
                    g.released = input & (input::JUMP | input::POGO | input::FIRE) == 0;
                    g.vbls = 0;
                    return None;
                }
                // Not ranked: straight back to the title.
                (g.vbls >= 360 || Self::any_press(input, prev, keys)).then_some(Mode::Front(Screen::Attract { page: 0, tics: 0 }))
            }
            Some(rank) => {
                if (g.vbls as usize) < ui::zoom_steps(32, 13).len() {
                    return None;
                }
                for &k in keys {
                    match k {
                        // The original reads scan codes: letters come out in capitals.
                        Key::Char(c) if (0x20..=0x7a).contains(&c) && g.name.len() < 12 => {
                            g.name.push(c.to_ascii_uppercase() as char)
                        }
                        Key::Backspace => {
                            g.name.pop();
                        }
                        Key::Enter | Key::Escape => {
                            let entry = ScoreEntry { score: self.score, parts: self.inv.parts, extra: [0, 0], name: g.name.clone() };
                            self.scores.insert(rank, entry);
                            let bytes = self.scores.to_bytes();
                            self.write_file("SCORES.CK1", bytes);
                            return Some(scores);
                        }
                        _ => {}
                    }
                }
                None
            }
        }
    }

    fn draw_game_over(&mut self, g: &GameOverState) {
        self.restore(&g.under);
        let (score, parts) = (self.score, self.inv.parts);
        let place = g.rank.map(|r| self.strings.get(ds::PLACES[r]));
        let s = &self.strings;
        let (score_label, congrats, you_got, place_name) =
            (s.get(ds::GAMEOVER_SCORE), s.bytes(ds::CONGRATULATIONS).to_vec(), s.get(ds::YOU_GOT), s.get(ds::PLACE_NAME));
        let (vbls, name) = (g.vbls, g.name.clone());
        let Some(mut c) = self.canvas0() else { return };
        let Some(place) = place else {
            c.bitmap(16, 80, bmp::GAMEOVER);
            return;
        };
        if !c.zoom_frame(32, 13, vbls as usize) {
            return;
        }
        c.bitmap(17, 48, bmp::GAMEOVER);
        let (col, row) = c.print(9, 9, 10, score_label.as_bytes(), false);
        c.print(9, col, row, score.to_string().as_bytes(), false);
        for (i, have) in parts.iter().enumerate() {
            if *have {
                c.tile(20 + 2 * i as i32, 92, 0x1c0 + i);
            }
        }
        let (col, row) = c.print(9, 9, 14, &congrats, false);
        let line = format!("{you_got}{place}{place_name}");
        let (col, row) = c.print(9, col, row, line.as_bytes(), false);
        let (col, row) = c.print(9, col, row, name.as_bytes(), false);
        c.glyph(col, row, 9 + ((vbls / 5) % 4) as u8);
    }

    // --- prompt windows ---------------------------------------------------------

    /// Open a zoom-open window over the current screen showing the strings
    /// at `offs`; `shift` is the fine x scroll it is drawn with.
    pub(crate) fn open_popup(&mut self, kind: Prompt, offs: &[u16], w: i32, h: i32, shift: i32, back: Mode) {
        let text = self.strings_run(offs);
        let under = self.snapshot();
        self.mode = Mode::Popup(Box::new(Popup { kind, w, h, text, shift, under, vbls: 0, back: Box::new(back) }));
    }

    pub(crate) fn popup_tick(&mut self, mut p: Box<Popup>, input: u32, prev: u32, vbls: u32, keys: &[Key]) {
        p.vbls += vbls;
        self.draw_popup(&p);
        let open = p.vbls as usize >= ui::zoom_steps(p.w, p.h).len();
        if !open {
            self.mode = Mode::Popup(p);
            return;
        }
        let ch = keys.iter().find_map(|k| match k {
            Key::Char(c) => Some(c.to_ascii_lowercase()),
            Key::Enter => Some(b'\r'),
            Key::Escape => Some(27),
            _ => None,
        });
        let back = |p: Box<Popup>| *p.back;
        match p.kind {
            Prompt::Message | Prompt::Cheat => {
                if Self::any_press(input, prev, keys) {
                    self.restore(&p.under);
                    let cheat = p.kind == Prompt::Cheat;
                    self.mode = back(p);
                    // FUN_1210 goes on to its Space check: with Space still
                    // held the status screen follows.
                    if cheat && input & input::STATUS != 0 {
                        self.status_ticks = 0;
                        self.mode = Mode::Status;
                    }
                    return;
                }
            }
            Prompt::QuitYesNo | Prompt::Sound | Prompt::QuitDosOrTitle => {
                if let Some(c) = ch {
                    self.restore(&p.under);
                    let kind = p.kind;
                    self.mode = back(p);
                    match (kind, c) {
                        (Prompt::QuitYesNo, b'y') | (Prompt::QuitDosOrTitle, b'd') => self.quit = true,
                        (Prompt::QuitDosOrTitle, b't') => self.end_game(),
                        (Prompt::Sound, b'y') => self.sound_on = true,
                        (Prompt::Sound, b'n') => {
                            self.sound_on = false;
                            self.active_sound = None;
                        }
                        _ => {}
                    }
                    return;
                }
            }
            Prompt::SaveWhich | Prompt::LoadWhich => match ch {
                Some(27) => {
                    self.restore(&p.under);
                    self.mode = back(p);
                    return;
                }
                Some(c @ b'1'..=b'9') => {
                    let n = c - b'0';
                    let name = format!("SAVED{n}.CK1");
                    let existing = self.files.get(&name).map(|b| b.len());
                    let shift = p.shift;
                    self.restore(&p.under);
                    let kind = p.kind;
                    let back_mode = back(p);
                    if kind == Prompt::SaveWhich {
                        if existing.is_some() {
                            self.open_popup(Prompt::SaveExists(n), &ds::SAVE_EXISTS, 20, 3, shift, back_mode);
                        } else {
                            self.save_slot(n, shift, back_mode);
                        }
                    } else {
                        match existing {
                            None => self.open_popup(Prompt::Message, &ds::LOAD_MISSING, 25, 2, shift, back_mode),
                            Some(len) if len != 92 => self.open_popup(Prompt::Message, &ds::LOAD_BAD, 25, 2, shift, back_mode),
                            Some(_) => {
                                let bytes = self.files[&name].clone();
                                if self.load_save(&bytes).is_err() {
                                    self.mode = back_mode;
                                }
                            }
                        }
                    }
                    return;
                }
                _ => {}
            },
            Prompt::SaveExists(n) => match ch {
                Some(b'y') => {
                    let shift = p.shift;
                    self.restore(&p.under);
                    let back_mode = back(p);
                    self.save_slot(n, shift, back_mode);
                    return;
                }
                Some(b'n') => {
                    let shift = p.shift;
                    self.restore(&p.under);
                    let back_mode = back(p);
                    self.open_popup(Prompt::SaveWhich, &ds::SAVE_WHICH, 20, 3, shift, back_mode);
                    return;
                }
                Some(27) => {
                    self.restore(&p.under);
                    self.mode = back(p);
                    return;
                }
                _ => {}
            },
        }
        self.mode = Mode::Popup(p);
    }

    fn save_slot(&mut self, n: u8, shift: i32, back: Mode) {
        let bytes = self.save();
        self.write_file(&format!("SAVED{n}.CK1"), bytes);
        self.open_popup(Prompt::Message, &ds::SAVE_DONE, 29, 3, shift, back);
    }

    fn draw_popup(&mut self, p: &Popup) {
        self.restore(&p.under);
        let Some(g) = self.graphics.as_ref() else { return };
        let mut c = Canvas { fb: &mut self.framebuffer[..], g, shift: p.shift };
        if !c.zoom_frame(p.w, p.h, p.vbls as usize) {
            return;
        }
        let (x1, y1, _, _) = ui::centred(p.w, p.h);
        let (col, row) = c.print(x1 + 1, x1 + 1, y1 + 1, &p.text, false);
        c.glyph(col, row, 9 + ((p.vbls / 5) % 4) as u8);
    }
}

pub(crate) enum MenuAction {
    Fade(Mode),
    #[allow(dead_code)]
    Now(Mode),
    NewGame,
    Popup(Prompt, Vec<u16>, i32, i32),
}
