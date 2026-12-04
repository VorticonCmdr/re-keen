# Observations from the supplied Keen 1 files

These observations were verified by decoding the files in `game/` on 2026-10-03. They supplement the linked wiki summaries and apply to this distribution.

## External EGA header

`EGAHEAD.CK1` uses a 64-byte main header. Compared with the wiki layout, fields from the tile count onward are shifted by six bytes:

| Offset | Type | Observed value |
| --- | --- | --- |
| 0 | u32 | Latch plane size: 29,920 |
| 4 | u32 | Sprite plane size: 6,320 |
| 8 | u32 | Bitmap directory: 64 |
| 12 | u32 | Sprite directory: 352 |
| 16 | u16 | Font glyph count: 256 |
| 18 | u32 | Font offset: 0 |
| 34 | u16 | Tile count: 611 |
| 36 | u32 | Tile plane offset: 2,048 |
| 40 | u16 | Bitmap count: 18 |
| 42 | u32 | Bitmap plane offset: 21,600 |
| 46 | u16 | Sprite count: 119 |
| 48 | u32 | Sprite plane offset: 0 |
| 52 | u16 | Compression flags: 3 |

LZW produces exactly 119,680 latch bytes and 31,600 sprite bytes. Every graphics record fits within its indicated plane. Sprite mask bits set to 1 preserve the background; set to 0 expose the colour planes.

## Full-screen RLE

`FINALE.CK1`, `PREVIEW2.CK1`, and `PREVIEW3.CK1` advertise 32,768 expanded bytes, arranged as four 8,192-byte planes. Each plane has 8,000 visible bytes and 192 padding bytes.

The final RLE packets in PREVIEW2 and PREVIEW3 expand two and nine bytes beyond the declared length respectively. The reader consumes the packet, retaining only the declared bytes. It still rejects truncated input. FINALE has trailing bytes after the compressed payload, which are ignored once the declared output length is reached.

## Sound directory

`SOUNDS.CK1` begins with `SND` and a NUL byte. Offset 4 contains the file size (8,898); offset 6 contains 63; offset 8 contains 0x003C. This reverses the count and reserved-field order in the generic wiki description.

The first sound offset is 1,024, confirming `(63 + 1) × 16` directory bytes. The decoder derives slot count from that first data offset. All 63 slots contain terminators. Slots 42–63 have placeholder names and a single divisor each; they remain visible rather than being silently dropped.

## Executable

Verified by unpacking `KEEN1.EXE` in `game/` on 2026-12-04. Offsets are into the unpacked load image (the bytes after the MZ header), not into the file.

`KEEN1.EXE` is 49,684 bytes, packed with PKLite 1.05 in "large" mode without the "extra" flag. Its version word at 0x1C is `05 21`. The stub's byte at 0x4E gives packed data starting at file offset 800; the stream ends with the 0xFF marker at 49,638. The image unpacks to 100,132 bytes and identifies itself as "version 1.34 8/7/91". Literal bytes are stored as-is; the XOR described for some PKLite files does not apply here. See [pklite-compression.md](pklite-compression.md).

| Image offset | Length | Content |
| --- | --- | --- |
| 0x123B0 | 7 | BSAVE header `FD 00 B8 00 00 A0 0F` (segment B800, 4,000 bytes) |
| 0x123B7 | 4,000 | The only exit screen: an ordering notice from the U.K. distributor |
| 0x13364 | | Start of the Borland C++ data segment |
| 0x1340A | 7,332 | Tile properties: six arrays of 611 words |

The tile-property table sits directly before the `LEVEL0` filename strings and is preceded by six zero words that are not part of it. Static tiles carry an animation value of 1 here, not 0. The reader finds the table by structure: animation groups of 2 or 4 must be complete runs, collision words are at most 4, and behaviours lie between -2 and 64. Checked against the levels: the grey sky tile 143 is open, the red ground tile 182 is solid on all sides, tile 221 is the joystick, and tiles 481–484 are a teleporter.

**No monochrome font is stored in this executable.** Every offset of the image was tested for glyph tables of 6 to 16 rows, and the bitmap-like regions that remain are text, pointer tables, and the screen above. The game draws its text with the 256 colour glyphs in `EGALATCH.CK1`. Other releases may differ.
