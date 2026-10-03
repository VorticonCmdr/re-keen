# Commander Keen 1–3 level format

Files: `LEVEL??.CK?`. Two word-valued layers describe scenery and sprite placement.

## Compression wrapper

The first four bytes specify the expanded byte count, followed by [RLEW-compressed data](https://moddingwiki.shikadi.net/wiki/RLEW_compression). The expanded count is divisible by four. All offsets below refer to the expanded buffer.

## Expanded layout

| Offset | Bytes | Meaning |
| --- | --- | --- |
| 0 | 2 | Width in tiles |
| 2 | 2 | Height in tiles |
| 4 | 2 | Layer count, 2 |
| 6 | 4 | Normally zero |
| 10 | 4 | Editor-only values |
| 14 | 2 | Padded layer byte length, P |
| 16 | 16 | Ignored header remainder |
| 32 | P | Scenery words |
| 32 + P | P | Sprite words |

Each layer contains `width × height` words, ordered across rows from top to bottom. Remaining layer bytes are zero padding. Compute `P = ceil((2 × width × height) / 16) × 16`.

Source: [ModdingWiki: level format](https://moddingwiki.shikadi.net/wiki/Commander_Keen_1-3_Level_format). Consulted 2026-10-03.
