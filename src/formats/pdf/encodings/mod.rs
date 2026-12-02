//! Predefined PDF character encodings and glyph names.
//!
//! Generated from Adobe's glyph lists and the predefined encodings of
//! ISO 32000-1, annex D. One file per encoding; do not edit by hand.

/// One glyph name per character code; `None` for undefined codes.
pub(crate) type EncodingTable = [Option<&'static str>; 256];

pub(crate) mod glyph_names;
pub(crate) mod mac_expert;
pub(crate) mod mac_roman;
pub(crate) mod standard;
pub(crate) mod symbol;
pub(crate) mod win_ansi;
pub(crate) mod zapf_dingbats;
