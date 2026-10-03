# Keen 1–3 LZW compression

The linked article redirects to a general compression reference. This document covers the separate-dictionary variant used for episode 1's `EGALATCH` and `EGASPRIT`.

## Header and codes

| Offset | Bytes | Meaning |
| --- | --- | --- |
| 0 | 4 | Expanded byte length |
| 4 | 2 | Maximum code width, normally 12 |
| 6 | Remaining | Packed codes, most-significant bit first |

The initial dictionary maps codes `0x000–0x0FF` to single bytes. `0x100` indicates an error; `0x101` terminates the stream. New entries begin at `0x102`.

Codes initially occupy nine bits. Increase width when the next free dictionary index reaches `0x1FF`, `0x3FF`, and `0x7FF`, reaching twelve bits. Stop adding entries at 4,096.

## Expansion

Output the current dictionary string; add the previous string followed by the current string's first byte. For the next-entry special case, expand the previous string plus its own first byte. Reset dictionary state for every file.

Require the end marker and check the expanded length. Executable LZEXE compression uses a different decoder.

Source: [ModdingWiki: LZW, Keen section](https://moddingwiki.shikadi.net/wiki/LZW_Compression#Commander_Keen_1-3). Consulted 2026-10-03.
