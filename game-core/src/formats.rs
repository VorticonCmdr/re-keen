//! Decoders for the original Commander Keen 1 data, ported from the JavaScript
//! asset viewer (`src/formats.js`, `src/pklite.js`) and kept byte-for-byte
//! compatible with it. These live in the core so the desktop shell shares them.
//!
//! Step 2 scope: the compression and level readers the game needs to load its
//! own data — LZW, RLE, RLEW, PKLite and the level reader (which builds on
//! RLEW). Planar/EGA image decoding and sound synthesis arrive with rendering
//! and audio in later steps.
//!
//! Every reader returns [`DecodeResult`]; the error messages mirror the JS
//! `throw`s (the viewer's tests match on substrings like "Truncated" or
//! "mismatch"), so the same golden vectors verify both implementations.

use core::fmt;

const MAX_EXPANDED: u32 = 16 * 1024 * 1024;

/// A decode failure, carrying a message compatible with the JS decoders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError(pub String);

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DecodeError {}

pub type DecodeResult<T> = Result<T, DecodeError>;

fn err<T>(message: impl Into<String>) -> DecodeResult<T> {
    Err(DecodeError(message.into()))
}

#[inline]
fn u16le(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

#[inline]
fn u32le(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The little-endian expanded-length header shared by the LZW/RLE/RLEW blobs.
fn size_of(bytes: &[u8], alignment: u32) -> DecodeResult<usize> {
    if bytes.len() < 4 {
        return err("Missing expanded-length header");
    }
    let size = u32le(bytes, 0);
    if !(size > 0 && size <= MAX_EXPANDED && size % alignment == 0) {
        return err("Invalid expanded length");
    }
    Ok(size as usize)
}

// ---------------------------------------------------------------------------
// LZW
// ---------------------------------------------------------------------------

/// Reads codes most-significant-bit-first from a byte slice.
struct MsbBits<'a> {
    bytes: &'a [u8],
    bit: usize,
}

impl MsbBits<'_> {
    fn read(&mut self, width: usize) -> DecodeResult<u32> {
        if self.bit + width > self.bytes.len() * 8 {
            return err("LZW stream is missing its end marker");
        }
        let mut value = 0u32;
        for _ in 0..width {
            let byte = self.bytes[self.bit >> 3];
            let bit = (byte >> (7 - (self.bit & 7))) & 1;
            value = (value << 1) | bit as u32;
            self.bit += 1;
        }
        Ok(value)
    }
}

/// Decode an id Software variable-width LZW blob (9–12 bit codes, MSB-first,
/// codes 256 = error and 257 = end), returning exactly the declared length.
pub fn decode_lzw(bytes: &[u8]) -> DecodeResult<Vec<u8>> {
    let size = size_of(bytes, 1)?;
    if bytes.len() < 7 {
        return err("Truncated LZW header");
    }
    let max_bits = u16le(bytes, 4) as usize;
    if !(9..=12).contains(&max_bits) {
        return err("Unsupported LZW code width");
    }

    let capacity = 1usize << max_bits;
    let mut dictionary: Vec<Option<Vec<u8>>> = Vec::with_capacity(capacity);
    for i in 0..capacity {
        dictionary.push(if i < 256 { Some(vec![i as u8]) } else { None });
    }

    let mut output = vec![0u8; size];
    let mut reader = MsbBits { bytes, bit: 48 };
    let mut width = 9usize;
    let mut next = 258usize;
    let mut written = 0usize;
    let mut previous: Option<Vec<u8>> = None;

    loop {
        let code = reader.read(width)? as usize;
        if code == 257 {
            break;
        }
        if code == 256 {
            return err("LZW error marker");
        }

        let entry: Vec<u8> = match dictionary[code].clone() {
            Some(entry) => entry,
            None => match previous.as_ref() {
                Some(prev) if code == next => {
                    let mut entry = prev.clone();
                    entry.push(prev[0]);
                    entry
                }
                _ => return err(format!("Invalid LZW dictionary reference {code}")),
            },
        };

        if written + entry.len() > size {
            return err("LZW output exceeds declared length");
        }
        output[written..written + entry.len()].copy_from_slice(&entry);
        written += entry.len();

        if let Some(prev) = previous.as_ref() {
            if next < dictionary.len() {
                let mut added = prev.clone();
                added.push(entry[0]);
                dictionary[next] = Some(added);
                next += 1;
                if next == (1 << width) - 1 && width < max_bits {
                    width += 1;
                }
            }
        }
        previous = Some(entry);
    }

    if written != size {
        return err(format!("LZW length mismatch: {written} / {size}"));
    }
    Ok(output)
}

// ---------------------------------------------------------------------------
// RLE (byte run-length)
// ---------------------------------------------------------------------------

/// Decode a byte RLE blob: control bytes with the high bit set introduce a
/// literal run of `(control & 127) + 1` bytes, otherwise a repeat of
/// `control + 3` copies of the next byte. The final packet of the original
/// preview files runs into padding; that packet is consumed whole but only the
/// declared length is retained.
pub fn decode_rle(bytes: &[u8]) -> DecodeResult<Vec<u8>> {
    let size = size_of(bytes, 1)?;
    let mut output = vec![0u8; size];
    let mut input = 4usize;
    let mut written = 0usize;

    while written < output.len() {
        if input >= bytes.len() {
            return err("Truncated RLE control");
        }
        let control = bytes[input];
        input += 1;
        let count = if control & 128 != 0 {
            (control & 127) as usize + 1
        } else {
            control as usize + 3
        };
        let retained = count.min(output.len() - written);

        if control & 128 != 0 {
            if input + count > bytes.len() {
                return err("Truncated RLE literals");
            }
            output[written..written + retained].copy_from_slice(&bytes[input..input + retained]);
            input += count;
        } else {
            if input >= bytes.len() {
                return err("Truncated RLE repeat");
            }
            let value = bytes[input];
            input += 1;
            for slot in &mut output[written..written + retained] {
                *slot = value;
            }
        }
        written += count;
    }
    Ok(output)
}

// ---------------------------------------------------------------------------
// RLEW (word run-length, used by level maps)
// ---------------------------------------------------------------------------

/// Decode a word RLE blob. Each 16-bit word is emitted verbatim, except the
/// escape word `0xFEFE` which is followed by a count word and a value word.
pub fn decode_rlew(bytes: &[u8]) -> DecodeResult<Vec<u8>> {
    let size = size_of(bytes, 2)?;
    let mut output = vec![0u8; size];
    let mut input = 4usize;
    let mut written = 0usize;

    while written < size {
        if input + 2 > bytes.len() {
            return err("Truncated RLEW word");
        }
        let mut value = u16le(bytes, input);
        input += 2;
        let mut count = 1usize;
        if value == 0xFEFE {
            if input + 4 > bytes.len() {
                return err("Truncated RLEW run");
            }
            count = u16le(bytes, input) as usize;
            value = u16le(bytes, input + 2);
            input += 4;
        }
        if written + count * 2 > size {
            return err("RLEW output exceeds declared length");
        }
        let bytes_val = value.to_le_bytes();
        for _ in 0..count {
            output[written] = bytes_val[0];
            output[written + 1] = bytes_val[1];
            written += 2;
        }
    }
    Ok(output)
}

// ---------------------------------------------------------------------------
// Level maps
// ---------------------------------------------------------------------------

/// A decoded level: two tile planes plus the surrounding bytes, preserved so
/// the map can be re-encoded exactly (the viewer's level editor relies on this).
#[derive(Debug, Clone)]
pub struct Level {
    pub width: usize,
    pub height: usize,
    pub tiles: Vec<u16>,
    pub objects: Vec<u16>,
    pub header: Vec<u8>,
    pub tile_padding: Vec<u8>,
    pub object_padding: Vec<u8>,
    pub trailing: Vec<u8>,
}

/// Decompress (RLEW) and parse a level file into its two planes.
pub fn read_level(bytes: &[u8]) -> DecodeResult<Level> {
    let expanded = decode_rlew(bytes)?;
    if expanded.len() < 32 {
        return err("Truncated level header");
    }
    let width = u16le(&expanded, 0) as usize;
    let height = u16le(&expanded, 2) as usize;
    let plane_size = u16le(&expanded, 14) as usize;

    if !(width > 0 && height > 0 && width * height <= 1024 * 1024) {
        return err("Invalid map dimensions");
    }
    if !(u16le(&expanded, 4) == 2
        && plane_size >= width * height * 2
        && plane_size % 16 == 0
        && 32 + plane_size * 2 <= expanded.len())
    {
        return err("Invalid map planes");
    }

    let plane = |offset: usize| -> Vec<u16> {
        (0..width * height)
            .map(|i| u16le(&expanded, offset + i * 2))
            .collect()
    };
    let useful = width * height * 2;

    Ok(Level {
        width,
        height,
        tiles: plane(32),
        objects: plane(32 + plane_size),
        header: expanded[0..32].to_vec(),
        tile_padding: expanded[32 + useful..32 + plane_size].to_vec(),
        object_padding: expanded[32 + plane_size + useful..32 + plane_size * 2].to_vec(),
        trailing: expanded[32 + plane_size * 2..].to_vec(),
    })
}

// ---------------------------------------------------------------------------
// PKLite (executable unpacker)
// ---------------------------------------------------------------------------

// Huffman code tables for PKLite 1.x "large" packing. Bits arrive LSB-first in
// little-endian 16-bit words; literal bytes are interleaved in the same stream.
const LENGTH_CODES: [&str; 24] = [
    "10", "11", "000", "0010", "0011", "0100", "01010", "01011", "01100", "011010", "011011",
    "011100", "0111010", "0111011", "0111100", "01111010", "01111011", "01111100", "011111010",
    "011111011", "011111100", "011111101", "011111110", "011111111",
];
const LENGTH_VALUES: [i32; 24] = [
    2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, -1, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
];
const OFFSET_CODES: [&str; 32] = [
    "1", "0000", "0001", "00100", "00101", "00110", "00111", "010000", "010001", "010010",
    "010011", "010100", "010101", "010110", "0101110", "0101111", "0110000", "0110001", "0110010",
    "0110011", "0110100", "0110101", "0110110", "0110111", "0111000", "0111001", "0111010",
    "0111011", "0111100", "0111101", "0111110", "0111111",
];

struct Node {
    children: [Option<usize>; 2],
    value: Option<i32>,
}

/// Build a binary trie from bit-string codes. With `values` absent the stored
/// value is the code's index (used for the offset table).
fn build_tree(codes: &[&str], values: Option<&[i32]>) -> Vec<Node> {
    let mut nodes = vec![Node { children: [None, None], value: None }];
    for (index, code) in codes.iter().enumerate() {
        let mut node = 0usize;
        for bit in code.bytes() {
            let slot = (bit - b'0') as usize;
            let next = match nodes[node].children[slot] {
                Some(child) => child,
                None => {
                    let child = nodes.len();
                    nodes.push(Node { children: [None, None], value: None });
                    nodes[node].children[slot] = Some(child);
                    child
                }
            };
            node = next;
        }
        nodes[node].value = Some(values.map(|v| v[index]).unwrap_or(index as i32));
    }
    nodes
}

/// Parsed DOS MZ executable header, including PKLite stub details.
#[derive(Debug, Clone)]
pub struct Mz {
    pub header_size: usize,
    pub file_size: usize,
    pub relocations: u16,
    pub min_alloc: u16,
    pub ss: u16,
    pub sp: u16,
    pub ip: u16,
    pub cs: u16,
    pub packer: Option<&'static str>,
    pub version: Option<String>,
    pub large: bool,
    pub extra: bool,
}

/// Read a DOS MZ header and detect PKLite packing.
pub fn read_mz(bytes: &[u8]) -> DecodeResult<Mz> {
    if !(bytes.len() >= 0x40 && bytes[0] == 0x4D && bytes[1] == 0x5A) {
        return err("Not a DOS MZ executable");
    }
    let pages = u16le(bytes, 4) as usize;
    let last = u16le(bytes, 2) as usize;
    let header_size = u16le(bytes, 8) as usize * 16;
    let advertised = if last != 0 { (pages - 1) * 512 + last } else { pages * 512 };
    let file_size = bytes.len().min(advertised);

    let is_pklite = &bytes[0x1E..0x24] == b"PKLITE";
    let packer = if is_pklite { Some("PKLite") } else { None };
    // Matches the JS: minor version is the decimal value of byte 0x1C.
    let version =
        if is_pklite { Some(format!("{}.{:02}", bytes[0x1D] & 15, bytes[0x1C])) } else { None };

    Ok(Mz {
        header_size,
        file_size,
        relocations: u16le(bytes, 6),
        min_alloc: u16le(bytes, 0x0A),
        ss: u16le(bytes, 0x0E),
        sp: u16le(bytes, 0x10),
        ip: u16le(bytes, 0x14),
        cs: u16le(bytes, 0x16),
        packer,
        version,
        large: is_pklite && (bytes[0x1D] & 0x20) != 0,
        extra: is_pklite && (bytes[0x1D] & 0x10) != 0,
    })
}

/// A PKLite-unpacked executable: the load image DOS would place after the PSP.
#[derive(Debug, Clone)]
pub struct Unpacked {
    pub image: Vec<u8>,
    pub mz: Mz,
    pub packed_start: usize,
    pub packed_end: usize,
}

/// Bit/byte reader for the interleaved PKLite stream.
struct PkReader<'a> {
    bytes: &'a [u8],
    input: usize,
    file_size: usize,
    word: u32,
    bits: u32,
}

impl PkReader<'_> {
    fn byte(&mut self) -> DecodeResult<u8> {
        if self.input >= self.file_size {
            return err("Truncated PKLite stream");
        }
        let byte = self.bytes[self.input];
        self.input += 1;
        Ok(byte)
    }

    fn refill(&mut self) -> DecodeResult<()> {
        let lo = self.byte()? as u32;
        let hi = self.byte()? as u32;
        self.word = lo | (hi << 8);
        self.bits = 0;
        Ok(())
    }

    fn bit(&mut self) -> DecodeResult<u32> {
        let value = (self.word >> self.bits) & 1;
        self.bits += 1;
        if self.bits == 16 {
            self.refill()?;
        }
        Ok(value)
    }

    fn decode(&mut self, nodes: &[Node]) -> DecodeResult<i32> {
        let mut node = 0usize;
        while nodes[node].value.is_none() {
            let bit = self.bit()? as usize;
            node = match nodes[node].children[bit] {
                Some(child) => child,
                None => return err("Invalid PKLite code"),
            };
        }
        Ok(nodes[node].value.unwrap())
    }
}

/// Unpack a PKLite "large", non-encrypted executable into its load image.
pub fn unpack_pklite(bytes: &[u8]) -> DecodeResult<Unpacked> {
    let mz = read_mz(bytes)?;
    if mz.packer != Some("PKLite") {
        return err("Executable is not PKLite packed");
    }
    if !(mz.large && !mz.extra) {
        return err("Only PKLite large, non-encrypted packing is supported");
    }

    // The stub stores its own paragraph count at 0x4E; packed data follows it.
    let marker_at = mz.header_size + 0x4E;
    if marker_at >= bytes.len() {
        return err("Cannot locate PKLite data");
    }
    let start = mz.header_size as i64 + (bytes[marker_at] as i64 - 0x10) * 16;
    if !(start > mz.header_size as i64 && start < mz.file_size as i64) {
        return err("Cannot locate PKLite data");
    }
    let start = start as usize;

    let lengths = build_tree(&LENGTH_CODES, Some(&LENGTH_VALUES));
    let offsets = build_tree(&OFFSET_CODES, None);

    let mut output = vec![0u8; 1 << 20];
    let mut written = 0usize;
    let mut reader = PkReader { bytes, input: start, file_size: mz.file_size, word: 0, bits: 0 };
    reader.refill()?;

    loop {
        if reader.bit()? == 0 {
            if written >= output.len() {
                return err("PKLite output too large");
            }
            output[written] = reader.byte()?;
            written += 1;
            continue;
        }

        let mut count = reader.decode(&lengths)?;
        if count < 0 {
            let extended = reader.byte()?;
            if extended == 0xFE {
                continue; // segment boundary marker
            }
            if extended == 0xFF {
                break;
            }
            count = extended as i32 + 25;
        }
        let count = count as usize;

        let high = if count == 2 { 0 } else { reader.decode(&offsets)? };
        let offset = ((high << 8) | reader.byte()? as i32) as usize;
        if !(offset > 0 && offset <= written && written + count <= output.len()) {
            return err("Invalid PKLite back-reference");
        }
        for _ in 0..count {
            output[written] = output[written - offset];
            written += 1;
        }
    }

    Ok(Unpacked { image: output[..written].to_vec(), mz, packed_start: start, packed_end: reader.input })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Mirror of the JS tests' helpers, so the exact same golden vectors verify
    // both implementations.
    fn wrap(size: u32, data: &[u8]) -> Vec<u8> {
        let mut out = size.to_le_bytes().to_vec();
        out.extend_from_slice(data);
        out
    }

    fn pack9(codes: &[u16]) -> Vec<u8> {
        let mut bits = String::new();
        for &code in codes {
            bits.push_str(&format!("{code:09b}"));
        }
        bits.as_bytes()
            .chunks(8)
            .map(|chunk| {
                let mut byte = 0u8;
                for i in 0..8 {
                    let set = chunk.get(i).copied() == Some(b'1');
                    byte = (byte << 1) | set as u8;
                }
                byte
            })
            .collect()
    }

    fn with(size: u32, head: &[u8], codes: &[u16]) -> Vec<u8> {
        let mut data = head.to_vec();
        data.extend_from_slice(&pack9(codes));
        wrap(size, &data)
    }

    #[test]
    fn rle_literal_repeat_and_preview_padding() {
        assert_eq!(decode_rle(&wrap(6, &[0x81, 10, 20, 1, 30])).unwrap(), [10, 20, 30, 30, 30, 30]);
        assert_eq!(decode_rle(&wrap(2, &[0, 99])).unwrap(), [99, 99]);
        assert!(decode_rle(&wrap(5, &[0x84, 1])).unwrap_err().0.contains("Truncated"));
    }

    #[test]
    fn rlew_literals_runs_and_escape() {
        let bytes = wrap(8, &[0x34, 0x12, 0xFE, 0xFE, 2, 0, 0x78, 0x56, 0xFE, 0xFE, 1, 0, 0xFE, 0xFE]);
        assert_eq!(
            decode_rlew(&bytes).unwrap(),
            [0x34, 0x12, 0x78, 0x56, 0x78, 0x56, 0xFE, 0xFE]
        );
        assert!(decode_rlew(&wrap(2, &[0xFE, 0xFE, 2, 0, 0, 0]))
            .unwrap_err()
            .0
            .contains("exceeds"));
    }

    #[test]
    fn lzw_next_entry_case_and_guards() {
        assert_eq!(decode_lzw(&with(3, &[12, 0], &[65, 258, 257])).unwrap(), [65, 65, 65]);
        assert!(decode_lzw(&with(3, &[12, 0], &[65, 259, 257]))
            .unwrap_err()
            .0
            .contains("dictionary"));
        assert!(decode_lzw(&with(2, &[12, 0], &[65, 257])).unwrap_err().0.contains("mismatch"));
        assert!(decode_lzw(&with(1, &[12, 0], &[65])).unwrap_err().0.contains("end marker"));
    }

    #[test]
    fn level_parses_two_planes_through_rlew() {
        // Build a tiny expanded level, then present it as an all-literal RLEW
        // stream (no 0xFEFE words) with the declared size header.
        let width = 2usize;
        let height = 1usize;
        let plane_size = 16usize; // >= width*height*2, multiple of 16
        let mut expanded = vec![0u8; 32 + plane_size * 2];
        expanded[0..2].copy_from_slice(&(width as u16).to_le_bytes());
        expanded[2..4].copy_from_slice(&(height as u16).to_le_bytes());
        expanded[4..6].copy_from_slice(&2u16.to_le_bytes());
        expanded[14..16].copy_from_slice(&(plane_size as u16).to_le_bytes());
        expanded[32..34].copy_from_slice(&1u16.to_le_bytes());
        expanded[34..36].copy_from_slice(&2u16.to_le_bytes());
        expanded[32 + plane_size..32 + plane_size + 2].copy_from_slice(&3u16.to_le_bytes());
        expanded[34 + plane_size..34 + plane_size + 2].copy_from_slice(&4u16.to_le_bytes());

        let compressed = wrap(expanded.len() as u32, &expanded);
        let level = read_level(&compressed).unwrap();
        assert_eq!((level.width, level.height), (2, 1));
        assert_eq!(level.tiles, [1, 2]);
        assert_eq!(level.objects, [3, 4]);
        assert_eq!(level.header.len(), 32);
    }

    #[test]
    fn rejects_short_mz() {
        assert!(read_mz(&[0u8; 8]).unwrap_err().0.contains("MZ"));
    }

    // ---- Golden check against the original files, when present ----------
    // Mirrors the JS "Original Keen 1 archives decode completely" test. The
    // reference lengths and byte sums were produced by the JS decoders, so a
    // pass means the Rust port is byte-for-byte identical. Skips when the
    // git-ignored game/ directory is absent (e.g. CI or a fresh clone).

    fn game_file(name: &str) -> Option<Vec<u8>> {
        let path = format!("{}/../game/{}", env!("CARGO_MANIFEST_DIR"), name);
        std::fs::read(path).ok()
    }

    fn byte_sum(bytes: &[u8]) -> u64 {
        bytes.iter().map(|&b| b as u64).sum()
    }

    #[test]
    fn golden_original_archives() {
        let Some(latch_raw) = game_file("EGALATCH.CK1") else {
            eprintln!("skipping golden_original_archives: game/ not present");
            return;
        };

        // LZW: EGALATCH decompresses to latchPlane*4 = 119680 bytes.
        let latch = decode_lzw(&latch_raw).unwrap();
        assert_eq!(latch.len(), 119680);
        assert_eq!(byte_sum(&latch), 12_899_099);

        // LZW: EGASPRIT decompresses to spritePlane*5 = 31600 bytes.
        let sprites = decode_lzw(&game_file("EGASPRIT.CK1").unwrap()).unwrap();
        assert_eq!(sprites.len(), 31600);
        assert_eq!(byte_sum(&sprites), 1_921_425);
        assert_eq!(&sprites[sprites.len() - 8..], &[34, 0, 67, 0, 0, 224, 0, 0]);

        // PKLite: KEEN1.EXE unpacks to a 100132-byte load image.
        let exe = unpack_pklite(&game_file("KEEN1.EXE").unwrap()).unwrap();
        assert_eq!(exe.image.len(), 100_132);
        assert_eq!(byte_sum(&exe.image), 9_524_101);
        assert_eq!(&exe.image[..8], &[186, 54, 19, 46, 137, 22, 53, 2]);
        assert_eq!(&exe.image[exe.image.len() - 8..], &[23, 211, 0, 0, 0, 16, 222, 232]);
        assert_eq!(exe.packed_start, 800);
        assert_eq!(exe.packed_end, 49638);
        assert!(exe.mz.large);
        assert_eq!(exe.mz.version.as_deref(), Some("1.05"));

        // RLEW + level: LEVEL01 is a 120x21 map.
        let level = read_level(&game_file("LEVEL01.CK1").unwrap()).unwrap();
        assert_eq!((level.width, level.height), (120, 21));
        assert_eq!(level.tiles.iter().map(|&t| t as u64).sum::<u64>(), 417_789);
        assert_eq!(level.objects.iter().map(|&t| t as u64).sum::<u64>(), 263);
        assert!(level.tiles.iter().all(|&t| t < 611));
    }
}
