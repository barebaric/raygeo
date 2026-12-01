# PDF test assets

- `text-base14.pdf`: one page with `Hello PDF` in Helvetica, written by
  PyMuPDF with `insert_text()`. The font is not embedded, so the reader
  falls back to the closest system font.
- `text-type0.pdf`: one page with `Hello PDF` in an embedded DejaVu Sans
  subset, written with Identity-H encoding and CIDFontType2 glyph ids.
  The font data is a subset of DejaVu Sans (Bitstream Vera license).
