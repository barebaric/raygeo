//! Bare CFF font programs.
//!
//! PDF files made by Ghostscript, LaTeX and older print tools embed CFF
//! fonts (FontFile3 subtypes Type1C and CIDFontType0C) without the OpenType
//! container that font parsers expect. This module adds a minimal container
//! around such a program so it can be read like any other font.

/// Tag of an OpenType font with PostScript outlines.
const OPENTYPE_TAG: [u8; 4] = *b"OTTO";

/// Top DICT operator of the CharStrings INDEX offset.
const CHAR_STRINGS: [u8; 1] = [17];

/// Top DICT operator of the font matrix, the escape operator 12 followed
/// by 7.
const FONT_MATRIX: [u8; 2] = [12, 7];

/// Units per em of fonts that do not state a font matrix.
const DEFAULT_UNITS_PER_EM: u16 = 1000;

/// `hhea` table with a single long horizontal metric, which `hmtx` below
/// provides.
const HHEA: [u8; 36] = [
    0x00, 0x01, 0x00, 0x00, //
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, //
    0, 1, 0, 0, 0, 0, //
    0, 0, 0, 0, 0, 0, 0, 0, //
    0, 0, 0, 1,
];

/// Whether the data is a CFF font program without a container.
pub(crate) fn is_bare_cff(data: &[u8]) -> bool {
    data.first() == Some(&1) && data.get(2).is_some_and(|&size| size >= 4)
}

/// Wraps a bare CFF font program in an OpenType table directory.
///
/// The container carries the program itself plus the tables a font parser
/// needs to scale it: `head`, `maxp`, `hhea` and `hmtx`. Glyph advances are
/// left at zero because CFF stores them in the charstrings.
///
/// Returns `None` when the program cannot be read.
pub(crate) fn wrap_cff(program: &[u8]) -> Option<Vec<u8>> {
    let header_size = usize::from(*program.get(2)?);
    if !is_bare_cff(program) || header_size >= program.len() {
        return None;
    }
    let (_names, offset) = read_index(program, header_size)?;
    let (top_dictionaries, _offset) = read_index(program, offset)?;
    let top = *top_dictionaries.first()?;
    let charstrings = read_dictionary_integers(top, &CHAR_STRINGS)?;
    let charstrings = usize::try_from(*charstrings.first()?).ok()?;
    let (charstrings, _) = read_index(program, charstrings)?;
    let num_glyphs = u16::try_from(charstrings.len()).ok()?;
    let units_per_em = read_dictionary_reals(top, &FONT_MATRIX)
        .first()
        .copied()
        .filter(|scale| *scale > 0.0)
        .map_or(DEFAULT_UNITS_PER_EM, |scale| (1.0 / scale).round() as u16);

    let head = build_head_table(units_per_em);
    let hmtx = build_hmtx_table(num_glyphs);
    let maxp = build_maxp_table(num_glyphs);
    Some(assemble(&[
        (b"CFF ", program),
        (b"head", &head),
        (b"hhea", &HHEA),
        (b"hmtx", &hmtx),
        (b"maxp", &maxp),
    ]))
}

/// `head` table; the units per em are what scales the outlines.
fn build_head_table(units_per_em: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(54);
    out.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
    out.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&0x5F0F_3CF5_u32.to_be_bytes());
    out.extend_from_slice(&[0; 2]);
    out.extend_from_slice(&units_per_em.to_be_bytes());
    out.extend_from_slice(&[0; 28]);
    out.extend_from_slice(&[0, 2]);
    out.extend_from_slice(&[0; 4]);
    out
}

/// `hmtx` table: one zero advance for the first glyph, then left side
/// bearings only.
fn build_hmtx_table(num_glyphs: u16) -> Vec<u8> {
    vec![0; 4 + 2 * usize::from(num_glyphs.saturating_sub(1))]
}

/// `maxp` table, version 0.5 as used by fonts with PostScript outlines.
fn build_maxp_table(num_glyphs: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(6);
    out.extend_from_slice(&0x0000_5000_u32.to_be_bytes());
    out.extend_from_slice(&num_glyphs.to_be_bytes());
    out
}

/// Assembles an offset table with the table records in tag order,
/// followed by the tables.
fn assemble(tables: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut sorted: Vec<(&[u8; 4], &[u8])> = tables.to_vec();
    sorted.sort_by_key(|(tag, _)| *tag);
    let count = sorted.len();
    let largest_power = count.checked_ilog2().unwrap_or(0);
    let search_range = (1_usize << largest_power) * 16;
    let body_size: usize = sorted
        .iter()
        .map(|(_, data)| data.len().div_ceil(4) * 4)
        .sum();
    let mut out = Vec::with_capacity(12 + 16 * count + body_size);
    out.extend_from_slice(&OPENTYPE_TAG);
    out.extend_from_slice(&(count as u16).to_be_bytes());
    out.extend_from_slice(&(search_range as u16).to_be_bytes());
    out.extend_from_slice(&(largest_power as u16).to_be_bytes());
    out.extend_from_slice(&((count * 16 - search_range) as u16).to_be_bytes());
    let mut offset = 12 + 16 * count;
    let mut body = Vec::with_capacity(body_size);
    for (tag, data) in sorted {
        out.extend_from_slice(tag);
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        body.extend_from_slice(data);
        let padding = (4 - data.len() % 4) % 4;
        body.resize(body.len() + padding, 0);
        offset += data.len() + padding;
    }
    out.extend_from_slice(&body);
    out
}

/// Reads a CFF INDEX at `offset`.
///
/// Returns the items and the offset just past the INDEX.
fn read_index(data: &[u8], offset: usize) -> Option<(Vec<&[u8]>, usize)> {
    let count = read_uint(data, offset, 2)?;
    if count == 0 {
        return Some((Vec::new(), offset + 2));
    }
    let offset_size = usize::from(*data.get(offset + 2)?);
    if !(1..=4).contains(&offset_size) {
        return None;
    }
    let offsets_start = offset + 3;
    let offsets = (0..=count)
        .map(|index| {
            read_uint(data, offsets_start + index * offset_size, offset_size)
        })
        .collect::<Option<Vec<usize>>>()?;
    let data_start = offsets_start + (count + 1) * offset_size - 1;
    let base = *offsets.first()?;
    let items = offsets
        .windows(2)
        .map(|pair| {
            data.get(data_start + pair[0] - base..data_start + pair[1] - base)
        })
        .collect::<Option<Vec<_>>>()?;
    Some((items, data_start + *offsets.get(count)? - base))
}

/// Reads a big-endian unsigned integer of `size` bytes.
fn read_uint(data: &[u8], offset: usize, size: usize) -> Option<usize> {
    let bytes = data.get(offset..offset + size)?;
    Some(
        bytes
            .iter()
            .fold(0, |value, &byte| value << 8 | usize::from(byte)),
    )
}

/// The integer operands of the Top DICT operator.
fn read_dictionary_integers(
    dictionary: &[u8],
    operator: &[u8],
) -> Option<Vec<i32>> {
    Some(
        read_dictionary_operands(dictionary, operator)?
            .into_iter()
            .filter_map(|operand| operand.integer)
            .collect(),
    )
}

/// The real operands of the Top DICT operator.
fn read_dictionary_reals(dictionary: &[u8], operator: &[u8]) -> Vec<f64> {
    read_dictionary_operands(dictionary, operator)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|operand| operand.real)
        .collect()
}

/// One operand of a DICT.
#[derive(Clone, Copy, Debug)]
struct Operand {
    integer: Option<i32>,
    real: Option<f64>,
}

/// The operands of the DICT operator.
fn read_dictionary_operands(
    dictionary: &[u8],
    operator: &[u8],
) -> Option<Vec<Operand>> {
    let mut operands: Vec<Operand> = Vec::new();
    let mut index = 0;
    while index < dictionary.len() {
        let byte = dictionary[index];
        let operand = match byte {
            32..=246 => Some(Operand {
                integer: Some(i32::from(byte) - 139),
                real: None,
            }),
            247..=250 => {
                let next = i32::from(*dictionary.get(index + 1)?);
                index += 1;
                Some(Operand {
                    integer: Some((i32::from(byte) - 247) * 256 + next + 108),
                    real: None,
                })
            }
            251..=254 => {
                let next = i32::from(*dictionary.get(index + 1)?);
                index += 1;
                Some(Operand {
                    integer: Some(-(i32::from(byte) - 251) * 256 - next - 108),
                    real: None,
                })
            }
            28 | 29 => {
                let size = if byte == 28 { 2 } else { 4 };
                let bytes = dictionary.get(index + 1..index + 1 + size)?;
                index += size;
                let value = bytes
                    .iter()
                    .fold(0_i64, |value, &byte| value << 8 | i64::from(byte));
                Some(Operand {
                    integer: i32::try_from(value).ok(),
                    real: None,
                })
            }
            30 => {
                let mut text = String::new();
                index += 1;
                'nibbles: while index < dictionary.len() {
                    for nibble in
                        [dictionary[index] >> 4, dictionary[index] & 0x0F]
                    {
                        match nibble {
                            0..=9 => text.push((b'0' + nibble) as char),
                            0xA => text.push('.'),
                            0xB => text.push('E'),
                            0xC => text.push_str("E-"),
                            0xE => text.push('-'),
                            0xF => break 'nibbles,
                            _ => {}
                        }
                    }
                    index += 1;
                }
                Some(Operand {
                    integer: None,
                    real: text.parse().ok(),
                })
            }
            0..=21 => {
                if dictionary[index..].starts_with(operator) {
                    return Some(operands);
                }
                index += usize::from(byte == 12);
                operands.clear();
                None
            }
            _ => None,
        };
        if let Some(operand) = operand {
            operands.push(operand);
        }
        index += 1;
    }
    None
}
