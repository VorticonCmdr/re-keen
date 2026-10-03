# Commander Keen EGA header

Embedded graphics metadata indexes four-plane `EGALATCH` and five-plane `EGASPRIT` data.

## Main structure

Offsets and lengths are bytes.

| Offset | Length | Meaning |
| --- | --- | --- |
| 0 | 4 | Latch plane length |
| 4 | 4 | Sprite plane length |
| 8 | 4 | Bitmap-record table offset |
| 12 | 4 | Sprite-record table offset |
| 16 | 2 | Font count |
| 18 | 4 | Font position |
| 22 | 2 | Screen count |
| 24 | 4 | Screen position |
| 28 | 2 | Tile count |
| 30 | 4 | Tile position |
| 34 | 2 | Bitmap count |
| 36 | 4 | Bitmap position |
| 40 | 2 | Sprite count |
| 42 | 4 | Sprite position |
| 46 | 2 | Compression flags |

Flags: bit 1 enables latch compression; bit 0 enables sprite compression. Stock Keen 1 uses this facility.

Bitmap records occupy 16 bytes: width/8 (2), height (2), relative position (4), null-padded name (8).

Sprite records occupy 128 bytes, comprising four 32-byte shift variants. The base includes width/8, height, location adjustment, paragraph location, collision bounds scaled by 256, and name. Sprite positioning uses `paragraph × 16 + adjustment`; graphics addresses are relative to each plane.

Source: [ModdingWiki: EGA header](https://moddingwiki.shikadi.net/wiki/Commander_Keen_EGA_Header). Consulted 2026-10-03.
