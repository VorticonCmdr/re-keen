# Keen 1–3 saved-game format

Files are `SAVEDx.CKy`, 92 bytes each, shared across episodes. Integers are little-endian. Offsets below are calculated from the source's sequential field list.

| Offset | Type | Contents |
| --- | --- | --- |
| 0–16 | u16 × 9 | Possession flags: battery, vacuum, joystick, pogo, whiskey, red/green/blue/yellow keys |
| 18 | u16 × 16 | Level completion flags |
| 50 | i16 | Remaining lives |
| 52 | u16 | Ammunition |
| 54 | i32 | Score |
| 58 | i32 | World-map X |
| 62 | i32 | World-map Y |
| 66 | i32 | Viewport X |
| 70 | i32 | Viewport Y |
| 74 | u16 × 9 | Episode 2 city flags |

Boolean flags use 0/1. Coordinates use 256 units per pixel and 4,096 per tile. The ninth city entry is retained but apparently is not a valid city.

The 32-level patch repurposes the completion array as 32 single-byte flags. Saving occurs on the world map, so keys are normally cleared. The pogo flag remains necessary in every episode.

Source and reverse-engineering credit: [Levellass / ModdingWiki](https://moddingwiki.shikadi.net/wiki/Keen_1-3_Saved_game_format). Consulted 2026-10-03.
