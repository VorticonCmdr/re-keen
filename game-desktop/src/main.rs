//! Desktop shell for the Commander Keen 1 core.
//!
//! Mirrors the web shell with native I/O: it reads the game files from a
//! directory, drives the same `game_core::Game` at a fixed timestep, presents
//! its software framebuffer in a window (scaled, nearest-neighbour) and feeds
//! its audio samples to the sound device. No game logic lives here — the core
//! owns it, so desktop and web stay pixel-identical.
//!
//! Usage: `game-desktop [GAME_DIR]` (default `game`). The controls are the
//! original's plus a dedicated fire key, C (see `read_input`). The game
//! pauses while the window is in the background. Files the game writes (SCORES.CK1,
//! SAVEDn.CK1) go to `GAME_DIR/saves`, so the original files are never
//! overwritten; `KEEN_SAVE_DIR` picks another directory.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use game_core::{input, Game, Key as GameKey, EGA_PALETTE, HEIGHT, WIDTH};

/// The EGA overscan border around the picture, in pixels.
const BORDER: usize = 8;
const OUT_W: usize = WIDTH + 2 * BORDER;
const OUT_H: usize = HEIGHT + 2 * BORDER;
use minifb::{Key, Scale, Window, WindowOptions};

const TICK: Duration = Duration::from_nanos(1_000_000_000 / 60); // 60 Hz fixed step
const REQUIRED: [&str; 5] =
    ["EGAHEAD.CK1", "EGALATCH.CK1", "EGASPRIT.CK1", "KEEN1.EXE", "LEVEL80.CK1"];

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "game".to_string());
    let dir = PathBuf::from(dir);

    let save_dir = std::env::var_os("KEEN_SAVE_DIR").map(PathBuf::from).unwrap_or_else(|| dir.join("saves"));
    let mut game = Game::new();
    if let Err(e) = load_files(&mut game, &dir, &save_dir) {
        eprintln!("Could not read game files from {} ({e}); showing the test pattern.", dir.display());
    }

    // Headless self-check (no window): run the gameplay path and report, so the
    // native load/begin/tick path can be verified in CI or over a terminal.
    if std::env::var_os("KEEN_HEADLESS").is_some() {
        let _ = game.begin();
        for i in 0..90 {
            game.tick(if i > 30 { input::RIGHT } else { 0 });
        }
        let non_black = game.framebuffer().iter().filter(|&&c| c != 0).count();
        println!("headless: ticked 90 frames, non-black pixels = {non_black}, score = {}", game.score());
        return;
    }

    // Interactive: open on the title screen (Space starts).
    match game.title() {
        Ok(()) => println!("Loaded game from {}", dir.display()),
        Err(e) => eprintln!("Could not start the game ({e}); showing the test pattern."),
    }

    let mut window = Window::new(
        "Commander Keen 1",
        OUT_W,
        OUT_H,
        WindowOptions { scale: Scale::X4, resize: true, ..WindowOptions::default() },
    )
    .expect("failed to open window");
    window.set_target_fps(60);

    // Audio: a lock-protected ring the main loop fills and the device drains.
    let ring = Arc::new(Mutex::new(VecDeque::<f32>::new()));
    let (sample_rate, _stream) = match start_audio(ring.clone()) {
        Ok((sr, stream)) => (sr, Some(stream)),
        Err(e) => {
            eprintln!("Audio unavailable ({e}); continuing without sound.");
            (44_100, None)
        }
    };

    // Scaled RGB buffer handed to the window.
    let mut frame = vec![0u32; OUT_W * OUT_H];
    let mut accumulator = Duration::ZERO;
    let mut last = Instant::now();

    while window.is_open() && !game.quit_requested() {
        let now = Instant::now();
        accumulator += now - last;
        last = now;

        // Typed keys feed menus, prompts, name entry, hotkeys and cheats.
        let shift = window.is_key_down(Key::LeftShift) || window.is_key_down(Key::RightShift);
        for k in window.get_keys_pressed(minifb::KeyRepeat::Yes) {
            if let Some(key) = game_key(k, shift) {
                game.key_down(key);
            }
        }
        for k in window.get_keys_released() {
            if let Some(key) = game_key(k, false) {
                game.key_up(key);
            }
        }

        // Pause while the window is in the background, so the game does not
        // run on without the player (KEEN_NO_PAUSE=1 keeps it running).
        if !window.is_active() && std::env::var_os("KEEN_NO_PAUSE").is_none() {
            accumulator = Duration::ZERO;
            window.update();
            continue;
        }

        let bits = read_input(&window);
        let mut steps = 0;
        while accumulator >= TICK && steps < 8 {
            game.tick(bits);
            accumulator -= TICK;
            steps += 1;
        }
        if accumulator > TICK * 8 {
            accumulator = Duration::ZERO;
        }

        for (name, bytes) in game.take_writes() {
            let path = save_dir.join(&name);
            if let Err(e) = std::fs::create_dir_all(&save_dir).and_then(|_| std::fs::write(&path, bytes)) {
                eprintln!("could not write {}: {e}", path.display());
            }
        }

        // Keep roughly 0.1 s of audio queued ahead.
        top_up_audio(&mut game, &ring, sample_rate);

        // Indexed framebuffer -> 0x00RRGGBB, inside the EGA border (overscan).
        let rgb = |index: u8| {
            let [r, g, b] = EGA_PALETTE[(index & 0x0f) as usize];
            (r as u32) << 16 | (g as u32) << 8 | b as u32
        };
        frame.fill(rgb(game.border()));
        for (y, row) in game.framebuffer().chunks(WIDTH).enumerate() {
            let start = (y + BORDER) * OUT_W + BORDER;
            for (dst, &index) in frame[start..start + WIDTH].iter_mut().zip(row) {
                *dst = rgb(index);
            }
        }
        window
            .update_with_buffer(&frame, OUT_W, OUT_H)
            .expect("failed to present frame");
    }
}

/// Read the required files from `dir` and hand them to the core, then the
/// optional ones (files in `save_dir` win over the originals).
fn load_files(game: &mut Game, dir: &Path, save_dir: &Path) -> std::io::Result<()> {
    for name in REQUIRED {
        let path = find_case_insensitive(dir, name)?;
        let bytes = std::fs::read(path)?;
        game.load_file(name, &bytes);
    }
    // Sound effects and the 16 levels are optional (load whatever is present).
    let mut optional: Vec<String> = [
        "SOUNDS.CK1", "LEVEL81.CK1", "LEVEL90.CK1", "STORYTXT.CK1", "HELPTEXT.CK1", "ENDTEXT.CK1",
        "PREVIEWS.CK1", "PREVIEW2.CK1", "PREVIEW3.CK1", "FINALE.CK1", "SCORES.CK1",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for n in 1..=16 {
        optional.push(format!("LEVEL{n:02}.CK1"));
    }
    for n in 1..=9 {
        optional.push(format!("SAVED{n}.CK1"));
    }
    for name in optional {
        let found = find_case_insensitive(save_dir, &name).or_else(|_| find_case_insensitive(dir, &name));
        if let Ok(path) = found {
            if let Ok(bytes) = std::fs::read(path) {
                game.load_file(&name, &bytes);
            }
        }
    }
    Ok(())
}

/// Find `name` in `dir`, ignoring case (the originals are upper-case, but a
/// user's copy may not be).
fn find_case_insensitive(dir: &Path, name: &str) -> std::io::Result<PathBuf> {
    let exact = dir.join(name);
    if exact.exists() {
        return Ok(exact);
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
            return Ok(entry.path());
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("missing {name}")))
}

/// The typed key for a window key, if the game uses it.
fn game_key(k: Key, shift: bool) -> Option<GameKey> {
    let letter = |c: u8| GameKey::Char(if shift { c.to_ascii_uppercase() } else { c });
    Some(match k {
        Key::Enter | Key::NumPadEnter => GameKey::Enter,
        Key::Escape => GameKey::Escape,
        Key::Backspace => GameKey::Backspace,
        Key::PageUp => GameKey::PageUp,
        Key::PageDown => GameKey::PageDown,
        Key::F1 => GameKey::F1,
        Key::F2 => GameKey::F2,
        Key::F5 => GameKey::F5,
        Key::Space => GameKey::Char(b' '),
        Key::Period => GameKey::Char(b'.'),
        Key::Comma => GameKey::Char(b','),
        Key::Minus => GameKey::Char(b'-'),
        _ => {
            let name = format!("{k:?}");
            match name.as_bytes() {
                [c] if c.is_ascii_alphabetic() => letter(c.to_ascii_lowercase()),
                [b'K', b'e', b'y', d] if d.is_ascii_digit() => GameKey::Char(*d),
                _ => return None,
            }
        }
    })
}

/// Map the keyboard to the shared input bitfield.
fn read_input(window: &Window) -> u32 {
    let mut bits = 0;
    let down = |keys: &[Key]| keys.iter().any(|&k| window.is_key_down(k));
    if down(&[Key::Left, Key::A]) {
        bits |= input::LEFT;
    }
    if down(&[Key::Right, Key::D]) {
        bits |= input::RIGHT;
    }
    if down(&[Key::Up, Key::W]) {
        bits |= input::UP;
    }
    if down(&[Key::Down, Key::S]) {
        bits |= input::DOWN;
    }
    // The original layout: Ctrl jumps, Alt is the pogo, both together fire,
    // Space shows the status screen. Z/X/C are alternatives.
    if down(&[Key::LeftCtrl, Key::RightCtrl, Key::Z]) {
        bits |= input::JUMP;
    }
    if down(&[Key::LeftAlt, Key::RightAlt, Key::X]) {
        bits |= input::POGO;
    }
    if down(&[Key::C]) {
        bits |= input::FIRE;
    }
    if down(&[Key::Space, Key::Enter]) {
        bits |= input::STATUS;
    }
    bits
}

/// Generate audio blocks until about 0.1 s is queued ahead of playback.
fn top_up_audio(game: &mut Game, ring: &Arc<Mutex<VecDeque<f32>>>, sample_rate: u32) {
    let target = sample_rate as usize / 10;
    let queued = ring.lock().map(|q| q.len()).unwrap_or(usize::MAX);
    if queued >= target {
        return;
    }
    let mut block = vec![0.0f32; target - queued];
    game.fill_audio(&mut block, sample_rate);
    if let Ok(mut q) = ring.lock() {
        q.extend(block);
    }
}

/// Open the default output device and stream samples pulled from `ring`.
fn start_audio(
    ring: Arc<Mutex<VecDeque<f32>>>,
) -> Result<(u32, cpal::Stream), Box<dyn std::error::Error>> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("no output device")?;
    let config = device.default_output_config()?;
    let sample_rate = config.sample_rate().0;
    let channels = config.channels() as usize;

    let fill = move |out: &mut [f32]| {
        let mut q = ring.lock().unwrap();
        for frame in out.chunks_mut(channels) {
            let sample = q.pop_front().unwrap_or(0.0);
            for slot in frame.iter_mut() {
                *slot = sample; // same sample on every channel (mono source)
            }
        }
    };

    let err = |e| eprintln!("audio stream error: {e}");
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => device.build_output_stream(
            &config.into(),
            move |data: &mut [f32], _| fill(data),
            err,
            None,
        )?,
        other => return Err(format!("unsupported sample format {other:?}").into()),
    };
    stream.play()?;
    Ok((sample_rate, stream))
}
