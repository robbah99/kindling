//! All USB traffic runs on one background thread. The UI sends [`Cmd`]s and receives [`Ev`]s.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::cache::Cache;

use kindling_core::backup::{self, Backup, RestoreParts};
use kindling_core::preset::{Preset, UserCab};
use kindling_core::protocol::{Device, Version, hid::HidTransport};
use kindling_core::{editor, ir};

pub enum Cmd {
    Connect,
    /// Read all 128 preset names.
    LoadNames,
    /// Switch to a preset slot and read it, except the cabinet IR.
    LoadPreset(u8),
    /// Read a preset's cabinet IR (slow, so only when needed).
    LoadPresetCab(u8),
    /// Live change by protocol key, device units.
    SetParam(u16, f32),
    SavePreset(u8, Box<Preset>, CabSave),
    Rename(u8, String),
    /// Replace a slot with a clean "Empty" preset (without switching to it).
    Clear(u8),
    Swap(u8, u8),
    LoadGlobals,
    LoadUserCabs,
    SaveUserCab(u16, Box<UserCab>),
    Backup(PathBuf),
    Restore {
        file: PathBuf,
        parts: RestoreParts,
        safety: PathBuf,
    },
    /// Ask which preset is current (detects changes made on the unit).
    PollPreset,
}

/// What to do with the embedded cabinet when saving a preset.
#[derive(Clone, Copy, PartialEq)]
pub enum CabSave {
    /// Leave the slot's cabinet as it is (same slot, cab not changed).
    Keep,
    /// The preset carries the cabinet to write.
    Write,
    /// Copy the cabinet stored in this slot (Save As before the IR was read).
    CopyFrom(u8),
}

pub enum Ev {
    Connected(Version),
    Disconnected(String),
    Names(Vec<String>),
    /// A preset without its cabinet IR (placeholder); the IR follows as `PresetCab`.
    Preset(u8, Box<Preset>),
    PresetCab(u8, ir::CabIr),
    Globals(Vec<(u32, f32)>),
    UserCabs(Vec<UserCab>),
    Progress(f32, String),
    Done(String),
    Error(String),
    /// The pedal's current preset, from [`Cmd::PollPreset`].
    Current(u8),
    /// A background check found the stored preset differs from the cached one.
    PresetUpdated(u8, Box<Preset>),
    Name(u8, String),
    /// Background sync progress: presets checked against the pedal this session.
    Sync(usize),
}

pub struct Worker {
    tx: Sender<Cmd>,
    pub rx: Receiver<Ev>,
}

impl Worker {
    pub fn start(ctx: eframe::egui::Context) -> Self {
        let (tx, crx) = channel();
        let (etx, rx) = channel();
        thread::spawn(move || run(crx, etx, ctx));
        Worker { tx, rx }
    }

    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
}

struct Ctx {
    tx: Sender<Ev>,
    ui: eframe::egui::Context,
}

impl Ctx {
    fn ev(&self, e: Ev) {
        let _ = self.tx.send(e);
        self.ui.request_repaint();
    }
}

struct State {
    dev: Option<Device<HidTransport>>,
    cache: Option<Cache>,
    /// The pedal's current preset as far as we know.
    current: u8,
    /// Last command from the user (not counting the periodic preset poll).
    last_user: Instant,
    /// Check this slot first (the one just shown from the cache).
    priority: Option<u8>,
}

fn run(rx: Receiver<Cmd>, tx: Sender<Ev>, ui: eframe::egui::Context) {
    let c = Ctx { tx, ui };
    let mut st = State {
        dev: None,
        cache: None,
        current: 0,
        last_user: Instant::now(),
        priority: None,
    };
    let mut queue: Vec<Cmd> = Vec::new();
    loop {
        if queue.is_empty() {
            match rx.recv_timeout(Duration::from_millis(300)) {
                Ok(cmd) => queue.push(cmd),
                Err(RecvTimeoutError::Timeout) => {
                    idle_step(&mut st, &c);
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        // Knob drags send many SetParams: keep only the newest value per key.
        loop {
            match rx.try_recv() {
                Ok(cmd) => queue.push(cmd),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        // Keep the order of commands, but merge each run of SetParams.
        let mut work: Vec<Cmd> = Vec::new();
        let mut latest: BTreeMap<u16, f32> = BTreeMap::new();
        for cmd in queue.drain(..) {
            match cmd {
                Cmd::SetParam(k, v) => {
                    latest.insert(k, v);
                }
                // Clicking through presets: only the last one in a row is loaded.
                Cmd::LoadPreset(n)
                    if latest.is_empty() && matches!(work.last(), Some(Cmd::LoadPreset(_))) =>
                {
                    *work.last_mut().unwrap() = Cmd::LoadPreset(n);
                }
                other => {
                    work.extend(
                        std::mem::take(&mut latest)
                            .into_iter()
                            .map(|(k, v)| Cmd::SetParam(k, v)),
                    );
                    work.push(other);
                }
            }
        }
        work.extend(latest.into_iter().map(|(k, v)| Cmd::SetParam(k, v)));

        for cmd in work {
            if !matches!(cmd, Cmd::PollPreset) {
                st.last_user = Instant::now();
            }
            if st.dev.is_none() || matches!(cmd, Cmd::Connect) {
                st.dev = connect(&c);
                if matches!(cmd, Cmd::Connect) {
                    continue;
                }
            }
            if st.dev.is_none() {
                continue;
            }
            if let Err(msg) = handle(&mut st, cmd, &c) {
                c.ev(Ev::Error(msg));
                // A USB error leaves the pedal in an unknown state: reconnect on the next command.
                st.dev = None;
                c.ev(Ev::Disconnected("connection lost".into()));
            }
        }
    }
}

/// Background sync while the user is idle: one segment group per call, so a click waits at
/// most one step (2 s for a preset's settings, 3.4 s for a cabinet IR).
fn idle_step(st: &mut State, c: &Ctx) {
    let (Some(d), Some(cache)) = (st.dev.as_mut(), st.cache.as_mut()) else {
        return;
    };
    let idle = st.last_user.elapsed();
    let e = |e: kindling_core::protocol::Error| e.to_string();
    let r: Result<(), String> = (|| {
        if let Some(slot) = st.priority.filter(|_| idle > Duration::from_millis(700)) {
            st.priority = None;
            check_head(d, cache, slot, c)?;
            return Ok(());
        }
        if idle < Duration::from_millis(1500) {
            return Ok(());
        }
        match cache.next_work(st.current) {
            Some((slot, false)) => check_head(d, cache, slot, c)?,
            Some((slot, true)) => {
                let name = cache
                    .get(slot)
                    .map(|e| e.preset.cab_name.clone())
                    .unwrap_or_default();
                let irr = editor::load_preset_cab(d, slot).map_err(e)?;
                cache.put_ir(slot, &name, &irr);
                c.ev(Ev::PresetCab(slot, irr));
            }
            None => {}
        }
        Ok(())
    })();
    if let Err(msg) = r {
        c.ev(Ev::Error(msg));
        st.dev = None;
        c.ev(Ev::Disconnected("connection lost".into()));
    }
}

/// Read a slot's settings, name and cab name; tell the UI if they differ from the cache.
fn check_head(
    d: &mut Device<HidTransport>,
    cache: &mut Cache,
    slot: u8,
    c: &Ctx,
) -> Result<(), String> {
    use kindling_core::datafile::{words_to_params, words_to_string};
    use kindling_core::protocol::{Seg, bytes_to_words};
    let e = |e: kindling_core::protocol::Error| e.to_string();
    let i = slot as u16;
    let params = words_to_params(&bytes_to_words(
        &d.read_segment(Seg::PresetParams, i).map_err(e)?,
    ));
    let name = words_to_string(&bytes_to_words(
        &d.read_segment(Seg::PresetName, i).map_err(e)?,
    ));
    let cab_name = words_to_string(&bytes_to_words(
        &d.read_segment(Seg::PresetCabName, i).map_err(e)?,
    ));
    let old_name = cache.get(slot).map(|e| e.preset.name.clone());
    let p = Preset {
        name: name.clone(),
        params,
        cab_ir: ir::CabIr::identity(),
        cab_name,
    };
    if cache.put_head(slot, &p) {
        if old_name.as_deref() != Some(name.as_str()) {
            c.ev(Ev::Name(slot, name));
        }
        let full = cache.get(slot).map(|e| e.preset.clone()).unwrap_or(p);
        c.ev(Ev::PresetUpdated(slot, Box::new(full)));
    }
    c.ev(Ev::Sync(cache.verified_count()));
    Ok(())
}

fn connect(c: &Ctx) -> Option<Device<HidTransport>> {
    let t = match HidTransport::open() {
        Ok(t) => t,
        Err(e) => {
            c.ev(Ev::Disconnected(e.to_string()));
            return None;
        }
    };
    let mut d = Device::new(t);
    for _ in 0..10 {
        if d.ping().unwrap_or(false) {
            break;
        }
        thread::sleep(Duration::from_millis(300));
    }
    match d.version() {
        Ok(v) => {
            c.ev(Ev::Connected(v));
            Some(d)
        }
        Err(e) => {
            c.ev(Ev::Disconnected(e.to_string()));
            None
        }
    }
}

fn handle(st: &mut State, cmd: Cmd, c: &Ctx) -> Result<(), String> {
    let e = |e: kindling_core::protocol::Error| e.to_string();
    let d = st.dev.as_mut().expect("connected");
    if st.cache.is_none() {
        let v = d.version().map_err(e)?;
        st.cache = Some(Cache::load(&format!(
            "{} sub{}",
            v.model(),
            v.subtype.unwrap_or(0)
        )));
    }
    let cache = st.cache.as_mut().expect("cache");
    match cmd {
        Cmd::Connect => {}
        Cmd::PollPreset => {
            let cur = d.current_preset().map_err(e)?;
            st.current = cur;
            c.ev(Ev::Current(cur));
        }
        Cmd::LoadNames => {
            // From the cache when it has all slots (checked in the background later).
            if let Some(names) = cache.names() {
                c.ev(Ev::Names(names));
                let cur = d.current_preset().map_err(e)?;
                st.current = cur;
                return show_preset(d, cache, cur, c, &mut st.priority, false);
            }
            let mut names = Vec::with_capacity(128);
            for n in 0..backup::PRESETS {
                let b = d
                    .read_segment(kindling_core::protocol::Seg::PresetName, n)
                    .map_err(e)?;
                names.push(kindling_core::datafile::words_to_string(
                    &kindling_core::protocol::bytes_to_words(&b),
                ));
                if n % 8 == 0 {
                    c.ev(Ev::Progress(
                        n as f32 / 128.0,
                        "Reading preset names".into(),
                    ));
                }
            }
            c.ev(Ev::Names(names));
            c.ev(Ev::Done(String::new()));
            let cur = d.current_preset().map_err(e)?;
            st.current = cur;
            show_preset(d, cache, cur, c, &mut st.priority, false)?;
        }
        Cmd::LoadPreset(slot) => {
            st.current = slot;
            show_preset(d, cache, slot, c, &mut st.priority, true)?;
        }
        Cmd::LoadPresetCab(slot) => {
            let entry = cache.get(slot).cloned();
            let irr = match entry {
                Some(en) if en.ir_known => en.preset.cab_ir,
                _ => {
                    c.ev(Ev::Progress(0.5, "Reading the preset's cabinet IR".into()));
                    let irr = editor::load_preset_cab(d, slot).map_err(e)?;
                    let name = cache
                        .get(slot)
                        .map(|e| e.preset.cab_name.clone())
                        .unwrap_or_default();
                    cache.put_ir(slot, &name, &irr);
                    c.ev(Ev::Done(String::new()));
                    irr
                }
            };
            c.ev(Ev::PresetCab(slot, irr));
        }
        Cmd::SetParam(k, v) => d.set_param(k, v).map_err(e)?,
        Cmd::SavePreset(slot, mut p, cab) => {
            c.ev(Ev::Progress(0.5, format!("Saving to preset {}", slot + 1)));
            match cab {
                CabSave::Keep => {
                    editor::save_preset_params(d, slot, &p).map_err(e)?;
                    cache.put_head(slot, &p);
                }
                CabSave::Write => {
                    editor::save_preset(d, slot, &p).map_err(e)?;
                    cache.put_full(slot, &p);
                }
                CabSave::CopyFrom(src) => {
                    c.ev(Ev::Progress(0.3, "Copying the cabinet IR".into()));
                    p.cab_ir = match cache.get(src) {
                        Some(en) if en.ir_known && en.preset.cab_name == p.cab_name => {
                            en.preset.cab_ir.clone()
                        }
                        _ => editor::load_preset_cab(d, src).map_err(e)?,
                    };
                    editor::save_preset(d, slot, &p).map_err(e)?;
                    cache.put_full(slot, &p);
                }
            }
            st.current = slot;
            let has_cab = cab != CabSave::Keep;
            let irr = p.cab_ir.clone();
            c.ev(Ev::Preset(slot, p));
            if has_cab {
                c.ev(Ev::PresetCab(slot, irr));
            }
            c.ev(Ev::Done(format!("Saved preset {}", slot + 1)));
        }
        Cmd::Clear(slot) => {
            c.ev(Ev::Progress(0.5, format!("Clearing preset {}", slot + 1)));
            let p = Preset::empty();
            editor::write_preset(d, slot, &p).map_err(e)?;
            cache.put_full(slot, &p);
            c.ev(Ev::Name(slot, p.name.clone()));
            if st.current == slot {
                show_preset(d, cache, slot, c, &mut st.priority, false)?;
            }
            c.ev(Ev::Done(format!("Preset {} cleared", slot + 1)));
        }
        Cmd::Rename(slot, name) => {
            editor::rename_preset(d, slot, &name).map_err(e)?;
            cache.rename(slot, &name);
            c.ev(Ev::Done(format!("Renamed preset {}", slot + 1)));
        }
        Cmd::Swap(a, b) => {
            c.ev(Ev::Progress(
                0.5,
                format!("Moving preset {} to {}", a + 1, b + 1),
            ));
            editor::swap_presets(d, a, b).map_err(e)?;
            cache.swap(a, b);
            c.ev(Ev::Done(format!("Swapped presets {} and {}", a + 1, b + 1)));
        }
        Cmd::LoadGlobals => c.ev(Ev::Globals(editor::load_globals(d).map_err(e)?)),
        Cmd::LoadUserCabs => {
            let mut v = Vec::new();
            for n in 0..backup::USER_CABS {
                c.ev(Ev::Progress(
                    n as f32 / 32.0,
                    "Reading user cabinets".into(),
                ));
                v.push(editor::load_user_cab(d, n).map_err(e)?);
            }
            c.ev(Ev::UserCabs(v));
            c.ev(Ev::Done(String::new()));
        }
        Cmd::SaveUserCab(slot, cab) => {
            c.ev(Ev::Progress(
                0.5,
                format!("Writing user cabinet {}", slot + 1),
            ));
            editor::save_user_cab(d, slot, &cab).map_err(e)?;
            c.ev(Ev::Done(format!("Wrote user cabinet {}", slot + 1)));
        }
        Cmd::Backup(path) => {
            let b = backup::backup_device(d, |i, n| {
                c.ev(Ev::Progress(i as f32 / n as f32, "Backing up".into()))
            })
            .map_err(e)?;
            write_backup(&b, &path)?;
            c.ev(Ev::Done(format!("Backup saved to {}", path.display())));
        }
        Cmd::Restore {
            file,
            parts,
            safety,
        } => {
            let b = Backup::read(std::fs::File::open(&file).map_err(|e| e.to_string())?)?;
            let sb = backup::backup_parts(d, &parts, |i, n| {
                c.ev(Ev::Progress(
                    i as f32 / n as f32 * 0.3,
                    "Safety backup".into(),
                ))
            })
            .map_err(e)?;
            write_backup(&sb, &safety)?;
            let cur = d.current_preset().map_err(e)?;
            d.defer_commits = true;
            let r = backup::restore_device(d, &b, &parts, |i, n, what| {
                c.ev(Ev::Progress(
                    0.3 + 0.7 * i as f32 / n as f32,
                    format!("Restoring {what}"),
                ))
            });
            d.defer_commits = false;
            r.map_err(e)?;
            for &n in &parts.presets {
                cache.forget(n as u8);
            }
            st.current = cur;
            show_preset(d, cache, cur, c, &mut st.priority, false)?;
            c.ev(Ev::Done(format!(
                "Restored. Undo file: {}",
                safety.display()
            )));
        }
    }
    Ok(())
}

/// Show a preset: from the cache at once if we have it (checked in the background soon),
/// else read it now.
fn show_preset(
    d: &mut Device<HidTransport>,
    cache: &mut Cache,
    slot: u8,
    c: &Ctx,
    priority: &mut Option<u8>,
    select: bool,
) -> Result<(), String> {
    let e = |e: kindling_core::protocol::Error| e.to_string();
    if let Some(en) = cache.get(slot).cloned() {
        if select {
            d.select_preset(slot).map_err(e)?;
        }
        c.ev(Ev::Preset(slot, Box::new(en.preset.clone())));
        if en.ir_known {
            c.ev(Ev::PresetCab(slot, en.preset.cab_ir));
        }
        if !en.verified {
            *priority = Some(slot);
        }
        return Ok(());
    }
    let p = editor::load_preset_fast(d, slot).map_err(e)?;
    cache.put_head(slot, &p);
    c.ev(Ev::Preset(slot, Box::new(p)));
    c.ev(Ev::Sync(cache.verified_count()));
    Ok(())
}

fn write_backup(b: &Backup, path: &std::path::Path) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    b.write(std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?)
}
