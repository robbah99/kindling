//! Editing operations on the pedal, built on [`crate::protocol`].
//!
//! The pedal cannot report its edit buffer (only the current cabinet, types 14/15), so the
//! editor keeps its own copy: load a slot, apply every live change to the copy too, and write
//! the copy back when saving. This is what the original editor does.

use crate::backup::{CAB_SEGS, PRESET_SEGS, read_preset, read_user_cab};
use crate::params::{self, Param, Scope};
use crate::preset::{Preset, UserCab};
use crate::protocol::{Device, Error, Result, Transport, words_to_bytes};

fn write_file<T: Transport>(
    dev: &mut Device<T>,
    f: &crate::datafile::DataFile,
    segs: &[crate::protocol::Seg],
    index: u16,
) -> Result<()> {
    for (seg, s) in segs.iter().zip(&f.segments) {
        dev.write_segment(*seg, index, &words_to_bytes(&s.words))?;
    }
    Ok(())
}

/// Switch the pedal to `slot` (0-based) and read its stored contents.
pub fn load_preset<T: Transport>(dev: &mut Device<T>, slot: u8) -> Result<Preset> {
    dev.select_preset(slot)?;
    let f = read_preset(dev, slot as u16)?;
    Preset::from_file(&f).ok_or(Error::Io("unexpected preset layout".into()))
}

/// Switch to `slot` and read everything except the 8 KB cabinet IR (about 2 s instead of
/// 5.5 s on an AmpliFire 6). The returned preset has a placeholder IR; read the real one
/// with [`load_preset_cab`] when needed.
pub fn load_preset_fast<T: Transport>(dev: &mut Device<T>, slot: u8) -> Result<Preset> {
    use crate::protocol::{Seg, bytes_to_words};
    dev.select_preset(slot)?;
    let i = slot as u16;
    let params =
        crate::datafile::words_to_params(&bytes_to_words(&dev.read_segment(Seg::PresetParams, i)?));
    let name =
        crate::datafile::words_to_string(&bytes_to_words(&dev.read_segment(Seg::PresetName, i)?));
    let cab_name = crate::datafile::words_to_string(&bytes_to_words(
        &dev.read_segment(Seg::PresetCabName, i)?,
    ));
    Ok(Preset {
        name,
        params,
        cab_ir: crate::ir::CabIr::identity(),
        cab_name,
    })
}

/// Read a stored preset's cabinet IR (about 3.4 s).
pub fn load_preset_cab<T: Transport>(dev: &mut Device<T>, slot: u8) -> Result<crate::ir::CabIr> {
    let b = dev.read_segment(crate::protocol::Seg::PresetCabIr, slot as u16)?;
    crate::ir::CabIr::from_words(&crate::protocol::bytes_to_words(&b))
        .ok_or(Error::Io("unexpected cabinet IR size".into()))
}

/// Store only the parameters and name into `slot` (the embedded cabinet stays as it is),
/// then make it the current preset. This is what the original editor's Save does.
pub fn save_preset_params<T: Transport>(dev: &mut Device<T>, slot: u8, p: &Preset) -> Result<()> {
    let f = p.to_file(slot as u16);
    let was = dev.defer_commits;
    dev.defer_commits = true;
    let r = write_file(
        dev,
        &crate::datafile::DataFile {
            file_type: f.file_type.clone(),
            segments: f.segments[..2].to_vec(),
        },
        &PRESET_SEGS[..2],
        slot as u16,
    )
    .and_then(|_| dev.flush());
    dev.defer_commits = was;
    r?;
    dev.select_preset(slot)
}

/// Read a stored preset without switching to it.
pub fn load_preset_quiet<T: Transport>(dev: &mut Device<T>, slot: u8) -> Result<Preset> {
    Preset::from_file(&read_preset(dev, slot as u16)?)
        .ok_or(Error::Io("unexpected preset layout".into()))
}

/// Change a preset parameter live and in `p`. Values are device units.
pub fn set_preset_param<T: Transport>(
    dev: &mut Device<T>,
    p: &mut Preset,
    param: &Param,
    v: f32,
) -> Result<()> {
    let id = param
        .id
        .filter(|_| param.scope == Scope::Preset)
        .ok_or(Error::Io(format!(
            "{} is not a preset parameter",
            param.name
        )))?;
    dev.set_param(param.key, v)?;
    p.set(id, v);
    Ok(())
}

/// Write a whole preset into `slot` (0-based) and commit it, without switching to it.
pub fn write_preset<T: Transport>(dev: &mut Device<T>, slot: u8, p: &Preset) -> Result<()> {
    let was = dev.defer_commits;
    dev.defer_commits = true;
    let r = write_file(dev, &p.to_file(slot as u16), &PRESET_SEGS, slot as u16)
        .and_then(|_| dev.flush());
    dev.defer_commits = was;
    r
}

/// Write a preset into `slot` (0-based), commit it, and make it the current preset.
pub fn save_preset<T: Transport>(dev: &mut Device<T>, slot: u8, p: &Preset) -> Result<()> {
    write_preset(dev, slot, p)?;
    dev.select_preset(slot)
}

/// Rename a stored preset without touching its sound.
pub fn rename_preset<T: Transport>(dev: &mut Device<T>, slot: u8, name: &str) -> Result<()> {
    let mut p = Preset::from_file(&read_preset(dev, slot as u16)?)
        .ok_or(Error::Io("unexpected preset layout".into()))?;
    p.name = name.to_string();
    let f = p.to_file(slot as u16);
    let was = dev.defer_commits;
    dev.defer_commits = true;
    let r = dev
        .write_segment(
            PRESET_SEGS[1],
            slot as u16,
            &words_to_bytes(&f.segments[1].words),
        )
        .and_then(|_| dev.flush());
    dev.defer_commits = was;
    r
}

/// Exchange two preset slots (0-based).
pub fn swap_presets<T: Transport>(dev: &mut Device<T>, a: u8, b: u8) -> Result<()> {
    if a == b {
        return Ok(());
    }
    let fa = read_preset(dev, a as u16)?;
    let fb = read_preset(dev, b as u16)?;
    let was = dev.defer_commits;
    dev.defer_commits = true;
    let r = write_file(dev, &fb, &PRESET_SEGS, a as u16)
        .and_then(|_| write_file(dev, &fa, &PRESET_SEGS, b as u16))
        .and_then(|_| dev.flush());
    dev.defer_commits = was;
    r
}

pub fn load_user_cab<T: Transport>(dev: &mut Device<T>, slot: u16) -> Result<UserCab> {
    UserCab::from_file(&read_user_cab(dev, slot)?)
        .ok_or(Error::Io("unexpected cabinet layout".into()))
}

pub fn save_user_cab<T: Transport>(dev: &mut Device<T>, slot: u16, c: &UserCab) -> Result<()> {
    let was = dev.defer_commits;
    dev.defer_commits = true;
    let r = write_file(dev, &c.to_file(slot), &CAB_SEGS, slot).and_then(|_| dev.flush());
    dev.defer_commits = was;
    r
}

/// Read all global settings as `(id, value)`.
pub fn load_globals<T: Transport>(dev: &mut Device<T>) -> Result<Vec<(u32, f32)>> {
    let b = dev.read_segment(crate::protocol::Seg::Globals, 0)?;
    Ok(crate::datafile::words_to_params(
        &crate::protocol::bytes_to_words(&b),
    ))
}

/// Set a global; the pedal stores it at once.
pub fn set_global<T: Transport>(
    dev: &mut Device<T>,
    globals: &mut Vec<(u32, f32)>,
    param: &Param,
    v: f32,
) -> Result<()> {
    let id = param
        .id
        .filter(|_| param.scope == Scope::Global)
        .ok_or(Error::Io(format!(
            "{} is not a global parameter",
            param.name
        )))?;
    dev.set_param(param.key, v)?;
    match globals.iter_mut().find(|g| g.0 == id) {
        Some(g) => g.1 = v,
        None => globals.push((id, v)),
    }
    Ok(())
}

/// Preset parameters of one UI group, with their values in `p` (default if missing).
pub fn group_values(p: &Preset, group: u32) -> Vec<(&'static Param, f32)> {
    params::all()
        .iter()
        .filter(|q| q.group == group && q.scope == Scope::Preset)
        .map(|q| (q, q.id.and_then(|id| p.get(id)).unwrap_or(q.default as f32)))
        .collect()
}
