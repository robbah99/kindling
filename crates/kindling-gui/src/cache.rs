//! On-disk copy of the pedal's presets, so the UI never waits for the pedal (24 ms per 62
//! bytes: 2 s per preset, 3.4 s more for its cabinet IR, 17 s for the name list).
//!
//! Each slot holds the stored parameters, name and cabinet name ("head") and, once read,
//! the cabinet IR. Entries are shown at once and re-checked against the pedal in the
//! background once per session; our own writes update them directly.

use std::collections::HashMap;
use std::path::PathBuf;

use kindling_core::datafile::{DataFile, Segment, words_to_params, words_to_string};
use kindling_core::ir::CabIr;
use kindling_core::preset::Preset;

#[derive(Clone)]
pub struct Entry {
    pub preset: Preset,
    pub ir_known: bool,
    /// Re-read from the pedal during this session.
    pub verified: bool,
}

pub struct Cache {
    dir: Option<PathBuf>,
    pub slots: HashMap<u8, Entry>,
}

impl Cache {
    /// Load the cache for a pedal model (separate caches if you own several models).
    pub fn load(model: &str) -> Self {
        let dir = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
            .map(|d| d.join("kindling").join(model.replace(['/', ' '], "_")));
        let mut slots = HashMap::new();
        if let Some(d) = &dir {
            for n in 0..128u8 {
                if let Some(e) = read_entry(&d.join(format!("{n:03}.pre"))) {
                    slots.insert(n, e);
                }
            }
        }
        Cache { dir, slots }
    }

    pub fn names(&self) -> Option<Vec<String>> {
        (0..128u8)
            .map(|n| self.slots.get(&n).map(|e| e.preset.name.clone()))
            .collect()
    }

    pub fn get(&self, slot: u8) -> Option<&Entry> {
        self.slots.get(&slot)
    }

    /// Store a freshly read head (params, name, cab name). Keeps a cached IR if the cab
    /// name is unchanged. Returns true if anything differs from what was cached.
    pub fn put_head(&mut self, slot: u8, p: &Preset) -> bool {
        let old = self.slots.get(&slot).cloned();
        let (ir, ir_known) = match &old {
            Some(o) if o.ir_known && o.preset.cab_name == p.cab_name => {
                (o.preset.cab_ir.clone(), true)
            }
            _ => (CabIr::identity(), false),
        };
        let changed = old.as_ref().is_none_or(|o| {
            o.preset.params != p.params
                || o.preset.name != p.name
                || o.preset.cab_name != p.cab_name
        });
        let preset = Preset {
            cab_ir: ir,
            ..p.clone()
        };
        self.store(
            slot,
            Entry {
                preset,
                ir_known,
                verified: true,
            },
        );
        changed
    }

    pub fn put_ir(&mut self, slot: u8, cab_name: &str, ir: &CabIr) {
        if let Some(mut e) = self.slots.get(&slot).cloned()
            && e.preset.cab_name == cab_name
        {
            e.preset.cab_ir = ir.clone();
            e.ir_known = true;
            self.store(slot, e);
        }
    }

    /// After we wrote a whole preset (params, name and cabinet).
    pub fn put_full(&mut self, slot: u8, p: &Preset) {
        self.store(
            slot,
            Entry {
                preset: p.clone(),
                ir_known: true,
                verified: true,
            },
        );
    }

    pub fn rename(&mut self, slot: u8, name: &str) {
        if let Some(mut e) = self.slots.get(&slot).cloned() {
            e.preset.name = name.to_string();
            self.store(slot, e);
        }
    }

    pub fn swap(&mut self, a: u8, b: u8) {
        let (ea, eb) = (self.slots.remove(&a), self.slots.remove(&b));
        for (slot, e) in [(b, ea), (a, eb)] {
            match e {
                Some(e) => self.store(slot, e),
                None => self.forget(slot),
            }
        }
    }

    /// The pedal may hold something else now (restore): drop the slot.
    pub fn forget(&mut self, slot: u8) {
        self.slots.remove(&slot);
        if let Some(d) = &self.dir {
            let _ = std::fs::remove_file(d.join(format!("{slot:03}.pre")));
        }
    }

    /// Next slot to check against the pedal: unverified heads first (nearest to `near`),
    /// then slots whose IR is not known yet.
    pub fn next_work(&self, near: u8) -> Option<(u8, bool)> {
        let order = (0..128i16)
            .flat_map(|d| [near as i16 + d, near as i16 - d - 1])
            .filter(|s| (0..128).contains(s))
            .map(|s| s as u8);
        let order: Vec<u8> = order.collect();
        if let Some(&s) = order
            .iter()
            .find(|s| self.slots.get(s).is_none_or(|e| !e.verified))
        {
            return Some((s, false));
        }
        order
            .iter()
            .find(|s| self.slots.get(s).is_some_and(|e| !e.ir_known))
            .map(|&s| (s, true))
    }

    pub fn verified_count(&self) -> usize {
        self.slots.values().filter(|e| e.verified).count()
    }

    fn store(&mut self, slot: u8, e: Entry) {
        if let Some(d) = &self.dir {
            let _ = std::fs::create_dir_all(d);
            let mut f = e.preset.to_file(slot as u16);
            // Fifth segment: whether the IR is real (1) or a placeholder (0).
            f.segments.push(Segment::new(vec![e.ir_known as u32]));
            let _ = std::fs::write(d.join(format!("{slot:03}.pre")), f.to_text());
        }
        self.slots.insert(slot, e);
    }
}

fn read_entry(path: &std::path::Path) -> Option<Entry> {
    let f = DataFile::parse(&std::fs::read_to_string(path).ok()?).ok()?;
    if f.segments.len() != 5 || !f.segments.iter().all(|s| s.crc_ok()) {
        return None;
    }
    let preset = Preset {
        params: words_to_params(&f.segments[0].words),
        name: words_to_string(&f.segments[1].words),
        cab_ir: CabIr::from_words(&f.segments[2].words)?,
        cab_name: words_to_string(&f.segments[3].words),
    };
    Some(Entry {
        preset,
        ir_known: f.segments[4].words.first() == Some(&1),
        verified: false,
    })
}
