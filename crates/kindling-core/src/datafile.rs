//! Text data files used by the original editor (`.pre`, `.cab`, `.glo`, `.amp`).
//!
//! Layout:
//! ```text
//! # File Type: Preset data, Index = 0
//!
//! Data Segment 0: 4096 bytes excluding CRC
//!
//! # Data Segment 0 Start - Do Not Delete
//! 0x00000000
//! ...
//! # Data Segment 0 End - Do Not Delete
//!
//! CRC = 0x9bbe
//! ```
//! Each segment is a list of 32-bit words followed by a 16-bit checksum
//! (BSD sum over the little-endian bytes of the words, see [`checksum`]).

use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub words: Vec<u32>,
    /// Checksum as stored in the file.
    pub crc: u16,
}

impl Segment {
    pub fn new(words: Vec<u32>) -> Self {
        let crc = checksum(&words);
        Segment { words, crc }
    }

    pub fn crc_ok(&self) -> bool {
        self.crc == checksum(&self.words)
    }
}

/// BSD checksum (rotate right by one, add next byte) over the words as
/// little-endian bytes. Matches the original editor's `CRC = 0x....` lines.
pub fn checksum(words: &[u32]) -> u16 {
    words
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .fold(0u16, |c, b| c.rotate_right(1).wrapping_add(b as u16))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataFile {
    /// Text after `# File Type: `, e.g. `Preset data, Index = 0`.
    pub file_type: String,
    pub segments: Vec<Segment>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ParseError {
    #[error("missing '# File Type:' header")]
    MissingHeader,
    #[error("line {line}: {msg}")]
    Syntax { line: usize, msg: String },
    #[error("segment {index}: header says {declared} bytes, found {found}")]
    SizeMismatch {
        index: usize,
        declared: usize,
        found: usize,
    },
}

impl DataFile {
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let mut lines = text.lines().enumerate().map(|(i, l)| (i + 1, l.trim()));
        let file_type = loop {
            match lines.next() {
                Some((_, "")) => continue,
                Some((_, l)) => match l.strip_prefix("# File Type:") {
                    Some(t) => break t.trim().to_string(),
                    None => return Err(ParseError::MissingHeader),
                },
                None => return Err(ParseError::MissingHeader),
            }
        };

        let syntax = |line, msg: &str| ParseError::Syntax {
            line,
            msg: msg.to_string(),
        };
        let mut segments = Vec::new();
        let mut declared: Option<usize> = None;
        let mut words: Option<Vec<u32>> = None;
        let mut ended = false;

        for (n, l) in lines {
            if l.is_empty() {
                continue;
            }
            if let Some(rest) = l.strip_prefix("Data Segment ") {
                let bytes = rest
                    .split(':')
                    .nth(1)
                    .and_then(|s| s.split_whitespace().next())
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| syntax(n, "bad segment size line"))?;
                declared = Some(bytes);
            } else if l.starts_with("# Data Segment") && l.contains(" Start") {
                words = Some(Vec::new());
                ended = false;
            } else if l.starts_with("# Data Segment") && l.contains(" End") {
                ended = true;
            } else if let Some(v) = l.strip_prefix("CRC = ") {
                let crc = parse_hex(v).ok_or_else(|| syntax(n, "bad CRC"))? as u16;
                let w = words
                    .take()
                    .filter(|_| ended)
                    .ok_or_else(|| syntax(n, "CRC outside segment"))?;
                let index = segments.len();
                if let Some(d) = declared.take()
                    && d != w.len() * 4
                {
                    return Err(ParseError::SizeMismatch {
                        index,
                        declared: d,
                        found: w.len() * 4,
                    });
                }
                segments.push(Segment { words: w, crc });
            } else if l.starts_with('#') {
                continue;
            } else {
                let v = parse_hex(l).ok_or_else(|| syntax(n, "expected 0x hex word"))?;
                words
                    .as_mut()
                    .filter(|_| !ended)
                    .ok_or_else(|| syntax(n, "word outside segment"))?
                    .push(v);
            }
        }
        Ok(DataFile {
            file_type,
            segments,
        })
    }

    /// Serialise in the same layout the original editor writes.
    pub fn to_text(&self) -> String {
        let mut s = format!("# File Type: {}\n\n\n", self.file_type);
        for (i, seg) in self.segments.iter().enumerate() {
            let _ = write!(
                s,
                "\nData Segment {i}: {} bytes excluding CRC\n\n",
                seg.words.len() * 4
            );
            let _ = writeln!(s, "# Data Segment {i} Start - Do Not Delete");
            for w in &seg.words {
                let _ = writeln!(s, "0x{w:08x}");
            }
            let _ = write!(
                s,
                "# Data Segment {i} End - Do Not Delete\n\nCRC = 0x{:04x}\n",
                seg.crc
            );
            s.push_str(if i + 1 < self.segments.len() {
                "\n\n"
            } else {
                "\n"
            });
        }
        s
    }
}

fn parse_hex(s: &str) -> Option<u32> {
    u32::from_str_radix(s.trim().strip_prefix("0x")?, 16).ok()
}

/// Decode a string stored one character per word, NUL terminated.
/// Names hold at most 16 characters; the pedal may leave junk in the last word.
pub fn words_to_string(words: &[u32]) -> String {
    words
        .iter()
        .take(16)
        .take_while(|&&w| w != 0)
        .filter_map(|&w| char::from_u32(w))
        .collect()
}

/// `(param id, value)` pairs, terminated by `0xffffffff`.
pub fn words_to_params(words: &[u32]) -> Vec<(u32, f32)> {
    words
        .chunks_exact(2)
        .take_while(|c| c[0] != 0xffff_ffff)
        .map(|c| (c[0], f32::from_bits(c[1])))
        .collect()
}
