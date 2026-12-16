//! `.abu` backup archives: a zip of `Atomic_Amplifire_<n>.<pre|cab|glo|amp>` data files,
//! compatible with the original editor.

use std::io::{Read, Seek, Write};

use crate::datafile::{DataFile, Segment};
use crate::protocol::{Device, Result as PResult, Seg, Transport, bytes_to_words};

pub const PRESETS: u16 = 128;
pub const USER_CABS: u16 = 32;

/// Segment order of each file kind, as in files written by the original editor.
pub const PRESET_SEGS: [Seg; 4] = [
    Seg::PresetParams,
    Seg::PresetName,
    Seg::PresetCabIr,
    Seg::PresetCabName,
];
pub const CAB_SEGS: [Seg; 2] = [Seg::UserCabIr, Seg::UserCabName];
pub const GLOBAL_SEGS: [Seg; 1] = [Seg::Globals];

#[derive(Debug, Clone, Default)]
pub struct Backup {
    /// (file name, contents)
    pub files: Vec<(String, DataFile)>,
}

impl Backup {
    pub fn read<R: Read + Seek>(r: R) -> Result<Self, String> {
        let mut z = zip::ZipArchive::new(r).map_err(|e| e.to_string())?;
        let mut files = Vec::new();
        for i in 0..z.len() {
            let mut e = z.by_index(i).map_err(|e| e.to_string())?;
            let name = e.name().map_err(|e| e.to_string())?.to_string();
            let mut s = String::new();
            e.read_to_string(&mut s)
                .map_err(|e| format!("{name}: {e}"))?;
            files.push((
                name.clone(),
                DataFile::parse(&s).map_err(|e| format!("{name}: {e}"))?,
            ));
        }
        Ok(Backup { files })
    }

    pub fn write<W: Write + Seek>(&self, w: W) -> Result<(), String> {
        let mut z = zip::ZipWriter::new(w);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, f) in &self.files {
            z.start_file(name.as_str(), opts)
                .map_err(|e| e.to_string())?;
            z.write_all(f.to_text().as_bytes())
                .map_err(|e| e.to_string())?;
        }
        z.finish().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&DataFile> {
        self.files.iter().find(|(n, _)| n == name).map(|(_, f)| f)
    }
}

fn read_file<T: Transport>(
    dev: &mut Device<T>,
    segs: &[Seg],
    index: u16,
    file_type: String,
) -> PResult<DataFile> {
    let mut segments = Vec::new();
    for &s in segs {
        let data = dev.read_segment(s, index)?;
        segments.push(Segment::new(bytes_to_words(&data)));
    }
    Ok(DataFile {
        file_type,
        segments,
    })
}

pub fn read_preset<T: Transport>(dev: &mut Device<T>, n: u16) -> PResult<DataFile> {
    read_file(dev, &PRESET_SEGS, n, format!("Preset data, Index = {n}"))
}

pub fn read_user_cab<T: Transport>(dev: &mut Device<T>, n: u16) -> PResult<DataFile> {
    read_file(dev, &CAB_SEGS, n, format!("User Cabinet data, Index = {n}"))
}

pub fn read_globals<T: Transport>(dev: &mut Device<T>) -> PResult<DataFile> {
    read_file(dev, &GLOBAL_SEGS, 0, "Globals data".into())
}

/// Full backup of presets, user cabinets and globals. `progress(done, total)`.
pub fn backup_device<T: Transport>(
    dev: &mut Device<T>,
    mut progress: impl FnMut(usize, usize),
) -> PResult<Backup> {
    let total = (PRESETS + USER_CABS + 1) as usize;
    let mut b = Backup::default();
    b.files
        .push(("Atomic_Amplifire_0.glo".into(), read_globals(dev)?));
    progress(1, total);
    for n in 0..USER_CABS {
        b.files
            .push((format!("Atomic_Amplifire_{n}.cab"), read_user_cab(dev, n)?));
        progress(2 + n as usize, total);
    }
    for n in 0..PRESETS {
        b.files
            .push((format!("Atomic_Amplifire_{n}.pre"), read_preset(dev, n)?));
        progress(2 + (USER_CABS + n) as usize, total);
    }
    Ok(b)
}

/// What to restore. Slot numbers are 0-based.
#[derive(Debug, Clone, Default)]
pub struct RestoreParts {
    pub presets: Vec<u16>,
    pub cabs: Vec<u16>,
    pub globals: bool,
}

/// A problem found before anything is written.
#[derive(Debug, Clone, PartialEq)]
pub enum RestoreIssue {
    Missing(String),
    BadChecksum(String),
    BadLayout(String),
    /// The backup's globals hold a different set of ids than the pedal's:
    /// they probably come from another model or firmware.
    ForeignGlobals {
        only_in_backup: Vec<u32>,
        only_on_pedal: Vec<u32>,
    },
}

impl std::fmt::Display for RestoreIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RestoreIssue::Missing(n) => write!(f, "{n} is not in the backup"),
            RestoreIssue::BadChecksum(n) => write!(f, "{n} fails its checksum"),
            RestoreIssue::BadLayout(n) => write!(f, "{n} has an unexpected layout"),
            RestoreIssue::ForeignGlobals {
                only_in_backup,
                only_on_pedal,
            } => write!(
                f,
                "the backup's globals do not match this pedal (only in backup: {only_in_backup:?}, only on pedal: {only_on_pedal:?}); they probably come from another model or firmware"
            ),
        }
    }
}

fn check_file<'a>(
    b: &'a Backup,
    name: &str,
    segs: &[Seg],
    optional_tail: usize,
    issues: &mut Vec<RestoreIssue>,
) -> Option<&'a DataFile> {
    let Some(f) = b.get(name) else {
        issues.push(RestoreIssue::Missing(name.into()));
        return None;
    };
    if !f.segments.iter().all(|s| s.crc_ok()) {
        issues.push(RestoreIssue::BadChecksum(name.into()));
        return None;
    }
    let n = f.segments.len();
    let sizes_ok = (segs.len() - optional_tail..=segs.len()).contains(&n)
        && f.segments
            .iter()
            .zip(segs)
            .all(|(s, t)| s.words.len() * 4 == t.size());
    if !sizes_ok {
        issues.push(RestoreIssue::BadLayout(name.into()));
        return None;
    }
    Some(f)
}

/// Check everything that would be written. Returns the issues; an empty list means safe to go.
/// `pedal_global_ids`: the ids in the pedal's current globals, to detect a backup from another
/// model. `ForeignGlobals` is a warning: the caller decides.
pub fn check_restore(
    b: &Backup,
    parts: &RestoreParts,
    pedal_global_ids: Option<&[u32]>,
) -> Vec<RestoreIssue> {
    let mut issues = Vec::new();
    for &n in &parts.presets {
        // A preset without an embedded cabinet has only params + name.
        check_file(
            b,
            &format!("Atomic_Amplifire_{n}.pre"),
            &PRESET_SEGS,
            2,
            &mut issues,
        );
    }
    for &n in &parts.cabs {
        check_file(
            b,
            &format!("Atomic_Amplifire_{n}.cab"),
            &CAB_SEGS,
            0,
            &mut issues,
        );
    }
    if parts.globals
        && let Some(f) = check_file(b, "Atomic_Amplifire_0.glo", &GLOBAL_SEGS, 0, &mut issues)
    {
        let theirs: std::collections::BTreeSet<u32> =
            crate::datafile::words_to_params(&f.segments[0].words)
                .iter()
                .map(|&(id, _)| id)
                .collect();
        let ours: std::collections::BTreeSet<u32> = match pedal_global_ids {
            Some(ids) => ids.iter().copied().collect(),
            None => crate::params::all()
                .iter()
                .filter(|p| p.scope == crate::params::Scope::Global)
                .filter_map(|p| p.id)
                .collect(),
        };
        let only_in_backup: Vec<u32> = theirs.difference(&ours).copied().collect();
        let only_on_pedal: Vec<u32> = if pedal_global_ids.is_some() {
            ours.difference(&theirs).copied().collect()
        } else {
            vec![]
        };
        if !only_in_backup.is_empty() || !only_on_pedal.is_empty() {
            issues.push(RestoreIssue::ForeignGlobals {
                only_in_backup,
                only_on_pedal,
            });
        }
    }
    issues
}

fn write_file<T: Transport>(
    dev: &mut Device<T>,
    f: &DataFile,
    segs: &[Seg],
    index: u16,
) -> PResult<()> {
    for (seg, data) in segs.iter().zip(&f.segments) {
        dev.write_segment(*seg, index, &crate::protocol::words_to_bytes(&data.words))?;
    }
    Ok(())
}

/// Write the chosen parts of a backup to the pedal, in the original editor's order:
/// presets, user cabinets, globals. Call [`check_restore`] first.
/// `progress(done, total, what)`.
pub fn restore_device<T: Transport>(
    dev: &mut Device<T>,
    b: &Backup,
    parts: &RestoreParts,
    mut progress: impl FnMut(usize, usize, &str),
) -> PResult<()> {
    let total = parts.presets.len() + parts.cabs.len() + parts.globals as usize;
    let mut done = 0;
    let missing = |n: &str| {
        crate::protocol::Error::Io(format!("{n} missing or invalid; run check_restore first"))
    };
    for &n in &parts.presets {
        let name = format!("Atomic_Amplifire_{n}.pre");
        let f = b.get(&name).ok_or_else(|| missing(&name))?;
        write_file(dev, f, &PRESET_SEGS, n)?;
        done += 1;
        progress(done, total, &name);
    }
    for &n in &parts.cabs {
        let name = format!("Atomic_Amplifire_{n}.cab");
        write_file(
            dev,
            b.get(&name).ok_or_else(|| missing(&name))?,
            &CAB_SEGS,
            n,
        )?;
        done += 1;
        progress(done, total, &name);
    }
    if parts.globals {
        let name = "Atomic_Amplifire_0.glo";
        write_file(
            dev,
            b.get(name).ok_or_else(|| missing(name))?,
            &GLOBAL_SEGS,
            0,
        )?;
        done += 1;
        progress(done, total, name);
    }
    dev.flush()
}

/// Read exactly the parts a restore would overwrite, as a safety backup.
pub fn backup_parts<T: Transport>(
    dev: &mut Device<T>,
    parts: &RestoreParts,
    mut progress: impl FnMut(usize, usize),
) -> PResult<Backup> {
    let total = parts.presets.len() + parts.cabs.len() + parts.globals as usize;
    let mut b = Backup::default();
    for &n in &parts.presets {
        b.files
            .push((format!("Atomic_Amplifire_{n}.pre"), read_preset(dev, n)?));
        progress(b.files.len(), total);
    }
    for &n in &parts.cabs {
        b.files
            .push((format!("Atomic_Amplifire_{n}.cab"), read_user_cab(dev, n)?));
        progress(b.files.len(), total);
    }
    if parts.globals {
        b.files
            .push(("Atomic_Amplifire_0.glo".into(), read_globals(dev)?));
        progress(b.files.len(), total);
    }
    Ok(b)
}
