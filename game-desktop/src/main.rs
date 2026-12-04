//! Desktop shell for the Commander Keen 1 core.
//!
//! Mirrors the web shell with native I/O: it reads the game files from a
//! directory, drives the same `game_core::Game` at a fixed timestep, presents
//! its software framebuffer in a window (scaled, nearest-neighbour) and feeds
//! its audio samples to the sound device. No game logic lives here — the core
//! owns it, so desktop and web stay pixel-identical.
//!
//! Usage: `game-desktop [GAME_DIR]` (default `game`). Arrow keys move, Space
//! jumps, Esc quits.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use game_core::{input, Game, EGA_PALETTE, HEIGHT, WIDTH};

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

    let mut game = Game::new();
    if let Err(e) = load_files(&mut game, &dir) {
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

    while window.is_open() && !window.is_key_down(Key::Escape) {
        let now = Instant::now();
        accumulator += now - last;
        last = now;

        // Enter restarts once the game is over or won.
        if window.is_key_pressed(Key::Enter, minifb::KeyRepeat::No) && (game.game_over() || game.won()) {
            let _ = game.restart();
        }
        // F2 saves, F3 loads (SAVED0.CK1 in the game directory).
        let save_path = dir.join("SAVED0.CK1");
        if window.is_key_pressed(Key::F2, minifb::KeyRepeat::No) {
            if let Err(e) = std::fs::write(&save_path, game.save()) {
                eprintln!("could not save: {e}");
            } else {
                println!("saved to {}", save_path.display());
            }
        }
        if window.is_key_pressed(Key::F3, minifb::KeyRepeat::No) {
            match std::fs::read(&save_path) {
                Ok(bytes) => {
                    if let Err(e) = game.load_save(&bytes) {
                        eprintln!("could not load: {e}");
                    } else {
                        println!("loaded from {}", save_path.display());
                    }
                }
                Err(e) => eprintln!("no saved game ({e})"),
            }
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

/// Read the five required files from `dir` and hand them to the core.
fn load_files(game: &mut Game, dir: &Path) -> std::io::Result<()> {
    for name in REQUIRED {
        let path = find_case_insensitive(dir, name)?;
        let bytes = std::fs::read(path)?;
        game.load_file(name, &bytes);
    }
    // Sound effects and the 16 levels are optional (load whatever is present).
    let mut optional: Vec<String> = vec!["SOUNDS.CK1".to_string()];
    for n in 1..=16 {
        optional.push(format!("LEVEL{n:02}.CK1"));
    }
    for name in optional {
        if let Ok(path) = find_case_insensitive(dir, &name) {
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
