# Inverse Frequency Sound format

PC-speaker effects may be embedded in the executable or stored as `SOUNDS.xxx`.

## Structures

The 16-byte header contains:

| Offset | Bytes | Meaning |
| --- | --- | --- |
| 0 | 4 | Signature, normally `SND` plus NUL |
| 4 | 2 | File length |
| 6 | 2 | Unknown value, often 0x003C |
| 8 | 2 | Sound count |
| 10 | 6 | Zero padding |

Each subsequent 16-byte definition contains a little-endian two-byte data offset, one-byte interruption priority, one-byte update-rate setting, and a 12-byte padded name. Data begins at `(sound_count + 1) × 16`.

## Playback

Read little-endian 16-bit timer divisors. For nonzero values other than the terminator, frequency is `1193181 / divisor` Hz. Zero silences the speaker; `0xFFFF` ends the effect. Updates are commonly around 140 Hz, but timing depends on the game.

An effect can interrupt another with equal or lower priority. The older `SPK` signature uses a fixed count of 63 rather than the header count.

Source: [ModdingWiki: inverse-frequency sound](https://moddingwiki.shikadi.net/wiki/Inverse_Frequency_Sound_format). Consulted 2026-10-03.
