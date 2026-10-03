# Commander Keen 1–3 score format

`SCORES.CK?` holds seven high-score entries in a 204-byte file. Fields are grouped into arrays rather than complete per-player records.

| Offset | Bytes | Contents |
| --- | --- | --- |
| 0 | 28 | Seven four-byte score values |
| 28 | 56 | Episode 1 item flags: four two-byte values per entry |
| 84 | 14 | Episode 2 rescued-city counts: seven two-byte values |
| 98 | 14 | Apparently unused two-byte values |
| 112 | 91 | Seven 13-byte name slots |
| 203 | 1 | Final terminator |

Item flags use 1 for possession. City counts range from 0 to 8. Name slots include a terminator, although the game's input limit is eight letters.

Do not assume the score array always has a particular ordering. Missing score files are generated from defaults embedded in the executable.

Source: [ModdingWiki: score format](https://moddingwiki.shikadi.net/wiki/Commander_Keen_1-3_Score_format). Consulted 2026-10-03.
