//! Tolerant tokenizing of content streams.
//!
//! lopdf's content grammar stops at the first token it cannot read and
//! drops the rest of the stream without reporting it. Damaged files contain
//! such tokens: binary garbage, stray punctuation, or numbers in exponent
//! notation, which PDF 2.0 allows. This pass rewrites the stream so that
//! every token is readable before it is decoded: bytes that cannot be part
//! of a token become spaces, and exponent numbers are written in plain
//! decimal.

/// A content stream prepared for decoding.
#[derive(Debug)]
pub(crate) struct Tokenized {
    /// The stream with its unreadable bytes removed.
    pub data: Vec<u8>,
    /// How many unreadable bytes were removed.
    pub skipped: usize,
    /// How many operator tokens the stream contains.
    pub operators: usize,
}

const DELIMITERS: &[u8] = b"()<>[]{}/%";

/// Bytes that numbers and operators are made of.
const TOKEN_BYTES: &[u8] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+.-*'\"";

enum Token {
    Number,
    Exponent(f64),
    Operator,
    Junk,
}

fn is_whitespace(byte: u8) -> bool {
    matches!(byte, 0 | 9 | 10 | 12 | 13 | 32)
}

fn is_delimiter(byte: u8) -> bool {
    DELIMITERS.contains(&byte)
}

fn is_regular(byte: u8) -> bool {
    !(is_whitespace(byte) || is_delimiter(byte))
}

/// Rewrites a content stream so that decoding reads it to the end.
pub(crate) fn tokenize(content: &[u8]) -> Tokenized {
    let mut out = Vec::with_capacity(content.len());
    let mut skipped = 0;
    let mut operators = 0;
    let mut index = 0;
    while index < content.len() {
        let byte = content[index];
        match byte {
            b'%' => {
                while index < content.len()
                    && !matches!(content[index], b'\r' | b'\n')
                {
                    out.push(content[index]);
                    index += 1;
                }
            }
            b'/' => {
                out.push(byte);
                index += 1;
                while index < content.len() && is_regular(content[index]) {
                    out.push(content[index]);
                    index += 1;
                }
            }
            b'(' => index = copy_literal_string(content, index, &mut out),
            b'<' => {
                if content.get(index + 1) == Some(&b'<') {
                    out.extend_from_slice(b"<<");
                    index += 2;
                } else {
                    while index < content.len() && content[index] != b'>' {
                        out.push(content[index]);
                        index += 1;
                    }
                    if index < content.len() {
                        out.push(b'>');
                        index += 1;
                    }
                }
            }
            _ if is_delimiter(byte) || is_whitespace(byte) => {
                out.push(byte);
                index += 1;
            }
            _ if !TOKEN_BYTES.contains(&byte) => {
                out.push(b' ');
                skipped += 1;
                index += 1;
            }
            _ => {
                let start = index;
                while index < content.len() && is_regular(content[index]) {
                    index += 1;
                }
                let run = &content[start..index];
                match classify(run) {
                    Token::Number => out.extend_from_slice(run),
                    Token::Exponent(value) => {
                        out.extend_from_slice(value.to_string().as_bytes())
                    }
                    Token::Operator => {
                        out.extend_from_slice(run);
                        operators += 1;
                        if run == b"BI" {
                            index = copy_inline_image(content, index, &mut out);
                        }
                    }
                    Token::Junk => {
                        out.push(b' ');
                        skipped += 1;
                    }
                }
            }
        }
    }
    Tokenized {
        data: out,
        skipped,
        operators,
    }
}

/// Copies a literal string with its escapes and nested parentheses.
fn copy_literal_string(
    content: &[u8],
    mut index: usize,
    out: &mut Vec<u8>,
) -> usize {
    let mut depth = 0;
    while index < content.len() {
        let byte = content[index];
        out.push(byte);
        index += 1;
        match byte {
            b'\\' => {
                if index < content.len() {
                    out.push(content[index]);
                    index += 1;
                }
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    index
}

/// Copies the dictionary and data of the inline image that follows `BI`.
fn copy_inline_image(
    content: &[u8],
    mut index: usize,
    out: &mut Vec<u8>,
) -> usize {
    while index < content.len() {
        let byte = content[index];
        if !is_regular(byte) {
            out.push(byte);
            index += 1;
            continue;
        }
        let start = index;
        while index < content.len() && is_regular(content[index]) {
            index += 1;
        }
        if &content[start..index] == b"ID" {
            break;
        }
        out.extend_from_slice(&content[start..index]);
    }
    if index >= content.len() {
        return index;
    }
    out.extend_from_slice(b"ID");
    index += 2;

    // A single white-space character (or one CR LF pair) separates `ID`
    // from the image data; further white space is already data.
    match content.get(index..index + 2) {
        Some([b'\r', b'\n']) => {
            out.extend_from_slice(b"\r\n");
            index += 2;
        }
        Some([byte, _]) if is_whitespace(*byte) => {
            out.push(*byte);
            index += 1;
        }
        _ => {}
    }

    // The data runs up to an `EI` that follows white space and is followed
    // by white space or the end of the stream. Byte values in between are
    // copied as they are, whether or not they look like tokens.
    let end = find_image_data_end(content, index);
    out.extend_from_slice(&content[index..end]);
    end
}

fn find_image_data_end(content: &[u8], start: usize) -> usize {
    let mut index = start;
    while index + 2 < content.len() {
        let ends_image = content[index] == b'E'
            && content[index + 1] == b'I'
            && index > 0
            && is_whitespace(content[index - 1])
            && content
                .get(index + 2)
                .is_none_or(|&byte| is_whitespace(byte));
        if ends_image {
            return index + 2;
        }
        index += 1;
    }
    content.len()
}

fn classify(run: &[u8]) -> Token {
    if let Some(value) = parse_exponent_number(run) {
        return Token::Exponent(value);
    }
    if is_number(run) {
        return Token::Number;
    }
    if is_operator(run) {
        return Token::Operator;
    }
    Token::Junk
}

fn is_number(run: &[u8]) -> bool {
    let digits = match run.first() {
        Some(b'+' | b'-') => &run[1..],
        _ => run,
    };
    let (whole, fraction) = match digits.iter().position(|&byte| byte == b'.') {
        Some(position) => (&digits[..position], Some(&digits[position + 1..])),
        None => (digits, None),
    };
    match fraction {
        None => !whole.is_empty() && whole.iter().all(u8::is_ascii_digit),
        Some(fraction) => {
            (whole.is_empty() || whole.iter().all(u8::is_ascii_digit))
                && !fraction.is_empty()
                && fraction.iter().all(u8::is_ascii_digit)
        }
    }
}

/// The value of a number written in exponent notation, if `run` is one.
fn parse_exponent_number(run: &[u8]) -> Option<f64> {
    let split = run.iter().position(|&byte| matches!(byte, b'e' | b'E'))?;
    let (mantissa, exponent) = (&run[..split], &run[split + 1..]);
    if !is_number(mantissa) {
        return None;
    }
    let digits = match exponent.first() {
        Some(b'+' | b'-') => &exponent[1..],
        _ => exponent,
    };
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(run).ok()?.parse().ok()
}

/// Whether `run` has the form of a content-stream operator.
fn is_operator(run: &[u8]) -> bool {
    match run.first() {
        Some(first)
            if first.is_ascii_alphabetic() || b"*'\"".contains(first) => {}
        _ => return false,
    }
    run.iter()
        .all(|byte| byte.is_ascii_alphanumeric() || b"*'\"".contains(byte))
}
