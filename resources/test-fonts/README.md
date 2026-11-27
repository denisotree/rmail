# Color emoji regression fixture

`NotoColorEmoji-digits.ttf` is a test-only subset of Google's Noto Color Emoji,
licensed under SIL OFL 1.1 (see `OFL-NotoEmoji.txt`). It is not bundled into the
application. The font's embedded copyright/name records are retained.

Source: https://github.com/googlefonts/noto-emoji/blob/f3ae03f5e9b3b8516fa151f7168159ca1a3e7515/fonts/NotoColorEmoji.ttf

Original SHA-256: `72a635cb3d2f3524c51620cdde406b217204e8a6a06c6a096ff8ed4b5fd6e27b`

Reproduce with FontTools (`pyftsubset`):

```sh
pyftsubset NotoColorEmoji.ttf \
  --unicodes=U+0023,U+002A,U+0030-0039,U+00A9,U+00AE,U+20E3,U+FE0E,U+FE0F,U+1F600 \
  --output-file=NotoColorEmoji-digits.ttf
```

This retains the bitmap digits, hash, asterisk, copyright/registered symbols,
keycap sequences, and grinning face. It reproduces issues #16/#23 without
depending on fonts installed on the machine: when an email names an unavailable
platform font, Parley can select
this emoji font for plain digits before reaching its Latin/Common fallback.
Vello CPU's current build lacks PNG glyph support, so these bitmap digits
vanish; Vello GPU paints them with emoji metrics and excessive spacing.
The tests verify that text uses the regular fallback while real emoji still
select the emoji family.

# Bitmap strike regression fixtures

`BitmapStrikes-EBDT.ttf` and `BitmapStrikes-CBDT.ttf` are test-only fonts
derived from the bundled Google Sans Flex, licensed under SIL OFL 1.1 (see
`OFL-GoogleSansFlex.txt`). They are not bundled into the application. Each is
the default instance subset to E, F and space, renamed to `rmail EBDT
Strikes Test` and `rmail CBDT Strikes Test`, with one 16 ppem monochrome
bitmap strike added, like the strikes in Calibri and Cambria. F's bitmap is
byte-aligned (image format 1, as in Calibri) and E's bit-aligned (format 2).
The EBDT font keeps them in `EBLC`/`EBDT`, the CBDT font in `CBLC`/`CBDT`.

Source: `resources/fonts/google-sans-flex`, SHA-256
`c6d53424121196b81de816b8daccf200e285dd506df43766db3d7e8cdf06ee30`

Reproduce with FontTools:

```sh
python3 scripts/make-bitmap-strike-test-fonts.py
```

Vello's GPU renderer dropped such glyphs or drew them white instead of drawing
their outlines (issue #342). The tests check that both renderers draw F and E
from their outlines.

# Cyrillic fit-test fonts

`DejaVuSans-Cyrillic.ttf` and `DejaVuSans-Bold-Cyrillic.ttf` are test-only
subsets of DejaVu Sans and DejaVu Sans Bold 2.37, under the Bitstream Vera and
DejaVu licence (see `DEJAVU-LICENSE.txt`: DejaVu changes are public domain, the
Bitstream Vera and Arev parts are permissive). They are not bundled into the
application. The family name stays "DejaVu Sans" (the licence only forbids
"Bitstream" and "Vera" in a modified font's name).

The bundled UI font has no Cyrillic, and Slint's font list is that font, then
`system-ui`, then `sans-serif`, so without help a Russian glyph comes from the
host's own font (Helvetica on macOS, fontconfig's choice on Linux). For the
Russian run, `tests/text_fit.rs` points Slint's `system-ui`, `sans-serif` and
`ui-sans-serif` generic families at these faces (as Slint's `SLINT_FONT_PATH`
does), so every machine measures the same glyphs, and it checks that every
Cyrillic word on screen measures what DejaVu Sans gives. The other languages
run with the host's fonts as before. DejaVu Sans is wider than the Cyrillic
faces users normally get (Helvetica is about a fifth narrower, and Noto Sans,
Cantarell, Roboto, Arial and the Windows UI fonts are narrower too), so a text
that fits it fits there as well.

Source: https://github.com/dejavu-fonts/dejavu-fonts/releases/download/version_2_37/dejavu-fonts-ttf-2.37.tar.bz2
(archive SHA-256 `fa9ca4d13871dd122f61258a80d01751d603b4d3ee14095d65453b4e846e17d7`;
`DejaVuSans.ttf` `7da195a74c55bef988d0d48f9508bd5d849425c1770dba5d7bfc6ce9ed848954`;
`DejaVuSans-Bold.ttf` `e6476c1b80502924294eed40894c5b18e06c181444ca953e5334262df9c27724`).
Subset SHA-256: `DejaVuSans-Cyrillic.ttf`
`2dc5af06ac90ef7a1eb5914f5b12c3938c7907fcb29adcd2c8f958ccd9af856f`,
`DejaVuSans-Bold-Cyrillic.ttf`
`d1a83a52871200533b50bb9d2c0950bb948d15471a1ce74b60d40cdb2c816ad0`
(fonttools 4.69.1; other versions may differ in bytes).

```sh
for w in "" -Bold; do
  pyftsubset DejaVuSans$w.ttf \
    --unicodes=U+0020,U+00A0,U+00AB,U+00BB,U+2010-2015,U+2018-201E,U+2026,U+2116,U+0400-04FF \
    --layout-features='kern,liga' --no-hinting --desubroutinize \
    --output-file=DejaVuSans$w-Cyrillic.ttf
done
```

The subset has no Basic Latin: the UI font supplies every Latin glyph first.
