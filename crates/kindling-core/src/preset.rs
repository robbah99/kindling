//! Typed, editable views over [`DataFile`] contents.

use crate::datafile::{DataFile, Segment, words_to_params, words_to_string};
use crate::ir::CabIr;
use crate::protocol::Seg;

/// Longest preset name the pedal shows.
pub const PRESET_NAME_LEN: usize = 16;
/// Longest cabinet name (the segment holds 16 words including the terminator).
pub const CAB_NAME_LEN: usize = 15;

/// A preset: parameters, name, embedded cabinet IR and cabinet name.
#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    pub name: String,
    /// `(stored id, value)` in stored order. Ids are preset-scope ids, see [`crate::params`].
    pub params: Vec<(u32, f32)>,
    pub cab_ir: CabIr,
    pub cab_name: String,
}

/// A user cabinet slot.
#[derive(Debug, Clone, PartialEq)]
pub struct UserCab {
    pub name: String,
    pub ir: CabIr,
}

/// Keep printable ASCII only, cut to `max` characters.
pub fn clean_name(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| c.is_ascii() && !c.is_ascii_control())
        .take(max)
        .collect()
}

fn name_words(s: &str, max: usize, total: usize) -> Vec<u32> {
    let mut w: Vec<u32> = clean_name(s, max).chars().map(|c| c as u32).collect();
    w.resize(total, 0);
    w
}

impl Preset {
    pub fn from_file(f: &DataFile) -> Option<Self> {
        let [p, n, ir, cn] = f.segments.as_slice() else {
            return None;
        };
        Some(Preset {
            params: words_to_params(&p.words),
            name: words_to_string(&n.words),
            cab_ir: CabIr::from_words(&ir.words)?,
            cab_name: words_to_string(&cn.words),
        })
    }

    pub fn get(&self, id: u32) -> Option<f32> {
        self.params.iter().find(|p| p.0 == id).map(|p| p.1)
    }

    /// Set a stored value; appends the id if the preset did not have it yet.
    pub fn set(&mut self, id: u32, v: f32) {
        match self.params.iter_mut().find(|p| p.0 == id) {
            Some(p) => p.1 = v,
            None => self.params.push((id, v)),
        }
    }

    /// Params segment: `(id, value)` pairs, then `(0xffffffff, 0)` padding.
    pub fn params_words(&self) -> Vec<u32> {
        let total = Seg::PresetParams.size() / 4;
        let mut w = Vec::with_capacity(total);
        for &(id, v) in &self.params {
            w.extend([id, v.to_bits()]);
        }
        while w.len() < total {
            w.extend([0xffff_ffff, 0]);
        }
        w.truncate(total);
        w
    }

    /// The four segments in file / restore order.
    pub fn to_file(&self, index: u16) -> DataFile {
        DataFile {
            file_type: format!("Preset data, Index = {index}"),
            segments: vec![
                Segment::new(self.params_words()),
                Segment::new(name_words(
                    &self.name,
                    PRESET_NAME_LEN,
                    Seg::PresetName.size() / 4,
                )),
                Segment::new(self.cab_ir.to_words()),
                Segment::new(name_words(
                    &self.cab_name,
                    CAB_NAME_LEN,
                    Seg::PresetCabName.size() / 4,
                )),
            ],
        }
    }
}

/// Presets named "Empty" (any case) count as unused slots; the pedal ships with them.
pub fn is_empty_name(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case("empty")
}

impl Preset {
    /// A clean "Empty" preset: every parameter at its default, every block off (amp too),
    /// no embedded cabinet IR.
    pub fn empty() -> Self {
        use crate::params::{Scope, all};
        let mut p = Preset {
            name: "Empty".into(),
            params: Vec::new(),
            cab_ir: CabIr::identity(),
            cab_name: String::new(),
        };
        for q in all().iter().filter(|q| q.scope == Scope::Preset) {
            if let Some(id) = q.id {
                p.set(id, q.default as f32);
            }
        }
        for b in crate::blocks::BLOCKS.iter().chain([&crate::blocks::AMP]) {
            if let Some(e) = b.enable_param().and_then(|e| e.id) {
                p.set(e, 0.0);
            }
        }
        p
    }
}

impl UserCab {
    pub fn from_file(f: &DataFile) -> Option<Self> {
        let [ir, n] = f.segments.as_slice() else {
            return None;
        };
        Some(UserCab {
            ir: CabIr::from_words(&ir.words)?,
            name: words_to_string(&n.words),
        })
    }

    pub fn to_file(&self, index: u16) -> DataFile {
        DataFile {
            file_type: format!("User Cabinet data, Index = {index}"),
            segments: vec![
                Segment::new(self.ir.to_words()),
                Segment::new(name_words(
                    &self.name,
                    CAB_NAME_LEN,
                    Seg::UserCabName.size() / 4,
                )),
            ],
        }
    }
}
