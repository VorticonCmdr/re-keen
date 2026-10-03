# Keen 1–3 RLE compression

Used for 320×200 ending and preview images, including `FINALE.CKx` and `PREVIEWx.CK1`.

## Stream layout

A four-byte little-endian expanded length precedes byte-oriented packets.

| Control byte c | Operation |
| --- | --- |
| `c & 0x80 != 0` | Copy the following `(c & 0x7F) + 1` bytes literally |
| `c & 0x80 == 0` | Read one byte; emit it `c + 3` times |

Continue until the advertised output length is reached. A truncated packet or exhausted input before that point should be treated as invalid data.

Examples: control `0x80` copies one literal; `0x81` copies two. Control `0x00` repeats the next byte three times; `0x05` repeats it eight times.

## Compatibility

This byte scheme differs from the word-oriented RLEW used for levels. Original 16-bit implementations have output-pointer normalization bugs near 64 KiB, potentially overwriting prior output. Ordinary four-plane full-screen images expand to 32,000 bytes, below that boundary.

Source: [ModdingWiki: Keen RLE](https://moddingwiki.shikadi.net/wiki/Keen_1-3_RLE_compression). Consulted 2026-10-03.
