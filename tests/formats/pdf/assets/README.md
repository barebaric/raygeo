# PDF test assets

- `vector.pdf`: a rectangle, a dashed line, a cubic curve and a closed
  triangle on a 200x120 pt page, written with cairo.
- `layers.pdf`: a 100x100 pt page with two optional-content groups,
  `Layer A` and `Layer B`, each holding one line.
- `form.pdf`: a 200x150 pt page that places a rectangle through nested
  form XObjects with a translation matrix.
- `text-base14.pdf`: a page with `Hello PDF` in Times-Roman, written by
  PyMuPDF with `insert_text()`. The font is not embedded, so the reader
  falls back to the closest system font.
- `text-type0.pdf`: a page with `Hello PDF` in an embedded DejaVu Sans
  subset, written with Identity-H encoding and CIDFontType2 glyph ids.
  The font data is a subset of DejaVu Sans (Bitstream Vera license).
- `encrypted.pdf`: a 100x50 pt page with an AES-256 user password.
