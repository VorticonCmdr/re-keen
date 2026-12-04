//! Building blocks of the presentation layer (KEEN1.EXE's title, menu,
//! windows, text viewer and high scores): see the presentation section of
//! `docs/keen1-re-notes.md`.
//!
//! Every piece of game text is read from the original files at run time:
//! strings from KEEN1.EXE by their data-segment offset, documents from the
//! text files. None of it is stored in this repository.

use crate::ui::Canvas;

/// The unpacked executable's data segment, for reading strings by offset.
#[derive(Default, Clone)]
pub struct Strings {
    image: Vec<u8>,
    ds: usize,
}

/// Data-segment offsets of the strings the presentation uses (KEEN1.EXE 1.34).
pub mod ds {
    pub const QUIT_YN: u16 = 0x1d5d;
    pub const QUIT_DOS_OR: u16 = 0x1d6a;
    pub const QUIT_TITLE: u16 = 0x1d7c;
    pub const SOUND_YN: u16 = 0x1d93;
    pub const CHEAT: [u16; 4] = [0x1da0, 0x1db7, 0x1dd3, 0x1deb];
    pub const STATUS_ROWS: [u16; 5] = [0x1e04, 0x1e25, 0x1e4c, 0x1e79, 0x1e8b];
    pub const GOD_ON: u16 = 0x1ea8;
    pub const GOD_OFF: u16 = 0x1eb9;
    pub const STATUES: [(u8, u16, usize); 7] =
        [(2, 0x2038, 7), (6, 0x20d2, 7), (9, 0x216c, 7), (10, 0x2206, 7), (11, 0x22a0, 4), (12, 0x22f8, 7), (15, 0x2393, 6)];
    pub const PRESS_ENTER: u16 = 0x2417;
    pub const DEFAULT_NAMES: [u16; 3] = [0x28f7, 0x2906, 0x2915];
    pub const PLACES: [u16; 7] = [0x2acb, 0x2ad2, 0x2ad9, 0x2ae0, 0x2ae7, 0x2aee, 0x2af5];
    pub const FINALE_MAP: [u16; 4] = [0x2bdc, 0x2c01, 0x2c24, 0x2c49];
    pub const FINALE_HOME: [u16; 3] = [0x2c75, 0x2c8d, 0x2ca1];
    pub const FINALE_HONEY: [u16; 3] = [0x2cb3, 0x2cc8, 0x2cdd];
    pub const FINALE_BILLY: [u16; 4] = [0x2ce8, 0x2cff, 0x2d16, 0x2d2b];
    pub const FINALE_AW_MOM: [u16; 2] = [0x2d38, 0x2d4a];
    pub const FINALE_WELL: [u16; 3] = [0x2d54, 0x2d6c, 0x2d82];
    pub const FINALE_OK_MOM: u16 = 0x2d9a;
    pub const FINALE_GOODNIGHT: u16 = 0x2dae;
    pub const FINALE_NO_SLEEP: [u16; 5] = [0x2dbf, 0x2dd6, 0x2def, 0x2e04, 0x2e1b];
    pub const TO_BE_CONTINUED: u16 = 0x2e2a;
    pub const GAMEOVER_SCORE: u16 = 0x2e3e;
    pub const CONGRATULATIONS: u16 = 0x2e4e;
    pub const YOU_GOT: u16 = 0x2e67;
    pub const PLACE_NAME: u16 = 0x2e75;
    pub const KEENS_LEFT: u16 = 0x2e90;
    pub const MENU: [u16; 7] = [0x2e9e, 0x2eab, 0x2ebd, 0x2ec7, 0x2ed7, 0x2ee7, 0x2ef5];
    pub const USE_THE: u16 = 0x2f07;
    pub const ARROWS: u16 = 0x2f10;
    pub const CREDITS: [u16; 11] = [0x2f26, 0x2f4e, 0x2f76, 0x2f9e, 0x2fc6, 0x2fee, 0x3016, 0x303e, 0x3066, 0x308e, 0x30b6];
    pub const SAVE_ONLY_MAP: [u16; 3] = [0x3112, 0x3129, 0x3141];
    pub const SAVE_WHICH: [u16; 3] = [0x3152, 0x3167, 0x317d];
    pub const SAVE_EXISTS: [u16; 3] = [0x318d, 0x31a1, 0x31b2];
    pub const SAVE_DONE: [u16; 3] = [0x31c1, 0x31dd, 0x31fb];
    pub const LOAD_WHICH: [u16; 2] = [0x3212, 0x322a];
    pub const LOAD_MISSING: [u16; 2] = [0x323d, 0x3251];
    pub const LOAD_BAD: [u16; 2] = [0x3264, 0x327f];
    pub const VIEWER_BAR: u16 = 0x3297;
    pub const SHIP: [u16; 4] = [0x32be, 0x32e5, 0x32f7, 0x3303];
}

impl Strings {
    /// The RNG table sits at DS:4ecd; its first bytes locate the segment.
    const RNG_AT: usize = 0x4ecd;
    const RNG_SIGNATURE: [u8; 8] = [0, 8, 109, 220, 222, 241, 149, 107];

    pub fn find(image: &[u8]) -> Strings {
        match image.windows(8).position(|w| w == Self::RNG_SIGNATURE) {
            Some(at) if at >= Self::RNG_AT => Strings { image: image.to_vec(), ds: at - Self::RNG_AT },
            _ => Strings::default(),
        }
    }

    /// The NUL-terminated bytes at `DS:off` (empty if unknown).
    pub fn bytes(&self, off: u16) -> &[u8] {
        let at = self.ds + off as usize;
        if self.image.is_empty() || at >= self.image.len() {
            return &[];
        }
        let end = self.image[at..].iter().position(|&b| b == 0).map_or(self.image.len(), |e| at + e);
        &self.image[at..end]
    }

    /// The string at `DS:off`.
    pub fn get(&self, off: u16) -> String {
        String::from_utf8_lossy(self.bytes(off)).into_owned()
    }

    /// `n` consecutive strings starting at `DS:off`.
    pub fn run(&self, off: u16, n: usize) -> Vec<String> {
        let mut at = off as usize;
        (0..n)
            .map(|_| {
                let s = self.bytes(at as u16).to_vec();
                at += s.len() + 1;
                String::from_utf8_lossy(&s).into_owned()
            })
            .collect()
    }
}

// --- the text viewer (FUN_b109, FUN_b283, FUN_afe7, FUN_9e8c) ------------------

const EOF: u8 = 0x1a;

/// A reflowed text file and its line table.
#[derive(Clone, Default)]
pub struct TextDoc {
    text: Vec<u8>,
    lines: Vec<(usize, usize)>,
}

impl TextDoc {
    pub fn new(bytes: &[u8]) -> TextDoc {
        let text = reflow(bytes);
        let lines = wrap(&text, 38, 200);
        TextDoc { text, lines }
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Draw the viewer (`FUN_9e8c`): a full-width frame from row `top` to
    /// `bottom`, the status bar under it, and the lines from `first`.
    pub fn draw(&self, c: &mut Canvas, strings: &Strings, first: usize, top: i32, bottom: i32) {
        c.frame(4, top, 43, bottom);
        c.glyph(4, bottom + 1, 4);
        c.glyph(43, bottom + 1, 4);
        c.glyph(4, bottom + 2, 1);
        c.glyph(43, bottom + 2, 3);
        for col in 5..43 {
            c.glyph(col, bottom + 2, 2);
        }
        for (i, &b) in strings.bytes(ds::VIEWER_BAR).iter().enumerate() {
            c.glyph(5 + i as i32, bottom + 1, b.wrapping_add(0x80));
        }
        let visible = (bottom - top - 1).max(0) as usize;
        for (row, &(start, len)) in self.lines.iter().skip(first).take(visible).enumerate() {
            let row = top + 1 + row as i32;
            let mut line = &self.text[start..start + len];
            if line.last() == Some(&b'\r') {
                line = &line[..line.len() - 1];
            }
            let mut add = 0u8;
            if line.first() == Some(&b'~') {
                add = 0x80;
                line = &line[1..];
            }
            let mut col = 5;
            for &b in line {
                c.glyph(col, row, b.wrapping_add(add));
                col += 1;
            }
            while col <= 42 {
                c.glyph(col, row, 0x20 + add);
                col += 1;
            }
        }
    }
}

/// `FUN_b109`: join the lines of each paragraph. A 0x1F becomes a hard line
/// break; a CR LF followed by another CR (a blank line) is kept; any other
/// CR LF becomes a space. The result ends with 0x1A.
pub fn reflow(bytes: &[u8]) -> Vec<u8> {
    let end = bytes.iter().position(|&b| b == EOF).unwrap_or(bytes.len());
    let t = &bytes[..end];
    let mut out = Vec::with_capacity(end + 1);
    let mut i = 0;
    while i < t.len() {
        match t[i] {
            0x1f => {
                out.push(b'\r');
                i += 1;
            }
            b'\r' if t.get(i + 2) == Some(&b'\r') => {
                while i < t.len() && t[i] == b'\r' {
                    out.push(b'\r');
                    if let Some(&lf) = t.get(i + 1) {
                        out.push(lf);
                    }
                    i += 2;
                }
            }
            b'\r' => {
                out.push(b' ');
                i += 2;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    out.push(EOF);
    out
}

/// `FUN_b283`: break reflowed text into lines of at most `width` characters:
/// a CR ends a line (the line keeps it; the byte after it is skipped);
/// otherwise wrap at the last space, or cut a word that fills the line.
pub fn wrap(t: &[u8], width: usize, max: usize) -> Vec<(usize, usize)> {
    let mut lines = Vec::new();
    let mut start = 0;
    loop {
        let mut ended = false;
        let mut u = start;
        while u < start + width {
            match t.get(u) {
                None | Some(&EOF) => {
                    lines.push((start, u - start));
                    return lines;
                }
                Some(&b'\r') => {
                    lines.push((start, u - start + 1));
                    start = u + 2;
                    ended = true;
                    break;
                }
                _ => u += 1,
            }
        }
        if !ended {
            let mut v = u;
            while v > start && t.get(v) != Some(&b' ') {
                v -= 1;
            }
            if v > start {
                lines.push((start, v - start));
                start = v + 1;
            } else {
                lines.push((start, width));
                start += width;
            }
        }
        if lines.len() == max {
            lines.pop();
            return lines;
        }
    }
}

// --- high scores (SCORES.CK1) ---------------------------------------------------

/// One row of the high-score table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScoreEntry {
    pub score: u32,
    /// Ship parts by pickup behaviour 11..=14.
    pub parts: [bool; 4],
    /// Two fields Keen 1 always leaves zero (used by later episodes).
    pub extra: [u16; 2],
    pub name: String,
}

/// The seven-entry table, stored as the 204-byte SCORES.CK1.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HighScores {
    pub entries: Vec<ScoreEntry>,
    /// The 13-byte name fields as stored. The original moves names down with
    /// a string copy, so bytes after a shorter name's terminator survive.
    raw: [[u8; 13]; 7],
}

/// A name zero-padded to its 13-byte field (at most 12 characters).
fn name_field(name: &str) -> [u8; 13] {
    let mut f = [0u8; 13];
    let n = name.len().min(12);
    f[..n].copy_from_slice(&name.as_bytes()[..n]);
    f
}

impl HighScores {
    pub const FILE_SIZE: usize = 204;

    /// File offsets of the part flags by pickup behaviour 11, 12, 13, 14.
    const PART_AT: [usize; 4] = [0x1c, 0x2a, 0x46, 0x38];

    /// The table the original creates when SCORES.CK1 is missing: seven
    /// scores of 100 with the three default names in turn.
    pub fn default_table(strings: &Strings) -> HighScores {
        let names: Vec<String> = ds::DEFAULT_NAMES.iter().map(|&o| strings.get(o)).collect();
        let entries: Vec<ScoreEntry> =
            (0..7).map(|i| ScoreEntry { score: 100, name: names[i % 3].clone(), ..ScoreEntry::default() }).collect();
        let raw = std::array::from_fn(|i| name_field(&entries[i].name));
        HighScores { entries, raw }
    }

    pub fn parse(b: &[u8]) -> Option<HighScores> {
        if b.len() < Self::FILE_SIZE - 1 {
            return None;
        }
        let u16_at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
        let entries = (0..7)
            .map(|i| {
                let name = &b[0x70 + i * 13..0x70 + (i + 1) * 13];
                let name = &name[..name.iter().position(|&c| c == 0).unwrap_or(13)];
                ScoreEntry {
                    score: u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap()),
                    parts: Self::PART_AT.map(|o| u16_at(o + i * 2) != 0),
                    extra: [u16_at(0x54 + i * 2), u16_at(0x62 + i * 2)],
                    name: String::from_utf8_lossy(name).into_owned(),
                }
            })
            .collect();
        let raw = std::array::from_fn(|i| b[0x70 + i * 13..0x70 + (i + 1) * 13].try_into().unwrap());
        Some(HighScores { entries, raw })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![0u8; Self::FILE_SIZE];
        for (i, e) in self.entries.iter().take(7).enumerate() {
            b[i * 4..i * 4 + 4].copy_from_slice(&e.score.to_le_bytes());
            for (k, &o) in Self::PART_AT.iter().enumerate() {
                b[o + i * 2] = e.parts[k] as u8;
            }
            b[0x54 + i * 2..0x56 + i * 2].copy_from_slice(&e.extra[0].to_le_bytes());
            b[0x62 + i * 2..0x64 + i * 2].copy_from_slice(&e.extra[1].to_le_bytes());
            let field = &self.raw[i];
            let stored = &field[..field.iter().position(|&c| c == 0).unwrap_or(13)];
            let field = if stored == e.name.as_bytes() { *field } else { name_field(&e.name) };
            b[0x70 + i * 13..0x70 + (i + 1) * 13].copy_from_slice(&field);
        }
        b
    }

    /// The place a score would take (first entry it strictly beats).
    pub fn rank(&self, score: u32) -> Option<usize> {
        self.entries.iter().position(|e| score > e.score)
    }

    /// Insert at `rank`, shifting lower entries down.
    pub fn insert(&mut self, rank: usize, entry: ScoreEntry) {
        for i in (rank + 1..7).rev() {
            let src = self.raw[i - 1];
            let len = src.iter().position(|&c| c == 0).map_or(13, |n| n + 1);
            self.raw[i][..len].copy_from_slice(&src[..len]);
        }
        if rank < 7 {
            self.raw[rank] = name_field(&entry.name);
        }
        self.entries.insert(rank, entry);
        self.entries.truncate(7);
    }
}

// --- palette fades (FUN_6d00 / FUN_6d44) -----------------------------------------

/// Show the frame at fade level 0 (black) to 3 (full palette). Level 1 shows
/// only the bright colours 9..15, as the dark ones 1..7; level 2 shows 8..15.
pub fn fade(fb: &mut [u8], level: u8) {
    match level {
        0 => fb.fill(0),
        1 => fb.iter_mut().for_each(|p| *p = if *p >= 9 { *p - 8 } else { 0 }),
        2 => fb.iter_mut().for_each(|p| *p = if *p >= 8 { *p } else { 0 }),
        _ => {}
    }
}

/// The byte-RLE fullscreen picture (PREVIEW2/3.CK1, FINALE.CK1): a u32
/// length, then RLE data that expands to four 0x2000-byte planes of 40x200
/// bytes (blue, green, red, intensity). Returns 320x200 colour indices.
pub fn decode_picture(bytes: &[u8]) -> Option<Vec<u8>> {
    let data = crate::formats::decode_rle(bytes).ok()?;
    if data.len() < 4 * 0x2000 {
        return None;
    }
    let mut out = vec![0u8; 320 * 200];
    for (p, px) in out.iter_mut().enumerate() {
        let at = p / 8;
        let bit = 0x80 >> (p % 8);
        let mut c = 0;
        for plane in 0..4 {
            if data[plane * 0x2000 + at] & bit != 0 {
                c |= 1 << plane;
            }
        }
        *px = c;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &[u8]) -> Vec<String> {
        let t = reflow(text);
        wrap(&t, 38, 200)
            .iter()
            .map(|&(s, l)| String::from_utf8_lossy(&t[s..s + l]).trim_end_matches('\r').to_string())
            .collect()
    }

    #[test]
    fn paragraphs_join_and_blank_lines_stay() {
        let text = b"one two\r\nthree\r\n\r\nfour\x1f\r\nfive\r\n\x1a";
        assert_eq!(lines(text), ["one two three", "", "four", "five "]);
    }

    #[test]
    fn long_lines_wrap_at_spaces_or_are_cut() {
        let word = "x".repeat(45);
        let text = format!("aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii\r\n\r\n{word}\x1a");
        let l = lines(text.as_bytes());
        assert_eq!(l[0], "aaaa bbbb cccc dddd eeee ffff gggg");
        assert_eq!(l[1], "hhhh iiii");
        assert_eq!(l[3].len(), 38);
        assert_eq!(l[4].len(), 7);
    }

    #[test]
    fn high_scores_round_trip() {
        let mut t = HighScores::default();
        for i in 0..7 {
            t.entries.push(ScoreEntry { score: 1000 - i * 100, parts: [i == 0, false, i == 1, true], extra: [0, 0], name: format!("N{i}") });
        }
        let b = t.to_bytes();
        assert_eq!(b.len(), 204);
        let mut parsed = HighScores::parse(&b).unwrap();
        assert_eq!(parsed.entries, t.entries);
        assert_eq!(t.rank(950), Some(1));
        // Names move down with a string copy: "N0" copied over "LONGER"
        // leaves that name's tail behind, as the original does.
        parsed.entries[1].name = "LONGER".into();
        let mut p2 = HighScores::parse(&parsed.to_bytes()).unwrap();
        p2.insert(0, ScoreEntry { score: 2000, name: "AB".into(), ..ScoreEntry::default() });
        let b2 = p2.to_bytes();
        assert_eq!(&b2[0x70..0x70 + 13], b"AB\0\0\0\0\0\0\0\0\0\0\0");
        assert_eq!(&b2[0x70 + 13..0x70 + 20], b"N0\0GER\0");
        assert_eq!(&b2[0x70 + 26..0x70 + 33], b"LONGER\0");
        assert_eq!(t.rank(400), None);
        // Part flags: behaviour 11 at 0x1c, 13 at 0x46, 14 at 0x38.
        assert_eq!((b[0x1c], b[0x46 + 2], b[0x38]), (1, 1, 1));
    }

    #[test]
    fn fades_step_through_the_palette_tables() {
        let mut fb: Vec<u8> = (0..16).collect();
        fade(&mut fb, 1);
        assert_eq!(fb, [0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7]);
        let mut fb: Vec<u8> = (0..16).collect();
        fade(&mut fb, 2);
        assert_eq!(&fb[..9], [0, 0, 0, 0, 0, 0, 0, 0, 8]);
    }
}
