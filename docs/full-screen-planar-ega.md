# Full-screen planar EGA / raw EGA data

The game page's full-screen-format link redirects to the general raw EGA article.

## Representation

Graphic-planar storage places each complete colour plane consecutively. Each bit describes one pixel component; blue, green, red, and intensity normally form four planes. Some sprite resources add a fifth masking plane.

Combine corresponding component bits into a palette index:

`index = blue + 2 × green + 4 × red + 8 × intensity`

Dimensions, plane lengths, and resource offsets come from surrounding metadata, such as the [EGA header](ega-header.md), rather than a universal image header. For four-plane 320×200 images, each plane contains 8,000 useful bytes. The game overview also notes 192 bytes of screen-plane padding; distinguish useful pixels from allocated plane storage.

## Keen resources

`EGALATCH` stores fonts, tiles, and unmasked images; `EGASPRIT` stores masked sprites. Episode 1 can apply [LZW](lzw-compression.md); ending and preview images use [RLE](rle-compression.md).

Sources: [ModdingWiki: raw EGA data](https://moddingwiki.shikadi.net/wiki/Raw_EGA_data), [Keen overview](https://moddingwiki.shikadi.net/wiki/Commander_Keen_1-3). Consulted 2026-10-03.
