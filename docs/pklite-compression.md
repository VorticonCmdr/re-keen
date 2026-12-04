# PKLite executable packing

Some releases of the game executable are packed with PKLite. The data inside (exit screen, tile properties) can only be read after unpacking the load image. `src/pklite.js` implements version 1.x "large" mode without encryption.

## Identification

| File offset | Bytes | Meaning |
| --- | --- | --- |
| 0x1C | 1 | Minor version |
| 0x1D | 1 | Low nibble: major version. Bit 0x10: "extra" (encrypted). Bit 0x20: "large" |
| 0x1E | 6 | `PKLITE` |

The decompression stub starts at the end of the MZ header (`header paragraphs × 16`). The byte at stub offset 0x4E gives where packed data begins: `(header paragraphs + value − 0x10) × 16`.

## Stream

Control bits come from 16-bit little-endian words, least significant bit first. The next word is fetched as soon as the sixteenth bit is consumed. Literal, count, and offset bytes are read from the same sequential position, so they interleave with the bit words.

| Bit | Action |
| --- | --- |
| 0 | Copy the next byte to the output |
| 1 | Back-reference: decode a length, then an offset |

Length codes, first bit first: `10`=2, `11`=3, `000`=4, `0010`=5, `0011`=6, `0100`=7, `01010`=8, `01011`=9, `01100`=10, `011010`=11, `011011`=12, `0111010`=13, `0111011`=14, `0111100`=15, `01111010`=16, `01111011`=17, `01111100`=18, `011111010`=19, `011111011`=20, `011111100`=21, `011111101`=22, `011111110`=23, `011111111`=24.

`011100` is special and is followed by one byte: 0xFF ends the stream, 0xFE is a segment marker with no output, and any other value means a length of `value + 25`.

The offset's high byte is 0 for a length of 2. Otherwise it is coded: `1`=0, `0000`=1, `0001`=2, `00100`–`00111`=3–6, `010000`–`010110`=7–13, `0101110`=14, `0101111`=15, `0110000`–`0111111`=16–31. The low byte follows as a plain byte. The offset counts back from the current end of the output, and the copy runs forward byte by byte so that it may overlap itself.

A relocation table and an eight-byte footer (SS, SP, CS, IP) follow the end marker. They are not needed to read embedded data.

Sources: [ModdingWiki: PKLite](https://moddingwiki.shikadi.net/wiki/PKLite) and the [OpenTESArena PKLITE specification](https://github.com/afritz1/OpenTESArena/blob/main/docs/pklite_specification.md). Consulted 2026-12-04.
