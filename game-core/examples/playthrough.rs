//! Play the whole game, from the title screen to the ending and the score
//! table, through `Game`'s public API: the calls the web and desktop shells
//! make (`tick` with the input bits, `key_down`/`key_up`).
//!
//! It uses the original's cheats as a player would (G+O+D on the map,
//! C+T+Space in every level) and plans its moves by trying inputs on a copy
//! of the running simulation (`Game::sim`): a beam search towards the next
//! ship part or the exit, guided by distances over the tile grid.
//!
//! ```text
//! cargo run --release -p game-core --example playthrough [GAME_DIR]
//! ```
//! `GAME_DIR` defaults to `game/`. It takes a few minutes and exits non-zero
//! if a level cannot be finished. `KEEN_SHOTS=dir` saves PPM screenshots.

use game_core::formats::{find_tile_info, read_level, unpack_pklite, Level, TileInfo};
use game_core::input;
use game_core::world::{Inventory, Rng, Think, World};
use game_core::{Game, Key, EGA_PALETTE, HEIGHT, WIDTH};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

fn shot(g: &Game, name: &str) {
    let Ok(dir) = std::env::var("KEEN_SHOTS") else { return };
    let mut out = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    for &i in g.framebuffer() {
        out.extend_from_slice(&EGA_PALETTE[(i & 15) as usize]);
    }
    let _ = std::fs::write(format!("{dir}/{name}.ppm"), out);
}

fn keen(g: &Game) -> (i32, i32) {
    let k = g.sim().expect("a world").0.keen();
    (k.x, k.y)
}

fn tic(g: &Game) -> u32 {
    g.sim().map(|s| s.0.tic).unwrap_or(0)
}

/// Hold `keys` together for one tick, then close the window they open.
fn cheat(g: &mut Game, keys: &[char]) {
    let keys: Vec<Key> = keys.iter().map(|c| Key::from_name(&c.to_string()).unwrap()).collect();
    keys.iter().for_each(|&k| g.key_down(k));
    g.tick(0);
    keys.iter().for_each(|&k| g.key_up(k));
    (0..30).for_each(|_| g.tick(0));
    g.tick(input::JUMP);
    (0..10).for_each(|_| g.tick(0));
}

/// The tile grid, in cells of Keen's size: a column and the top one of two rows.
struct Grid<'a> {
    l: &'a Level,
    info: &'a [TileInfo],
}

impl Grid<'_> {
    fn ti(&self, x: i32, y: i32) -> TileInfo {
        if x < 0 || y < 0 || x >= self.l.width as i32 || y >= self.l.height as i32 {
            return TileInfo { frames: 1, behaviour: 0, top: 1, right: 1, bottom: 1, left: 1 };
        }
        let t = self.l.tiles[y as usize * self.l.width + x as usize] as usize;
        self.info.get(t).copied().unwrap_or_default()
    }
    fn beh(&self, x: i32, y: i32) -> i16 {
        self.ti(x, y).behaviour
    }
    /// Keycard doors count as open: the C+T+Space cheat gives every key.
    fn door(&self, x: i32, y: i32) -> bool {
        (2..=5).contains(&self.beh(x, y))
    }
    fn fits(&self, x: i32, y: i32) -> bool {
        let solid = |t: TileInfo| t.top != 0 && t.right != 0 && t.bottom != 0 && t.left != 0;
        x >= 2 && y >= 1 && x < self.l.width as i32 - 2 && y < self.l.height as i32 - 2
            && (0..2).all(|r| self.door(x, y + r) || !solid(self.ti(x, y + r)))
    }
    /// A move by one cell, judged by the tile edges Keen's box crosses.
    fn can_move(&self, x: i32, y: i32, dx: i32, dy: i32) -> bool {
        let (nx, ny) = (x + dx, y + dy);
        self.fits(nx, ny)
            && match (dx, dy) {
                (1, 0) => (0..2).all(|r| self.door(nx, y + r) || self.ti(nx, y + r).left == 0),
                (-1, 0) => (0..2).all(|r| self.door(nx, y + r) || self.ti(nx, y + r).right == 0),
                (0, -1) => self.ti(x, y - 1).bottom == 0,
                _ => self.ti(x, y + 2).top == 0,
            }
    }
    /// Steps from every cell to the nearest goal cell (`i32::MAX`: none).
    fn distances(&self, goal: impl Fn(i32, i32) -> bool) -> Vec<i32> {
        let (w, h) = (self.l.width as i32, self.l.height as i32);
        let mut d = vec![i32::MAX; (w * h) as usize];
        let mut q = VecDeque::new();
        for y in 1..h - 2 {
            for x in 2..w - 2 {
                if self.fits(x, y) && goal(x, y) {
                    d[(y * w + x) as usize] = 0;
                    q.push_back((x, y));
                }
            }
        }
        while let Some((x, y)) = q.pop_front() {
            for (dx, dy) in [(1, 0), (-1, 0), (0, -1), (0, 1)] {
                let (px, py) = (x - dx, y - dy);
                if self.fits(px, py) && d[(py * w + px) as usize] == i32::MAX && self.can_move(px, py, dx, dy) {
                    d[(py * w + px) as usize] = d[(y * w + x) as usize] + 1;
                    q.push_back((px, py));
                }
            }
        }
        d
    }
}

/// Inputs held for three frames; the last taps the pogo on or off.
const ACTIONS: [[u32; 3]; 7] = {
    use game_core::input::{JUMP, LEFT, POGO, RIGHT};
    [[0; 3], [LEFT; 3], [RIGHT; 3], [JUMP; 3], [LEFT | JUMP; 3], [RIGHT | JUMP; 3], [POGO, 0, 0]]
};

/// A copy of the simulation to try inputs on.
#[derive(Clone)]
struct Sim {
    behaviour: Rc<Vec<i16>>,
    w: World,
    l: Level,
    inv: Inventory,
    rng: Rng,
    done: bool,
}

impl Sim {
    fn of(g: &Game, behaviour: &Rc<Vec<i16>>) -> Sim {
        let (w, l, _, inv, rng) = g.sim().expect("a world");
        Sim { behaviour: behaviour.clone(), w: w.clone(), l: l.clone(), inv: inv.clone(), rng: rng.clone(), done: false }
    }
    fn step(&mut self, info: &[TileInfo], bits: u32) {
        let ev = self.w.step(bits, &mut self.l, info, &mut self.inv, &mut self.rng);
        self.done |= ev.result.is_some() || self.w.keen().think == Think::KeenExit;
    }
    /// Lower is better: the distance of Keen's cell, then his offset in it.
    fn score(&self, d: &[i32]) -> i64 {
        if self.done {
            // Leaving with a ship part still in the level is a failure.
            let part_left = self.l.tiles.iter().any(|&t| (11..=14).contains(&self.behaviour[t as usize]));
            return if part_left { i64::MAX / 8 } else { -1_000_000 };
        }
        let width = self.l.width as i32;
        let k = self.w.keen();
        let (cx, cy) = ((k.x + 0x780) >> 12, (k.y + 0x100) >> 12);
        let mut best = i64::MAX / 4;
        // Keen's own cell, or a neighbour (penalised) when his is off the grid.
        for (ox, oy) in [(0, 0), (0, 1), (0, -1), (1, 0), (-1, 0)] {
            let (x, y) = (cx + ox, cy + oy);
            let Some(&v) = (x >= 0 && x < width && y >= 0).then(|| d.get((y * width + x) as usize)).flatten() else { continue };
            if v == i32::MAX {
                continue;
            }
            let off = ((k.x + 0x780) - ((x << 12) + 0x800)).abs() + ((k.y + 0x100) - ((y << 12) + 0x200)).abs();
            let s = v as i64 * 0x1000 + off as i64 / 2;
            if (ox, oy) == (0, 0) {
                return s;
            }
            best = best.min(s + 0x4000);
        }
        best
    }
}

/// Beam search: the first action of the best sequence found.
fn plan(root: Sim, info: &[TileInfo], d: &[i32], depth: usize, width: usize) -> usize {
    let mut beam = vec![(root.score(d), 0usize, root)];
    let mut best = (i64::MAX, 0usize);
    for level in 0..depth {
        let mut next = Vec::new();
        for (_, first, s) in &beam {
            for (ai, a) in ACTIONS.iter().enumerate() {
                let mut c = s.clone();
                for &bits in a {
                    if !c.done {
                        c.step(info, bits);
                    }
                }
                let f = if level == 0 { ai } else { *first };
                let sc = c.score(d);
                if sc < best.0 {
                    best = (sc, f);
                }
                next.push((sc, f, c));
            }
        }
        next.sort_by_key(|e| e.0);
        next.truncate(width);
        beam = next;
    }
    best.1
}

fn play_level(g: &mut Game, n: u8, info: &[TileInfo], behaviour: &Rc<Vec<i16>>) -> Result<usize, String> {
    let (mut frames, mut stuck, mut rnd) = (0usize, (0usize, i64::MAX), 12345u32);
    while !g.on_map() && !g.won() {
        let d = {
            let (_, l, _, _, _) = g.sim().expect("a world");
            let grid = Grid { l, info };
            let part = |x, y| (11..=14).contains(&grid.beh(x, y));
            if l.tiles.iter().any(|&t| (11..=14).contains(&behaviour[t as usize])) {
                grid.distances(|x, y| part(x, y) || part(x, y + 1))
            } else {
                grid.distances(|x, y| grid.beh(x, y) == 17 || grid.beh(x, y + 1) == 17)
            }
        };
        let now = Sim::of(g, behaviour);
        let cur = now.score(&d);
        if cur < stuck.1 - 0x400 {
            stuck = (frames, cur);
        }
        // Look further ahead once progress stalls; random moves as a last resort.
        let mut a = if frames - stuck.0 > 300 { plan(now, info, &d, 24, 80) } else { plan(now, info, &d, 6, 24) };
        if frames - stuck.0 > 1500 {
            rnd = rnd.wrapping_mul(1103515245).wrapping_add(12345);
            a = (rnd >> 16) as usize % ACTIONS.len();
            if frames - stuck.0 > 1800 {
                stuck = (frames, cur);
            }
        }
        // Hold each frame's input until the game has run that frame.
        for &bits in &ACTIONS[a] {
            let t0 = tic(g);
            let mut ticks = 0;
            while !g.on_map() && tic(g) == t0 && ticks < 10 {
                g.tick(bits);
                ticks += 1;
            }
            if ticks == 10 {
                // A window is open (a Yorp statue's message): Enter closes it.
                shot(g, &format!("level-{n:02}-message"));
                for b in [input::STATUS, input::STATUS, 0, 0] {
                    g.tick(b);
                }
            }
            frames += 1;
        }
        if frames > 40_000 {
            shot(g, &format!("level-{n:02}-stuck"));
            return Err(format!("level {n}: no way to the goal found"));
        }
    }
    Ok(frames)
}

fn main() -> Result<(), String> {
    let dir = std::env::args().nth(1).unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/../game").into());
    let mut files = HashMap::new();
    for e in std::fs::read_dir(&dir).map_err(|e| format!("{dir}: {e}"))? {
        let e = e.map_err(|e| e.to_string())?;
        let name = e.file_name().to_string_lossy().to_uppercase();
        // Not the player's saves or score table: start from a clean slate.
        if name == "KEEN1.EXE" || (name.ends_with(".CK1") && !name.starts_with("SAVED") && name != "SCORES.CK1") {
            files.insert(name, std::fs::read(e.path()).map_err(|e| e.to_string())?);
        }
    }
    let mut g = Game::new();
    for (name, bytes) in &files {
        g.load_file(name, bytes);
    }
    let exe = unpack_pklite(files.get("KEEN1.EXE").ok_or("KEEN1.EXE missing")?).map_err(|e| e.to_string())?;
    let info = find_tile_info(&exe.image, 611).ok_or("no tile info in KEEN1.EXE")?;
    let behaviour = Rc::new(info.iter().map(|t| t.behaviour).collect::<Vec<_>>());
    let level = |n: u8| read_level(&files[&format!("LEVEL{n:02}.CK1")]).map_err(|e| e.to_string());
    // Each level's entrance: the first cell with its number on the map.
    let map = level(80)?;
    let entrance = |n: u8| {
        let i = map.objects.iter().position(|&o| o & 0x7fff == n as u16).expect("entrance on the map");
        ((i % map.width) as i32, (i / map.width) as i32)
    };

    // Title, menu, New Game, then close the Keens Left window.
    g.title()?;
    g.tick(input::JUMP);
    (0..60).for_each(|_| g.tick(0));
    g.tick(input::STATUS);
    (0..40).for_each(|_| g.tick(0));
    g.tick(0);
    g.tick(input::JUMP);
    (0..5).for_each(|_| g.tick(0));
    if !g.on_map() {
        return Err("New Game did not reach the map".into());
    }
    shot(&g, "map");
    cheat(&mut g, &['g', 'o', 'd']);

    // Levels with ship parts last: leaving one with all four ends the game.
    let has_part = |n: u8| level(n).map(|l| l.tiles.iter().any(|&t| (11..=14).contains(&behaviour[t as usize])));
    let mut order = Vec::new();
    for part in [false, true] {
        for n in 1..=16 {
            if has_part(n)? == part {
                order.push(n);
            }
        }
    }
    let mut total = 0;
    for &n in &order {
        // God mode walks through everything on the map: straight to the entrance.
        let (ex, ey) = entrance(n);
        let (tx, ty) = (ex << 12, (ey << 12) + 0x800);
        for t in 0.. {
            if !g.on_map() {
                break;
            }
            if t == 5000 {
                return Err(format!("could not enter level {n} from the map"));
            }
            let (x, y) = keen(&g);
            let mut b = 0;
            if x < tx - 0x180 { b |= input::RIGHT } else if x > tx + 0x180 { b |= input::LEFT }
            if y < ty - 0x180 { b |= input::DOWN } else if y > ty + 0x180 { b |= input::UP }
            if b == 0 && t % 2 == 0 {
                b = input::JUMP;
            }
            g.tick(b);
        }
        (0..60).for_each(|_| g.tick(0));
        if g.current_level() != n as u32 {
            return Err(format!("entered level {} instead of {n}", g.current_level()));
        }
        cheat(&mut g, &['c', 't', ' ']);
        let frames = play_level(&mut g, n, &info, &behaviour)?;
        total += frames;
        println!("level {n:2}: {frames:5} frames, parts {}, levels done {:2}, score {}", g.parts(), g.levels_done(), g.score());
        if g.won() {
            break;
        }
        (0..60).for_each(|_| g.tick(0));
    }
    if !g.won() || g.levels_done() != 16 {
        return Err(format!("not won: {} levels, {} parts", g.levels_done(), g.parts()));
    }
    println!("all 16 levels in {total} frames");

    // The finale: a key now and then through its windows, up to the ending text.
    let mut ticks = 0;
    while !g.on_viewer() {
        g.tick(if ticks % 40 == 0 { input::JUMP } else { 0 });
        ticks += 1;
        if ticks % 1500 == 0 {
            shot(&g, &format!("finale-{ticks:05}"));
        }
        if ticks > 20_000 {
            return Err("the finale did not reach the ending text".into());
        }
    }
    println!("finale: ending text after {ticks} ticks");
    shot(&g, "ending-text");
    // Leave it; the score is ranked, so the game asks for a name.
    g.key_down(Key::Escape);
    g.tick(0);
    g.key_up(Key::Escape);
    (0..600).for_each(|_| g.tick(0));
    for c in ['B', 'O', 'T'] {
        let k = Key::from_name(&c.to_string()).unwrap();
        g.key_down(k);
        g.tick(0);
        g.key_up(k);
        g.tick(0);
    }
    g.key_down(Key::Enter);
    g.tick(0);
    g.key_up(Key::Enter);
    (0..120).for_each(|_| g.tick(0));
    shot(&g, "scores");
    let writes = g.take_writes();
    if !writes.iter().any(|w| w.0 == "SCORES.CK1") {
        return Err("no score table written".into());
    }
    println!("high score entered; wrote {}", writes.iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join(", "));
    Ok(())
}
