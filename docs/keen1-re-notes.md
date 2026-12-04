# KEEN1.EXE reverse-engineering notes

Facts recovered from the Commander Keen 1 executable (v1.34, 8/7/91) to make the
Rust port in `game-core` behave like the original. Addresses are `1000:xxxx` for
code and `DS:xxxx` for data (DS = image segment `0x1336`). Strings from the game
are referenced by their `DS:` offset rather than quoted; the port reads them from
the user's `KEEN1.EXE` at runtime.

## Contents

1. [Reproducing the analysis](#reproducing-the-analysis)
2. [Game flow](#game-flow-traced-directly)
3. [Keen in a level and frame timing](#keen-in-a-level-and-frame-timing)
4. [Creatures and projectiles](#creatures-and-projectiles)
5. [Tiles, tile behaviours and the world map](#tiles-tile-behaviours-and-the-world-map)
6. [Presentation: startup, menus, text, scores, finale, sound](#presentation)

## Reproducing the analysis

1. Unpack: `unpack_pklite` (in `game-core/src/formats.rs` and `src/pklite.js`)
   returns the load image. The PKLite trailer after the compressed stream holds
   the relocation table (groups of `count:u8, segment:u16, offsets:u16[count]`,
   ended by count 0) and the original `SS, SP, CS, IP`. For KEEN1.EXE: 17
   relocations, SS:SP `1DD4:0080`, CS:IP `0000:0000`.
2. Rebuild an MZ file from the image plus that table and those registers.
3. Import it into Ghidra (the MZ loader places it at `1000:0000`), analyse, and
   decompile all functions (357) to one text file for searching. A few routines
   reached only through function pointers (Keen's think states, shot spawns)
   need to be disassembled and decompiled separately.
4. Dynamic checks use DOSBox running a scratch copy of the game files.


## Game flow (traced directly)

Executable: `KEEN1.EXE` v1.34 (8/7/91), Borland C++ 1991, PKLite 1.05 packed.
Unpacked entry CS:IP 0000:0000, SS:SP 1DD4:0080, 17 relocations (all pointing at
segments 0x1336 = DS, 0x123B, 0x0E9F). Data segment DS = image segment 0x1336.

#### Top level
- `main` tail (end of `FUN_79da`, after loading the text files):
  `forever { FUN_9088(); FUN_7cb6(); }`, with `FUN_9088` the title/menu side and
  `FUN_7cb6` one complete game.

#### One game (`FUN_7cb6`)
- Loads level 80 (the world map). Unless a game was restored (`a8f4`), Keen's map
  start comes from `FUN_9026` (scan for the start marker). The map camera is
  `keenX - 0x9000` (offset by `-0x7000 + 0x10000`) / `keenY - 0x3000` in 1/256 px.
- Each time the map is (re)entered: `FUN_8110` scans the map info plane for
  level codes 1..255, recording each code's first tile and whether the entrance
  is 2 tiles wide. For every level with `done[level]` (`DS:a90a`, a word per
  level), the entrance code is cleared from the info plane and its tiles are
  replaced: 1 wide gets tile `0x4d`, 2 wide gets `0x4e 0x4f / 0x50 0x51` (2x2).
- Map loop: frame sync, `FUN_a838` (map Keen), `FUN_0c6e` (keys), status screen
  `FUN_0e5a` when `4dd9` is set. It leaves when `7d38` (level entered) becomes
  non-zero or `7d34` (quit) is set.
- Entering a level that is not done: `result = FUN_4bfb(level)`:
  - `0` = Keen died: `lives (a92c) -= 1`, back to the map.
  - `1` = finished: `done[level] = 1`.
  - `2` = `FUN_89c1` (see tiles-map notes).
  After a non-zero result, if all four parts `a8fa a902 a8fc a8fe` are set, the
  finale `FUN_823f` runs and the game ends.
- The game ends when `lives < 0` (so the counter shown is *extra* lives), or on
  quit; it then shows `FUN_8b87` (high-score check/entry).

#### One level (`FUN_4bfb`)
- Resets the object table (Keen is object 0: think `0x38e3`, contact `0x464b`),
  then `FUN_162c(level)` loads the level and spawns from the info plane:
  `1` Yorp `FUN_18c1`, `2` Garg `FUN_1884`, `3` Vorticon `FUN_1816`, `4` Butler
  `FUN_17b8`, `5` Tank `FUN_1754`, `6/7/8/9` `FUN_1961(x, y, dir 0..3)`, `10`
  `FUN_1924`, `255` Keen start (x = tile*0x1000, y = tile*0x1000 + 0x800). Every
  other value (23, 144, LEVEL12's large numbers) is ignored.
- Objects: array `DS:53c6`, stride 54 bytes (0x1b words), count `6c2c`. Word 0 is
  active, word 1 awake, words 2-3 x, words 4-5 y (32-bit, 1/256 px), word 0x19
  think, word 0x1a contact.
- Per frame: a sleeping object wakes once it is within tile window
  `[scrollX-2, scrollX+0x17) x [scrollY-2, scrollY+0xc)`. Each awake object is
  copied to `DS:7fac`, its think runs with `dx/dy (7fc8/7fca)` cleared, the deltas
  are added to its position, and `FUN_2aa7` runs before/after; then `FUN_3494`;
  then every overlapping pair (`FUN_2a29`) calls both contact functions; objects
  draw in reverse order (`FUN_02c9`); `FUN_4378`; effects run (count `7fa2`,
  stride 0x24, function at +0x22); then keys `FUN_0c6e`.
- The scroll follows Keen at `keenX - 0xA000` (160 px), `keenY - 0x5000` (80 px),
  clamped to `[64c2, 64aa]` / `[64c6, 64ae]`.
- The level ends when `7ad8` (result) becomes non-zero, which is returned, or
  when Keen's object goes inactive (death), which returns 0. On death the
  keycards `a904[0..3]` are cleared, and the ship part belonging to that level is
  taken back: level 3 `a902`, level 4 `a8fa`, level 8 `a8fc`, level 16 `a8fe`.

## Keen in a level and frame timing

All addresses are 1000:xxxx (code) or DS:xxxx (DS = 2336). Units: 1 px = 0x100 (256) units, 1 tile = 0x1000.
"tic" = one PIT interrupt (see Timing). Velocities are in **units per tic**.
Some think states were not split out as functions in keen1.c (3c08, 3d1c, 3e97, 40dd, 2765). I decompiled them
separately with a read-only headless script.

---------------------------------------------------------------------------------------------------------------
### 1. Timing model (the most important thing)

* **PIT channel 0 is set to divisor 0x2000** (1000:9978: `out 43,36; out 40,00; out 40,20`) =>
  1193182 / 8192 = **145.65 Hz**. ISR 1000:bd39 increments the 32-bit tick counter **DS:4ea9/4eab**, and chains the
  BIOS 18.2 Hz handler every 8th tick (DS:4ebd counter). It also steps the PC speaker sound (one divisor per tic).
* **FUN_0239 (frame start / frame sync)**: busy-waits until `tics = 4ea9 - 64b6 >= 6`, then clamps `tics` to max 15
  and stores it in **DS:698c = tics for this frame**. 64b6/64b8 = tick count at the previous frame start.
  Also resets the per-frame draw lists (7d50, 7d44, 7d36, pointers 7d3e/7d46/64a6/6c2e).
* **FUN_028d (frame end)**: b4f2 = draw sprites/tiles into back page, set CRTC start address, **wait for vertical
  retrace**, then mark dirty tiles. Because the retrace wait is ~14 ms < 41 ms, on any reasonably fast machine
  (and DOSBox) every frame is **exactly 6 tics = 41.19 ms => 24.27 frames/s**. Slower machines get up to 15 tics.
* Hotkey dialogs (0c6e returns 1) restore 4ea9 and reset 64b6 so no big tic jump after a menu.
* **Movement is scaled by tics, not per frame.** Every think integrates with DS:698c. The integrators have a
  quirk (see 1a) that makes per-frame displacement depend on tics nonlinearly. For the port: use tics = 6 always.

#### 1a. The velocity integrators (exact, verified in disassembly)

Current-object fields: vx = 7fcc, vy = 7fce, dx = 7fc8, dy = 7fca (dx/dy are zeroed by the main loop before think).

```
accel_x(a)        @2c0e:  for i = 1..tics: vx += a; clamp vx to [-0x78, +0x78];  if i != tics: dx += vx
accel_y(lim,a)    @2c53:  for i = 1..tics: vy += a; clamp vy to [-lim, +lim];      if i != tics: dy += vy
gravity()         @2c9e:  for i = 1..tics: vy += 3; clamp vy to [-400, +200];      if i != tics: dy += vy
integrate()       @2ce1:  dx += vx * tics;  dy += vy * tics;  return clip_move()     (@2d0b)
```
So each accel call adds the *intermediate* velocities of tics-1 sub-steps to dx/dy, and then integrate() adds
the *final* velocity times tics again. Per frame (tics = 6) a velocity that went through one accel loop moves
**~11 tics' worth**, through two accel loops (pogo + held jump) **~16 tics' worth**, and through none (e.g. no
horizontal input) only **6 tics' worth**. This is genuine original behaviour and is what makes the numbers below
come out (jump ~3.3 tiles, pogo high ~6.5 tiles). The port must replicate it to match.

Note accel_x always clamps |vx| <= 0x78 (120): any horizontal input instantly caps a faster vx (e.g. after a push).

---------------------------------------------------------------------------------------------------------------
### 2. Object layout / current-object globals

Object array DS:53c6, 0x36 bytes each; object 0 = Keen. Current object copied to DS:7fac (FUN_e5e3) before think
and back after. Field offsets (object +off = current global):

| off | global | meaning |
|----|----|----|
| +00 | 7fac | type / active (0 = free). Keen = 1. Yorp 2, Garg 3, Vorticon 4, Butler 5, Tank 6, chain(?) 8, Keen shot 0xa, enemy (tank) shot 0xb, shot splash 0xd -> 0xe, ice chunk 0xf |
| +02 | 7fae | awake |
| +04 | 7fb0/7fb2 | x (32-bit, units) = **sprite top-left** |
| +08 | 7fb4/7fb6 | y (32-bit) |
| +0c | 7fb8/7fba | box left  = x + sprite.hitbox.left  (inclusive) |
| +10 | 7fbc/7fbe | box top   = y + hitbox.top |
| +14 | 7fc0/7fc2 | box right = x + hitbox.right (inclusive) |
| +18 | 7fc4/7fc6 | box bottom= y + hitbox.bottom (inclusive) |
| +1c | 7fc8 | dx this frame |
| +1e | 7fca | dy this frame |
| +20 | 7fcc | vx (units/tic) |
| +22 | 7fce | vy |
| +24 | 7fd0 | (unused by Keen) |
| +26 | 7fd2 | base sprite (jump/pogo base) |
| +28 | 7fd4 | current sprite number |
| +2a | 7fd6 | state timer (tics) |
| +2c | 7fd8 | aux: jump power / saved vx / "shot fired" flag |
| +2e | 7fda | aux: saved vx during jump wind-up |
| +30 | 7fdc | "riding" counter (only set by 30b0, which has no callers -> always 0 in Keen 1) |
| +32 | 7fde | think fn |
| +34 | 7fe0 | contact fn |

Keen-object direct addresses: 53ca x, 53ce y, 53d2 left, 53d6 top, 53da right, 53de bottom, 53e2 dx, 53e4 dy,
53e6 vx, 53e8 vy, 53ee sprite, 53f0 timer, 53f2 aux, 53f8 think, 53fa contact.

Other Keen globals: **6ec4 = facing** (last nonzero vx; sign used; = 1 at level start), a92e ammo, a900 has-pogo,
a92c lives, a904/a906/a908/a90a keycards (yellow/red/green/blue order per behaviour 0x12..0x15),
a8fa/a902/a8fc/a8fe ship parts, 6c22 god mode (G+O+D toggles, FUN_1210), 7d52 = second "no death" flag
(only ever cleared, no writer found), 7d54 = "standing on a usable switch tile", 7fa4/7fa6 its tile coords,
7ad8 = level-exit code (1 done, 2 = behaviour 0x18, 3 = Tantalus switch), 7d48/7d4a & 7d4c/7d4e scroll x/y.

#### Per-sprite hitbox (from EGAHEAD sprite table, 32-byte entry per shift; FUN_2aa7)
2aa7 picks entry `sprite*4 + ((x >> 9) & 3)` (4 pre-shifted copies, 2 px apart) and copies 0x20 bytes to DS:8098;
8098 width/8, 809a height, 80a0..80a6 = hitbox left, top, right, bottom in units (all 4 shifts are identical
in this data). Box is rebuilt before and after every think, so the box follows the *current sprite*.

| sprites | hitbox (px, inclusive) |
|---|---|
| 0x00-0x15 walk/jump/shoot, 0x1c-0x1f frozen | left 4, top 1, right 11, bottom 23 -> 8 px wide, 23 px tall |
| 0x18-0x1b pogo | left 4, **top 0**, right 11, bottom 23 |
| 0x16-0x17 KEENISDEAD | 4, 4, 11, 15 (16x16 sprite) |
| 0x6c KEENSHOT | 0, 0, 15, 7 |

Keen spawn (162c, info code 0xff): x = tx<<12, y = (ty<<12) + 0x800 (8 px down). Bottom = y+0x1700 -> feet on top
of row ty+2.

---------------------------------------------------------------------------------------------------------------
### 3. Input (FUN_5ace / 5638 keyboard)

5ace returns {dir, b1, b2} (3 words) copied to **7d56 dir, 7d58 button1, 7d5a button2** once per frame, at the top
of the frame (main loop, after 0239). After the frame **7d56..5a are copied to 7d5c..60 (previous)**.
Demo playback/record packs this as bit0 = b1, bit1 = b2, bits2-5 = dir.

* Default keys (1000:5778): arrows up 0x48, right 0x4d, down 0x50, left 0x4b; diagonals PgUp 0x49 (NE),
  PgDn 0x51 (SE), End 0x4f (SW), Home 0x47 (NW). **button1 = 0x1d Ctrl (JUMP), button2 = 0x38 Alt (POGO)**
  (DS:8016/8017). Key state array DS:4da0[scancode].
* dir: 0 N, 1 NE, 2 E, 3 SE, 4 S, 5 SW, 6 W, 7 NW, **8 = none**. Two arrows combine (Left+Up = 7).
  Keen code only looks at "right-ish" (1,2,3) / "left-ish" (5,6,7) / exactly 8. **Pure up (0) or down (4) is
  neither: no acceleration and also no friction** (Keen keeps sliding while holding Up/Down).
* **Fire = both buttons**: on ground/in air needs b1 && b2 && !prev_b1 && !prev_b2 (both newly pressed this
  frame); during jump wind-up, pogo and pogo-ground just b1 && b2 held.
* Jump uses b1 **held** (level, not edge) -> holding Ctrl re-jumps immediately on every landing.
* Pogo uses b2 **edge** (b2 && !prev_b2): toggles on/off. Without the pogo stick, b2 on the ground still zeroes
  vx (Keen stops dead) and does nothing else. On a switch tile, b2 = "use" (FUN_364e) instead.
* The pogo-air think (3f4f) calls 5ace again itself and overwrites 7d56..5a (harmless double read; ignore).
* Other keys: Space = status screen; C+T+Space = item cheat (pogo, 100 ammo, keys, +life?); G+O+D god mode;
  F1..F5 / Esc dialogs (0c6e).

---------------------------------------------------------------------------------------------------------------
### 4. Main loop per frame (FUN_4bfb), relevant order

```
0239 (wait >=6 tics; tics=min(elapsed,15))
input -> 7d56/58/5a
for each active object i (Keen first):
    copy to 7fac
    if asleep: wake if tile pos within screen-2..+0x17 / -2..+0xc, then do the update below
    else if i != 0 and FUN_3312(): (removed/slept) skip
    update: 2aa7 (box from sprite+pos); dx=dy=0; think(); x+=dx; y+=dy; 2aa7
    copy back
3494 scroll (uses Keen's dx/dy)
pairwise contact: i<j, both active+awake, boxes overlap inclusive (2a29) -> contact_i(i,j), contact_j(j,i)
draw objects in reverse order (Keen drawn last = on top)
4378 Keen tile interactions (behaviour array)
effects array update; 028d page flip + vsync; prev input = input; 1210 cheats/status; 0c6e hotkeys
end if 7ad8 != 0 or Keen object inactive (53c6 == 0)
```
FUN_3312 (non-Keen objects): outside level (x > (W-2)<<12, x < 0, y > H<<12) -> deleted; y < 0 -> y = 0;
tile pos outside [scrX-8, scrX+0x1c] x [scrY-8, scrY+0x12] -> type < 9 goes to sleep, type >= 9 (shots,
splashes) deleted. scrX/scrY = 64ce/698a = scroll >> 12.

---------------------------------------------------------------------------------------------------------------
### 5. Tile collision (FUN_2d0b `clip_move`, called from integrate)

Tileinfo arrays (word per tile, 611 tiles, stride 0x4c6): DS:00aa anim frames, **0570 behaviour, 0a36 top,
0efc right, 13c2 bottom, 1888 left**. Map plane: far ptr 7ac0, width 7a80.

```
clamp dx, dy to [-0xf00, +0xf00]     (15 px; <1 tile so only one new row/col can be entered)
-- vertical first --
top += dy; bottom += dy; cols = left>>12 .. right>>12
if dy > 0 and (bottom>>12) != ((bottom-dy)>>12):         # entered a new row
    for c in cols: if TOP[tile(c, bottom>>12)] != 0:
        vy = 0; d = (bottom+1) & 0xfff; dy -= d; top -= d; bottom -= d   # bottom = row*0x1000 - 1
        result |= 2 (landed); break
if dy < 0 and (top>>12) != ((top-dy)>>12):
    for c in cols: if BOTTOM[tile(c, top>>12)] != 0:
        vy = 0; d = 0x1000 - (top & 0xfff); dy += d; ...      # top = (row+1)*0x1000
        result |= 8 (ceiling); break
-- then horizontal, using the corrected vertical box --
left += dx; right += dx; rows = top>>12 .. bottom>>12
if dx > 0 and right entered a new column:
    for r in rows: if LEFT[tile(right>>12, r)] != 0: vx = 0; snap right = col*0x1000-1; dx adjusted; return result|4
if dx < 0 and left entered a new column:
    for r in rows: if RIGHT[tile(left>>12, r)] != 0: vx = 0; snap left = (col+1)*0x1000; return result|1
return result
```
* Only the *newly entered* row/column is tested, so a tile with only a TOP flag is a one-way platform, and an
  object already overlapping a solid tile is not pushed out.
* Return bits: **1 wall on left, 2 landed, 4 wall on right, 8 ceiling**.
* No out-of-map test (levels have solid borders, plus FUN_33e1 clamps Keen, see 6.9).
* Being "on the ground" = gravity pushes Keen into the floor row every frame and bit 2 comes back. There is no
  separate on-ground flag.
* Floor type (38e3 only): scan TOP[] of the row *below* the box bottom ((bottom>>12)+1) over cols
  left>>12..right>>12; start at 1, any value > 1 replaces it (last one wins): **1 normal, 2 slippery (no friction),
  3 ice (forced slide)**.

---------------------------------------------------------------------------------------------------------------
### 6. Keen's think states (7fde)

Sprite numbers: 0-3 KEENWALKR1-4, 4-7 KEENWALKL1-4, 8-0xd KEENJUMPR1-6, 0xe-0x13 KEENJUMPL1-6, 0x14 KEENSHOOTR,
0x15 KEENSHOOTL, 0x16/0x17 KEENISDEAD1/2, 0x18/0x19 KEENPOGOR1/2, 0x1a/0x1b KEENPOGOL1/2, 0x1c/0x1d KEENSICLE1/2,
0x1f KEENMELT.
Sound numbers: FUN_bc95(n) plays SOUNDS.CK1 directory entry n = **port sound id n-1**: 4 KEENWALKSND,
0x1e KEENWLK2SND, 5 KEENBLOKSND, 6 KEENJUMPSND, 7 KEENLANDSND, 8 KEENDIESND, 9 GOTBONUSSND, 0xa GOTITEMSND,
0xb GOTPARTSND, 0xc KEENFIRESND, 0xf LVLDONESND, 0x15 BUMPHEADSND, 0x19 CLICKSND, 0x1b PLUMMETSND,
0x1d YORPBUMPSND, 0x1f YORPBOPSND, 0x20 GETCARDSND, 0x24 GUNCLICK, 0x25 SHOTHIT, 0x28 keencicle.
`anim16 = (4ea9 >> 4)` = global tick counter / 16 (changes every 16 tics = every 2.67 frames).

Helpers used below: `start_windup()` = { 7fda = vx; vx = 0; 7fd8 = 0; 7fd6 = 0; 7fd2 = facing<0 ? 0xe : 8;
think = 3c08 }. `start_shoot()` = { dx = 0; 7fd8 = 0; 7fd6 = 0; think = 3e97; sprite = facing<=0 ? 0x15 : 0x14 }.
`fric(n)` = if vx>0 { accel_x(-n); if vx<0 vx=0 } else if vx<0 { accel_x(+n); if vx>0 vx=0 }.
`steer(n)` = dir in {1,2,3}: accel_x(+n), if vx<0 then dir=8;  dir in {5,6,7}: accel_x(-n), if vx>0 then dir=8.
(So pushing against your motion = +n accel plus the friction step when friction applies.)

#### 6.1 Ground / walk — 38e3 (initial state)
```
floor = (riding ? 1 : floor_type())
if b1: start_windup()                          # NOTE: rest of this function still runs this frame
if floor < 3: steer(2)                         # 2 units/tic^2
if floor == 1 and dir == 8: fric(3)            # 3 units/tic^2; slippery (2) has no friction
if floor == 3: if facing>0 vx = +0xb4 elif facing<0 vx = -0xb4   # ice: 180 units/tic, no control
sprite: vx==0 -> (facing<0 ? 4 : 0)
        vx<0  -> 4 + (floor<3 ? anim16&3 : 0);   vx>0 -> 0 + (floor<3 ? anim16&3 : 0);   facing = vx
if vx != 0 and (anim16&1) and floor<3: sound (anim16>>1 & 1) ? KEENWLK2SND : KEENWALKSND
gravity(); bits = integrate(); clamp_to_level()               # 33e1
if bits & (1|4) and (anim16 & 1): KEENBLOKSND
if !(bits & 2) and !riding: think = 3d1c (air); PLUMMETSND; return     # walked off a ledge
if b1: start_windup()                          # again: 7fda = the vx after this frame's accel (see note)
if b2 && !prev_b2:
    if on_switch(7d54): use_switch (364e)
    else: 7fd6 = 0; 7fd8 = vx; vx = 0; if has_pogo: think = 40dd
if b1 && b2 && !prev_b1 && !prev_b2: start_shoot()
if riding: riding--
```
Note on jumping from a run: the first start_windup zeroes vx, the steer then re-accelerates from 0 for this
frame, and the second start_windup stores that small value (<= 12) in 7fda. **Run-up momentum is discarded**;
the jump's horizontal speed is built during the wind-up (6.2).

Walk numbers (tics = 6): accel 2/tic -> vx after n frames = 12n, max 0x78 = 120 units/tic reached after 10
frames (60 tics). Per-frame dx while accelerating = 11*12n - 30 (frame1 102 units = 0.40 px ... ) and at top
speed **dx = 11*120 = 1320 units = 5.16 px/frame (~125 px/s)**. Release on normal floor: friction 3/tic stops
from 120 in 40 tics (~7 frames). Ice (3): constant 180 * 6 = 1080 units = 4.22 px/frame (no accel loop).
Walk animation: frame = anim16 & 3 (each frame shown 16 tics; full cycle 64 tics = 0.44 s); standing = WALK1.

#### 6.2 Jump wind-up — 3c08
```
sprite = 7fd2 + 7fd6/6                      # JUMP1..JUMP6 over 36 tics
if !b1: if 7fd6 < 12: 7fd6 = 24 - 7fd6       # released early: skip ahead
else:   7fd8 += 6*tics                       # jump power
steer-like on 7fda: right-ish 7fda += 2*tics (max +0x78); left-ish 7fda -= 2*tics (min -0x78)   # no dir-8 friction
vx = 0
7fd6 += tics
if 7fd6 > 35: think = 3d1c; vy -= 7fd8; vx = 7fda; KEENJUMPSND      # take-off
gravity(); integrate(); clamp_to_level()
if b1 && b2: start_shoot()                   # (no edge test here)
```
With tics = 6 the wind-up lasts **6 frames (7fd6 = 0,6,...,30)**, Keen stands still in JUMP1..6.
Jump power = 36 per frame Ctrl is held during the wind-up -> **max 216 (0xd8)** => take-off vy = -216 units/tic
(-0.84 px/tic). Tap (released before the first wind-up frame): power 0, wind-up shortened to 2 frames (7fd6 0->24->30->36),
Keen does not leave the ground. Released after 1 frame: power 36 (7fd6 0->6, then 6->18->24, 24->30, 30->36:
4 frames).
Peak heights (simulated with the exact integrator, tics = 6):

| power | peak | air frames |
|---|---|---|
| 36 | 1.1 px | 4 |
| 72 | 5.3 px | 8 |
| 108 | 12.7 px | 12 |
| 144 | 23.1 px | 16 |
| 180 | 36.6 px | 20 |
| **216 (full)** | **53.2 px = 3.32 tiles** | **24 (12 up, ~12 down)** |

Take-off vx: up to 12 (from the frame jump was pressed) + 12 per wind-up frame with direction held, clamped 120.

#### 6.3 In the air — 3d1c (jumping or falling, not pogo)
```
steer(2)                                      # same accel as ground
if dir == 8: fric(1)                          # air friction 1/tic only when no direction
sprite = facing<=0 ? 0x13 : 0x0d              # JUMPL6 / JUMPR6 for the whole flight (up AND down)
if vx: facing = vx
gravity(); bits = integrate()
if bits & (1|4) and (anim16&1): KEENBLOKSND
if bits & 2: think = 38e3; KEENLANDSND; return
if bits & 8: BUMPHEADSND
clamp_to_level()
if b2 && !prev_b2: on_switch ? use_switch : (has_pogo ? think = 3f4f : nothing)   # mount pogo in mid-air, keeps vy
if b1 && b2 && !prev_b1 && !prev_b2: start_shoot()
```
Gravity: +3 units/tic^2, terminal fall **vy = +200 units/tic**, so falling at terminal speed moves
11*200 = 2200 units = **8.6 px/frame** (clip clamp is 15 px). Upward vy floor is -400.

#### 6.4 Pogo, in the air — 3f4f
```
(re-reads input)
steer(1)                                      # half the air control; NO friction on pogo
if b1 && vy < 0: accel_y(200, -1)             # holding JUMP while rising: -1/tic (net gravity +2) AND an extra
                                              #   set of intermediate dy terms (see 1a) -> much higher bounce
if god_mode && b1: vy = -200                  # god-mode flying
if vx: facing = vx
7fd2 = facing<0 ? 0x1a : 0x18; sprite = 7fd2  # POGOL1 / POGOR1 (stick extended)
gravity(); bits = integrate()
if bits & (1|4) and (anim16&1): KEENBLOKSND
if bits & 2: think = 40dd; 7fd6 = 0; 7fd8 = vx; vx = 0          # landed: compress
if bits & 8: BUMPHEADSND
clamp_to_level()
if b2 && !prev_b2: on_switch ? use_switch : think = 3d1c        # dismount in the air
if b1 && b2: start_shoot()
```

#### 6.5 Pogo, on the ground (compressed) — 40dd
```
vx = 0; dx = 0
sprite = 7fd2 + 1                             # POGOR2 / POGOL2 (when entered from 3f4f)
7fd6 += tics
if 7fd6 > 22: think = 3f4f; riding = 0; vy -= 200; vx = 7fd8 (saved); KEENJUMPSND   # bounce
if b2 && !prev_b2: think = 38e3               # dismount
if b1 && b2: start_shoot()
integrate()                                   # no gravity this state
riding = 0
```
Ground contact lasts **4 frames (24 tics)** at tics = 6; horizontal speed is preserved across bounces via 7fd8.
Bounce vy is always **-200**; there is no separate "high bounce" velocity — holding Ctrl while rising is what
makes it high (6.4). Simulated (tics = 6): **plain bounce peak 50.1 px = 3.13 tiles (24 air frames); Ctrl held
peak 104.2 px = 6.5 tiles (35 air frames)**.
Uncertain/quirk: when the pogo is started from the ground (38e3 -> 40dd), 7fd2 still holds the last jump base
(8/0xe, or 0 if Keen has never jumped this level), so the first compressed frame shows sprite 9/0xf (JUMPR2/L2)
or 1 (WALKR2) — faithful to the code, probably invisible in practice (4 frames).

#### 6.6 Shooting pose — 3e97
```
7fd6 += tics
if 7fd8 == 0 and 7fd6 > 1:                    # first frame in this state
    if ammo == 0: GUNCLICK  else: KEENFIRESND; ammo--; spawn_shot(x, y)     # current x/y (before this frame's move)
    7fd8 = 1
if 7fd6 > 30 and !b1 and !b2: think = 38e3
fric(1)                                       # no steering
gravity(); integrate(); clamp_to_level()
```
Pose (sprite 0x14/0x15 set by start_shoot) is held **at least 6 frames (36 tics) and while either button is
held**. One shot per press. Works on the ground and in the air (Keen keeps falling in the shoot pose; when it
ends, 38e3 sees no floor and switches to 3d1c).

#### 6.7 Keen's raygun shot (spawn FUN_4741, think 4891, contact 48d7)
* New object: type 0xa, x = Keen.x, **y = Keen.y + 0x900 (9 px)**, sprite 0x6c KEENSHOT, vy = 0,
  **vx = +0x190 (400) if facing >= 0, else -0x190**. 400*6 = 2400 units = **9.375 px/frame** (integrate only, no
  accel loop). No lifetime: it flies until it hits a wall or gets > 8 tiles off screen (FUN_3312, type >= 9 deleted).
* Spawn-in-wall test: facing right: tile (Keen.x>>12 + 1, Keen.y>>12 + 1) RIGHT[] != 0; facing left:
  tile (Keen.x>>12, Keen.y>>12 + 1) LEFT[] != 0 -> immediately becomes a splash.
* Think 4891: `if integrate() != 0` (any wall/floor bit) -> SHOTHIT, type 0xd, think 486f, timer 0,
  sprite = rand > 0x80 ? 0x6e SHOTSPLASHR : 0x6f SHOTSPLASHL (random, not by direction).
* Splash think 486f: type = 0xe; timer += tics; > 20 -> deleted (i.e. 4 frames at tics=6, invisible in frame 4).
* Contact 48d7: touching any object whose type is not 1 (Keen) or 0xe (splash) turns the shot into a splash
  (SHOTHIT). The victim's own contact fn decides damage (other agent).
* Ammo: DS:a92e. New game 0 (1000:7705: lives a92c = 4, ammo 0, pogo 0). Raygun pickup +5. Cheat sets 100.

#### 6.8 Contact with objects — 464b(keen, other)
| other type | effect |
|---|---|
| 2 Yorp | ignored if Yorp stunned (think 0x1a71). If Keen vy > 0 and Keen.y + 0x800 <= Yorp.y (Keen's sprite top at least 8 px above Yorp's): **stomp** — Yorp think = 0x1a71, timer 0; Keen vy = 0, Keen think = 38e3 (knocks him off the pogo); YORPBOPSND. Otherwise **push**: Keen vy = 0; Keen vx = Yorp.vx > 0 ? +0xf0 : -0xf0 (240 units/tic); YORPBUMPSND |
| 3 Garg, 4 Vorticon, 0xb enemy shot | kill (42ee). Exception: 0xb while Keen is frozen (think 0x2765): Keen timer = 0 (thaws sooner) |
| 5 Butler, 6 Tank | push: Keen vy = 0; vx = other.vx > 0 ? +0xf0 : -0xf0; YORPBUMPSND |
| 0xf ice chunk | freeze: Keen think = 0x2765, Keen vx/vy = chunk's vx/vy, timer = 800; keencicle sound |

Push note: vx 240 exceeds walk max; on the ground it decays by friction (3/tic) only if no direction is held;
any direction input clamps it to 120 at once (accel_x clamp). In the air it persists (friction only with dir 8).

Frozen think 2765: sprite = 0x1c + ((4ea9>>5)&1) (SICLE1/2 alternate every 32 tics); timer -= tics; timer < 0 ->
sprite 0x1f KEENMELT; timer < -50 -> think 38e3. Gravity + integrate + clamp; vx is never reduced (slides at the
chunk's speed until a wall). Total ~850 tics = 5.8 s.

#### 6.9 Death
* **kill_keen 42ee** (enemy contact, deadly tile): unless god mode (6c22) or 7d52: object0 think = 4283,
  contact = none (33dc), **y += 0x800**, vx = vy = 0, timer = 0, sprite 0x16; KEENDIESND.
* **fell off the map** (33e1): if y > H<<12: PLUMMETSND, **wait for the sound to finish** (bd21 busy-wait, game
  frozen), then 433a = same as 42ee but on the current copy, ignores god mode, and **does not clear vy** (only vx)
  -> Keen keeps falling at his previous speed during the pause (probably off-screen). (Read from code; plausible.)
* **dying think 4283**:
  ```
  timer += tics
  if timer >= 200: timer = -999; vx = rand(0..255) - 128; vy = -400      # once
  sprite = 0x16 + ((4ea9>>4)&1)                   # ISDEAD1/2 alternate every 16 tics
  dx = vx*tics; dy = vy*tics                      # NO gravity, NO collision
  if box bottom < scrollY: Keen inactive -> level loop returns 0 (life lost)
  ```
  i.e. Keen freezes in place for **200 tics (1.37 s, ~34 frames)** showing the two death frames, then flies
  **straight up** at 400 units/tic = **2400 units = 9.4 px/frame** with a random horizontal drift of -128..+127
  units/tic (up to ±3 px/frame) until he leaves the top of the screen. The camera does not follow (3494 returns
  while think is 4283 or 417a). Other objects keep running during all of this.
* 4378 skips tile interactions while dying.

#### 6.10 clamp_to_level — 33e1
x < 0x2000 + 8 -> x = 0x2000 + 8, vx = dx = 0; x > (W-3)<<12 -> x = that, vx = dx = 0;
y < 0x2000 -> y = 0x2000, vy = dy = 0; y > H<<12 -> fall death (6.9). (Note: compares sprite x/y and runs *after*
integrate, so the clamp applies to the pre-move position and dx was already computed — it zeroes dx.)

#### 6.11 Exit walk — 417a
Entered from 4378 when Keen touches behaviour 0x11 **and his think is 38e3** (on the ground, not jumping/pogo):
LVLDONESND; think 417a; contact none; 7fd6 = exit tile x + 2; 7fd8 = exit tile y.
Each frame: dx = 60*tics (= 360 units = 1.41 px/frame, no collision, no gravity), sprite = anim16&3 (walk right),
and tiles 0xa0 at (tx, ty), (tx, ty+1) and 0x8f at (tx+1, ty), (tx+1, ty+1) are drawn *over* Keen (so he
disappears into the door). When x >= (tx+2)<<12: Keen inactive, 7ad8 = 1 (level done).

---------------------------------------------------------------------------------------------------------------
### 7. Tile interactions done for Keen (4378, once per frame after all thinks and contacts)

Scans every tile overlapped by Keen's box (left>>12..right>>12 x top>>12..bottom>>12) using BEHAVIOUR (DS:0570).
Skipped entirely while dying. 7d54 cleared first.

| behaviour | action |
|---|---|
| 1 | kill_keen (42ee) |
| 2..5 | keycard door: if key a900[n] (a904/a906/a908/a90a) -> FUN_2862 open door; else **block by snapping Keen's x** (sprite x): if Keen dx <= 0: x = (x + 0x1000) & 0xf000 else x &= 0xf000. (Doors are NOT solid in clip_move; vx is not touched.) |
| 6..10 | points item: score table, GOTBONUSSND, tile -> 0x8f (if tile < 0x131) else 0x114 |
| 0xb..0xe | ship parts a8fa/a902/a8fc/a8fe, score, GOTPARTSND, tile -> 0x8f |
| 0xf | raygun: ammo += 5; GOTITEMSND; tile -> 0x8f |
| 0x10 | pogo: a900 = 1; GOTITEMSND; tile -> 0x8f |
| 0x11 | exit (only when think == 38e3) -> 6.11 |
| 0x12..0x15 | keycards -> a904/a906/a908/a90a = 1, GETCARDSND, tile -> 0x8f |
| 0x16 | Yorp statue message FUN_255a; tile -> 0x1b2 (level 11) else 0x13b |
| 0x17, 0x19, 0x1a | usable switch: 7d54 = 1, 7fa4/7fa6 = tile (b2 then calls 364e: light switch 0x10f toggles darkness 7faa, bridge switch 0x1e0<->0x1ed + bridge effect, Tantalus switch -> 7ad8 = 3) |
| 0x18 | 7ad8 = 2 |

---------------------------------------------------------------------------------------------------------------
### 8. Camera (3494) — for reference
Scroll x moves by Keen's dx when dx > 0 and Keen.x - scrollX > 0xb000 (176 px), or dx < 0 and < 0x9000 (144 px);
scroll y by dy when dy > 0 and Keen.y - scrollY > 0x7000 (112 px), or dy < 0 and < 0x3000 (48 px). Clamped to
[0x2000, (W-22)<<12] and [0x2000, ((H-15)<<12)+0x800]. Start: keen - (0xA000, 0x5000), clamped.

---------------------------------------------------------------------------------------------------------------
### 9. Unresolved / uncertain
* FUN_30b0 / FUN_3254 (push Keen out of / stand on another object, sets riding 7fdc, 3d1c->38e3, 3f4f->40dd) have
  no callers found (code or pointer bytes) — leftover, ignore.
* 7d52 has no writer (debug flag?).
* Frame length is 6 tics only when the machine renders a frame in < 41 ms (true for DOSBox at normal cycles);
  the physics is frame-rate dependent through the integrator quirk.
* The double input read in 3f4f — assumed irrelevant.

---------------------------------------------------------------------------------------------------------------
### 10. Port implications (game-core/src/world.rs)

1. **Timebase**: run the level simulation at one game frame = 6 PIT tics = 6/145.65 s (41.19 ms, 24.27 Hz),
   not 60 Hz. Either let the shell call the sim at 24.27 Hz, or accumulate 145.65/60 tics per 60 Hz tick and run a
   frame each time >= 6 have accumulated (always with tics = 6). Global anim counter = PIT tics (advance 6 per
   frame) and animations use (tics>>4)&3 / &1 / (tics>>5)&1.
2. **Use integer units** (i32, 1/256 px) for x, y, vx, vy, dx, dy, and replicate accel_x / accel_y / gravity /
   integrate exactly, including the "add intermediate velocity on sub-steps 1..tics-1, then add v*tics" quirk.
   Replace GRAVITY 0.5 / MAX_FALL 9 / WALK_SPEED 2 / JUMP_VELOCITY / POGO_* with: gravity +3/tic (vy in
   [-400, 200]), walk accel 2/tic, max |vx| 120 (0x78), ground friction 3/tic, air friction 1/tic, pogo air
   control 1/tic with no friction, jump power 6/tic held (max 216), pogo bounce vy -200, pogo hold-jump
   accel_y(200, -1), ice 180, push 240, shot 400, death leap vy -400.
3. **State machine** instead of on_ground/pogo booleans: Walk(38e3), JumpWindup(3c08), Air(3d1c), PogoAir(3f4f),
   PogoGround(40dd), Shoot(3e97), Frozen(2765), Dying(4283), ExitWalk(417a) with the transitions above
   (including run-up momentum being discarded on jump, jump wind-up of 6 frames with Keen standing still, pogo
   ground phase of 4 frames).
4. **Input**: add a POGO bit (Alt) separate from JUMP (Ctrl). Fire = JUMP+POGO (both newly pressed on ground/air;
   both held during wind-up/pogo). Jump is level-triggered (auto re-jump), pogo is edge-triggered toggle.
   Drop the Down+Jump pogo toggle. Up/Down held = no accel and no friction. A FIRE convenience key can simply set
   both bits.
5. **Collision box**: inclusive box x+4..x+11 (8 px wide), y+1..y+23 (pogo frames y+0..y+23); the port's w = 7 is
   one pixel narrow. Position = sprite top-left. Box should follow the current sprite's hitbox.
6. **clip_move**: vertical first, then horizontal; only the newly entered row/column is tested; landing snaps
   bottom to row*16-1 px; return bits 1/2/4/8 drive sounds and state changes. Clamp |dx|,|dy| <= 15 px.
   Don't treat out-of-map as solid; use the 33e1 clamps (x >= 2 tiles + 8 units, x <= W-3 tiles, y >= 2 tiles,
   y > H tiles = fall death).
7. **Floor types** from TOP[] of the row under Keen: 2 = slippery (no ground friction), 3 = ice (vx forced ±180,
   no walk animation/sound).
8. **Keycard doors**: not solid for movement; after movement, if Keen overlaps a locked door tile, snap his sprite
   x to the tile grid as in section 7 (only Keen). Shots/enemies are not blocked by this rule.
9. **Sprites**: stand = WALK1; walk = WALK1-4 by (tics>>4)&3; wind-up JUMP1..6 (one per 6 tics); entire flight
   (up and down) = JUMP6; shoot pose >= 6 frames; pogo air POGO1, pogo ground POGO2; death ISDEAD1/2 every 16 tics.
10. **Shot**: spawn at (Keen.x, Keen.y+9 px), ±400 units/tic, no life timer (delete > 8 tiles off screen),
    splash SHOTSPLASHR/L chosen at random, 20 tics; spawn-in-wall test as 6.7; 0 ammo plays GUNCLICK.
11. **Death**: 200-tic freeze with y += 8 px, then straight-up flight at -400/tic with random vx -128..127, no
    gravity/collision, ends when the box bottom passes above the top of the screen (then life lost). Camera frozen.
    Replace DEATH_JUMP/DEATH_FALL logic. Falling off the map waits for PLUMMETSND first.
12. **Contacts**: Yorp stomp/push rule (8 px), Butler and Tank push (vx ±240, vy 0) — Tank body is not lethal;
    Garg, Vorticon and enemy shots kill; ice chunk freezes 800 tics.
13. **Exit**: only triggers while in the Walk state; walk right at 60/tic for 2 tiles behind the door, then end.
14. **Camera**: dead zone 144..176 px horizontally, 48..112 px vertically, moves by Keen's dx/dy.
15. Sounds per state as listed (sound id = bc95 argument - 1).

## Creatures and projectiles

All addresses are 1000:xxxx code / DS:xxxx data. "u" = position unit (1 px = 0x100 u, 1 tile = 0x1000 u).
Several think/contact pointers show up in keen1.c as bogus string refs, e.g. `s_anyway__Y..._2336_1fc9` means the
value 0x1fc9. The functions Ghidra never created (21ac, 2765, 3c08, 3d1c, 3e97, 40dd, 4741) were decompiled read-only
with cscripts/DecompAt.java; the output is in extra1.c to extra4.c.

### 0. Common machinery

#### Timing
- DS:4ea9 is the global tic counter (incremented by the timer ISR at bd39). The PIT divisor is 0x2000, so the rate is
  1193182/8192 = **145.65 Hz**. The ISR also calls the old BIOS handler every 8 tics (18.2 Hz).
- DS:698c is **tics elapsed this frame**. FUN_0239 (called at the top of each level-loop iteration) busy-waits until
  `4ea9 - 64b6 >= 6`, then caps the value at 15. So **a frame is 6..15 tics** (24.3 fps max, on any fast machine).
- All velocities are in **u per tic**. Thinks add `vel * tics` to the frame's displacement accumulators
  7fc8 (x) and 7fca (y). The main loop then adds those to the position.
- Conversions used below: u/tic -> px/s is `u * 0.5690`; px per 60 Hz port step is `u * 0.009483`.
  Tics -> 60 Hz steps is `t * 0.41195`.
- Animation frames come from the global tic counter: `(4ea9 >> 4) & 1` (16-tic frames), `(4ea9 >> 5) & 3`
  (32-tic frames), and so on. **All creatures of a species animate in lockstep.**

#### Current-object copy (DS:7fac, 0x36 bytes). Object word to global:
| word | DS | meaning |
|---|---|---|
| 0 | 7fac | type (0 = free slot). 1 Keen, 2 Yorp, 3 Garg, 4 Vorticon, 5 Butler, 6 Tank, 8 Chain, 0xa Keen shot, 0xb Tank shot, 0xc ice fragment, 0xd shot splash (first frame only), 0xe inert (dying creature, corpse or splash), 0xf ice chunk |
| 1 | 7fae | awake |
| 2-3 / 4-5 | 7fb0 / 7fb4 | x / y (32-bit, u). This is the sprite's top-left; the hitbox comes from the sprite header |
| 6-0xd | 7fb8..7fc6 | hitbox left/top/right/bottom (32-bit each), recomputed from the sprite (FUN_2aa7 / FUN_2b59) |
| 0xe/0xf | 7fc8/7fca | frame displacement x/y (zeroed before think) |
| 0x10 | 7fcc | xvel (u/tic) |
| 0x11 | 7fce | yvel |
| 0x12 | 7fd0 | Vorticon hit points |
| 0x13 | 7fd2 | (Keen only) |
| 0x14 | 7fd4 | sprite number |
| 0x15 | 7fd6 | state timer (accumulates tics). The Garg reuses it as its "jumped" flag |
| 0x16 | 7fd8 | aux: next xvel after a pause / death-frame countdown / "fired" flag |
| 0x17 | 7fda | aux: saved xvel (Tank) |
| 0x19 | 7fde | think fn |
| 0x1a | 7fe0 | contact fn, called as `contact(this, other)` |

Allocation: FUN_29a1 takes the first free slot from index 1 (or appends one). It zeroes the slot, sets **awake=1** and
installs the "Bad think/contact pointer" stubs. Effects use FUN_29ea (array DS:7d62, stride 0x24, count 7fa2).

#### Main-loop rules that matter for creatures (FUN_4bfb)
- **Wake**: a sleeping object wakes when its tile position (x>>12, y>>12) is strictly inside
  `(scrollTileX-2 .. scrollTileX+0x17)` x `(scrollTileY-2 .. scrollTileY+0xc)`. When it wakes it thinks on that same
  frame. **A stunned Yorp (think 1a71) that wakes is reset to the look state 1a15 with timer 0.**
- **Sleep / cull** (FUN_3312, run for every awake object except Keen before its think):
  - Outside the level bounds (x > 64ba, x < 0, y > 64be; y < 0 is clamped to 0): the object is deleted.
  - More than 8 tiles outside the window (tile x < sx-8 or > sx+0x1c, tile y < sy-8 or > sy+0x12): **types below 9
    go to sleep; types 9 and up (shots, splashes, fragments, corpses/dying (0xe), ice chunks) are deleted.** The think
    is skipped on that frame.
  - So the creatures placed at level start (all awake=1) keep simulating as long as they are within this 8-tile margin.
- Per frame: thinks for all objects, then the scroll update (3494), then **pairwise contacts**. For every pair i<j that
  are both active and awake and whose hitboxes overlap (FUN_2a29, inclusive comparisons; an object with hitbox left == 0
  never collides), `contact_i(i, j)` runs, then `contact_j(j, i)`. Then the draw (reverse order), the tile-item scan
  (4378), then **all effects run every frame**.
- A type change made in a contact only takes effect at the next think. So a shot that hits still counts as type 0xa
  for every other contact in the same frame. If two creatures overlap one shot in the same frame, **both** are hit.

#### Physics helpers
- **FUN_2c9e (gravity)**: for each tic: `yvel += 3`, clamp yvel to `[-400, 200]`. On every tic except the last,
  `7fca += yvel`.
- **FUN_2ce1 (move)**: `7fc8 += xvel*tics`, `7fca += yvel*tics`, then FUN_2d0b. Returns collision flags.
  - Quirk: with gravity, the vertical displacement per frame is `sum_{i=1}^{n-1} v_i + n*v_n`, about (2n-1) tics'
    worth of velocity. At n=6 that is `11*v0 + 153`. Keen uses the same code, so this is the "real" fall feel.
  - Constants: gravity 3 u/tic^2 = 248.6 px/s^2 = 0.0691 px/step^2 at 60 Hz (before the quirk).
    Terminal fall speed 200 u/tic = 113.8 px/s = 1.90 px/step.
- **FUN_2d0b (tile clip)**: the same routine Keen uses. It clamps each axis's frame displacement to +-0xf00 (15 px).
  Y is resolved first, then X. It only tests when an edge crosses into a new tile row or column. Tile property tables
  (indexed by tile number, word arrays): 0xa36 = floor (top edge), 0x13c2 = ceiling, 0xefc = wall hit when moving left,
  0x1888 = wall hit when moving right. On a hit it snaps the edge flush and zeroes the velocity on that axis.
  **Flags: 2 = landed (moving down onto a floor), 8 = bumped a ceiling, 1 = blocked moving left, 4 = blocked moving
  right.** Something standing on a floor gets flag 2 every frame, because gravity pushes it down each frame.
- No creature checks for ledges except the Butler and the Tank. Yorps, Gargs and Vorticons walk off edges and fall.

#### RNG
- **FUN_be70 `rnd()`**: `idx = (idx+1) & 0xff; return table[idx]`. idx is at DS:4ecb and the table is 256 bytes at
  DS:4ecd (image offset 0x13360+0x4ecd): `0,8,109,220,222,241,149,107,75,248,254,140,16,66,74,21,...` (the full dump
  can be redone from image.bin). FUN_be4e(1) at startup seeds `idx = DL` from DOS INT 21h (presumably AH=2Ch, time:
  hundredths of a second); be4e(0) would set it to 0.
  - Usage pattern `rnd() < tics` gives probability tics/256 per frame, i.e. **about 1/256 per tic**
    (0.0095 per 60 Hz step). `rnd() < 2*tics` is about 1/128 per tic.
  - `rnd() <= 0x80` selects SHOTSPLASHL (0x6f), otherwise SHOTSPLASHR (0x6e).
- **FUN_bdfe `rand_upto(n)`**: an additive lagged-Fibonacci generator.
  `mask = 2^bitlen(n) - 1`. With `T` = the words at DS:4fd1 (T[0] is the accumulator) and byte indices
  i = 4fcd, j = 4fcf: `T[i] += T[j] + 1; T[0] += T[i]; i -= 2; if i == 0 then i = 0x22; same for j`.
  `r = T[0] & mask; if r > n then r >>= 1`. Result is 0..n inclusive, not uniform.
  Init (FUN_bdb5): T[1..17] = 1,1,2,3,5,8,13,21,54,75,129,204,323,527,850,1377,2227; T[0] = 0; i = 0x22; j = 10.
  With seed=1 (always, at startup): T[5] = DX^CX and T[17] = DX from the DOS time (the decompile shows CX as 0, but
  INT 21h overwrites it). It is then called once.

#### Sound
FUN_bc95(n) plays sound n (1-based index into SOUNDS.CK1). It only replaces the current sound if the new sound's
priority >= the playing one's (priority byte at entry+2). It is muted when 4ec5 != 0. Names used here:
0x13 CHUNKSMASH, 0x17 CANNONFIRE, 0x1d YORPBUMPSND, 0x1f YORPBOPSND, 0x22 YORPSCREAM, 0x23 GARGSCREAM,
0x24 GUNCLICK, 0x25 SHOTHIT, 0x26 TANKFIRE, 0x27 vortscream, 0x28 keencicle, 0x0c KEENFIRESND, 0x08 KEENDIESND.

#### Generic death sequence (think 492b, then 491c)
On a kill, the contact sets: timer=0, count (w0x16)=N, sprite=first death frame, think=492b, contact=33dc (no-op).
Some kills also set yvel.
- 492b, every frame: **type := 0xe** (inert, no longer harmful, deleted when far off-screen). `timer += tics`. When
  timer > 40 (0x28): `timer -= 40; sprite++; count--`; if count == 1 then think = 491c. xvel = 0. Gravity, then move.
- 491c: gravity and move forever (the corpse falls to the floor and stays).
- So the sprite advances N-1 times, every 40+ tics (0.275 s = 16.5 steps), and holds the last frame.

#### Shot splash (think 486f)
type := 0xe; `timer += tics`; when timer > 20 the object is deleted (about 21-35 tics including frame granularity,
roughly 0.14-0.24 s). It shows SHOTSPLASHR or SHOTSPLASHL, picked at random.

### 1. Yorp — spawn 18c1 (info code 1), type 2
- Spawn: x = tile<<12, **y = (tile<<12) + 0x800**. xvel = -0x3c if yorp.x >= keen.x, else +0x3c (walks toward Keen).
  think 1990, contact 1ab0, sprite 0x30.
- Sprites: 0x30-33 YORPSTAND1-4 (looking), 0x34/35 YORPRIGHT1/2, 0x36/37 YORPLEFT1/2, 0x38/39 YORPSTUN1/2,
  0x3a/3b YORPCORPSE1/2. Hitbox x 4..11 px, y 4..23 px.
```
walk (1990):
  if yvel == 0:                                  # on the ground (landed last frame)
     if rnd() < tics: yvel = -rand_upto(0x80)    # hop, 0..128 u/tic up (max about 10.7 px high)
     elif rnd() < tics: think = look; timer = 0
  sprite = (xvel < 1 ? 0x36 : 0x34) + ((tic>>4)&1)
  gravity; f = move
  if f&4: xvel = -0x3c ;  if f&1: xvel = +0x3c   # bounce off walls; does not turn at ledges
look (1a15):
  xvel = 0; sprite = 0x30 + ((tic>>5)&3)          # 4 frames, 32 tics each
  timer += tics; if timer > 199: xvel = (yorp.x >= keen.x) ? -0x3c : +0x3c; think = walk
  gravity; move
stunned (1a71):
  sprite = 0x38 + ((tic>>4)&1); xvel = 0
  timer += tics; if timer > 799: timer = 0; think = look
  gravity; move
contact (1ab0): if other.type in {0xa, 0xb}:     # Keen shot or Tank shot
  timer=0; count=2; sprite=0x3a; think=492b; contact=none; yvel=-0x50; sound YORPSCREAM
```
- Speed 60 u/tic = 34.1 px/s = 0.569 px/step. Look 200 tics = 1.37 s = 82 steps. Stun 800 tics = 5.49 s = 330 steps.
- One shot kills it (Tank shots too). Death: a hop of -80 u/tic, YORPCORPSE1 for 40 tics, then YORPCORPSE2 held.
- **Keen touching a Yorp** (Keen's contact 464b, case 2):
  - Nothing happens if the yorp is already stunned (think == 1a71).
  - Stomp: if Keen.yvel > 0 and `keen.y + 0x800 <= yorp.y` (Keen's feet are at least 8 px above the yorp's), the yorp
    gets think = 1a71 and timer 0, Keen gets yvel = 0 and think = 38e3 (his normal walk/stand state), and YORPBOPSND
    plays. Keen does not bounce.
  - Otherwise, push: Keen yvel = 0 and **Keen xvel = +0xf0 if yorp.xvel >= 1, else -0xf0**. A looking or stunned yorp
    (xvel 0) pushes Keen *left*. YORPBUMPSND plays. A yorp never kills Keen.

### 2. Garg — spawn 1884 (code 2), type 3
- Spawn: x = tile<<12, y = tile<<12 (no offset), xvel 0. **It starts in the look state** (think 1b9a, timer 0),
  contact 1c17, sprite 0x3c.
- Sprites: 0x3c-3f GARGSTAND1-4, 0x40/41 GARGRIGHT1/2, 0x42/43 GARGLEFT1/2, 0x44/45 GARGCORPSE1/2.
  Hitbox x 4..19 px, y 4..31 px.
```
look (1b9a):
  xvel = 0; sprite = 0x3c + ((tic>>5)&3); timer += tics; gravity; move
  if timer > 0x4f (80 tics):
     speed = (garg.y + 0x800 == keen.y) ? 0xdc : 0x3c   # 0x800 = Keen's hitbox bottom 0x1700 vs Garg's 0x1f00, so
                                                         # this means "both are standing on the same floor"
     xvel = (keen.x < garg.x) ? -speed : +speed;  think = walk    # timer is not reset here
walk/charge (1af0):
  if yvel == 0 and |xvel| < 0xdc and rnd() < tics: think = look; timer = 0   # only while walking, never mid-charge
  sprite = (xvel < 1 ? 0x42 : 0x40) + ((tic>>4)&1)
  gravity; f = move
  if f&4: xvel = -0x3c ; if f&1: xvel = +0x3c      # a wall ends a charge: it turns back at walking speed
  if !(f&2):                                       # airborne
     if |xvel| == 0xdc and timer == 0: timer = 1; yvel = -200   # a charging Garg hops once when it runs off a ledge
  else: timer = 0
contact (1c17): other.type in {0xa,0xb}: timer=0; count=2; sprite=0x44; think=492b; yvel=-0x50; sound GARGSCREAM
```
- Walk 60 u/tic = 0.569 px/step. **Charge 220 u/tic = 125 px/s = 2.09 px/step.** Ledge hop -200 (about 26 px high).
- The Garg's decision is made once per look, at the end of each 80-tic look: if Keen is on the same floor, it charges,
  otherwise it walks toward him. It does not look again until it reaches a wall (then walks at 60) or a random look
  happens while walking.
- Kills Keen on touch (464b case 3 -> FUN_42ee; skipped if god mode 6c22 or 7d52 is set). One shot kills it.

### 3. Vorticon — spawn 1816 (code 3), type 4
- Spawn: x/y = tile<<12. **HP (w0x12) = 3, or 0x68 = 104 if the level number (DS:8096) == 16.** xvel = +0x5a if
  vort.x <= keen.x, else -0x5a (toward Keen). think 1c57, contact 1dbb, sprite 0x4e.
- Sprites: 0x46-49 VORTLEFT1-4, 0x4a-4d VORTRIGHT1-4, 0x4e/4f VORTSTAND1/2, 0x50 VORTJUMPL, 0x51 VORTJUMPR,
  0x52-57 VORTDIE1-6. Hitbox x 2..20 px, y 1..31 px.
```
walk (1c57):
  sprite = (xvel < 1 ? 0x46 : 0x4a) + ((tic>>4)&3)     # 4 frames, 16 tics each
  if rnd() < 2*tics: yvel = -rand_upto(300); think = jump    # jump 0..300 u/tic (max about 58 px, 3.7 tiles)
  elif rnd() < 2*tics: toggle speed 90 <-> 120 (sign kept; only exact values +-90/+-120 are toggled)
  gravity; f = move; if f&4: xvel = -0x5a ; if f&1: xvel = +0x5a    # walls also reset the speed to 90
jump (1d12):
  sprite = (xvel < 1) ? 0x51 : 0x50                     # sic: moving left uses "VORTJUMPR"
  gravity; f = move
  if f&2: think = look; timer = 0                       # lands, then looks
  if f&4: xvel = -0x5a ; if f&1: xvel = +0x5a
look (1d60):
  xvel = 0; sprite = 0x4e + ((tic>>5)&3)                # verified in disasm: cycles STAND1, STAND2, JUMPL, JUMPR
  timer += tics; if timer > 0x4f: xvel = (keen.x < vort.x) ? -0x5a : +0x5a; think = walk
  gravity; move
contact (1dbb): if other.type in {0xa,0xb} and (hp-- == 0):    # post-decrement: dies on hit number hp+1
  sound vortscream; timer=0; count=6; sprite=0x52; think=492b; contact=none   (yvel not changed)
  effect: kind 5, fn 4ad7, timer 0 -> border (overscan) flash
```
- Speeds 90 / 120 u/tic = 0.853 / 1.138 px/step. Random jump about 1/128 per tic, speed toggle about 1/128 per tic.
  It jumps at any time (even mid-air: there is no ground check). Look 80 tics.
- **Shots to kill: 4 normally; 105 for the level-16 Vorticon Commander.** This is the only creature code that
  depends on the level number. Other level checks: the Yorp-statue messages (255a) and the statue tile in level 11.
- Death: VORTDIE1..6, each about 40 tics; VORTDIE6 is held as the corpse.
- Death flash, effect fn 4ad7: `t += tics`; while t <= 300: INT 10h AX=1001h sets the border colour to 0x0E (yellow)
  when `(tic>>6)&1`, else 3 (cyan), i.e. toggling every 64 tics. After that the border is set back to 3 and the
  effect is freed. Lasts about 2.06 s.
- Kills Keen on touch (464b case 4).
- The Commander can also be killed by the **Chain** (see 6).

### 4. Butler Robot — spawn 17b8 (code 4), type 5
- Spawn: x/y = tile<<12. **xvel = -0x5a if butler.x < keen.x, else +0x5a (it starts moving away from Keen).**
  think 1e14, contact 1ee4, sprite 0x60.
- Sprites: 0x58-5b "CANLEFT1-4" are used when **xvel > 0**; 0x5c-5f "CANRIGHT1-4" when xvel <= 0;
  0x60/61 CANSTAND1/2 while turning. Hitbox x 3..12 px, y 3..15 px.
  Either the EGAHEAD names are swapped against the art, or the art faces the other way. Check visually; the port
  should use these sprite numbers.
```
walk (1e14):
  sprite = (xvel < 1 ? 0x5c : 0x58) + ((tic>>5)&3)        # 4 frames, 32 tics each
  gravity; f = move
  if !(f&2):                        # walked off a ledge
     7fc8 = -2*7fc8; 7fca = 0       # undo and back off: net -2x this frame's step, no fall
     next = -xvel; think = turn; xvel = 0; timer = 0
  if f&4: next = -0x5a; think = turn; xvel = 0; timer = 0
  if f&1: next = +0x5a; think = turn; xvel = 0; timer = 0
turn (1eac):
  timer += tics; if timer > 0x32 (50): think = walk; xvel = next
  sprite = 0x60 + ((tic>>5)&1); gravity; move
contact (1ee4): if other.type == 0xa: timer = 0   # effectively nothing: the robot is indestructible
```
- Speed 90 u/tic = 0.853 px/step. Pause 50 tics (0.34 s = 21 steps) at every wall and ledge. It never falls off ledges.
- Keen's shot hitting it: the shot splashes (from the shot's own contact) and the Butler is unaffected.
- **Touch** (464b case 5): Keen yvel = 0 and **Keen xvel = +0xf0 if butler.xvel >= 1, else -0xf0** (so while pausing it
  pushes Keen left). YORPBUMPSND plays. Never lethal. Keen's own movement code limits xvel to +-0x78 through FUN_2c0e
  when he walks, so how far the push carries depends on Keen's state (that is Keen's area).

### 5. Tank Robot — spawn 1754 (code 5), type 6
- Spawn: x = tile<<12, **y = (tile<<12) + 0x800**. **xvel = -0x5a if tank.x < keen.x, else +0x5a (moves away from
  Keen).** think 1fc9 (fall), contact 20a0 (no-op), sprite 0x6a.
- Sprites: 0x62-65 "TANKLEFT1-4" when xvel > 0; 0x66-69 "TANKRIGHT1-4" when xvel <= 0 (names swapped as with the
  Butler); 0x6a/6b TANKSTAND1/2. Hitbox x 0..15 px, y 0..23 px.
```
fall (1fc9): gravity; if move & 2: think = walk(1efd)
walk (1efd):
  sprite = (xvel < 1 ? 0x66 : 0x62) + ((tic>>3)&3)       # 4 frames, 8 tics each
  if rnd() < tics: think = fire; timer = 0; fired = 0; saved = xvel; xvel = 0
  gravity; f = move; yvel = 0; 7fca = 0                  # gravity only probes the floor; it never falls here
  if !(f&2):                                             # floor ends ahead
     movingRight = sprite < 0x66
     7fc8 = (movingRight ? -0xb4 : +0xb4) * tics         # back up 180*tics u (net about -2x its step)
     next = movingRight ? -0x5a : +0x5a; think = turn; timer = 0; xvel = 0
  else:
     if f&4: next = -0x5a; think = turn; xvel = 0; timer = 0
     if f&1: next = +0x5a; think = turn; xvel = 0; timer = 0
turn (1fe8):  timer += tics; sprite = 0x6a + ((tic>>4)&1); if timer > 0x32: think = walk; xvel = next   (no physics)
fire (201a):  (no physics, the sprite stays the last walk frame)
  timer += tics
  if !fired and timer > 0x50: sound TANKFIRE; spawn TankShot(x, y, saved < 0 ? -0x15e : +0x15e); fired = 1
  if timer > 0x78: next = (keen.x < tank.x) ? -0x5a : +0x5a; timer = 0; think = turn
```
- Speed 90 u/tic = 0.853 px/step. It fires at random (about 1/256 per tic while walking, mean about 1.8 s), not on
  sight. It stops, waits 81 tics, then **fires in the direction it was moving, whatever side Keen is on**. At 121 tics
  it picks the direction toward Keen, pauses 50 more tics, then walks that way. It turns at walls and ledges with a
  50-tic pause.
- **Touch: push, exactly like the Butler** (464b case 6: xvel +-0xf0, yvel 0, YORPBUMPSND). Never lethal.
  Indestructible: its contact is a no-op and shots splash on it.

### 6. Code 10 — "Chain" (spawn 1924), type 8: the level-16 trap
- Spawn: x/y = tile<<12, think 33dc (none), contact 2321, **sprite 0x72 CHAIN**. It is stationary and harmless.
  Being type 8, it sleeps rather than being deleted when far away.
- contact 2321, **only when other.type == 0xa (Keen's shot)**:
  - The chain becomes a splash (think 486f, timer 0, SHOTSPLASHR or SHOTSPLASHL) and vanishes after 20 tics.
  - A falling block is added as effect kind 4, fn 23cf, at `(chain tile x, chain tile y + 1)`.
  - It searches the object array **backwards from the end for the first type-4 object (a Vorticon)** and kills it at
    once: vortscream, count 6, sprite 0x52, think 492b, contact none. There is no HP check and no border flash. If no
    Vorticon is alive, the search runs off the start of the array (undefined behaviour).
  - Falling block fn 23cf, each time `tic>>5` changes (every 32 tics): for columns cx-4..cx+4 it writes the
    foreground tile 0x9b on row y, 0x1dc/0x1dd/0x1de on row y+1 (left/middle/right) and 0x1e9/0x1ea/0x1eb on row y+2.
    That is a 9-wide, 2-tall block that moves down one tile, leaving tile 0x9b behind. Then y++. It frees itself after
    4 steps (about 128 tics).
- Hints in the game: level-10 statue "You will need a raygun in the end, but not to shoot the Vorticon...", level 15
  "You cannot kill the Vorticon Commander directly". (In practice 105 shots also kill him.)

### 7. Codes 6-9 — Ice cannons (spawn 1961(x, y, dir)): effects, not objects
- An effect slot of kind 3 with fn 20a5, holding the tile x/y (32-bit tile units) and `dir = code-6`. It has no
  sprite of its own; the cannon is drawn in the tiles.
- 20a5, every frame: when `tic>>7` changes (**every 128 tics, 0.88 s, 53 steps**; first at tic 128) and the cannon
  tile is strictly within `(sx-4 .. sx+0x18)` x `(sy-4 .. sy+0xe)` of the scroll tile, it plays CANNONFIRE and spawns an
  **ice chunk** (FUN_2126) at the cannon tile <<12:

| code | dir | spawn | vel (x, y) u/tic |
|---|---|---|---|
| 6 | 0 | x + 0x1000 (one tile right) | (+200, -200) up-right |
| 7 | 1 | cannon tile | (0, -200) up |
| 8 | 2 | cannon tile | (0, +200) down |
| 9 | 3 | cannon tile | (-200, -200) up-left |

- **Ice chunk**: type 0xf, sprite 0x70 ICESHOT (hitbox 4..13 px), think 21ef, contact 2308. Speed 200 u/tic per axis
  (1.90 px/step). **No gravity.**
  - 21ef: if move() returns any flag (it hit any wall, floor or ceiling): the chunk is deleted, CHUNKSMASH plays, and
    4 fragments spawn at its position: type 0xc, sprite 0x71 ICECHUNK, velocities (+300,+300), (+300,-300),
    (-300,+300), (-300,-300), think 21ac, contact none.
  - 21ac (fragment): timer += tics; while timer < 61 (0x3d): gravity, then `pos += vel*tics` **with no tile
    collision**; after that the fragment is deleted. Harmless.
  - contact 2308: if other is Keen (type 1), the chunk's think becomes 297a, which deletes it on its next think.
- **Keen hit by a chunk** (464b case 0xf): Keen think = **2765 (frozen)**, Keen xvel/yvel = the chunk's velocity
  (he is knocked along with it), timer = 800, sound keencicle (0x28).
  - Frozen 2765: sprite = 0x1c + ((tic>>5)&1) (**KEENSICLE1/2**). `timer -= tics`. When timer < 0: sprite 0x1f
    **KEENMELT**. When timer < -50: think = 38e3 (normal). Gravity, move and the level-bounds check (33e1) still run.
    xvel is never damped, so on the ground he slides until a wall stops him.
    Total about 850 tics = 5.8 s.
  - While frozen, a **Tank shot does not kill Keen**: it sets timer = 0, so he thaws almost at once (KEENMELT for 50
    tics). Gargs and Vorticons still kill a frozen Keen. Another chunk refreezes him.
- Shots against chunks: Keen's and Tank shots splash on chunks and fragments (the shot's contact only ignores
  Keen/Tank and 0xe). The chunk is unaffected.

### 8. Projectiles
#### Keen's raygun shot (spawned by 1000:4741 from Keen's shoot state 3e97)
- Shoot state 3e97: when the state timer > 1 and he has not fired yet: if ammo (DS:a92e) == 0, GUNCLICK; else
  KEENFIRESND, ammo--, spawn. The pose (KEENSHOOTR 0x14 / KEENSHOOTL 0x15) lasts until timer > 30 tics and fire/jump are
  released.
- Shot: type 0xa, at **(keen.x, keen.y + 0x900)** (no x offset; the shot starts overlapping Keen), **xvel = +400 if
  Keen faces right (6ec4 >= 0), else -400** (227.6 px/s, 3.79 px/step), yvel 0, sprite 0x6c KEENSHOT (16x8, hitbox
  0..15 x 0..7 px), think 4891, contact 48d7.
  If the tile under the spawn point is a wall on the side the shot is heading into, it becomes a splash at once
  (type 0xd, SHOTHIT).
- think 4891: move() with no gravity. **Any collision flag**: SHOTHIT, type 0xd, think 486f (splash), timer 0, splash
  sprite (random R/L).
- contact 48d7: **for any other object except Keen (1) and inert (0xe)**: SHOTHIT and it becomes a splash. That
  includes Yorp, Garg, Vorticon, Butler, Tank, Chain, Tank shot, ice chunk and ice fragment.
- **No lifetime limit.** It lives until it hits something, or is deleted when more than 8 tiles off-window or outside
  the level.
- Damage: 1 per hit. Yorp/Garg die on any hit; Vorticon loses 1 HP (4 or 105 hits); Butler/Tank are immune; the Chain
  triggers.
#### Tank shot (FUN_496e)
- Type 0xb, at **(tank.x, tank.y + 0x500)**, xvel +-0x15e = **350 u/tic** (199 px/s, 3.32 px/step), sprite 0x6d
  TANKSHOT (16x8, hitbox 0..15 x 0..7 px), think 4891 (same as Keen's), contact 4a92. It splashes at once if spawned
  in a wall.
- contact 4a92: splashes on anything except Tank (6) and 0xe, i.e. on Keen, other creatures, Keen shots, chunks and
  the Butler.
- Effects of a hit: **it kills Keen** (464b case 0xb), unless Keen is frozen (see 7). **It also kills Yorps and Gargs
  and damages Vorticons** (their contacts accept type 0xb).
#### Shot against shot
Keen shot (0xa) against Tank shot (0xb): both contacts fire, so **both become splashes (they cancel)**.
#### Splash
Type 0xd on the spawn frame, then 0xe; SHOTSPLASHR (0x6e) or SHOTSPLASHL (0x6f) chosen by rnd(); lasts about
21 tics (deleted when timer > 20).

### 9. Effects array (DS:7d62, 0x24 bytes each, count 7fa2, active = word 4 != 0, fn at +0x22, called every frame
after drawing)
Words: [0..1] tile x (32-bit), [2..3] tile y, [4] kind (0 = free), [5] timer/param, [6] last-tick or step,
[7], [8] saved tiles.
| kind | fn | created by | what |
|---|---|---|---|
| 1 | 27a7 | 2862 (keycard door opened) | door slides down 1 px per 5 tics, 32 steps (160 tics) |
| 2 | 4b1d / 4b8c | 364e (switch) | bridge extends / retracts one tile (0x10e) every 12 tics; toggled by the switch |
| 3 | 20a5 | 1961 (codes 6-9) | ice cannon |
| 4 | 23cf | 2321 (Chain shot) | falling block, 4 steps of 32 tics |
| 5 | 4ad7 | 1dbb (Vorticon death) | border flash, 300 tics |

### 10. Keen contact table (464b), for reference
| other type | effect |
|---|---|
| 2 Yorp | stomp (stun) or push +-0xf0, see 1 |
| 3 Garg, 4 Vorticon | kill (42ee) |
| 0xb Tank shot | kill, or thaw if frozen |
| 5 Butler, 6 Tank | push: xvel +-0xf0 by the creature's xvel sign (<1 means left), yvel = 0, YORPBUMPSND |
| 0xf ice chunk | freeze for 800 tics, Keen takes the chunk's velocity, keencicle |
| others (0xa, 0xc, 0xd, 0xe, 8) | nothing |

### Port implications (game-core/src/world.rs)
1. **Timebase.** Simulate in original tics (145.65 Hz) with frames of n tics. The faithful choice is n = 6 (24.27 Hz,
   what any fast PC ran). A 60 Hz step is about 2.43 tics. If you keep 60 Hz, keep integer u/tic velocities and a tic
   accumulator, and use n = 2 or 3 tics per step through the same `sum_{i<n} v_i + n*v_n` gravity formula. The fall
   quirk depends on n, so n = 6 frames are needed for exact jump arcs. Animations should key off a global tic counter
   (`tic>>4`, `tic>>5`), not per-actor `anim/8`.
2. **Units.** Store positions as i32 u (1/256 px), with the sprite top-left as the origin and hitboxes from the sprite
   header (per frame). Gravity +3 u/tic per tic, clamp [-400, 200]. Per-axis frame displacement clamp +-0xf00.
   Y is resolved before X, using the same clip code as Keen.
3. **Replace the species() Profile values:**
   - Yorp: speed 60 u/tic (0.57 px/step, not 0.5). It **walks off ledges**, bounces only at walls. Random hop
     `-rand_upto(128)` when yvel == 0 with chance tics/256 (not a 90-frame timer, not -3.5). Random look state
     (200 tics, YORPSTAND1-4). Stun when stomped: 800 tics, YORPSTUN1/2, no Keen bounce. Push Keen
     xvel +-240 u/tic (sign from the yorp's xvel; 0 counts as left) and Keen yvel = 0. Death hop -80 and corpse frames
     at 40 tics. Tank shots kill it too.
   - Garg: there is no "near Keen" radius. A look state (80 tics, GARGSTAND1-4) is followed by a charge at 220 if
     `garg.y + 0x800 == keen.y` (same floor), otherwise a walk at 60, toward Keen. While charging it never re-targets
     until a wall (then walks at 60 the other way). It hops -200 once when charging off a ledge. Random look while
     walking. It **walks off ledges**. Starts in look with xvel 0. One shot.
   - Vorticon: HP **3 + 1 (4 hits); 105 hits when level == 16**. Speed 90, toggling randomly to 120 (not
     "sight_speed"); there is no sight logic. Random jump `-rand_upto(300)` at 2*tics/256 per frame, from any state
     including mid-air. On landing, a look state (80 tics, sprites 0x4e..0x51) then walk toward Keen. It **walks off
     ledges**. Jump sprite: moving left uses 0x51, right uses 0x50. Death VORTDIE1..6 at 40 tics each, plus a 300-tic
     border flash (yellow/cyan every 64 tics). There is no death hop.
   - Butler: speed 90, starts moving **away** from Keen. Turns at walls **and ledges**, backing off 2x the step, with a
     50-tic pause on CANSTAND1/2. Walk frames change every 32 tics. Push = Keen xvel +-240, yvel 0 (not a 1.5 px
     displacement). Check the sprite direction: xvel <= 0 uses 0x5c-5f ("CANRIGHT"), xvel > 0 uses 0x58-5b.
   - Tank: speed 90, starts moving away from Keen. Spawn y + 8 px; falls until it lands, then never falls (yvel zeroed
     each frame). Turns at walls and ledges (backs up 180*tics, 50-tic pause on TANKSTAND1/2). **Firing is random,
     not sighted:** chance tics/256 per frame while walking. It stops, fires at 81 tics in its old direction, then at
     121 tics turns toward Keen and pauses 50. **Touching the Tank pushes Keen like the Butler (it is not lethal).**
     Walk frames change every 8 tics. Sprites: xvel <= 0 uses 0x66-69 ("TANKRIGHT"), xvel > 0 uses 0x62-65.
4. **Spawn rules:** Yorp and Tank get y + 0x800; the others are at the tile origin. Initial xvel per the sections
   above (Yorp/Vorticon toward Keen, Butler/Tank away, Garg 0).
5. **Shots:** Keen shot 400 u/tic (3.79 px/step, not 6), spawned at (keen.x, keen.y + 9 px), 16x8 box from sprite
   0x6c. **No life timer**: it dies on tile contact, on any object, or when more than 8 tiles off-window. Tank shot
   350 u/tic at (tank.x, tank.y + 5 px). Shots cancel each other. Both leave a 20-tic splash (SHOTSPLASHR/L,
   random) and play SHOTHIT. A tank shot kills Yorps/Gargs and damages Vorticons. Shots splash on Butlers, Tanks,
   chunks and fragments.
6. **Add the missing objects:**
   - Ice cannons (codes 6-9): every 128 tics, when near the screen, CANNONFIRE plus an ICESHOT at 200 u/tic per axis,
     no gravity, in the directions in the table. On hitting a tile: CHUNKSMASH and 4 ICECHUNK fragments (+-300
     diagonals, gravity, no collision, 60 tics).
   - Freezing Keen: KEENSICLE1/2 for 800 tics, KEENMELT for 50, carried by the chunk's velocity with no friction.
     A tank shot thaws instead of killing.
   - Code 10 Chain (sprite 0x72): shooting it kills the last Vorticon at once and runs the 9x2 falling-block tile
     effect (4 steps, 32 tics each).
7. **Sleep/cull:** creatures (types < 9) freeze when more than 8 tiles outside the view and wake 2 tiles from it;
   shots, splashes, corpses and chunks are deleted there. A stunned Yorp that re-wakes goes back to looking.
8. **Contact order:** process pairs i<j, calling both contacts. The type change takes effect next frame (so one shot
   can hit two overlapping creatures).
9. **Sounds:** YORPBOPSND (stomp), YORPBUMPSND (any push), YORPSCREAM, GARGSCREAM, vortscream (Vorticon death and
   chain kill), TANKFIRE, SHOTHIT, CANNONFIRE, CHUNKSMASH, keencicle, GUNCLICK (empty raygun), KEENFIRESND. Priority:
   play only if the new sound's priority is >= the playing one's.
10. **RNG:** use the 256-byte rnd table (DS:4ecd) and the lagged-Fibonacci rand_upto. They are seeded from the clock in
    the original, so exact sequences are not reproducible anyway, but the distributions (for example
    rand_upto's `>>1` fold) are worth keeping.

### Unresolved / guesses
- The Butler/Tank sprite naming (CANLEFT vs CANRIGHT, TANKLEFT vs TANKRIGHT) and the VORTJUMPL/R use are swapped
  against the movement direction in the code. Either the EGAHEAD names are wrong or the art faces the other way.
  Not checked visually.
- INT 21h function used for seeding: assumed AH=2Ch (get time).
- Keen's raygun pose / ammo and Keen's response to the 0xf0 push belong to the Keen-physics area and were only
  skimmed here.

## Tiles, tile behaviours and the world map

Addresses are `1000:xxxx` for code and `DS:xxxx` for data (DS = 2336, image offset = 0x13360 + x).
Positions use 1/256-pixel units (0x1000 = one 16 px tile). Sound numbers are 1-based indices into
SOUNDS.CK1 (`FUN_bc95(n)` = play sound n if its priority is >= the priority of the sound now playing).

### 0. Timing (needed for everything below)

- PIT channel 0 is reprogrammed to divisor 0x2000 (8192), so ticks run at **1193182/8192 = 145.65 Hz**
  (ISR `FUN_bd39` increments the 32-bit tick counter `DAT_4ea9/4eab`; it chains the BIOS every 8 ticks).
- Frame start `FUN_0239`: busy-waits until `elapsed = tick - DAT_64b6 >= 6`, then clamps
  `DAT_698c = min(elapsed, 15)`. **`DAT_698c` is the elapsed ticks this frame (6..15)**, so the game
  runs at most ~24.3 frames/s. `FUN_028d` is frame end (present plus dirty-tile bookkeeping).
- Some things scale by `DAT_698c` (door slide, bridge, exit walk, Keen physics). Others are **per frame and
  do not scale**: map walking speed, teleporter animations, and the title-screen timers. See below.

### 1. Tileinfo at runtime

The six arrays (611 tiles each, int16) start at **DS:0x00AA** (image 0x1340A). The code reads them as
fixed DS offsets:

| DS offset | Array | Read by |
|---|---|---|
| 0x00AA | animation (1 = static, 2 or 4 = frames in group) | `FUN_12f2` only (builds the animation tables at startup) |
| 0x0570 | behaviour | `FUN_4378` (Keen's tile-touch handler), `FUN_02c9` (sprite drawing: -1 means foreground, -2 means masked foreground), `FUN_2862` (door) |
| 0x0A36 | top (floor) 0/1/2/3 | `FUN_2d0b` (object moving down), `FUN_a3bc` (map Keen), `FUN_38e3` (Keen: floor type) |
| 0x0EFC | right side | `FUN_2d0b` (moving left), `FUN_a3bc`, `FUN_496e` |
| 0x13C2 | bottom (ceiling) | `FUN_2d0b` (moving up), `FUN_a3bc` |
| 0x1888 | left side | `FUN_2d0b` (moving right), `FUN_a3bc`, `FUN_364e`, `FUN_496e` |

Collision tests are `!= 0`, so top values 2 and 3 are also solid floors. `FUN_2d0b` (generic object vs tile
clip) checks a tile edge only when the moving edge **crosses into a new tile row or column**. That alone makes
"top only" tiles (top=1, other sides 0) **one-way platforms**: 0x99-0x9a, 0xb1-0xb5, 0xc2, 0xd0-0xdb,
0xfe-0x100, 0x109, 0x14f, 0x184. Per-frame velocity is clamped to +/-0xF00 before clipping. The return
value has bit 1 = hit wall on left, 2 = landed, 4 = hit wall on right, 8 = hit ceiling.

Floor types (top array) are read by Keen's walk think `FUN_38e3`: it takes the max top value > 1 over the
tiles in the row under Keen's feet (`bottom>>12 + 1`), across his width.
- 1 = normal: walking accelerates `FUN_2c0e(+/-2)`; with no direction pressed, friction is `FUN_2c0e(-/+3)` to 0.
- 2 = slippery (tiles 0x183-0x185, 0x191): same acceleration but **no friction** (Keen keeps sliding).
- 3 = ice (0x18a, 0x193-0x195): no control. Keen's x velocity is forced to **+/-0xB4** in his facing
  direction, he shows the standing frame (no walk cycle), and there are no footstep sounds.
  (Keen physics belongs to another note; listed here only for the tile side.)

#### Tile animation

`FUN_12f2` builds four tables of tile-to-graphic byte offsets (`tile*0x20`), one per animation frame:
frame0 `DS:3790`, frame1 `DS:3D08`, frame2 `DS:4280`, frame3 `DS:47F8`. A pointer table at `DS:4D70`
lists the four. It walks tiles 0..N in order. A tile with anim=n starts a group of n tiles (the walker
skips n). Inside a group, tile at position p shows **graphic `group_start + (p + frame) % n`**. So each tile
of a group runs the same cycle with a different phase. It is **not** "tile + frame".

The renderer `FUN_b4f2` picks the table each frame:
`DAT_3332 = table[(tick >> DAT_7ada) & 6]`, so `frame = (tick >> (DAT_7ada+1)) & 3`.
`DAT_7ada = 3` in the title and in-game (it is 7 only before the title), so **frame = (tick >> 4) & 3:
the frame changes every 16 ticks (0.11 s, 9.1 Hz) and a 4-frame cycle lasts 64 ticks (0.44 s)**. Every
animated tile on screen (level and map) uses this one global clock. 2-frame groups (only 0xa7/0xa8) show
frames 0,1,0,1. **FUN_4378 is not animation.** It is Keen's tile-touch handler (section 2).

### 2. Tile behaviours: `FUN_4378` (Keen touching tiles)

Called once per frame from `FUN_4bfb`, after all thinks, contacts and sprite draws, and before effects.
It is skipped entirely while Keen's think is the death think `0x4283`. It scans **Keen's bounding box**
(object 0 words 6..13 = `DS:53d2..53e0`: left, top, right, bottom as 32-bit values), over tiles
`left>>12 .. right>>12` (outer loop, x) and `top>>12 .. bottom>>12` (inner loop, y). It clears
`DAT_7d54` (the "standing on a switch" flag) first. Each cell's behaviour is acted on **as soon as it is
seen**. The blank tile written back is **0x8f**, not 0.

| Beh | Tiles (Keen 1) | Code | Effect |
|---|---|---|---|
| 1 | 0xa9-0xac, 0xd0-0xdb, 0xfa-0xfd, 0x10a-0x10d, 0x117-0x11a, 0x150, 0x1ad-0x1b0 | `FUN_42ee` | Kill Keen unless god mode (`DAT_6c22`) or `DAT_7d52` is set: think becomes 0x4283, contact 0x33dc, y += 0x800, sprite 0x16, sound 8 KEENDIESND. |
| 2-5 | doors 0xad/0xae (2), 0xc3/0xc4 (3), 0xc5/0xc6 (4), 0xc7/0xc8 (5) | inline | If key `a900[beh]` (= `a904/a906/a908/a90a`) is 0: push Keen out of the door. If Keen's dx this frame (`DAT_53e2`) <= 0, then `x = (x + 0x1000) & 0xF000`; otherwise `x &= 0xF000` (x is the object's x, not the bbox). No sound. With the key: `FUN_2862(x,y)` opens the door (below). Door tiles are solid only top and bottom (top=1, bottom=1, sides 0); the sides are blocked by this push-out. |
| 6-10 | 0xc9..0xcd | inline | Score += table `DS:2022[beh]` = **6:500, 7:100, 8:200, 9:1000, 10:5000** (`FUN_0d72`, which also gives an extra life every 20000 with sound 28 EXTRAMANSND). Sound 9 GOTBONUSSND. The tile becomes 0x8f (0x114 if the tile id is >= 0x131, which never happens in Keen 1). |
| 11-14 | ship parts 0xdd-0xe0 (11), 0xed-0xf0 (12), 0xf1-0xf4 (13), 0xf5-0xf8 (14) | inline | 11 sets `a8fa`, 12 `a902`, 13 `a8fc`, 14 `a8fe`. **+10000 points** (immediate 0x2710). Sound 11 GOTPARTSND. Tile becomes 0x8f. |
| 15 | raygun 0xaf | inline | `a92e += 5` (**+5 charges**). Sound 10 GOTITEMSND. Tile becomes 0x8f. |
| 16 | pogo 0xb0 | inline | `a900 = 1`. Sound 10. Tile becomes 0x8f. |
| 17 | exit 0x9f (left door post) | inline | **Only if Keen's think is the normal walk/stand think 0x38e3** (so not while jumping, pogoing or dying). Sound 15 LVLDONESND. Think becomes 0x417a (exit walk), contact 0x33dc (none). Words 0x15/0x16 (`53f0/53f2`) = (tile x + 2, tile y). See "Exit walk". |
| 18-21 | keycards 0xbe..0xc1 | inline | `*(DS:0xa8e0 + beh*2) = 1`, so 18 sets `a904` (opens door beh 2), 19 `a906` (door 3), 20 `a908` (door 4), 21 `a90a` (door 5). Sound 32 GETCARDSND. Tile becomes 0x8f. |
| 22 | Yorp/Garg statue 0x1b3-0x1b6, 0x1e5-0x1e8 | `FUN_255a` | Modal message (below). Afterwards that one cell becomes **0x1b2 on level 11**, otherwise **0x13b**. |
| 23 | 0x10f (light switch) | inline | `DAT_7d54 = 1`, `DAT_7fa4/7fa6` = cell. Handled by `FUN_364e` when the pogo button is pressed. **Never placed in any Keen 1 level.** |
| 24 | in-level teleporter 0x1e1-0x1e4, 0x1ee-0x1f1 | inline | `DAT_7ad8 = 2`: the level ends with result 2 (see 4.6). Only level 13 has these, at (124,71)-(124,72). |
| 25, 26 | none in Keen 1 | | Same as 23. |
| -1 / -2 | many | `FUN_02c9` | Foreground (-1) and masked (-2) tiles drawn over sprites. |

#### Door opening: `FUN_2862(x, y)` and its effect `FUN_27a7`
```
sound 33 DOOROPENSND
beh = behaviour(tile[x,y]); if behaviour(tile[x,y-1]) == beh: y -= 1     // always use the upper cell
effect e = alloc (DS:7d62 array, stride 0x24, count DAT_7fa2); e.active=1; e.fn=0x27a7
e.x = x<<12; e.y = y<<12; e.timer = 0
e.saved_y3 = tile[x,y+3]; e.saved_y2 = tile[x,y+2]; e.door = tile[x,y]
a900[beh] = 0                       // the key is used up
tile[x,y] = tile[x,y+1] = 0x8f      // exactly 2 cells, passable at once
FUN_27a7 each frame: timer += DAT_698c; off = timer/5 (px); if off > 32: off = 32, active = 0
  draw as over-sprite tiles (FUN_050b): e.door at y*16+off, e.door+1 at y*16+16+off,
  then saved_y2 at y+2 and saved_y3 at y+3 (on top, so the door sinks behind the floor)
```
So the door slides **down 32 px over 160 ticks (~1.1 s)**, hidden by the two tiles under it. Only 2 cells
open, even for a taller door run. The key is consumed per door.

#### Exit walk: think `FUN_417a`
```
dx = DAT_698c * 0x3C        // 60/256 px per tick ~= 34 px/s; no gravity (dy stays 0)
sprite = (tick>>4)&3        // walk-right frames 0..3
X = exit_x+2, Y = exit_y    // exit_x/y = the first 0x9f cell found (leftmost column, topmost row)
each frame queue over-sprite tiles: 0xA0 at (X,Y),(X,Y+1); 0x8F at (X+1,Y),(X+1,Y+1)
if (X<<12) <= keen.x: keen.active = 0; DAT_7ad8 = 1      // level done
```
So Keen walks right through the door. The right post (0xA0) and a blank 0x8F column are drawn over him, so
he disappears into the doorway. The level ends when his x reaches the right post's column.

#### Level end (in `FUN_4bfb`)
When `DAT_7ad8 != 0` or Keen is inactive: `FUN_bd21`, `FUN_6d44` (fade, guess), **all 4 keys cleared**.
If died (`7ad8 == 0`), the part from that level is revoked (3: a902, 4: a8fa, 8: a8fc, 16: a8fe).
The function returns `DAT_7ad8` (0 died, 1 exit, 2 teleporter exit, 3 dead code).

#### Yorp statue messages: `FUN_255a`
The tick counter is saved and restored around the message, so no time passes in game. It draws a frame
`FUN_60e6(0x15,10)` (a 21x10 interior, i.e. 23x12 cells including the border, centred on character cell
(DAT_24d6=23, DAT_24d8=11) in the scroll buffer). In buffer columns that is x 13..35 and y rows 6..17.
On screen that is about pixels x 72..255 and y 48..143 (horizontally centred: the buffer has a 4-column
left margin). No grow animation. The lines below are printed from column 14, starting at row 7. Then
"Press ENTER:" is centred on row 16, and the game **waits for Enter only** (`\r`). Last, `FUN_b4d8`
forces a full redraw. The message depends on the level (`DAT_8096`); every line is padded to 20 chars:

| Level | Lines |
|---|---|
| 2 | DS:2038 / DS:204e / "" / DS:207a / DS:2090 / DS:20a6 / DS:20bc |
| 6 | DS:20d2 / DS:20e8 / "" / DS:2114 / DS:212a / DS:2140 / DS:2156 |
| 9 | DS:216c / DS:2182 / "" / DS:21ae / DS:21c4 / DS:21da / DS:21f0 |
| 10 | DS:2206 / DS:221c / "" / DS:2248 / DS:225e / DS:2274 / DS:228a |
| 11 | DS:2038 / DS:204e / "" / DS:22e2 |
| 12 | DS:22f8 / DS:230e / "" / DS:233a / DS:2351 / DS:2367 / DS:237d |
| 15 | DS:2393 / DS:23a9 / "" / DS:23d5 / DS:23eb / DS:2401 |
| other | (empty box, only DS:2417) |

Statues exist exactly in levels 2, 6, 9, 10, 11 (Garg statue 0x1b4), 12 and 15, one behaviour cell each.

#### Switches, bridges, darkness (engine code shared with Keen 2/3, **dead in Keen 1**)
`FUN_364e` runs when the pogo button is newly pressed (`7d5a && !7d60`) while `DAT_7d54` is set (from
`FUN_38e3`/`FUN_3d1c`). It plays sound 25 CLICKSND, then:
- If `tile[sx+3, sy+5] == 0x1df`: 80 frames of random screen shake (+/-0x20 px), then `FUN_be84(100)` and
  `DAT_7ad8 = 3` (Keen 2's Tantalus ray). LEVEL90 contains a 0x1df tile, but that is not reachable.
- Else if the tile is 0x10f (light switch): `DAT_7faa` is the "lights on" flag. If it is 0, `FUN_360e`
  sets it to 1 and loads the normal palette `DS:2543` = `00 01 02 03 04 05 06 07 18 19 1a 1b 1c 1d 1e 1f`
  (+ overscan 03) via int 10h AX=1002. Otherwise `FUN_362e` sets it to 0 and loads the dark palette
  `DS:2521` = `00 00 00 00 00 00 00 00 00 01 02 03 04 05 06 07` (+ 03). In the dark palette colours 0-7
  are black and 8-15 are dimmed to 0-7. There is a 1-tick wait before each switch. `FUN_4bfb` sets
  `7faa = 1` at each level start (no palette call).
- Else (bridge switch): tile 0x1e0 and 0x1ed swap. The info plane at the switch holds signed byte offsets
  (dx = low byte, dy = high byte) to the bridge start. An effect `FUN_4b1d` (extend) or `FUN_4b8c`
  (retract) steps one tile every 12 ticks, writing 0x10e (a solid bridge) or restoring the saved tile.
  Direction is +1 unless the tile right of the target is solid on its left. Pressing again reverses a
  running effect.

No Keen 1 level contains a tile with behaviour 23/25/26 (checked all 16 levels plus 80/81/90), so none of
this can trigger. **Keen 1 has no switches, bridges, dark levels or light switches.** The "dark" areas
mentioned in the hints are only drawn dark.

#### Other level-number-specific code
- `FUN_067c` (the loader) sets `DAT_8096 = level`. LEVEL0n.CK1 is used for n < 10.
- `FUN_083f` (Esc/quit): on level 90 (title) it asks "Quit (Y/N)?". Elsewhere it asks "Quit to (D)os or (T)itle".
- `FUN_1816` (Vorticon spawn): health 0x68 on level 16 (otherwise 3). AI area.
- `FUN_4378` case 22: level 11 uses the 0x1b2 replacement tile.
- `FUN_4bfb`: on death, revoke the ship part for levels 3/4/8/16.
- `FUN_5be9`/`FUN_5c5e`: DEMOn.CK1 playback and recording (they set `DAT_8096` from the file). **Nothing
  calls them** (no demos in Keen 1).

### 3. LEVEL81 / LEVEL90 / LEVEL80 uses (all `FUN_067c` callers)

| Caller | Level | Use |
|---|---|---|
| `FUN_7cb6` (play game) | 0x50 = 80 | world map |
| `FUN_89c1` | 80 | return to map after an in-level teleporter (4.6) |
| `FUN_823f` (finale) | 80, then 81 twice | the ship leaves the map (80), then the **Earth/home scenes (LEVEL81, 62x34, no behaviours or objects)** with scripted sprite paths and text boxes |
| `FUN_9088` (title loop) | 0x5a = 90 | **title backdrop.** LEVEL90 (126x17) is shown as camera "pages". First boot: scroll (0x68000, 0x2000) then `FUN_a287` intro. After that it cycles every **0x960 = 2400 ticks (16.5 s, scaled by 698c)**: page 0 at (0x2000,0x2000) with `FUN_97ec`, page 1 at (0x3F000,0x1C00) with `FUN_9865`, page 2 at (0x54000,0x2000) with `FUN_9a3d`. |
| `FUN_8b87` (high scores) | 90 | high-score backdrop |
| `FUN_96fb` | 90 | previews (PREVIEW2/3) backdrop |

### 4. World map

#### 4.1 Map loop (`FUN_7cb6`)
- Start of game (`a8f4 == 0`, i.e. not a loaded save): `FUN_9026` finds info code 0xFF. Keen map position is
  `a934/a938 = (tx<<12, ty<<12)` (no +0x800 y offset as in levels). Camera `a93c/a940 = keen - (0x9000,
  0x3000)`, i.e. 9 tiles left and 3 tiles up. **Not clamped.**
- Every time round the loop (each return to the map): reload LEVEL80, `FUN_8110` (done-markers), then for
  each level k = 1..16 with `a90a[k] != 0`:
  - 1 wide: `info[x,y] = 0`, `tile[x,y] = 0x4d`.
  - 2 wide: info of the 2x2 block = 0; tiles `0x4e 0x4f / 0x50 0x51`.
  Keen's position and the camera are **restored from `a560/a564` and `a568..a56e`**. They are saved every
  map frame, so Keen reappears where he stood when he entered the level. He is not sent back to the start.
- If the last result was 0 (start or died): `FUN_8fbc` ("Keens Left" box). Then wait up to 60 frames
  (`be84(1)` each) for a key or button, then wait for the buttons to be released. `FUN_6d00` (fade in, guess)
  runs if result < 2.
- Per frame: `FUN_0239`, read input (`FUN_5ace`: {dir 0..8, button1, button2}; dir 0=N, clockwise, 8=none),
  `FUN_a838(dir, b1, b2, &keen)`, `FUN_028d`, `FUN_1210` (G+O+D and status keys), save the position and
  camera, `FUN_0c6e` (hotkeys). The loop exits when `DAT_7d38 != 0` (a level was chosen).
- On exit: if `a90a[7d38] == 0`: sound 3 **WLDENTERSND**, then `r = FUN_4bfb(7d38 & 0xff)`.
  - r=0: lives -= 1.
  - r=1: `a90a[lvl] = 1`.
  - r=2: `FUN_89c1`.
  - After r != 0: if all 4 parts are held, `FUN_823f` finale, then the high-score screen.

  The game ends when lives < 0. **Finishing all 16 levels does nothing special. Only the four parts win,
  checked when a level is left alive.**

#### 4.2 `FUN_8110` (entrance positions)
For info codes c = 1..255 (value & 0x7fff), scanning rows top to bottom and columns left to right, record
the first cell: `entry[c-1] = {x, y, wide}` at `DS:a574 + 6*(c-1)`. `wide = 1` if the right neighbour has
the same masked code (then the column after it is skipped).

#### 4.3 `FUN_a838` (map step)
```
FUN_2b59(keen)                                   // bbox = pos + sprite hitbox (80a0..80a6)
if b1 || b2:                                     // EITHER button, held (no edge detection); Up does NOT enter
    for x in bbox.left>>12 ..= right>>12, y in top>>12 ..= bottom>>12:
        if info[x,y] != 0: DAT_7d38 = info[x,y] (0xff -> 0); remember (x,y)   // the last hit wins
dx = dy = 0
switch dir: 0 N: dy=-0x400, sprite base 0x2c   1 NE: dy=-0x400,dx=+0x400, 0x2c   2 E: dx=+0x400, 0x20
            3 SE: +,+ 0x24   4 S: dy=+0x400 0x24   5 SW: dy=+,dx=- 0x24   6 W: dx=-0x400 0x28
            7 NW: -,- 0x2c   8: nothing (sprite base unchanged)
frame = moving ? (tick>>4)&3 : 0                 // sprite = base + frame
a54e = 0x8000; if key[0x0F Tab] && key[0x2A LShift]: a54e = 0   // cheat: walk through level gates
blocked = FUN_a3bc(keen)                         // clip dx/dy against map tiles + info gates
keen.x += dx; keen.y += dy                       // per FRAME, not scaled by DAT_698c
if moving && ((tick>>3)&3) == 0: sound(blocked ? 2 WLDBLOCKSND : 1 WLDWALKSND)
camera (dead zone, in Keen-minus-camera units, using the new position):
  dx>0 && keen.x-cam.x >= 0xB001 (>176 px): cam.x += dx, clamp <= DAT_64aa = (W-22)<<12
  dx<0 && keen.x-cam.x <  0x9000 (<144 px): cam.x += dx, clamp >= DAT_64c2 = 0x2000
  dy>0 && keen.y-cam.y >  0x7000 (>112 px): cam.y += dy, clamp <= DAT_64ae = ((H-15)<<12)+0x800
  dy<0 && keen.y-cam.y <  0x3000 (< 48 px): cam.y += dy, clamp >= DAT_64c6 = 0x2000
draw keen (FUN_02c9) with sprite base+frame
if DAT_7d38 && FUN_abc2(7d38, keen, x, y) returns 1: DAT_7d38 = 0      // ship or teleporter handled
```
- **Speed is 0x400 = 4 px per frame on each axis**, so diagonals move 4 px on both axes. At the usual
  6-tick frame (24.3 fps) that is about 97 px/s.
- The camera position in pixels is `cam >> 8`. The view starts at the camera. The 2-tile border on each
  side is never shown.
- Sprite numbers 0x20/0x24/0x28/0x2c (right/down/left/up) are bases into the sprite table, 4 frames each.
  Diagonals use the up or down set.

`FUN_a3bc` (map collision) is the same algorithm as `FUN_2d0b`, on a copy of Keen (`DS:a956`). A cell
blocks if its tile edge is solid (top/right/bottom/left as usual) **or `info[x,y] & a54e`** is set (bit 15
of the info plane). In **god mode (`DAT_6c22`) collision is skipped entirely** (no clipping on the map).
It returns 1 if anything clipped.

#### 4.4 Level gates (paths blocked until a level is done)
Info values with bit 15 set block movement. They mark one half of a level's 2x2 building. In LEVEL80:
level 1 is 0x8001 at (22,39),(22,40) (right column) and level 7 is 0x8007 at (27,10),(28,10) (top row).
Keen enters from the unblocked half (plain codes 1 / 7). Entering uses the full value; the level number is
`value & 0xff`, and `a90a[value]` wraps to the right index in 16-bit arithmetic. When the level is done, the
done-marker pass sets all 4 info cells to 0, which removes the gate. No other blocking mechanism exists.

#### 4.5 `FUN_abc2` (ship and teleporters)
- **code 0x14 (the ship, at (11,39),(12,39))**: it always shows the "missing parts" dialog. The finale
  triggers right after a level is left alive with all 4 parts, so the ship is never reached with all of them.
  - `FUN_6165(0x14,8)`: a box that grows step by step (one tick per step) to 20x8, at cells x 13..34,
    y 7..16 (buffer).
  - Text: "Your ship is missing" / "these parts:" / 3 blank lines / "    GO GET THEM!" / "   press a " +
    ("key:" if `DAT_80d0 == 0` (keyboard) else "button:").
  - Each missing part is drawn as a 16x16 tile at y = (row-4)*8 = 88 px (buffer row 11) and buffer columns
    17/21/25/29: 0x141 if `a8fa` (beh 11) is missing, 0x142 for `a902` (12), 0x143 for `a8fc` (13),
    0x144 for `a8fe` (14).
  - Then `be84(15)` (wait 15 ticks), then `FUN_af2b`: a blinking cursor after "key:" (characters 9..13,
    changing every 6 ticks) until a key or button is pressed, then wait for release.
  - Redraw, return 1 (no level is entered).
- **code & 0x20 (map teleporters)**: src = `((code>>2)&3) - 1`, dst = `(code&3) - 1`. The table is at
  `DS:2896` (stride 10: x long, y long, ice flag):

  | idx | tile | ice |
  |---|---|---|
  | 0 | (28,6) | 1 |
  | 1 | (36,5) | 1 |
  | 2 | (62,37) | 0 (used only by `FUN_89c1`) |

  LEVEL80 codes: 0x26 at (28,6) goes to idx 1 (36,5). 0x29 at (36,5) goes to idx 0 (28,6). 0x2e at
  (62,37) goes to idx 1 (36,5) (one way).

  Sequence:
  - Sound 18 TELEPORTSND.
  - **16 frames** on the source cell: the tile is `base + f`, with f advancing every 2 frames (0..3, wrapping;
    the start value is an uninitialised local). base is 0x156 if the source is on ice, else 0x152. Each
    frame is `FUN_0239` (6+ ticks) plus a full redraw.
  - The source tile becomes 99 (ice) or 0x145.
  - Keen goes to `(dst.x, dst.y)` exactly (tile<<12). The camera is set to keen - (0x9000,0x3000),
    **unclamped**. The saved map position is updated.
  - The same 16-frame animation on the destination cell, then it becomes 99 or 0x145.
  - Wait for button release (drawing Keen), then return 1.

  Animation tiles 0x152-0x155 and 0x156-0x159 are anim-4 groups. The teleporter tiles are restored when the
  map reloads.
- Any other code (1..16): returns 0, so the level is entered (if not done).

#### 4.6 Result 2: `FUN_89c1` (level 13's teleporter back to the map)
Behaviour 24 sets `DAT_7ad8 = 2`, so `FUN_4bfb` returns 2. **The level is not marked done.** `FUN_89c1`:
- Reloads LEVEL80 and plays sound 18.
- Puts Keen at teleporter idx 2 = **(62,37)** with sprite 0x24 (facing down), camera keen - (9,3) tiles
  (unclamped: x = 53 tiles, past the normal max of 48; it scrolls back only when Keen walks left, a quirk
  to verify in DOSBox).
- Fade in, then the 16-frame arrival animation at (62,37) (non-ice: 0x152.. then 0x145).
- Waits for button release.

The map loop then reloads the map at that position. No "Keens left" box is shown.

### 5. Port implications (game-core)

world.rs
1. **Tile animation** (lib.rs `render_level`): replace `index += anim % frames` with group-phase logic.
   Precompute the group start for each tile by walking the anim array as `FUN_12f2` does. Then
   `gfx = start + ((tile - start) + frame) % n`, with `frame = (ticks145 >> 4) & 3`. Levels contain
   non-base group tiles (for example statues 0x1e6 and fire tiles), so the current code shows wrong tiles.
2. **Blank tile is 0x8f**: every pickup (points, parts, raygun, pogo, keys) and every opened door must write
   0x8f, not 0 (lib.rs `step_world`).
3. **Doors**: drop the "doors solid on all sides" special case in `edge_solid` (door tiles are top/bottom
   solid only). Instead, in the tile scan, without the key snap Keen's x to the tile grid
   (`dx<=0 ? ceil to next tile : floor`). With the key: open **exactly 2 cells** (the touched cell, moved
   up one if the cell above has the same behaviour), **consume the key**, play sound 33, and run a
   160-tick slide-down animation (door drawn sinking 32 px, covered by the tiles at y+2/y+3). Replace
   `detect_doors`' whole-run clearing and its 3 px reach. The trigger is bbox overlap, which happens
   because the sides are not solid.
4. **Exit**: only trigger when Keen is in the normal walk/stand state (not airborne or pogo). Then lock input
   and walk right at 60/256 px per tick, frames (tick>>4)&3, with tile 0xA0 drawn over him at column
   exit_x+2 (2 tiles tall) and 0x8F at exit_x+3. End the level when keen.x >= (exit_x+2)*16. Do not return
   to the map at the instant of touching.
5. **Yorp statues (behaviour 22)**: add a modal message box (text table above, keyed by level), dismissed
   only by Enter. Replace the touched cell with 0x13b (level 11: 0x1b2). Pause the game clock while it shows.
6. **Behaviour 24 (level 13 teleporter)**: emit a new event `teleport_out`. lib.rs returns to the map
   **without** marking the level done, places Keen at (62,37) with the arrival animation (sound 18).
7. **Raygun gives +5 charges** per pickup (check World adds 5; it must not set ammo to 5). Sound 10
   GOTITEMSND for raygun and pogo; 9 GOTBONUSSND for points; 11 GOTPARTSND; 32 GETCARDSND (the port's
   names match these).
8. Deadly tiles: immediate death (sound 8), skipped when god mode is on. The scan order (x outer, y inner)
   and the "apply immediately" rule matter only for the exit and door edge cases.
9. Floor types 2/3 (slippery/ice) need support in Keen's ground movement (see Keen-physics notes).
10. **Map movement**: 4 px per original frame on each axis (diagonals included, no normalisation), not
    `WALK_SPEED` 2.0 in x/y. Model the original frame as 6 ticks at 145.65 Hz (24.3 fps) when converting.
    Collision uses the tile edges **plus info-plane bit 15** gates (the port currently ignores 0x8000).
    God mode means no collision on the map.
11. **Map entering**: button1 or button2 held (Jump/Pogo, i.e. Ctrl/Alt), **not Up**. The last nonzero info
    value under the bbox wins. Codes: 1..16 are levels (use `& 0xff`, skip if done); 0x14 is the ship
    dialog; codes with 0x20 are teleporters; 0xff is ignored. Sound 3 WLDENTERSND (the port uses
    GOINDOORSND).
12. Map sprites: bases right 0x20, down 0x24, left 0x28, up 0x2c, 4 frames at (tick>>4)&3, frame 0 when
    idle. Diagonals use up/down. Footstep sound 1 every 32 ticks while moving (sound 2 if blocked).

lib.rs
13. **Done markers**: on every map (re)load, write 0x4d (1-wide) or the 2x2 block 0x4e/0x4f/0x50/0x51 at
    the first cell of each done level's info code (masked 0x7fff), and zero those info cells (this opens
    the gates).
14. **Keep Keen's map position** (and camera) across levels. Do not respawn at code 255 each time; 255 is
    only for a new game.
15. **Map camera**: dead-zone scrolling (x 144..176 px, y 48..112 px of Keen minus camera), moving by
    Keen's own delta, clamped to [2 tiles, W-22 tiles] by [2 tiles, H-14.5 tiles]. The initial or
    teleport camera is keen - (144, 48) px, unclamped. Levels keep their own camera (other note).
16. **Win condition**: the finale starts when a level is left (result 1 or 2) with all four parts. It is
    not on pickup, and not when all 16 levels are done (remove `exit_reached` from all-levels-done).
    Dying in levels 3/4/8/16 revokes that level's part.
17. Keys: clear all four when a level ends (any result). Each door consumes its key.
18. Ship (code 0x14): show the "Your ship is missing these parts:" dialog with the missing part tiles
    0x141-0x144 and wait for a key or button.
19. Map teleporters: the table and animation from 4.5 (16 frames per end, tiles 0x152+/0x156+, final tile
    0x145 or 99, sound 18).
20. Tile animation clock: 16 ticks per frame at 145.65 Hz (~0.11 s). The port's `tick/8` must be converted
    to the port's tick rate.
21. LEVEL90 is the title, high-score and preview backdrop (camera pages listed above). LEVEL81 is the
    finale's Earth scene. Dark levels, switches, bridges and demos do not exist in Keen 1.

### Unresolved / guesses
- The exact on-screen row of the message boxes depends on the CRTC start or row table. The buffer
  coordinates are certain; the pixel positions on screen are derived (the buffer has a 32 px left margin
  and the window centre is (23, 11) chars).
- `FUN_6d00`/`FUN_6d44` are guessed to be the palette fade in/out.
- Teleporter animation start phase is an uninitialised stack value (so in practice arbitrary).
- After `FUN_89c1` the camera is past the map's max x. Whether that shows garbage columns has not been
  checked in DOSBox.
- Map hitbox values come from the sprite table (`80a0..80a6` = hitbox of the current sprite). See the
  graphics notes.

## Presentation

Everything outside the gameplay simulation, reverse-engineered from KEEN1.EXE (v1.34, 8/7/91; this is the
UK release distributed by Precision Software Applications). Addresses are `1000:xxxx` code and `DS:xxxx`
data (DS = 2336). "vbl" = one wait for vertical retrace via `FUN_be84(n)` (n retraces: 70 Hz on VGA,
60 Hz on EGA). "tick" = one PIT interrupt (see Timing). Anything marked *guess* is a guess.

---------------------------------------------------------------------------------------------------
### 0. Primitives you need to reproduce everything below

#### Timing
* `FUN_bc07` programs PIT channel 0 with divisor **0x2000**, giving **145.65 Hz** (1193182/8192). The ISR
  `FUN_bd39` does `DS:4ea9/4eab` (32-bit tick counter) += 1, advances the PC-speaker sound one word per
  tick, and chains to the BIOS int 8 every 8th tick (keeps 18.2 Hz time).
* Frame pacing `FUN_0239`: spins until `elapsed = ticks - last >= 6`, clamps elapsed to **15**, stores it in
  `DS:698c` (elapsed ticks for this frame). So the game runs at most **24.3 fps** (6 ticks = 41.2 ms) and
  timers measured in ticks subtract `DS:698c` per frame.
* `FUN_be84(n)`: wait n vertical retraces (busy-waits on port 3DA bit 3). Used for all UI delays
  and animations; these are **not** tick-based. Convert with 70 Hz (VGA).
* Tile-animation phase in the renderer `FUN_b4f2`: `frame = (ticks >> DS:7ada) & 6` (word index into
  `DS:4d70`); `DS:7ada` = 3 on title/menu/map/levels => the animation frame changes every 16 ticks
  (9.1 Hz) cycling 4 phases.

#### Screen coordinates for text/bitmaps (important)
The playfield buffer is 48 bytes (384 px) wide; overlays are written relative to segment `DS:3328`, whose
column 4 is the left edge of the visible screen when the scroll is tile aligned. Text/bitmap x is in
**8-pixel columns**, y in pixels (text rows are `row*8`). Exact mapping:

    screen_x = (col - 4) * 8 - (scroll_x_pixels & 15)
    screen_y = y_pixels                        (fine Y scroll is already included in DS:3328)

Most screens snap the scroll to whole tiles before drawing (`7d48 &= 0xf000`), so `screen_x = (col-4)*8`.
The status screen (and in-game prompts) do NOT snap, so in a level they shift left by the fine x scroll.
Below, every coordinate is given as (col,row) **and** as screen pixels for a tile-aligned scroll.

#### Font (256 glyphs of 8x8 from EGALATCH, drawn OPAQUE by latch copy, `FUN_b682(col, y, glyph)`)
Decoded from EGALATCH:
* glyphs 0x20..0x7f: **black (0) text on white (15)**; 0x20 = solid white. Glyph 0 = solid black.
* glyphs 0x80..0xff (= ASCII + 0x80): **red (4) text on light grey (7)**; 0xa0 = solid grey. 0x8f / 0x93 =
  up / down arrows, 0x97..0x9a = little Keen-face, 0x9f = red brick block (used by HELPTEXT banner).
* glyphs 1..8: window frame, 3-D grey bevel: 1 TL, 2 top, 3 TR, 4 left, 5 right, 6 BL, 7 bottom, 8 BR
  (2==7 and 4==5 are pixel-identical).
* glyphs 9..13: a blue/cyan ball spinning on white = the animated cursor.
There are two string printers: `FUN_637b(str)` (glyph = byte) and `FUN_a360(str)` (glyph = byte + 0x80,
i.e. red-on-grey). Both: `'\n'` -> row+1, col = left margin (`DS:80e6`); `'\r'` -> col = left margin.
Cursor = `DS:8010` (col), `DS:808a` (row). The port's `draw_text` treats colour 0 as transparent; the
original never does for text (glyphs are opaque 8x8 cells).

#### Bitmaps (EGAHEAD bitmap table, unmasked, opaque), `FUN_b858(col, y_px, n)`
| n | name | size px | | n | name | size px |
|---|---|---|---|---|---|---|
| 0 | TITLE | 264x112 | | 9 | PRESENT | 88x16 |
| 1 | IDLOGO | 112x40 | | 10 | APOGEE | 120x32 |
| 2 | F1HELP | 64x16 | | 11 | KEENSHIP | 120x40 (unused here) |
| 3 | HIGHSCOR | 136x24 | | 12 | WINDON | 56x32 |
| 4 | NAME | 48x16 | | 13 | WINDOFF | 56x32 |
| 5 | SCORE | 48x16 | | 14 | ONEMOMEN | 88x48 (unused here) |
| 6 | PARTS | 48x16 | | 15 | OFAN | 40x16 |
| 7 | GAMEOVER | 112x24 | | 16 | PRODUCT | 72x16 |
| 8 | AN | 16x8 | | 17 | IDSOFT | 72x48 |

`FUN_b6db(col, y_px, tile)` draws a 16x16 map tile (opaque). `FUN_b8cf(col, y_px, n)` draws a masked
sprite where n indexes the raw EGAHEAD sprite table (4 pre-shifted entries per sprite, so n = sprite*4).

#### Windows
* `FUN_5fb6(x1,y1,x2,y2)` (cols/rows): frame with glyphs 1..8, interior filled with glyph 0x20 (white).
  Sets left margin and cursor to (x1+1, y1+1). Remembers the box in `DS:80ea/80f0/80ec/80f2`.
* `FUN_60e6(w,h)`: centred box, interior w x h chars: `x1 = 23 - w/2`, `y1 = 11 - h/2`, `x2 = x1+w+1`,
  `y2 = y1+h+1` (centre `DS:24d6` = 0x17 set at startup, `DS:24d8` = 11). Immediate.
* `FUN_6165(w,h)`: the same box but **animated "zoom-open"**: recursively draws boxes from the smallest
  size up, each step adding 2 to both w and h (once one dimension is <=2 only the other grows), one
  centred box per vbl (`be84(1)` before each). Used by nearly every popup.
* `FUN_81e5()`: fill the last box (borders included) with glyph 0 (black) = "close window" in the finale.
* Prompt-wait `FUN_6311()`: at the cursor, animate glyphs 9,10,11,12 (5 vbl each) until a key with an
  ASCII code arrives; erase cursor (glyph 0x20); return the char.
* Press-a-key-wait `FUN_af2b()`: animate glyphs 9..13 (6 vbl each) until key or button; wait release.
* Line input `FUN_6667(buf, max)`: uses `FUN_6311` per char; accepts 0x20..0x7a, Backspace/Del erase,
  ends on Enter (returns 1) or Esc; zero-fills the rest.

#### Palette fades (EGA, BIOS int 10h AX=1002 "set all palette registers")
Four 17-byte tables (16 palette regs + overscan):
* `DS:2510` all 0 (black)
* `DS:2521` regs 0-8 = 0, regs 9..15 = 1..7 (only bright colours, shown dark)
* `DS:2532` regs 0-7 = 0, regs 8..15 = 0x18..0x1f (normal)
* `DS:2543` normal palette 0..7, 0x18..0x1f
Overscan (border) byte is **3 (cyan)** in all of them.
* Fade-in `FUN_6d00`: vbl, black, 8 vbl, `2521`, 8 vbl, full. (~0.25 s)
* Fade-out `FUN_6d44`: vbl, full, 8 vbl, `2532`, 8 vbl, `2521`, 8 vbl, black. (~0.36 s)
In 16-colour terms: step `2521` shows only colours 9..15, as colours 1..7 (everything else black);
step `2532` shows colours 8..15 normally and 0..7 black.

---------------------------------------------------------------------------------------------------
### 1. Startup `FUN_12f2` (text mode, before graphics)
1. Text mode, prints `DS:1ecf`.
2. Joystick probe -> `DS:1f0c` / `DS:1f1e`. Command-line arg starting `K`/`k`
   -> `DS:1f34`.
3. Video detect: `DS:1f5a` / `DS:1f6c`, otherwise
   `Hey, I don't see an EGA or VGA card here!  Do you want to run the program anyway (Y = go ahead, N =
   quit to dos) ?`
4. `DS:1ff2`, loads EGAHEAD/EGALATCH/EGASPRIT (`FUN_6d9d`),
   builds tile-animation tables, loads SOUNDS.CK1, installs timer/keyboard, loads CTLPANEL.CK1
   (`FUN_670f`; defaults if missing: sound on, keyboard, arrows + Home/PgUp/End/PgDn diagonals,
   button1 = Ctrl (0x1d), button2 = Alt (0x38)), then `FUN_79da`.
5. `FUN_79da`: loads HELPTEXT/STORYTXT/ENDTEXT/PREVIEWS and reflows each (`FUN_b109`, see 4.1; error
   `DS:3310`), loads SCORES.CK1 or creates it (7 x score 100, names cycling
   `Yorpy`,`Gargile`,`Zzapp!`, all other fields 0), fades out, then forever `{ FUN_9088(); FUN_7cb6(); }`.
There is no graphics-mode "loading" screen.

---------------------------------------------------------------------------------------------------
### 2. Title, intro and attract loop `FUN_9088`

#### New-game initialisation (top of FUN_9088, runs every time the title is entered)
`a8f4 = 0` (not a loaded game), **lives `a92c` = 4**, **ammo `a92e` = 0**, pogo `a900` = 0, parts
`a8fa/a902/a8fc/a8fe` = 0, `a944[0..7]` = 0, keycards `a904..a90a` = 0, level-done flags `a90c[0..15]`=0.
Score `a930` = 0 and the map start position are set in `FUN_7cb6` when `a8f4 == 0`.

#### Backdrop: every title-ish screen is LEVEL90 (map 0x5a) rendered at a fixed scroll
`FUN_067c(0x5a)` loads LEVEL90. Scroll units are 1/256 px (0x1000 = one 16-px tile).
| screen | scroll x,y (raw) | tiles | camera px |
|---|---|---|---|
| intro (Apogee/id) | 0x68000, 0x2000 | 104, 2 | 1664, 32 |
| title (+menu) | 0x2000, 0x2000 | 2, 2 | 32, 32 |
| credits / About ID | 0x3f000, 0x1c00 | 63, 1.75 | 1008, 28 |
| high scores | 0x54000, 0x2000 | 84, 2 | 1344, 32 |
| Story viewer | 0x2a000, 0x2000 | 42, 2 | 672, 32 |

#### Intro (only once per run: `DS:28b4` = 1 initially) `FUN_a287`
Fade in on the intro backdrop, then 300 frames (frame-paced, ~24 fps => ~12.4 s):
* frames 0..30: backdrop only.
* then APOGEE (bitmap 10) at col 16 (x=96), y = `a556` starting at 200 and decreasing 1 px per frame.
* when y < 56 (stops at 55): static composition (`FUN_a210`):
  AN (8) col 22 (x=144) y=45; APOGEE (10) col 16 (x=96) y=55; PRESENT (9) col 18 (x=112) y=87;
  OFAN (15) col 21 (x=136) y=99; PRODUCT (16) col 19 (x=120) y=114; IDSOFT (17) col 19 (x=120) y=159.
* Any key or button skips (also skips straight to the main menu: sets `a55e`). Then fade out.

#### Attract loop (`DI` = screen index, timer 0x960 = **2400 ticks = 16.5 s** per screen)
* 0 Title `FUN_97ec`: TITLE (0) at col 8, y=1 (screen x=32, y=1); F1HELP (2) at col 16, y=182 (x=96).
* 1 Credits `FUN_9865` (same as menu "About ID..."): IDLOGO (1) at col 17, y=23 (x=104). Then 11 lines
  in red-on-grey (`FUN_a360`) starting at row 9 (y=72), left margin col 7 (x=24):

      (13 lines of the publisher's credits text, starting at DS:2f26; read from the EXE)

* 2 High scores `FUN_9a3d`/`FUN_9885` (section 7).
Cycle: Title -> (fade out, credits, fade in) -> (fade out, high scores, fade in) -> (fade out, title, fade
in) ... Each frame calls the hotkey handler (F1 help etc. work here). **Any key or button 1/2** leaves to
the main menu (fade out first if not on the title screen).

There is **no demo playback** in this build: `FUN_5be9`/`FUN_5c5e` (DEMOn.CK1 play/record) exist but
have no callers, and no DEMO files ship. "Restart Demo" just restarts this attract loop.

---------------------------------------------------------------------------------------------------
### 3. Main menu `FUN_92c4` (+ draw callback at 1000:9620, not a Ghidra function)
Drawn over the title screen (title bitmaps on LEVEL90 at tile 2,2); faded in if coming from another
screen. Window `FUN_6165(18,10)` (zoom-open) = cols 14..33, rows 6..17 = **px x 80..239, y 48..143**.
Text (black on white) at left margin col 15, row 7:

    row 7   "   New Game"          (text starts col 18, x=112, y=56)
    row 8   "   Continue Game"
    row 9   "   Story"
    row 10  "   About ID..."
    row 11  "   High Scores"
    row 12  "   Previews!"
    row 13  "   Restart Demo"
    row 14  (blank)
    row 15  "Use the arrows"       ("mouse" / "joystick" instead, per control mode DS:80d0)

**No difficulty selection exists anywhere in the binary** (no strings, no variable): the port's
Easy/Normal/Hard screen is an invention and should be removed. Starting lives are always 4.

Cursor: at col 16 (x=96) on the selected row; glyphs 9,10,11 cycling (one step per loop pass, a pass
waits up to 6 vbl for input). Up/down (direction 0 / 4) slide the cursor **one pixel per vbl over 8 vbl**
(erasing with glyph 0x20), then auto-repeat after up to 20 vbl or on release. Wraps (Up on New Game ->
Restart Demo, Down on Restart Demo -> New Game) with an instant jump, no slide. Initial selection: New
Game. Select: **Space or Enter** (keyboard mode) / any key (mouse/joystick mode) / button (*guess*: the
button path was lost in decompilation). Esc -> "Quit (Y/N)?" (quit to DOS). F-keys work (section 9).
Actions:
0 New Game -> return true (play). 1 Continue Game -> load menu (section 8), plays if a game loaded.
2 Story -> fade out, Story viewer on LEVEL90 (42,2), fade in; back to menu after.
3 About ID... -> fade out, credits screen (as attract screen 1), fade in, wait key/button, fade out.
4 High Scores -> same with the high score screen. 5 Previews! -> section 10.
6 Restart Demo -> back to the attract loop (title, no intro).

---------------------------------------------------------------------------------------------------
### 4. Text viewer `FUN_9fd7(text, top_row, bottom_row)`
Used for: Story `(STORYTXT, 0, 16)`, F1 help `(HELPTEXT, 1, 20)`, Previews `(PREVIEWS, 0, 22)`,
ending `(ENDTEXT, 0, 22)`.

#### 4.1 Load-time reflow `FUN_b109` (text ends at 0x1a)
For each byte:
* `0x1F` -> replaced by `'\r'` = "hard line break": keeps the following CR LF as a real break.
* `CR LF` **not** followed by another CR -> replaced by a single space (the LF is removed): lines inside
  a paragraph are joined.
* runs of `CR LF CR LF ...` (blank lines) are kept unchanged (paragraph breaks, blank lines preserved).
#### 4.2 Line breaking `FUN_b283` (width 38 = 0x26, max 200 lines)
Scan up to 38 chars: a `'\r'` ends the line (it and the following byte are skipped); otherwise wrap at
the last space in the 38 chars (the space is dropped); a 38-char word is hard-cut. Table of
(offset,len) at `DS:a5d4`.
#### 4.3 Drawing `FUN_9e8c`/`FUN_afe7`
* Frame `FUN_5fb6(4, top, 43, bottom)`: full screen width (**x 0..319**).
* Text at col 5 (x=8), rows top+1 .. bottom-1 (visible lines = bottom-top-1: Story 15, Help 18,
  Previews/End 21). Each line: if it starts with `'~'`, the `~` is skipped and the line is drawn with
  glyph+0x80 (red on grey) **and padded with grey (0xa0) to col 42** = a full-width highlight bar;
  otherwise black on white padded with 0x20. Other bytes are drawn as raw glyph indices (TAB = glyph 9,
  0x97..0x9a Keen face, 0x9f bricks in HELPTEXT).
* Status bar under the frame: row bottom+1: glyph 4 at col 4 and col 43, and in red-on-grey at col 5
  `"       ESC to Exit / " 0x8f " " 0x93 " to Read      "` (= "ESC to Exit / [up] [down] to Read");
  row bottom+2: glyph 1 col 4, glyph 2 cols 5..42, glyph 3 col 43.
* For Story the area below row 18 shows LEVEL90 at (42,2); Help overlays the current game screen (scroll
  snapped to tiles, restored afterwards).
#### 4.4 Keys
Initial wait 8 vbl. Down arrow (or joystick down) scrolls one line (8 px hardware copy, new line drawn
at the bottom) every 2 vbl while held; Up arrow likewise; PgDn/PgUp jump by (visible-1) lines (wait for
release). Stops at top / at last page. **Esc or button 1/2 exits** (then waits for button release).
Scan codes: Up 0x48 (`DS:4de8`), Down 0x50 (`4df0`), PgUp 0x49 (`4de9`), PgDn 0x51 (`4df1`), Esc 1.

---------------------------------------------------------------------------------------------------
### 5. Status screen `FUN_0e5a` (opened by **Space**)
Opened from the map loop (`FUN_7cb6`) and via `FUN_1210` (map and levels) when Space (scan 0x39) is held
and G+O+D are not. Pauses the game clock. Window `FUN_6165(28,13)` = cols 9..38, rows 5..19 =
**px x 40..279, y 40..159**. Origin O = (col 10, row 6). Rows relative to O (glyph+0x80 rows are red on
grey, i.e. grey bands; values are black on white):

    r0  (a360) "    SCORE     EXTRA KEEN AT "        full-width grey label band
    r1  values: score right-aligned ending col 19; one grey cell at col 22;
                "extra keen at" = DS:7d3a + 20000 right-aligned ending col 35
    r2  (a360) "    KEENS       SHIP PARTS  "
    r3..r5  grey cell at col 24 on each row (divider)
    r3  Keens: sprite entry 0 (KEENWALKR1) at cols 11,13,..,21 (one per life, max 6), y=(6+3)*8=72
        Ship parts at y=76 (row 9 + 4): cols 26, 29, 32, 35 =
          a8fa: tile 0x1c0 if have else 0x141; a902: 0x1c1/0x142; a8fc: 0x1c2/0x143; a8fe: 0x1c3/0x144
    r6  (a360) " RAYGUN   POGO    KEYCARDS  "
    r7..r9  grey cells at col 18 and col 25
    r7  raygun icon tile 0x19e at col 13, y=108;   keycards (only if held), 16x16 tiles:
        a904 0x1a8 at (col 29, y 107), a906 0x1a9 at (col 33, y 107),
        a908 0x1aa at (col 29, y 125), a90a 0x1ab at (col 33, y 125)
    r8  pogo tile 0x19f at col 21, y=116 if a900
    r10 (a360) " CHARGE  " (cols 10..18), grey cell col 25
    r11 ammo number (black on white) at col 13, row 17;  grey cells col 18, col 25
    r12 (a360) "     PLEASE PRESS A KEY     "
Waits for any key (`FUN_bb70(0)`), then full redraw. Note glyph 0xa0 cells form the grey boxes.

---------------------------------------------------------------------------------------------------
### 6. Small popups (all `FUN_6165` zoom-open unless noted; black text on white; wait = `FUN_6311`)
* **Keens Left** `FUN_8fbc` (on entering the map: at game start and after every death; not after a won
  level): window (16,4) = cols 15..32, rows 9..14 (px 88..263, 72..119); `"   Keens Left"` at
  (16,10); then sprite entry 0x90 (= sprite 36 MAPKEEND1) at cols 17,19,..(max 6 = min(lives,6)),
  y = 91; sound 41 `keensleft`. Shown over the map before the fade-in; then waits up to 60 vbl or a
  key/button, then waits for release.
* **Yorp statue messages** `FUN_255a` (by level number): `FUN_60e6(21,10)` (not animated) = cols
  13..35, rows 6..17. Seven 20-char lines from (14,7), then `Press ENTER:` centred on row 16 (col 18);
  only Enter closes. Levels 2, 6, 9, 10, 11, 12, 15 (texts in DS 2038..2401; level 11 is
  `DS:2038` ...).
* **Ship, parts missing** `FUN_abc2(0x14)`: (20,8) = cols 13..34, rows 7..16; text from (14,8):
  `DS:32be` / `these parts:` / 4 blank rows / `    GO GET THEM!` / `   press a key:`
  (`button:` in joystick/mouse mode). Missing parts only, as tiles 0x141 (a8fa), 0x142 (a902),
  0x143 (a8fc), 0x144 (a8fe) at cols 17, 21, 25, 29, y=88. Wait 15 vbl, then `FUN_af2b`.
* **Quit** (Esc): on LEVEL90 screens `(12,1)` `Quit (Y/N)?` -> Y exits to DOS. Elsewhere `(20,2)`
  `DS:1d6a` / `(T)itle:` -> D exits, T returns to the title (sets `DS:7d34`).
  Exit to DOS writes CTLPANEL.CK1 and prints an embedded 80x25 text-mode ordering screen (UK prices,
  Precision Software Applications); PREVIEWS is NOT involved.
* **Sound** (F2): `(13,1)` `Sound (Y/N)?` -> N off, Y on, other keys leave it unchanged.
* **Cheat** C+T+Space (scan 0x2e,0x14,0x39 all held): `(26,4)` `DS:1da0` / `You just got
  a pogo stick,` / `all the key cards, and` / `lots of ray gun charges.`; sets pogo, all 4 keycards, ammo
  **= 100** (not +100). The window shows the prompt cursor and closes on a key; the status screen
  follows only if Space is still held then (checked in DOSBox: released Space, no status screen).
* **God mode** G+O+D (0x22,0x18,0x20): `(20,1)` `DS:1ea8` / `DS:1eb9`, toggles
  `DS:6c22`.
* **Save** (F5) only on the world map (`DS:a47c` set in the map loop), else `(22,3)` `DS:3112` /
  `DS:3129` / `    press a key:`. See section 8.
* After any of these: game clock restored (ticks saved/restored), keyboard flushed, full redraw.

---------------------------------------------------------------------------------------------------
### 7. High scores
#### SCORES.CK1 (204 bytes = memory block DS:a47e..a549, little-endian)
| file off | DS | content |
|---|---|---|
| 0x00 | a47e | 7 x u32 score |
| 0x1c | a49a | 7 x u16 has part a8fa |
| 0x2a | a4a8 | 7 x u16 has part a902 |
| 0x38 | a4b6 | 7 x u16 has part a8fe |
| 0x46 | a4c4 | 7 x u16 has part a8fc |
| 0x54 | a4d2 | 7 x u16 sum of a944[0..7] (always 0 in Keen 1; *guess*: episode 2 "cities saved") |
| 0x62 | a4e0 | 7 x u16 copy of a954 (always 0 in Keen 1; *guess*: episode 3 field) |
| 0x70 | a4ee | 7 x 13-byte NUL-padded names (max 12 chars) |
| 0xcb | | 1 padding byte |

#### Display `FUN_9885` (LEVEL90 at tile 84,2; tile aligned)
HIGHSCOR (3) at col 15, y=7 (x=88); NAME (4) at col 9, y=44 (x=40); SCORE (5) at col 23, y=44
(x=152); PARTS (6) at col 33, y=44 (x=232). For entry i = 0..6 (row r = 8+2i, y = 64+16i), red on grey:
name at col 9 (x=40); score right-aligned so its last digit is at col 28 (ends at x=200). Parts are
written **into the LEVEL90 tile plane** at screen tile columns 14,15,16,17 (x=224,240,256,272), tile row
4+i: a8fa-flag -> tile 0xdd + i%4, a902 -> 0xed + i%4, a8fc -> 0xf1 + i%4, a8fe -> 0xf5 + i%4 (the
+i%4 staggers animated tiles; *guess*).

#### Game over / entry `FUN_8b87` (after the last life, after quitting to title, and after the finale)
Rank = first i with score > entry i (strictly). Scroll snapped to tiles.
* Not ranked: GAMEOVER (7) at col 16, y=80 (x=96) over the frozen screen, sound 16 `GAMEOVERSND`;
  wait for button release, then up to 360 vbl or any key/button, then **straight back to the title**
  (no high-score table; checked in DOSBox). The frozen screen is redrawn at the tile-snapped scroll
  without windows or sprites (after the finale: bare LEVEL81).
* Ranked: window `FUN_6165(32,13)` = cols 7..40, rows 5..19; GAMEOVER at col 17, y=48 (x=104);
  sound 16; at (9,10) `         SCORE:` + score; collected-part tiles 0x1c0 (a8fa), 0x1c1 (a902),
  0x1c2 (a8fc), 0x1c3 (a8fe) at cols 20,22,24,26, y=92 (only those held); row 14
  `       CONGRATULATIONS!`, row 15 `     You got <first|second|third|fourth|fifth|sixth|last>
  place!`, row 18 `Enter your name:` and input at col 25, max 12 chars (`FUN_6667`, letters come out
  as capitals). Lower entries shift down; names move with a string copy, so the tail of a longer
  name that was in the field survives after the terminator (e.g. `Yorpy\0e`). The new entry's field
  is zero-padded. The port's SCORES.CK1 is byte-identical to the original's after an entry.
* Then: fade out, LEVEL90, high-score table, fade in, show for 2400 ticks or until key/button, fade out,
  back to the title.

---------------------------------------------------------------------------------------------------
### 8. Save / load
* Save `FUN_9acd` (F5, map only): `(20,3)` `DS:3152` / `DS:3167` /
  `    1-9 or ESC:` (accepts '1'..'9' or Esc). If `SAVEDn.CK1` exists: `(20,3)` `DS:318d` /
  `DS:31a1` / `DS:31b2` (Y / N re-asks / Esc). Writes **92 bytes = DS:a8fa..a955 raw**:
  a8fa, a8fc, a8fe (part flags), a900 pogo, a902 (part), a904..a90a keycards, a90c..a92a level 1..16
  done, a92c lives, a92e ammo, a930 score (u32), a934/a938 map Keen x,y (u32), a93c/a940 map scroll x,y
  (u32), a944[8], a954. Then `(29,3)` `DS:31c1` / `DS:31dd` /
  `DS:31fb`.
* Load `FUN_9c73` (menu "Continue Game"): `(25,2)` `  Continue Which Game?` / `       1-9 or ESC:`;
  missing file: `DS:323d` / `DS:3251`; size != 92: `DS:3264` /
  `DS:327f` (sic). Success sets `a8f4 = 1` (map loop keeps the saved position/score).

---------------------------------------------------------------------------------------------------
### 9. Hotkeys `FUN_0c6e` (title, menu, map, levels; uses the last scan code)
Esc = quit prompt; **F1** = help viewer (HELPTEXT); **F2** = sound on/off; **F3** = keyboard config
(`FUN_5453`, "Keyboard Commands" text screen); **F4** = joystick config (`FUN_503d`); **F5** = save.
There is no load hotkey. Cheats/status are in `FUN_1210` (section 5/6): Space = status, C+T+Space,
G+O+D. Default controls (CTLPANEL defaults): arrows (+Home/PgUp/End/PgDn diagonals), Ctrl = button 1
(jump), Alt = button 2 (pogo); both = fire (gameplay agent's area).

---------------------------------------------------------------------------------------------------
### 10. Previews `FUN_96fb` (menu item only)
`FUN_099e(PREVIEW2.CK1)` fullscreen, fade in, wait 300 vbl (~4.3 s), fade out; PREVIEW3.CK1, fade in,
LEVEL90 loaded, wait 300 vbl; then (no fade) the text viewer with PREVIEWS (rows 0..22). Fade out.
Fullscreen picture format (`FUN_099e`, also FINALE.CK1): u32 length (0x8000) then byte-RLE
(`FUN_c101` = port's `decode_rle`: b<0x80 -> next byte repeated b+3 times, b>=0x80 -> b-0x7f literals);
output = 4 planes of 0x2000 bytes, each 40 bytes x 200 rows (8000 used), plane order Blue, Green, Red,
Intensity (map masks 1,2,4,8). Shown at scroll (0,0) of the currently loaded map, picture covers it.

---------------------------------------------------------------------------------------------------
### 11. Lives, scoring
* Start: lives 4, ammo 0, score 0, no items. A death does `lives -= 1`; the game continues while
  **lives >= 0** (so 5 attempts; the status/Keens Left show the remaining count, 0 icons on the last).
* Score is added only by `FUN_0d72`, called only from item pickup (`FUN_4378`): bonus codes 6..10 =
  500, 100, 200, 1000, 5000 (table DS:202e) and **ship part = 10000** (codes 11..14). Raygun pickup
  (code 15) = ammo += 5, no score. Pogo (16) no score.
* Extra life: `DS:7d3a` = last threshold = `(score / 20000) * 20000`; when `score - 7d3a >= 20000`:
  sound 28 `EXTRAMANSND`, lives += 1, 7d3a recomputed. => **one extra Keen every 20000 points**
  (20000, 40000, 60000 ...; no doubling). Status shows `7d3a + 20000`.
* Finale trigger: after any level returns "completed" (or teleport), if all four parts are held ->
  `FUN_823f` immediately (no need to walk to the ship), then high scores. Touching the ship with parts
  missing shows the popup in section 6.

---------------------------------------------------------------------------------------------------
### 12. Finale `FUN_823f`
Sprites passed to the object drawer `FUN_02c9(x32, y32, sprite)` are real sprite numbers:
40 MAPKEENL1, 115 SMALLSHIP1, 116 SMALLSHIP2, 117 POINT, 118 MARK. "frame" = one paced frame (`FUN_0239`).
1. LEVEL80, scroll (0x3000, 0x23000) = camera px (48, 560); MAPKEENL1 at world (0xd000, 0x27000) =
   px (208, 624), i.e. screen (160, 64). Wait 300 vbl. Window `FUN_5fb6(5,15,42,20)`, fade in, type
   (6 vbl per char, `FUN_8203`): `DS:2bdc` / `DS:2c01`
   / `DS:2c24` / `DS:2c49`
2. LEVEL81, wait 240 vbl, fade out; scroll (0,0); fade in. Ship (SMALLSHIP1) at px (100, 80), moved by
   per-frame deltas (px) from DS:2936: 10x(0,-3), (3,-3), (3,-2), (3,-1), (3,0), each step also wait 4 vbl.
   Then 21 frames ship +(3,+1); 201 frames ship and camera both +(3,+1); 61 frames ship +(0,+1) with
   camera y +3 for the first 20; wait 20 vbl; 31 frames SMALLSHIP1 + MARK at ship+(6,-14); 51 frames
   SMALLSHIP2 moving -2 px x; 31 frames SMALLSHIP2 + POINT at ship+(6,-14); then SMALLSHIP1 along
   DS:2a1e deltas: 2x(3,-1), 6x(3,-2), 7x(3,0), 8x(3,1), 8x(3,2), (2,2), 7x(1,2). Wait 60 vbl, fade out.
3. FINALE.CK1 fullscreen (section 10), all windows from col 4, row 15; fade in. Sequence (text typed
   at 6 vbl/char unless noted; "clear" = fill box with black; "click" = sound 25 CLICKSND):
   * box (4,15,27,19): `DS:2c75` / `DS:2c8d` / `DS:2ca1`; 120 vbl;
     clear; 60 vbl; WINDON (12) at col 14, y=0 (x=80) + click; 120 vbl; WINDOFF (13) + click; 300 vbl.
   * box (4,15,27,19): `Shhh, honey...let's` / `DS:2cc8` / `is asleep.`; 180; clear; 60;
     WINDON + click.
   * box (4,15,27,20): `DS:2ce8` typed, then instantly `WHAT IS THIS ONE-EYED` /
     `GREEN THING IN YOUR` / `ROOM!!!!???`; 240; clear.
   * box (4,15,27,18): `Aw, Mom, can't I` / `keep him?`; 180; clear.
   * box (4,15,29,19): `DS:2d54` / `DS:2d6c` / `DS:2d82`;
     180; clear.
   * box (4,15,27,17): `OK, Mom. Goodnight.`; 180. box (4,15,27,17): `Goodnight, dear.`; 180; clear;
     60; WINDOFF + click; 300; WINDON.
   * box (4,15,29,21) + click: `DS:2dbf` / `for Commander Keen! The` / `Vorticon
     Mothership` / `looms above, ready to` / `destroy Earth!`; 300 vbl; fade out.
4. LEVEL81 again at the saved scroll, SMALLSHIP2 at the ship position, fade in, 30 vbl; SMALLSHIP2
   along DS:2972 deltas (8x(-3,-3), 8x(-3,-2), 8x(-3,-1), 7x(-3,0), 2x(-3,1), 2x(-3,2), 4x(-4,2),
   (-4,3), (-3,3), (-2,3)); one frame SMALLSHIP1; 60 vbl; box (12,3,32,5): `TO BE CONTINUED....`
   typed; 400 vbl; sound 41; text viewer ENDTEXT (rows 0..22). Then high scores (section 7).

---------------------------------------------------------------------------------------------------
### 13. Sound
`FUN_bc95(n)` plays SOUNDS.CK1 entry n (16-byte table entries: u16 offset, u8 priority, u8 rate, name)
if sound is not globally disabled and `priority >= current priority`; `FUN_bd21` waits for the end.
One word (PIT divisor, 0 = silence, 0xffff = end) per timer tick => **145.65 Hz** playback rate (the
entry's rate byte 8 is not used by this player; *guess*: 8 = "every tick at 8x18.2 Hz"). F2 toggles
`DS:4eb7` (speaker output).
| n | name | pri | triggered by (function: event) |
|---|---|---|---|
| 1 | WLDWALKSND | 128 | a838 map walk step |
| 2 | WLDBLOCKSND | 200 | a838 map walk blocked |
| 3 | WLDENTERSND | 255 | 7cb6 entering a level from the map |
| 4 / 30 | KEENWALKSND / KEENWLK2SND | 128 | 38e3 Keen walk, alternating by a position bit |
| 5 | KEENBLOKSND | 200 | 38e3, 3f4f walk into a wall |
| 6 | KEENJUMPSND | 128 | 38e3, 3f4f jump |
| 7 | KEENLANDSND | 128 | 38e3 landing |
| 8 | KEENDIESND | 255 | 42ee, 433a Keen dies |
| 9 | GOTBONUSSND | 190 | 4378 bonus item (codes 6..10) |
| 10 | GOTITEMSND | 190 | 4378 raygun / pogo |
| 11 | GOTPARTSND | 255 | 4378 ship part |
| 12 | KEENFIRESND | 200 | 38e3 fire |
| 15 | LVLDONESND | 255 | 4378 exit reached |
| 16 | GAMEOVERSND | 255 | 8b87 game over |
| 18 | TELEPORTSND | 250 | 89c1, abc2 teleport |
| 19 | CHUNKSMASH | 200 | 21ef |
| 21 | BUMPHEADSND | 150 | 38e3, 3f4f head bump |
| 23 | CANNONFIRE | 128 | 20a5 ice cannon |
| 25 | CLICKSND | 250 | 364e; 823f window light click |
| 27 | PLUMMETSND | 128 | 33e1, 38e3 |
| 28 | EXTRAMANSND | 255 | 0d72 extra life |
| 31 | YORPBOPSND | 200 | 464b |
| 32 | GETCARDSND | 240 | 4378 keycard |
| 33 | DOOROPENSND | 230 | 2862 door opens |
| 34 | YORPSCREAM | 250 | 1ab0 Yorp killed |
| 35 | GARGSCREAM | 250 | 1c17 Garg killed |
| 36 | GUNCLICK | 200 | 38e3 fire with no ammo |
| 37 | SHOTHIT | 200 | 464b, 4891, 48d7, 496e (2x), 4a92 shot hits |
| 38 | TANKFIRE | 200 | 201a |
| 39 | vortscream | 255 | 1dbb, 2321 Vorticon |
| 40 | keencicle | 200 | 464b |
| 41 | keensleft | 255 | 8fbc Keens Left popup; 823f before ENDTEXT |
Never triggered: 13 KEENPOGOSND, 14 POGOJUMPSND, 17 HISCORESND, 20 GOINDOORSND, 22 USEKEYSND,
24 SLAMSND, 26 CRYSTALSND, 42..63 unnamed. (29 YORPBUMPSND *is* used: Keen's contact 464b plays it
when a Yorp, Butler or Tank pushes him; see 6.8.) (Gameplay events per function are
the other agents' area; names above for 1ab0..4a92 are from function roles in BRIEF.)

---------------------------------------------------------------------------------------------------
### 14. Port implications (game-core/src/lib.rs)
1. **Delete `Mode::Difficulty`, `enum Difficulty`, `draw_difficulty`, `diff_index`** and the test
   `menu_picks_difficulty_and_sets_lives`. Lives always start at 4 (`START_LIVES` is correct; drop the
   "approximate" comment).
2. **Game over rule**: `lives -= 1` on death and game over only when `lives < 0` (5 attempts). Today the
   port ends at `lives <= 0`.
3. **Starting ammo is 0**, not 5 (`carry_ammo = 5` in `new()`/`begin()`); raygun pickup gives +5.
4. **Ship part = +10000 points** (codes 11..14); bonus values 500/100/200/1000/5000 already match.
5. **Extra life every 20000 points** (play EXTRAMANSND); track `next_extra = (score/20000+1)*20000`.
6. **Finale** right after leaving the level that completes the parts (not on pickup, not on touching
   the ship): add `Mode::Finale` that scripts section 12 (needs LEVEL80, LEVEL81, FINALE.CK1 via
   `decode_rle` + planar 4x0x2000, ENDTEXT viewer), then high scores. The `won` flag set on pickup
   should instead start the finale on level exit.
7. **Title**: replace `draw_title` with LEVEL90 rendered at camera (32,32) + TITLE bitmap at (32,1) +
   F1HELP at (96,182) (needs bitmaps from EGAHEAD in `Graphics`; render must allow LEVEL90). Add the
   one-time Apogee/id intro (Mode::Intro) and the attract cycle Title -> credits -> high scores, 2400
   ticks (16.5 s) each, with fades; any key/button -> menu.
8. **Main menu**: 7 items with exact labels/positions (section 3), zoom-open window, spinning-ball
   cursor (glyphs 9-11) sliding 1 px/vbl, wrap, Space/Enter select. Wire: New Game, Continue Game
   (save slots 1-9 if the shell offers storage; else hide behaviour but keep the label), Story, About
   ID..., High Scores, Previews!, Restart Demo (= back to attract).
9. **Text viewer**: replace hard-coded `draw_story`/`draw_help` with a generic viewer over the real
   STORYTXT/HELPTEXT/PREVIEWS/ENDTEXT files: reflow (0x1F / CRLF rules), 38-col wrap, '~' highlight bars
   (glyph+0x80, grey fill to col 42), frame (4,top)-(43,bottom), status bar, Up/Down/PgUp/PgDn,
   Esc/button exits. The shell must `load_file` those four files.
10. **Font rendering**: add an opaque glyph blit (8x8 cell incl. colour 0) and use glyph indices directly
    (ASCII for black-on-white, ASCII+0x80 for red-on-grey); keep `draw_text` transparency only if a
    caller really needs it (none in the original).
11. **Window helper**: `draw_box(x1,y1,x2,y2)` with glyphs 1..8 + 0x20 fill, `centred_box(w,h)` with
    centre (23,11) in cols and the zoom-open animation (one size step per vbl), and the col->pixel rule
    `x = (col-4)*8 - (camera_x & 15)`, `y = row*8`.
12. **Status screen** on Space (map and levels), layout per section 5, freezing the game until a key.
13. **Keens Left** popup on entering the map at game start and after each death (sound 41), max 6
    MAPKEEND1 icons, ~60 vbl or key.
14. **Yorp statue messages** (levels 2,6,9,10,11,12,15; Enter to close) and the **ship missing-parts**
    popup on the map, exact texts in section 6.
15. **High scores**: parse/write SCORES.CK1 (layout section 7), game-over GAMEOVER bitmap or name entry
    (12 chars), table screen on LEVEL90 at camera (1344,32). If the shell can't persist, keep it in
    memory.
16. **Hotkeys** (if the input bitfield grows): F1 help viewer, F2 sound toggle, F5 save (map only, else
    the "ONLY on the World Map!" popup), Esc quit prompt ("Quit to (D)os or (T)itle:" -> T = title),
    cheats C+T+Space (pogo, 4 keycards, ammo=100, then status) and G+O+D (god mode toggle).
17. **Fades**: implement the 3-step EGA palette fades (section 0) between screens; border/overscan is
    cyan (colour 3) if the shell draws a border.
18. **Save file**: the 92-byte file is raw DS:a8fa..a955; offset 0 = part flag a8fa, 2 = a8fc, 4 = a8fe,
    6 = pogo, 8 = a902. Pickup code 11 sets a8fa, 12 a902, 13 a8fc, 14 a8fe. The port's `save()` maps
    offset 0 to `parts[1]` while its pickup handler maps code 11 to `parts[0]`: these disagree; per the
    executable offset 0 must hold the part from code 11, offset 2 code 13, offset 4 code 14, offset 8
    code 12. (Which physical part each code is - joystick/battery/vacuum/whiskey - is not settled
    here.) Lives at offset 50 are the raw remaining count (can be 0 and still alive).
19. **Timing**: UI waits in the original are in vbl (70 Hz) and game timers in 145.65 Hz ticks with a
    6..15 tick frame step; convert both to the port's fixed tick rate.

#### Unresolved
* Button-press selection in the main menu (decompiled variable `local_c` is never written; likely
  button 1 via the joystick path).
* Whether "Continue Game" should be shown/working in the web shell (needs persistent storage).
* Exact meaning of SCORES fields 0x54/0x62 and save fields a944/a954 (zero in Keen 1).
* Physical identity of part flags a8fa/a902/a8fc/a8fe (tiles 0x1c0..0x1c3 in that order).

---------------------------------------------------------------------------------------------------
## Replaying recorded input (verification method)

`FUN_5ace` has a demo player: with `DS:94c4 = 1` it returns one byte per call from the buffer at the
pointer `DS:80f4` (bit 0 button 1, bit 1 button 2, bits 2-5 direction 0..8), instead of reading the
keyboard. Writing a byte stream at `DS:8103`, pointing `80f4` at it and setting `94c4 = 1` feeds the
original exact per-frame input. An execute breakpoint at `1000:0239` (frame start; CS = 0x1F5 in a
DOSBox session with DS = 0x152B) stops once per frame; there Keen's and all objects' state, the tics
of the last frame (`DS:698c`) and the generator state (`4ecb`, `4fcd`, `4fcf`, `4fd1[18]`) can be read.
The first stop in a level is a setup render before the level loop (no thinks, no input read), so
recorded stop k+1 is game frame k. The pogo-air think calls `5ace` a second time, consuming an extra
byte in those frames. Tics are 6 except the first frame after loading (15) and occasional slow frames.

Results: two streams on level 2 (587 frames: walking, running jumps, jumps after landing, Alt, firing)
and synced recordings of level 3 (114 frames up to Keen's death, all 14 objects) and level 8 (400 frames
in god mode, 15 objects plus tank shots and splashes) match the port exactly, frame by frame, after four
fixes the recordings exposed: the level-edge clamp tests the pre-move position (one-frame overshoot),
the walk think starts the wind-up before steering as well as after, a fresh button 2 press stops Keen
even without the pogo, and firing from the ground needs both buttons fresh. A pogo recording on level 9
(356 frames, replayed with the double read) found a fifth: dismounting on the ground (40dd) leaves vx
at 0, it does not restore the saved pogo speed.

Every level has now been recorded this way (a random 300-frame stream per level with walking, jumps,
pogo and firing) and all 16 replay exactly up to the level's end. They found three more differences:
mounting the pogo in mid-air (3d1c) does not require button 1 to be up; the shooting pose (3e97) ends at
`7fd6 > 0x1e` (30), not 35; and Keen's jump/pogo base sprite (object field +0x26, `7fd2`) is never reset.
The level setup (`FUN_4bfb`) writes only kind, awake, think, contact, vx, vy and sprite of object 0, and
the program clears the object table only once at start-up, so a level starts with the base left from
the last jump or pogo in an earlier level (0 if there was none). It matters for the first ground-pogo
frames, whose sprite (base + 1) sets the collision box: a pogo base has a box top 1 px higher than a walk
or jump base, which decides whether the first bounce hits a ceiling (seen on level 14).
To replay, the port needs the original's ammo, pogo and that base at level entry.

