# B800 Text

Embedded exit screens use a text-mode video-memory dump: 80 columns × 25 rows × 2 bytes = 4,000 bytes.

## Layout

Cells proceed across each row, beginning at the upper-left corner. Each cell contains:

| Relative offset | Bytes | Meaning |
| --- | --- | --- |
| 0 | 1 | DOS character code |
| 1 | 1 | Colour and blink attributes |

The attribute's low nibble selects the foreground colour. Bits 4–6 select the background colour; bit 7 normally enables blinking. Disabling hardware blinking allows bit 7 to select background intensity instead.

## Reading

Read binary bytes, preserving DOS character codes rather than interpreting the data as Unicode text. A 4,000-byte length is a useful clue, not definitive identification. The dump can be copied to real-mode video memory at `B800:0000` while text mode is active.

VGA commonly uses nine-pixel-wide cells; character codes 192–223 can repeat their eighth glyph column into the ninth to connect line art.

Source: [ModdingWiki: B800 Text](https://moddingwiki.shikadi.net/wiki/B800_Text). Consulted 2026-10-03.
