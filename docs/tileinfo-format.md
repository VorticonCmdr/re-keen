# Keen 1–3 tileinfo format

Tile properties reside inside the decompressed executable. Offsets depend on episode and version.

| Episode | Tiles | v1.1 offset | v1.31 offset |
| --- | --- | --- | --- |
| 1 | 611 | 0x131F8 | 0x130F8 |
| 2 | 689 | 0x17938 | 0x17828 |
| 3 | 715 | 0x199F8 | 0x198C8 |

## Structure

Six arrays each contain one two-byte value per tile, in this order: animation, behavior, upper collision, right collision, lower collision, left collision. Total length is `12 × tile_count` bytes.

Animation values are 0, 2, or 4. Animated groups should occupy consecutive tiles with consistent values.

Behavior selects effects such as death, doors, points, inventory, exits, switches, or teleportation. Negative values identify masked (-2) and foreground (-1) tiles. Zero has no special effect; 1 kills; 17 exits; 18–21 grant keys.

Side and lower collision values use 0/1. The upper array additionally distinguishes slippery (2) and ice (3). The source mentions a range through 4 but does not explain 4.

Source: [ModdingWiki: tileinfo](https://moddingwiki.shikadi.net/wiki/Keen_1-3_Tileinfo_format), including the complete behavior table. Consulted 2026-10-03.
