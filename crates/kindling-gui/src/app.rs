use std::path::PathBuf;

use eframe::egui::{self, Color32, RichText, Stroke, Ui, vec2};
use kindling_core::backup::{self, Backup, RestoreParts};
use kindling_core::blocks::{self, AMP, Block, CAB};
use kindling_core::ir::{self, CabIr};
use kindling_core::params::{self, Param, Scope};
use kindling_core::preset::{self, Preset, UserCab};
use kindling_core::protocol::{Model, Version};

use crate::widgets::{self as w, AMBER, MUTED, TEAL, TEXT};
use crate::worker::{CabSave, Cmd, Ev, Worker};

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Edit,
    Cabinets,
    Controls,
    Globals,
    Backup,
}

/// Something the user must confirm before it happens.
enum Confirm {
    Discard(u8),
    SaveTo(u8),
    Restore,
    WriteCab(u16),
    Clear(u8),
}

pub struct App {
    worker: Worker,
    tab: Tab,
    version: Option<Version>,
    status: String,
    busy: Option<(f32, String)>,
    log: Vec<String>,

    names: Vec<String>,
    filter: String,
    slot: Option<u8>,
    saved: Option<Preset>,
    edit: Option<Preset>,
    /// Showing the saved version (A) instead of the edited one (B).
    showing_a: bool,
    /// The edit copy's cabinet IR has been read (it is loaded on demand).
    cab_known: bool,
    /// The cabinet was replaced in the editor (imported preset): write it on save.
    cab_changed: bool,
    cab_requested: bool,
    export_pending: bool,
    /// A preset the user clicked that is still being read.
    loading: Option<u8>,
    /// Presets checked against the pedal this session (background sync).
    synced: usize,
    /// Stage view: just the preset, effect switches and the main knobs.
    stage: bool,
    block: Block,

    save_as_slot: u8,
    save_as_name: String,
    rename_to: String,
    confirm: Option<Confirm>,

    globals: Vec<(u32, f32)>,
    user_cabs: Vec<UserCab>,
    cab_slot: usize,
    import: Option<(CabIr, ir::ImportReport, String)>,
    fs_view: usize,

    backup_path: String,
    restore_path: String,
    restore_presets: bool,
    restore_cabs: bool,
    restore_globals: bool,
    restore_check: Option<Vec<String>>,

    /// Debug: KINDLING_SCREENSHOT=<file.png> saves the window once the data is loaded, then quits.
    shot: Option<(PathBuf, std::time::Instant, bool)>,
    last_poll: std::time::Instant,
    /// The pedal switched to another preset while there were unsaved edits.
    unit_switched: Option<u8>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> Self {
        w::theme(&cc.egui_ctx);
        let worker = Worker::start(cc.egui_ctx.clone());
        worker.send(Cmd::Connect);
        worker.send(Cmd::LoadNames);
        worker.send(Cmd::LoadGlobals);
        App {
            worker,
            tab: Tab::Edit,
            version: None,
            status: "Connecting…".into(),
            busy: None,
            log: Vec::new(),
            names: Vec::new(),
            filter: String::new(),
            slot: None,
            saved: None,
            edit: None,
            showing_a: false,
            cab_known: false,
            cab_changed: false,
            cab_requested: false,
            export_pending: false,
            loading: None,
            synced: 0,
            stage: false,
            block: AMP,
            save_as_slot: 0,
            save_as_name: String::new(),
            rename_to: String::new(),
            confirm: None,
            globals: Vec::new(),
            user_cabs: Vec::new(),
            cab_slot: 0,
            import: None,
            fs_view: 0,
            backup_path: default_backup_path(),
            restore_path: String::new(),
            restore_presets: true,
            restore_cabs: true,
            restore_globals: false,
            restore_check: None,
            last_poll: std::time::Instant::now(),
            unit_switched: None,
            shot: std::env::var_os("KINDLING_SCREENSHOT")
                .map(|p| (PathBuf::from(p), std::time::Instant::now(), false)),
        }
        .with_debug_tab()
    }

    fn with_debug_tab(mut self) -> Self {
        match std::env::var("KINDLING_TAB").as_deref() {
            Ok("cabinets") => {
                self.tab = Tab::Cabinets;
                self.worker.send(Cmd::LoadUserCabs);
            }
            Ok("controls") => self.tab = Tab::Controls,
            Ok("globals") => self.tab = Tab::Globals,
            Ok("backup") => self.tab = Tab::Backup,
            Ok("stage") => self.stage = true,
            _ => {}
        }
        if let Some(n) = std::env::var("KINDLING_PRESET")
            .ok()
            .and_then(|v| v.parse::<u8>().ok())
            .filter(|n| (1..=128).contains(n))
        {
            self.worker.send(Cmd::LoadPreset(n - 1));
        }
        self
    }

    fn debug_screenshot(&mut self, ctx: &egui::Context) {
        if std::env::var_os("KINDLING_DEBUG_DIRTY").is_some()
            && let (Some(sv), Some(ed)) = (&self.saved, &self.edit)
            && sv != ed
        {
            eprintln!(
                "dirty: params_eq={} name_eq={} cab_eq={} ir_eq={} diff={:?}",
                sv.params == ed.params,
                sv.name == ed.name,
                sv.cab_name == ed.cab_name,
                sv.cab_ir == ed.cab_ir,
                self.diff()
                    .iter()
                    .map(|(p, a, b)| format!("{}:{}->{}", p.name.trim(), a, b))
                    .collect::<Vec<_>>()
            );
        }
        if self.shot.is_some() && self.tab == Tab::Cabinets {
            self.request_cab();
        }
        let Some((path, start, requested)) = &mut self.shot else {
            return;
        };
        let loaded = match self.tab {
            Tab::Cabinets => !self.user_cabs.is_empty() && self.cab_known,
            Tab::Controls | Tab::Globals => !self.globals.is_empty(),
            _ => {
                self.edit.is_some()
                    && std::env::var("KINDLING_PRESET")
                        .ok()
                        .and_then(|v| v.parse::<u8>().ok())
                        .is_none_or(|n| self.slot == Some(n - 1))
            }
        };
        let ready = self.busy.is_none()
            && !self.names.is_empty()
            && loaded
            && start.elapsed().as_secs_f32() > 3.0;
        // KINDLING_SCREENSHOT_AFTER=<s>: take it after that long even without a pedal (CI smoke test).
        let after = std::env::var("KINDLING_SCREENSHOT_AFTER")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(120.0);
        if !*requested && (ready || start.elapsed().as_secs_f32() > after) {
            *requested = true;
            eprintln!(
                "screenshot requested at {:.1}s (ready={ready})",
                start.elapsed().as_secs_f32()
            );
            let path = path.clone();
            let c = ctx.clone();
            ctx.request_screenshot(move |image| {
                let f = std::fs::File::create(&path).expect("screenshot file");
                let mut enc = png::Encoder::new(
                    std::io::BufWriter::new(f),
                    image.resolution()[0] as u32,
                    image.resolution()[1] as u32,
                );
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                let bytes: Vec<u8> = image.pixels().iter().flat_map(|c| c.to_array()).collect();
                enc.write_header()
                    .and_then(|mut w| w.write_image_data(&bytes))
                    .expect("png");
                eprintln!("screenshot saved");
                c.send_viewport_cmd(egui::ViewportCommand::Close);
                c.request_repaint();
            });
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }

    fn model(&self) -> Option<Model> {
        self.version.map(|v| v.model())
    }

    fn dirty(&self) -> bool {
        matches!((&self.saved, &self.edit), (Some(a), Some(b)) if a != b)
    }

    fn events(&mut self) {
        while let Ok(ev) = self.worker.rx.try_recv() {
            match ev {
                Ev::Connected(v) => {
                    self.status = format!(
                        "Connected · {} · DSP {}.{}.{} · System {}.{}.{}",
                        v.model(),
                        v.dsp[0],
                        v.dsp[1],
                        v.dsp[2],
                        v.system[0],
                        v.system[1],
                        v.system[2]
                    );
                    self.version = Some(v);
                }
                Ev::Disconnected(why) => {
                    self.version = None;
                    self.status = format!("Not connected: {why}");
                    self.busy = None;
                }
                Ev::Names(n) => self.names = n,
                Ev::Preset(slot, p) => {
                    if let Some(n) = self.names.get_mut(slot as usize) {
                        n.clone_from(&p.name);
                    }
                    self.slot = Some(slot);
                    self.save_as_slot = slot;
                    self.save_as_name.clone_from(&p.name);
                    self.rename_to.clone_from(&p.name);
                    self.unit_switched = None;
                    self.loading = None;
                    self.export_pending = false;
                    self.cab_known = false;
                    self.cab_changed = false;
                    self.cab_requested = false;
                    self.saved = Some((*p).clone());
                    self.edit = Some(*p);
                    self.showing_a = false;
                }
                Ev::PresetCab(slot, irr) => {
                    if self.slot == Some(slot) && !self.cab_changed {
                        for p in [self.saved.as_mut(), self.edit.as_mut()]
                            .into_iter()
                            .flatten()
                        {
                            p.cab_ir = irr.clone();
                        }
                        self.cab_known = true;
                    }
                }
                Ev::PresetUpdated(slot, p) => {
                    // The pedal's stored preset differs from our cached copy: take the stored one.
                    // Keep the user's unsaved edits if there are any.
                    if self.slot == Some(slot) {
                        if self.dirty() {
                            self.saved = Some(*p);
                            self.log.push(format!("Preset {} changed on the pedal since last time; your edits are kept", slot + 1));
                        } else {
                            self.saved = Some((*p).clone());
                            self.edit = Some(*p);
                        }
                    }
                }
                Ev::Name(slot, n) => {
                    if let Some(x) = self.names.get_mut(slot as usize) {
                        *x = n;
                    }
                }
                Ev::Sync(n) => self.synced = n,
                Ev::Globals(g) => self.globals = g,
                Ev::UserCabs(c) => self.user_cabs = c,
                Ev::Progress(f, s) => self.busy = Some((f, s)),
                Ev::Done(msg) => {
                    self.busy = None;
                    if !msg.is_empty() {
                        self.log.push(msg);
                    }
                }
                Ev::Current(cur) => {
                    if self.slot.is_some_and(|s| s != cur) && self.busy.is_none() {
                        if self.dirty() {
                            self.unit_switched = Some(cur);
                        } else {
                            self.worker.send(Cmd::LoadPreset(cur));
                        }
                    }
                }
                Ev::Error(e) => {
                    self.busy = None;
                    self.log.push(format!("Error: {e}"));
                }
            }
        }
    }

    /// Change a preset parameter: live on the pedal and in the edit copy.
    fn set_preset_param(&mut self, p: &Param, v: f32) {
        if let (Some(e), Some(id)) = (self.edit.as_mut(), p.id) {
            e.set(id, v);
            self.showing_a = false;
            self.worker.send(Cmd::SetParam(p.key, v));
        }
    }

    fn set_global(&mut self, p: &Param, v: f32) {
        if let Some(id) = p.id {
            match self.globals.iter_mut().find(|g| g.0 == id) {
                Some(g) => g.1 = v,
                None => self.globals.push((id, v)),
            }
            self.worker.send(Cmd::SetParam(p.key, v));
        }
    }

    fn global(&self, p: &Param) -> f32 {
        p.id.and_then(|id| self.globals.iter().find(|g| g.0 == id).map(|g| g.1))
            .unwrap_or(p.default as f32)
    }

    /// Send every parameter that differs between `from` and `to` (A/B compare, revert).
    fn send_diff(&self, from: &Preset, to: &Preset) {
        for &(id, v) in &to.params {
            if from.get(id) != Some(v)
                && let Some(p) = params::by_id(Scope::Preset, id)
            {
                self.worker.send(Cmd::SetParam(p.key, v));
            }
        }
    }

    fn select_preset(&mut self, slot: u8) {
        if self.dirty() && self.slot != Some(slot) {
            self.confirm = Some(Confirm::Discard(slot));
        } else {
            self.loading = Some(slot);
            self.worker.send(Cmd::LoadPreset(slot));
        }
    }

    // ---------------------------------------------------------------- top bar

    fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            crate::skin::flame(ui, 26.0);
            ui.label(RichText::new("KINDLING").strong().size(17.0).color(w::FIRE).extra_letter_spacing(2.0));
            ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).color(MUTED).size(11.0));
            ui.add_space(10.0);
            for (t, name) in [(Tab::Edit, "Edit"), (Tab::Cabinets, "Cabinets"), (Tab::Controls, "Controls"), (Tab::Globals, "Globals"), (Tab::Backup, "Backup & restore")] {
                if crate::skin::hw_button(ui, name, vec2(0.0, 30.0), AMBER, false, Some(self.tab == t)).clicked() {
                    self.tab = t;
                    if t == Tab::Cabinets && self.user_cabs.is_empty() && self.version.is_some() {
                        self.worker.send(Cmd::LoadUserCabs);
                    }
                    if matches!(t, Tab::Controls | Tab::Globals) {
                        self.worker.send(Cmd::LoadGlobals);
                    }
                }
            }
            ui.add_space(10.0);
            // The current preset in a small display window.
            let (num, name, busy) = if let Some(l) = self.loading {
                (Some(l), self.names.get(l as usize).cloned().unwrap_or_default(), true)
            } else if let (Some(slot), Some(e)) = (self.slot, &self.edit) {
                (Some(slot), e.name.clone(), false)
            } else {
                (None, String::new(), false)
            };
            let (rect, _) = ui.allocate_exact_size(vec2(250.0, 34.0), egui::Sense::hover());
            crate::skin::lcd(ui, rect, AMBER);
            if let Some(n) = num {
                crate::skin::glow_text(ui, egui::pos2(rect.left() + 10.0, rect.center().y), egui::Align2::LEFT_CENTER, &format!("{:03}", n + 1), egui::FontId::monospace(16.0), TEAL);
                crate::skin::glow_text(ui, egui::pos2(rect.left() + 52.0, rect.center().y), egui::Align2::LEFT_CENTER, name.trim(), egui::FontId::monospace(17.0), AMBER);
            } else {
                crate::skin::glow_text(ui, egui::pos2(rect.left() + 10.0, rect.center().y), egui::Align2::LEFT_CENTER, "--- no preset", egui::FontId::monospace(15.0), MUTED);
            }
            if busy {
                ui.spinner();
                ui.label(RichText::new("reading settings…").color(MUTED));
            } else if self.dirty() {
                let n = self.diff().len();
                let (r, _) = ui.allocate_exact_size(vec2(12.0, 20.0), egui::Sense::hover());
                crate::skin::led(ui, r.center(), 4.0, w::FIRE, true);
                ui.label(RichText::new(format!("{n} unsaved")).color(AMBER));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // The pedal's tuner cannot be started or read over USB (checked: no command,
                // no parameter, no data while it runs). Offer its settings and how to start it.
                let mut tuner_changes = Vec::new();
                let tuner_btn = crate::skin::hw_button(ui, "Tuner", vec2(70.0, 30.0), TEAL, false, None);
                egui::Popup::menu(&tuner_btn).show(|ui| {
                    ui.set_width(300.0);
                    ui.label(RichText::new("Start the tuner on the pedal:").strong());
                    ui.label("Hold SAVE for one second, or hold a footswitch that switches an effect. Press any button to leave.");
                    ui.label(RichText::new("The pedal does not let a computer start its tuner or read it.").color(MUTED).size(11.0));
                    ui.separator();
                    for name in ["Tuner Ref", "Tuner Silent"] {
                        if let Some(p) = params::all().iter().find(|p| p.scope == Scope::Global && p.name.trim() == name) {
                            let mut v = self.global(p);
                            if w::param_row(ui, p, &mut v, false) {
                                tuner_changes.push((p, v));
                            }
                        }
                    }
                });
                for (p, v) in tuner_changes {
                    self.set_global(p, v);
                }
                if ui.add_enabled_ui(self.edit.is_some(), |ui| crate::skin::hw_button(ui, "Stage", vec2(70.0, 30.0), TEAL, false, None)).inner.on_hover_text("Big, simple view for playing live (F11: full screen, Esc: back)").clicked() {
                    self.stage = true;
                }
                if self.edit.is_some() {
                    let dirty = self.dirty();
                    let save = ui.add_enabled_ui(dirty, |ui| crate::skin::hw_button(ui, "Save", vec2(70.0, 30.0), w::FIRE, dirty, None)).inner;
                    if save.clicked()
                        && let Some(s) = self.slot
                    {
                        self.confirm = Some(Confirm::SaveTo(s));
                    }
                    let save_as_btn = crate::skin::hw_button(ui, "Save as…", vec2(0.0, 30.0), AMBER, false, None);
                    egui::Popup::menu(&save_as_btn).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                        ui.label("Slot");
                        ui.add(egui::DragValue::new(&mut self.save_as_slot).range(0..=127).custom_formatter(|v, _| format!("{}", v as u32 + 1)).custom_parser(|s| s.parse::<f64>().ok().map(|v| v - 1.0)));
                        if let Some(n) = self.names.get(self.save_as_slot as usize) {
                            ui.label(RichText::new(format!("replaces: {n}")).color(MUTED));
                        }
                        ui.label("Name");
                        ui.text_edit_singleline(&mut self.save_as_name);
                        if ui.button("Save").clicked() {
                            self.confirm = Some(Confirm::SaveTo(self.save_as_slot));
                            ui.close();
                        }
                    });
                    if self.dirty() {
                        let a = self.showing_a;
                        if crate::skin::hw_button(ui, "B · edited", vec2(0.0, 30.0), AMBER, false, Some(!a)).clicked() && a {
                            if let (Some(s), Some(e)) = (&self.saved, &self.edit) {
                                self.send_diff(s, e);
                            }
                            self.showing_a = false;
                        }
                        if crate::skin::hw_button(ui, "A · saved", vec2(0.0, 30.0), TEAL, false, Some(a)).clicked() && !a {
                            if let (Some(s), Some(e)) = (&self.saved, &self.edit) {
                                self.send_diff(e, s);
                            }
                            self.showing_a = true;
                        }
                    }
                }
            });
        });
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
            crate::skin::led(ui, r.center(), 4.0, TEAL, self.version.is_some());
            ui.label(RichText::new(&self.status).color(MUTED).size(12.0));
            if self.version.is_none() && ui.small_button("Reconnect").clicked() {
                self.worker.send(Cmd::Connect);
                self.worker.send(Cmd::LoadNames);
                self.worker.send(Cmd::LoadGlobals);
            }
            if let Some((f, s)) = &self.busy {
                ui.add(
                    egui::ProgressBar::new(*f)
                        .desired_width(200.0)
                        .text(s.as_str()),
                );
            } else if self.version.is_some() && self.synced < 128 {
                ui.label(
                    RichText::new(format!(
                        "syncing presets in the background {}/128",
                        self.synced
                    ))
                    .color(MUTED)
                    .size(11.0),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(cur) = self.unit_switched {
                    ui.label(
                        RichText::new(format!(
                            "The pedal switched to preset {}. Your unsaved edits are still here.",
                            cur + 1
                        ))
                        .color(AMBER)
                        .size(12.0),
                    );
                    if ui.small_button("Load it").clicked() {
                        self.unit_switched = None;
                        self.worker.send(Cmd::LoadPreset(cur));
                    }
                }
                if let Some(m) = self.log.last() {
                    let col = if m.starts_with("Error") {
                        Color32::from_rgb(0xE5, 0x6B, 0x6B)
                    } else {
                        MUTED
                    };
                    ui.label(RichText::new(m).color(col).size(12.0));
                }
            });
        });
    }

    // ---------------------------------------------------------------- presets

    fn preset_list(&mut self, ui: &mut Ui) {
        let f = self.filter.to_lowercase();
        let mut clicked = None;
        let mut swap = None;
        let mut clear = None;
        let used = self
            .names
            .iter()
            .filter(|n| !preset::is_empty_name(n))
            .count();
        let filter = &mut self.filter;
        let names = &self.names;
        let slot = self.slot;
        crate::skin::section(
            ui,
            &format!("Presets  ·  {used}/128"),
            w::STEEL,
            true,
            |ui| {
                ui.add(
                    egui::TextEdit::singleline(filter)
                        .hint_text("Search name or number…")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (i, n) in names.iter().enumerate() {
                            if !f.is_empty()
                                && !n.to_lowercase().contains(&f)
                                && !(i + 1).to_string().starts_with(&f)
                            {
                                continue;
                            }
                            let sel = slot == Some(i as u8);
                            let empty = preset::is_empty_name(n);
                            let r = crate::skin::preset_row(ui, i + 1, n.trim(), sel, empty);
                            if r.clicked() {
                                clicked = Some(i as u8);
                            }
                            r.context_menu(|ui| {
                                if ui.button("Clear (make Empty)…").clicked() {
                                    clear = Some(i as u8);
                                    ui.close();
                                }
                                ui.separator();
                                if i > 0 && ui.button("Move up").clicked() {
                                    swap = Some((i as u8, i as u8 - 1));
                                    ui.close();
                                }
                                if i < 127 && ui.button("Move down").clicked() {
                                    swap = Some((i as u8, i as u8 + 1));
                                    ui.close();
                                }
                            });
                        }
                    });
            },
        );
        if let Some(s) = clicked {
            self.select_preset(s);
        }
        if let Some(s) = clear {
            self.confirm = Some(Confirm::Clear(s));
        }
        if let Some((a, b)) = swap {
            self.names.swap(a as usize, b as usize);
            if self.slot == Some(a) {
                self.slot = Some(b);
            } else if self.slot == Some(b) {
                self.slot = Some(a);
            }
            self.worker.send(Cmd::Swap(a, b));
        }
    }

    // ---------------------------------------------------------------- edit

    fn diff(&self) -> Vec<(&'static Param, f32, f32)> {
        let (Some(s), Some(e)) = (&self.saved, &self.edit) else {
            return vec![];
        };
        e.params
            .iter()
            .filter_map(|&(id, v)| {
                let old = s.get(id).unwrap_or(f32::NAN);
                (old != v)
                    .then(|| params::by_id(Scope::Preset, id).map(|p| (p, old, v)))
                    .flatten()
            })
            .collect()
    }

    fn chain(&mut self, ui: &mut Ui) {
        use blocks::{Mobility, Side};
        let Some(e) = self.edit.clone() else { return };
        let (pre, post) = blocks::chain(&e);
        let mut pick = None;
        let mut toggle = None;
        // Chip rectangles per box and the boxes themselves, for the drop markers.
        let mut pre_rects: Vec<(Block, egui::Rect)> = Vec::new();
        let mut post_rects: Vec<(Block, egui::Rect)> = Vec::new();
        let mut pre_box = egui::Rect::NOTHING;
        let mut post_box = egui::Rect::NOTHING;
        // Debug: KINDLING_DRAG=<code> shows the drop markers as if that block were dragged.
        let debug_drag = std::env::var("KINDLING_DRAG")
            .ok()
            .and_then(|c| blocks::BLOCKS.iter().find(|b| b.code == c).copied());
        let dragging = egui::DragAndDrop::payload::<Block>(ui.ctx())
            .map(|b| *b)
            .or(debug_drag)
            .filter(|b| b.mobility() != Mobility::Fixed);
        // PRE (mono) and POST (stereo) blocks sit in tinted boxes either side of AMP and CAB.
        let section =
            |ui: &mut Ui, title: &str, col: Color32, add: &mut dyn FnMut(&mut Ui)| -> egui::Rect {
                let out = egui::Frame::new()
                    .fill(Color32::from_black_alpha(90))
                    .corner_radius(8)
                    .inner_margin(egui::Margin {
                        left: 8,
                        right: 8,
                        top: 5,
                        bottom: 8,
                    })
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(8.0, 12.0), egui::Sense::hover());
                                crate::skin::led(ui, r.center(), 2.8, col, true);
                                ui.label(RichText::new(title).color(col).size(10.0).strong());
                            });
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                add(ui)
                            });
                        });
                    });
                crate::skin::engrave(ui, out.response.rect, Some(col));
                out.response.rect
            };
        egui::ScrollArea::horizontal()
            .id_salt("chain")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    crate::skin::jack(ui, "IN");
                    pre_box = section(ui, "PRE · MONO", AMBER, &mut |ui| {
                        for b in &pre {
                            let r =
                                chip(ui, b, &e, self.block == *b, AMBER, &mut pick, &mut toggle);
                            pre_rects.push((*b, r.rect));
                        }
                    });
                    arrow(ui, MUTED, false);
                    for b in [AMP, CAB] {
                        chip(
                            ui,
                            &b,
                            &e,
                            self.block == b,
                            if b == AMP { w::FIRE } else { TEAL },
                            &mut pick,
                            &mut toggle,
                        );
                    }
                    arrow(ui, TEAL, true);
                    post_box = section(ui, "POST · STEREO", TEAL, &mut |ui| {
                        for b in &post {
                            let r = chip(ui, b, &e, self.block == *b, TEAL, &mut pick, &mut toggle);
                            post_rects.push((*b, r.rect));
                        }
                    });
                    crate::skin::jack(ui, "OUT");
                });
            });
        ui.label(RichText::new("Click a block to edit · double-click to switch it on/off · blocks with dots in the corner can be dragged (hover one to see where it can go)").color(MUTED).size(11.0));
        if let Some(b) = pick {
            self.block = b;
        }

        // While dragging: one marker per position the pedal allows for this block. Each is
        // found by setting that position on a copy of the preset and seeing where the block
        // lands, so the marker is exactly where the block will appear.
        if let Some(b) = dragging
            && let Some(ins) = b.insert.and_then(|n| b.param(n))
            && let Some(id) = ins.id
        {
            let mut marks: Vec<(usize, Side, f32, String)> = Vec::new();
            for i in 0..ins.labels.len() {
                let mut p2 = e.clone();
                p2.set(id, (ins.min + i as f64) as f32);
                let side = b.side(&p2);
                let (pre2, post2) = blocks::chain(&p2);
                let (list, rects, bx) = if side == Side::Pre {
                    (&pre2, &pre_rects, pre_box)
                } else {
                    (&post2, &post_rects, post_box)
                };
                let Some(at) = list.iter().position(|c| *c == b) else {
                    continue;
                };
                let rect_of = |c: &Block| {
                    rects
                        .iter()
                        .find(|(r, _)| r == c && *r != b)
                        .map(|(_, r)| *r)
                };
                let left = list[..at]
                    .iter()
                    .rev()
                    .filter(|c| **c != b)
                    .find_map(&rect_of)
                    .map(|r| r.right());
                let right = list[at + 1..]
                    .iter()
                    .filter(|c| **c != b)
                    .find_map(&rect_of)
                    .map(|r| r.left());
                let x = match (left, right) {
                    (Some(l), Some(r)) => (l + r) / 2.0,
                    (Some(l), None) => l + 5.0,
                    (None, Some(r)) => r - 5.0,
                    (None, None) => bx.center().x,
                };
                if !marks.iter().any(|m| m.1 == side && (m.2 - x).abs() < 2.0) {
                    marks.push((i, side, x, ins.labels[i].trim().to_string()));
                }
            }
            let pointer = ui.ctx().pointer_latest_pos();
            let in_box = |side: Side| {
                pointer.is_some_and(|p| {
                    if side == Side::Pre {
                        pre_box.contains(p)
                    } else {
                        post_box.contains(p)
                    }
                })
            };
            // The marker a drop would choose: nearest one in the box under the pointer.
            let chosen = pointer.and_then(|p| {
                marks
                    .iter()
                    .filter(|m| in_box(m.1))
                    .min_by(|a, c| (a.2 - p.x).abs().total_cmp(&(c.2 - p.x).abs()))
                    .cloned()
            });
            let painter = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("drop-marks"),
            ));
            for m in &marks {
                let bx = if m.1 == Side::Pre { pre_box } else { post_box };
                let col = if m.1 == Side::Pre { AMBER } else { TEAL };
                let (top, bottom) = (bx.top() + 16.0, bx.bottom() - 6.0);
                let is_chosen = chosen.as_ref().is_some_and(|c| c.0 == m.0);
                let (w, c) = if is_chosen {
                    (5.0, col)
                } else {
                    (3.0, col.gamma_multiply(0.6))
                };
                painter.line_segment(
                    [egui::pos2(m.2, top), egui::pos2(m.2, bottom)],
                    Stroke::new(w, c),
                );
                for y in [top, bottom] {
                    painter.circle_filled(egui::pos2(m.2, y), w, c);
                }
                if is_chosen {
                    let label = if m.3 == "PRE" || m.3 == "POST" {
                        format!("{} to {}", b.code, m.3)
                    } else {
                        m.3.clone()
                    };
                    let gal = painter.layout_no_wrap(
                        label,
                        egui::FontId::proportional(12.0),
                        Color32::BLACK,
                    );
                    let r = egui::Rect::from_center_size(
                        egui::pos2(m.2, bx.top() - 2.0),
                        gal.size() + vec2(10.0, 4.0),
                    );
                    painter.rect_filled(r, 4.0, col);
                    painter.galley(r.min + vec2(5.0, 2.0), gal, Color32::BLACK);
                }
            }
            // Drop: apply the highlighted position.
            if ui.input(|i| i.pointer.any_released())
                && let Some(m) = chosen
                && b.insert_index(&e) != Some(m.0)
            {
                self.block = b;
                self.set_preset_param(ins, (ins.min + m.0 as f64) as f32);
            }
        }

        if let Some(b) = toggle
            && let Some(p) = b.enable_param()
            && b.code != "CAB"
        {
            let on = b.is_on(&e);
            self.set_preset_param(p, if on { 0.0 } else { 1.0 });
        }
    }

    fn inspector(&mut self, ui: &mut Ui) {
        let Some(e) = self.edit.clone() else {
            ui.label("Select a preset.");
            return;
        };
        let saved = self.saved.clone();
        let b = self.block;
        let on = b.is_on(&e);
        let (pre, _) = blocks::chain(&e);
        let col = if b == AMP {
            w::FIRE
        } else if b == CAB || !pre.contains(&b) {
            TEAL
        } else {
            AMBER
        };
        egui::ScrollArea::vertical().id_salt("insp").show(ui, |ui| {
            let title = format!(
                "{}  ·  {}",
                b.name,
                if on { "on" } else { "bypassed" }
            );
            crate::skin::section(ui, &title, col, on, |ui| {
            let all = b.params();
            // Amp: model picker + knobs.
            if b == AMP {
                if let Some(m) = b.param("Model") {
                    let cur = blocks::value(&e, Some(m)) as i32;
                    let families: [(&str, &[i32]); 5] = [
                        ("Clean", &[20, 21, 23, 24, 30]),
                        ("Crunch", &[10, 12, 13, 668, 669]),
                        ("High gain", &[41, 42, 70, 72, 73, 74, 80]),
                        ("Bass", &[40, 43, 90]),
                        ("Power amp only", &[990, 991, 992, 993]),
                    ];
                    let mut newm = None;
                    egui::Grid::new("models").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                        for (fam, ids) in families {
                            w::heading(ui, fam);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                for &id in ids {
                                    let name = params::amp_model_name(id).unwrap_or("?");
                                    if crate::skin::hw_button(ui, name, vec2(0.0, 28.0), w::FIRE, cur == id, None).clicked() {
                                        newm = Some(id);
                                    }
                                }
                            });
                            ui.end_row();
                        }
                    });
                    if let Some(id) = newm {
                        self.set_preset_param(m, id as f32);
                    }
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    for name in ["Gain", "Bass", "Mids", "Treble", "Presence", "Master"] {
                        if let Some(p) = b.param(name) {
                            let mut v = blocks::value(&e, Some(p));
                            let ghost = saved.as_ref().map(|s| blocks::value(s, Some(p)));
                            if w::knob_colored(ui, p, &mut v, ghost, 1.0, None, w::FIRE).changed() {
                                self.set_preset_param(p, v);
                            }
                        }
                    }
                });
                ui.add_space(8.0);
            }
            if b == CAB {
                ui.label(RichText::new("Cabinet: NONE, FILTER ONLY, MATCHED (the amp's own), a factory cab, or a user slot. Curves and IR import are on the Cabinets tab.").color(MUTED));
            }
            // Parameters flow over as many columns as the window allows.
            let rows: Vec<&'static Param> = all.into_iter().filter(|p| !(b == AMP && ["Model", "Gain", "Bass", "Mids", "Treble", "Presence", "Master"].contains(&p.name.trim()))).collect();
            let n = w::column_count(ui, 400.0);
            let per = rows.len().div_ceil(n).max(1);
            let mut changes = Vec::new();
            ui.columns(n, |cols| {
                for (i, p) in rows.iter().enumerate() {
                    let ui = &mut cols[(i / per).min(n - 1)];
                    let mut v = blocks::value(&e, Some(p));
                    let was = saved.as_ref().map(|s| blocks::value(s, Some(p)));
                    let differs = was.is_some_and(|x| x != v);
                    if w::param_row(ui, p, &mut v, differs) {
                        changes.push((*p, v));
                    }
                }
            });
            for (p, v) in changes {
                self.set_preset_param(p, v);
            }
            });
        });
    }

    fn changes_panel(&mut self, ui: &mut Ui) {
        let d = self.diff();
        let dirty = !d.is_empty();
        crate::skin::section(ui, "Changes since save", AMBER, dirty, |ui| {
            if d.is_empty() {
                ui.label(RichText::new("None").color(MUTED));
            }
            let mut revert = None;
            for (p, old, new) in &d {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(params::group_name(p.group))
                            .color(MUTED)
                            .size(11.0),
                    );
                    ui.label(p.name.trim());
                    ui.label(
                        RichText::new(format!("{} to {}", p.format(*old), p.format(*new)))
                            .monospace()
                            .color(AMBER),
                    );
                    if ui
                        .small_button("Undo")
                        .on_hover_text("Back to the saved value")
                        .clicked()
                    {
                        revert = Some((*p, *old));
                    }
                });
            }
            if let Some((p, v)) = revert {
                self.set_preset_param(p, v);
            }
            if !d.is_empty()
                && ui.button("Revert all").clicked()
                && let (Some(s), Some(e)) = (self.saved.clone(), &self.edit)
            {
                self.send_diff(e, &s);
                self.edit = Some(s);
            }
        });
        ui.add_space(10.0);
        if let Some(slot) = self.slot {
            crate::skin::section(ui, "Preset", w::STEEL, true, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.rename_to)
                            .char_limit(preset::PRESET_NAME_LEN)
                            .desired_width(150.0),
                    );
                    if ui.button("Rename").clicked() {
                        let n = preset::clean_name(&self.rename_to, preset::PRESET_NAME_LEN);
                        if let Some(e) = self.edit.as_mut() {
                            e.name.clone_from(&n);
                        }
                        if let Some(s) = self.saved.as_mut() {
                            s.name.clone_from(&n);
                        }
                        if let Some(x) = self.names.get_mut(slot as usize) {
                            x.clone_from(&n);
                        }
                        self.worker.send(Cmd::Rename(slot, n));
                    }
                });
                ui.horizontal(|ui| {
                    let export = ui.button("Export .pre…").clicked()
                        || (self.export_pending && self.cab_known);
                    if export && !self.cab_known {
                        // A .pre carries the cabinet IR: read it first, then come back here.
                        self.export_pending = true;
                        self.request_cab();
                    } else if export {
                        self.export_pending = false;
                        if let Some(e) = &self.edit
                            && let Some(path) = rfd::FileDialog::new()
                                .add_filter("Preset", &["pre"])
                                .set_file_name(format!("{}.pre", e.name))
                                .save_file()
                        {
                            let r = std::fs::write(&path, e.to_file(slot as u16).to_text());
                            self.log.push(match r {
                                Ok(()) => format!("Exported to {}", path.display()),
                                Err(x) => format!("Error: {x}"),
                            });
                        }
                    }
                    if ui
                        .button("Import .pre…")
                        .on_hover_text("Loads into the editor; Save writes it to the pedal")
                        .clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("Preset", &["pre"])
                            .pick_file()
                    {
                        match std::fs::read_to_string(&path)
                            .map_err(|e| e.to_string())
                            .and_then(|t| {
                                kindling_core::datafile::DataFile::parse(&t)
                                    .map_err(|e| e.to_string())
                            }) {
                            Ok(f) => match Preset::from_file(&f) {
                                Some(p) => {
                                    if let Some(cur) = &self.edit {
                                        self.send_diff(cur, &p);
                                    }
                                    self.edit = Some(p);
                                    self.cab_known = true;
                                    self.cab_changed = true;
                                    self.log
                                        .push("Imported preset: press Save to store it".into());
                                }
                                None => self.log.push("Error: not a preset file".into()),
                            },
                            Err(x) => self.log.push(format!("Error: {x}")),
                        }
                    }
                });
            });
        }
        ui.add_space(12.0);
        ui.label(RichText::new("Edits play live on the pedal. Nothing is stored until you save. The embedded cab IR in an imported preset is written on save.").color(MUTED).size(11.0));
    }

    // ---------------------------------------------------------------- cabinets

    /// Ask for the current preset's cabinet IR once.
    fn request_cab(&mut self) {
        if let Some(s) = self.slot
            && !self.cab_known
            && !self.cab_requested
            && self.loading.is_none()
        {
            self.cab_requested = true;
            self.worker.send(Cmd::LoadPresetCab(s));
        }
    }

    fn cabinets(&mut self, ui: &mut Ui) {
        self.request_cab();
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            let n_cabs = self.user_cabs.len();
            crate::skin::section(ui, &format!("User cabinet slots  ·  {n_cabs}/32"), TEAL, n_cabs > 0, |ui| {
            if self.user_cabs.is_empty()
                && ui.button("Read user cabinets").clicked() {
                    self.worker.send(Cmd::LoadUserCabs);
                }
            egui::ScrollArea::vertical().id_salt("cabs").max_height(420.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (i, c) in self.user_cabs.iter().enumerate() {
                    let empty = c.name.starts_with("User Cab");
                    if crate::skin::preset_row(ui, i + 1, c.name.trim(), self.cab_slot == i, empty).clicked() {
                        self.cab_slot = i;
                    }
                }
            });
            });
            ui.add_space(10.0);
            crate::skin::section(ui, "Import an IR", w::STEEL, self.import.is_some(), |ui| {
            ui.label(RichText::new("WAV or AIFF, mono or stereo, any sample rate. Converted to the pedal's format: 48 kHz, 1024 samples per channel (21 ms).").color(MUTED));
            if ui.button("Choose file…").clicked()
                && let Some(path) = rfd::FileDialog::new().add_filter("Impulse response", &["wav", "aif", "aiff"]).pick_file()
            {
                match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| ir::import_audio(&b).map_err(|e| e.to_string())) {
                    Ok((irr, rep)) => {
                        let name = preset::clean_name(&path.file_stem().unwrap_or_default().to_string_lossy(), preset::CAB_NAME_LEN);
                        self.import = Some((irr, rep, name));
                    }
                    Err(e) => self.log.push(format!("Error: {e}")),
                }
            }
            let mut write = false;
            if let Some((_, rep, name)) = &mut self.import {
                ui.label(RichText::new(format!(
                    "{} Hz, {} ch, {} samples{}{}",
                    rep.source_rate,
                    rep.source_channels,
                    rep.source_len,
                    if rep.resampled { ", resampled to 48 kHz" } else { "" },
                    if rep.truncated > 0 { format!(", {} samples faded out", rep.truncated) } else { String::new() }
                ))
                .color(TEAL));
                ui.horizontal(|ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(name).char_limit(preset::CAB_NAME_LEN));
                });
                write = ui.button(format!("Write to user slot {}", self.cab_slot + 1)).clicked();
            }
            if write {
                self.confirm = Some(Confirm::WriteCab(self.cab_slot as u16));
            }
            ui.horizontal(|ui| {
                if let Some(c) = self.user_cabs.get(self.cab_slot)
                    && ui.button("Export slot as .cab…").clicked()
                    && let Some(path) = rfd::FileDialog::new().add_filter("Cabinet", &["cab"]).set_file_name(format!("{}.cab", c.name)).save_file()
                {
                    let r = std::fs::write(&path, c.to_file(self.cab_slot as u16).to_text());
                    self.log.push(r.map(|_| format!("Exported to {}", path.display())).unwrap_or_else(|e| format!("Error: {e}")));
                }
                if ui.button("Import .cab…").clicked()
                    && let Some(path) = rfd::FileDialog::new().add_filter("Cabinet", &["cab"]).pick_file()
                {
                    match std::fs::read_to_string(&path).ok().and_then(|t| kindling_core::datafile::DataFile::parse(&t).ok()).and_then(|f| UserCab::from_file(&f)) {
                        Some(c) => self.import = Some((c.ir, ir::ImportReport { source_rate: 48_000, source_channels: 2, source_len: 1024, resampled: false, truncated: 0 }, c.name)),
                        None => self.log.push("Error: not a cabinet file".into()),
                    }
                }
            });
            });

            let ui = &mut cols[1];
            crate::skin::section(ui, "Frequency response (left channel)", TEAL, true, |ui| {
            let mut curves: Vec<(String, Color32, Vec<(f32, f32)>)> = Vec::new();
            if let Some(e) = &self.edit {
                if self.cab_known {
                    curves.push((format!("A · preset cab: {}", e.cab_name), AMBER, ir::response_db(&e.cab_ir.left, 96)));
                } else {
                    ui.label(RichText::new(format!("A · preset cab: {} (reading…)", e.cab_name)).color(MUTED));
                }
            }
            if let Some((irr, _, n)) = &self.import {
                curves.push((format!("B · import: {n}"), TEAL, ir::response_db(&irr.left, 96)));
            } else if let Some(c) = self.user_cabs.get(self.cab_slot) {
                curves.push((format!("B · user slot {}: {}", self.cab_slot + 1, c.name), TEAL, ir::response_db(&c.ir.left, 96)));
            }
            for (name, col, _) in &curves {
                ui.label(RichText::new(name).color(*col));
            }
            response_plot(ui, &curves);
            });
        });
    }

    // ---------------------------------------------------------------- controls

    fn controls(&mut self, ui: &mut Ui) {
        let count = match self.model() {
            Some(Model::Af6) => 6,
            Some(Model::Af3) => 3,
            _ => 12,
        };
        let fs: Vec<&'static Param> = params::all().iter().filter(|p| p.group == 21).collect();
        let switches: Vec<&'static Param> = fs
            .iter()
            .copied()
            .filter(|p| p.name.starts_with("Footswitch"))
            .take(count)
            .collect();
        egui::ScrollArea::vertical().id_salt("ctl").show(ui, |ui| {
            ui.label(RichText::new(format!("{count} footswitches on this model. Modes are global; \"Preset assign\" lets each preset choose (block Button settings).")).color(MUTED));
            ui.add_space(4.0);
            // Switch tiles fill the width: one row of up to 6 (AmpliFire 12: two rows).
            let per_row = count.min(6);
            let gap = 8.0;
            let tile_w = ((ui.available_width() - gap * (per_row as f32 - 1.0)) / per_row as f32).max(100.0);
            for row in switches.chunks(per_row).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (j, p) in row.1.iter().enumerate() {
                        let i = row.0 * per_row + j;
                        let text = RichText::new(format!("FS {}\n{}", i + 1, p.format(self.global(p)))).size(14.0);
                        if ui.add_sized([tile_w, 56.0], egui::Button::selectable(self.fs_view == i, text)).clicked() {
                            self.fs_view = i;
                        }
                    }
                });
            }
            ui.add_space(10.0);

            #[derive(Clone, Copy)]
            enum Card {
                Switch,
                Effect,
                Expression,
                Midi,
            }
            let any_effect = switches.iter().any(|p| p.format(self.global(p)) == "EFFECT");
            let mut cards = vec![Card::Switch];
            if any_effect {
                cards.push(Card::Effect);
            }
            cards.extend([Card::Expression, Card::Midi]);
            let sel = switches.get(self.fs_view).copied();
            let ccs: Vec<&'static Param> = params::all().iter().filter(|p| p.group == 20 && p.scope == Scope::Global).collect();
            let changes = w::card_columns(
                ui,
                440.0,
                &cards,
                |c| match c {
                    Card::Switch => format!("Footswitch {}", self.fs_view + 1),
                    Card::Effect => "\"Effect\" switch: the modulation it toggles".into(),
                    Card::Expression => "Expression pedals".into(),
                    Card::Midi => "MIDI control changes".into(),
                },
                |c| match c {
                    Card::Switch => 4,
                    Card::Effect => 8,
                    Card::Expression => 5,
                    Card::Midi => ccs.len() / 2,
                },
                |ui, c| {
                    let mut ch: Vec<(&'static Param, f32)> = Vec::new();
                    match c {
                        Card::Switch => {
                            let Some(p) = sel else { return ch };
                            let mut v = self.global(p);
                            if w::param_row(ui, p, &mut v, false) {
                                ch.push((p, v));
                            }
                            // Preset A/B only matter in the A<->B and A/B<->BYPASS modes.
                            let mode = p.format(v);
                            if mode.contains("A<->B") || mode.contains("A/B<->") {
                                let tag = p.name.trim().trim_start_matches("Footswitch ").to_string();
                                for q in fs.iter().filter(|q| q.name.starts_with(&format!("FS{tag} Preset"))) {
                                    let cur = self.global(q) as usize;
                                    let mut pick = cur;
                                    ui.horizontal(|ui| {
                                        ui.add_sized([120.0, 20.0], egui::Label::new(RichText::new(q.name.trim()).color(MUTED)));
                                        let show = |i: usize| format!("{:03}  {}", i + 1, self.names.get(i).map(String::as_str).unwrap_or(""));
                                        egui::ComboBox::from_id_salt(q.key).width((ui.available_width() - 8.0).max(140.0)).selected_text(show(cur)).show_ui(ui, |ui| {
                                            for i in 0..self.names.len().max(128) {
                                                ui.selectable_value(&mut pick, i, show(i));
                                            }
                                        });
                                    });
                                    if pick != cur {
                                        ch.push((*q, pick as f32));
                                    }
                                }
                                ui.label(RichText::new("Hold the switch 2 s for the alternate action.").color(MUTED).size(11.0));
                            }
                        }
                        Card::Effect => {
                            for p in fs.iter().filter(|p| p.name.starts_with("Eff ")) {
                                let mut v = self.global(p);
                                if w::param_row(ui, p, &mut v, false) {
                                    ch.push((*p, v));
                                }
                            }
                        }
                        Card::Expression => {
                            for p in params::all().iter().filter(|p| p.group == 12 && p.scope == Scope::Global && (p.name.starts_with("Heel") || p.name.starts_with("Toe"))) {
                                let mut v = self.global(p);
                                if w::param_row(ui, p, &mut v, false) {
                                    ch.push((p, v));
                                }
                            }
                            ui.label(RichText::new("What each pedal controls is set per preset (Loop & expression block: Param A/B, Min, Max).").color(MUTED).size(11.0));
                        }
                        Card::Midi => {
                            let pairs = ((ui.available_width() / 190.0).floor() as usize).clamp(1, 4);
                            egui::Grid::new("cc").num_columns(pairs * 2).spacing([16.0, 4.0]).show(ui, |ui| {
                                for (i, p) in ccs.iter().enumerate() {
                                    let mut v = self.global(p) as i32;
                                    ui.add_sized([110.0, 20.0], egui::Label::new(RichText::new(p.name.trim().trim_start_matches("CC ")).color(MUTED)).truncate());
                                    if ui.add(egui::DragValue::new(&mut v).range(p.min as i32..=p.max as i32)).changed() {
                                        ch.push((*p, v as f32));
                                    }
                                    if i % pairs == pairs - 1 {
                                        ui.end_row();
                                    }
                                }
                            });
                        }
                    }
                    ch
                },
            );
            for (p, v) in changes {
                self.set_global(p, v);
            }
        });
    }

    // ---------------------------------------------------------------- globals

    fn globals_tab(&mut self, ui: &mut Ui) {
        // The pedal's "Options" group is large; split it into topics. Other groups with
        // global settings get a card each. Expression pedals and footswitches are on Controls.
        let topics: [(&str, &[&str]); 5] = [
            (
                "Outputs",
                &[
                    "Main Level",
                    "Aux Level",
                    "Phones Level",
                    "Main Mode",
                    "Aux Mode",
                    "Level Assign",
                ],
            ),
            ("MIDI", &["MIDI In", "MIDI Out", "MIDI Thru", "MIDI Clock"]),
            ("Tempo", &["TapTmpo Mode", "Global BPM"]),
            ("Tuner", &["Tuner Ref", "Tuner Silent", "Silenc Enabl"]),
            (
                "Presets & display",
                &["Preset Index", "Default Prst", "Contrast"],
            ),
        ];
        let global = |name: &str| {
            params::all()
                .iter()
                .find(|p| p.scope == Scope::Global && p.group == 22 && p.name.trim() == name)
        };
        let mut cards: Vec<(String, Vec<&'static Param>)> = topics
            .iter()
            .map(|(t, names)| {
                (
                    t.to_string(),
                    names.iter().filter_map(|n| global(n)).collect(),
                )
            })
            .collect();
        let mut groups: Vec<u32> = params::all()
            .iter()
            .filter(|p| p.scope == Scope::Global && !matches!(p.group, 20..=22))
            .map(|p| p.group)
            .collect();
        groups.dedup();
        for g in groups {
            let ps: Vec<&'static Param> = params::all()
                .iter()
                .filter(|p| {
                    p.scope == Scope::Global
                        && p.group == g
                        && !(g == 12 && (p.name.starts_with("Heel") || p.name.starts_with("Toe")))
                })
                .collect();
            let title = match g {
                2 => "Cabinet output".to_string(),
                12 => "Effects loop".to_string(),
                10 => "Noise gate (global)".to_string(),
                13 => "Wah auto-off".to_string(),
                _ => params::group_name(g).to_string(),
            };
            cards.push((title, ps));
        }
        egui::ScrollArea::vertical().id_salt("glo").show(ui, |ui| {
            ui.label(RichText::new("Global settings apply to every preset and are stored on the pedal immediately.").color(MUTED));
            ui.add_space(6.0);
            let changes = w::card_columns(
                ui,
                420.0,
                &cards,
                |c| c.0.clone(),
                |c| c.1.len(),
                |ui, c| {
                    let mut ch = Vec::new();
                    for p in &c.1 {
                        let mut v = self.global(p);
                        if w::param_row(ui, p, &mut v, false) {
                            ch.push((*p, v));
                        }
                    }
                    ch
                },
            );
            for (p, v) in changes {
                self.set_global(p, v);
            }
        });
    }

    // ---------------------------------------------------------------- backup

    fn backup_tab(&mut self, ui: &mut Ui) {
        let n = w::column_count(ui, 460.0).min(3);
        ui.columns(n, |cols| {
            w::card(&mut cols[0], "Back up", |ui| self.backup_card(ui));
            cols[0].add_space(10.0);
            let c = &mut cols[1 % n];
            w::card(c, "Restore", |ui| self.restore_card(ui));
            c.add_space(10.0);
            crate::skin::section(&mut cols[2 % n], "Firmware", MUTED, false, |ui| {
                ui.label(RichText::new("Not implemented yet.").color(MUTED));
            });
        });
    }

    fn backup_card(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Saves all 128 presets, 32 user cabinets and the global settings to an .abu file (compatible with the original editor). About 11 minutes.").color(MUTED));
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.backup_path)
                    .desired_width(ui.available_width() - 150.0),
            );
            if ui.button("…").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter("Backup", &["abu"])
                    .set_file_name("amplifire-backup.abu")
                    .save_file()
            {
                self.backup_path = p.display().to_string();
            }
            if ui
                .add_enabled(
                    self.version.is_some() && self.busy.is_none(),
                    egui::Button::new("Back up now"),
                )
                .clicked()
            {
                self.worker
                    .send(Cmd::Backup(expand_home(&self.backup_path)));
                self.backup_path = default_backup_path();
            }
        });
    }

    fn restore_card(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("From one of your backups, or from a factory set such as AF-Final-Prod-Backup-12-2-16.abu. What will be overwritten is saved to a safety backup first.").color(MUTED));
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.restore_path)
                        .hint_text("backup file")
                        .desired_width(ui.available_width() - 40.0),
                )
                .changed()
            {
                self.restore_check = None;
            }
            if ui.button("…").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter("Backup", &["abu"])
                    .pick_file()
            {
                self.restore_path = p.display().to_string();
                self.restore_check = None;
            }
        });
        ui.horizontal(|ui| {
            let mut ch = false;
            ch |= ui
                .checkbox(&mut self.restore_presets, "All presets")
                .changed();
            ch |= ui
                .checkbox(&mut self.restore_cabs, "All user cabinets")
                .changed();
            ch |= ui
                .checkbox(&mut self.restore_globals, "Global settings")
                .changed();
            if ch {
                self.restore_check = None;
            }
        });
        if ui.button("Check backup").clicked() {
            self.restore_check = Some(self.check_restore());
        }
        if let Some(issues) = &self.restore_check {
            if issues.is_empty() {
                ui.label(RichText::new("Backup looks good.").color(TEAL));
                if ui
                    .add_enabled(
                        self.version.is_some() && self.busy.is_none(),
                        egui::Button::new(RichText::new("Restore…").color(Color32::BLACK))
                            .fill(AMBER),
                    )
                    .clicked()
                {
                    self.confirm = Some(Confirm::Restore);
                }
            } else {
                for i in issues {
                    ui.label(RichText::new(i).color(Color32::from_rgb(0xE5, 0x6B, 0x6B)));
                }
            }
        }
    }

    fn parts(&self) -> RestoreParts {
        RestoreParts {
            presets: if self.restore_presets {
                (0..backup::PRESETS).collect()
            } else {
                vec![]
            },
            cabs: if self.restore_cabs {
                (0..backup::USER_CABS).collect()
            } else {
                vec![]
            },
            globals: self.restore_globals,
        }
    }

    fn check_restore(&self) -> Vec<String> {
        let b = match std::fs::File::open(expand_home(&self.restore_path))
            .map_err(|e| e.to_string())
            .and_then(Backup::read)
        {
            Ok(b) => b,
            Err(e) => return vec![e],
        };
        let parts = self.parts();
        if parts.presets.is_empty() && parts.cabs.is_empty() && !parts.globals {
            return vec!["Choose what to restore.".into()];
        }
        let ids: Vec<u32> = self.globals.iter().map(|g| g.0).collect();
        backup::check_restore(&b, &parts, (!ids.is_empty()).then_some(ids.as_slice()))
            .iter()
            .map(|i| i.to_string())
            .collect()
    }

    // ---------------------------------------------------------------- confirm dialog

    /// Next non-empty preset in `dir` (+1 / -1), wrapping around.
    fn step_preset(&self, dir: i32) -> Option<u8> {
        let n = self.names.len() as i32;
        let start = self.slot? as i32;
        (1..n)
            .map(|k| (start + dir * k).rem_euclid(n))
            .find(|&i| !preset::is_empty_name(&self.names[i as usize]))
            .map(|i| i as u8)
    }

    /// Stage view: the preset as a big dropdown, effect on/off tiles, amp knobs and the main
    /// knob(s) of each active effect. Empty presets are left out.
    fn stage_view(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        // Keys: arrows / Page Up / Page Down step presets, F11 full screen, Esc leaves.
        let (prev, next, f11, esc) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::PageUp),
                i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::PageDown),
                i.key_pressed(egui::Key::F11),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if f11 {
            let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full));
        }
        if esc && self.confirm.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            self.stage = false;
            return;
        }
        let mut go = None;
        if self.confirm.is_none() {
            if prev {
                go = self.step_preset(-1);
            } else if next {
                go = self.step_preset(1);
            }
        }
        let Some(e) = self.edit.clone() else {
            ui.label("Select a preset first.");
            return;
        };
        let saved = self.saved.clone();
        let mut changes: Vec<(&'static Param, f32)> = Vec::new();

        // Top row: previous, preset dropdown, next, tuner, exit.
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let big = vec2(84.0, 84.0);
            if nav_button(ui, big, false).clicked() {
                go = self.step_preset(-1);
            }
            let slot = self.slot.unwrap_or(0);
            let width = (ui.available_width() - 84.0 - 280.0).max(300.0);
            let (rect, resp) = ui.allocate_exact_size(vec2(width, 84.0), egui::Sense::click());
            crate::skin::lcd(ui, rect, AMBER);
            crate::skin::glow_text(
                ui,
                egui::pos2(rect.left() + 18.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                &format!("{:03}", slot + 1),
                egui::FontId::monospace(40.0),
                TEAL,
            );
            crate::skin::glow_text(
                ui,
                egui::pos2(rect.left() + 118.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                &format!("{}{}", e.name.trim(), if self.dirty() { " *" } else { "" }),
                egui::FontId::monospace(42.0),
                AMBER,
            );
            // A drawn "open list" triangle at the right.
            let c = egui::pos2(rect.right() - 28.0, rect.center().y);
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    c + vec2(-9.0, -5.0),
                    c + vec2(9.0, -5.0),
                    c + vec2(0.0, 6.0),
                ],
                if resp.hovered() { AMBER } else { MUTED },
                Stroke::NONE,
            ));
            egui::Popup::menu(&resp).width(width).show(|ui| {
                egui::ScrollArea::vertical()
                    .max_height(600.0)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (i, n) in self.names.iter().enumerate() {
                            if preset::is_empty_name(n) {
                                continue;
                            }
                            let r = crate::skin::preset_row(
                                ui,
                                i + 1,
                                n.trim(),
                                self.slot == Some(i as u8),
                                false,
                            );
                            if r.clicked() {
                                go = Some(i as u8);
                                ui.close();
                            }
                        }
                    });
            });
            if nav_button(ui, big, true).clicked() {
                go = self.step_preset(1);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::skin::hw_button_font(
                    ui,
                    "Exit stage",
                    vec2(130.0, 52.0),
                    18.0,
                    TEAL,
                    false,
                    None,
                )
                .clicked()
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                    self.stage = false;
                }
                // Red while there are unsaved tweaks; one click saves to this slot, no dialog.
                let dirty = self.dirty();
                let red = Color32::from_rgb(0xE0, 0x3E, 0x32);
                if ui
                    .add_enabled_ui(dirty, |ui| {
                        crate::skin::hw_button_font(
                            ui,
                            "Save",
                            vec2(110.0, 52.0),
                            18.0,
                            red,
                            dirty,
                            Some(dirty),
                        )
                    })
                    .inner
                    .on_hover_text("Save the tweaks to this preset (Ctrl+S)")
                    .clicked()
                    && let Some(s) = self.slot
                {
                    self.save_to(s);
                }
            });
        });
        ui.add_space(14.0);

        // Effect tiles in signal order, in a PRE (mono) and a POST (stereo) box.
        let (pre, post) = blocks::chain(&e);
        let tiles: Vec<(Block, bool)> = pre
            .iter()
            .map(|b| (*b, false))
            .chain(post.iter().map(|b| (*b, true)))
            .collect();
        let section = |ui: &mut Ui, title: &str, col: Color32, list: &[Block], out: &mut Vec<_>| {
            let any_on = list.iter().any(|b| b.is_on(&e));
            crate::skin::section(ui, title, col, any_on, |ui| {
                let cols = ((ui.available_width() + 10.0) / 170.0)
                    .floor()
                    .clamp(3.0, 10.0) as usize;
                let tile_w = (ui.available_width() - 10.0 * (cols as f32 - 1.0)) / cols as f32;
                for row in list.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        for b in row {
                            let on = b.is_on(&e);
                            if crate::skin::tile(ui, vec2(tile_w, 70.0), b.code, on, col)
                                .on_hover_text(b.name)
                                .clicked()
                                && let Some(p) = b.enable_param()
                            {
                                out.push((p, if on { 0.0 } else { 1.0 }));
                            }
                        }
                    });
                    ui.add_space(8.0);
                }
            });
        };
        egui::ScrollArea::vertical()
            .id_salt("stage-body")
            .show(ui, |ui| {
                section(
                    ui,
                    "PRE · MONO  (before the amp)",
                    AMBER,
                    &pre,
                    &mut changes,
                );
                ui.add_space(10.0);
                section(
                    ui,
                    "POST · STEREO  (after the amp)",
                    TEAL,
                    &post,
                    &mut changes,
                );
                ui.add_space(14.0);

                // Amp knobs in their own box, in the amp's colour.
                let amp_items: Vec<&'static Param> = [
                    "Gain", "Bass", "Mids", "Treble", "Presence", "Master", "Level",
                ]
                .iter()
                .filter_map(|n| AMP.param(n))
                .collect();
                let model = AMP
                    .param("Model")
                    .map(|p| p.format(blocks::value(&e, Some(p))))
                    .unwrap_or_default();
                let knob = |ui: &mut Ui,
                            p: &'static Param,
                            k: f32,
                            col: Color32,
                            out: &mut Vec<(&'static Param, f32)>| {
                    let mut v = blocks::value(&e, Some(p));
                    let ghost = saved.as_ref().map(|s| blocks::value(s, Some(p)));
                    if w::knob_colored(ui, p, &mut v, ghost, k, None, col).changed() {
                        out.push((p, v));
                    }
                };
                crate::skin::section(
                    ui,
                    &format!("Amp  ·  {}", model.trim()),
                    w::FIRE,
                    true,
                    |ui| {
                        let (k, gap) = (1.45, 22.0);
                        let kw = 76.0 * k;
                        let per_row =
                            (((ui.available_width() + gap) / (kw + gap)).floor() as usize).max(1);
                        for row in amp_items.chunks(per_row) {
                            let used = row.len() as f32 * kw + (row.len() as f32 - 1.0) * gap;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                ui.add_space(((ui.available_width() - used) / 2.0).max(0.0));
                                for p in row {
                                    knob(ui, p, k, w::FIRE, &mut changes);
                                }
                            });
                        }
                    },
                );
                ui.add_space(12.0);

                // Active effects: one small card per effect, coloured by PRE/POST,
                // packed into centred rows.
                let ek = 1.1;
                let ekw = 76.0 * ek;
                let (kgap, cgap, pad) = (10.0, 12.0, 14.0);
                let cards: Vec<(Block, Color32, Vec<&'static Param>)> = tiles
                    .iter()
                    .filter(|(b, _)| b.is_on(&e))
                    .filter_map(|(b, post)| {
                        let ps: Vec<&'static Param> = stage_knobs(b.code)
                            .iter()
                            .filter_map(|n| b.param(n))
                            .collect();
                        (!ps.is_empty()).then_some((*b, if *post { TEAL } else { AMBER }, ps))
                    })
                    .collect();
                ui.vertical_centered(|ui| w::heading(ui, "Active effects"));
                if cards.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("No effects on.").color(MUTED))
                    });
                }
                let card_w = |n: usize| n as f32 * ekw + (n as f32 - 1.0) * kgap + 2.0 * pad;
                let avail = ui.available_width();
                let mut rows: Vec<Vec<usize>> = Vec::new();
                let mut row_w = 0.0;
                for (i, (_, _, ps)) in cards.iter().enumerate() {
                    let cw = card_w(ps.len());
                    if rows.is_empty() || row_w + cgap + cw > avail {
                        rows.push(vec![i]);
                        row_w = cw;
                    } else {
                        rows.last_mut().unwrap().push(i);
                        row_w += cgap + cw;
                    }
                }
                for row in rows {
                    let used: f32 = row.iter().map(|&i| card_w(cards[i].2.len())).sum::<f32>()
                        + (row.len() as f32 - 1.0) * cgap;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = cgap;
                        ui.add_space(((ui.available_width() - used) / 2.0).max(0.0));
                        for i in row {
                            let (b, col, ps) = &cards[i];
                            crate::skin::section_sized(
                                ui,
                                b.name,
                                *col,
                                true,
                                Some(card_w(ps.len()) - 2.0 * pad),
                                |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = kgap;
                                        for p in ps {
                                            knob(ui, p, ek, *col, &mut changes);
                                        }
                                    });
                                },
                            );
                        }
                    });
                    ui.add_space(cgap);
                }
            });

        for (p, v) in changes {
            self.set_preset_param(p, v);
        }
        // On stage a preset change never asks: unsaved tweaks are dropped, like a footswitch.
        if let Some(s) = go
            && Some(s) != self.slot
        {
            self.loading = Some(s);
            self.worker.send(Cmd::LoadPreset(s));
        }
    }

    /// Store the edit copy in slot `s` (the current slot, or Save As).
    fn save_to(&mut self, s: u8) {
        let Some(mut p) = self.edit.clone() else {
            return;
        };
        if Some(s) != self.slot {
            p.name = preset::clean_name(&self.save_as_name, preset::PRESET_NAME_LEN);
        }
        if let Some(n) = self.names.get_mut(s as usize) {
            n.clone_from(&p.name);
        }
        let cab = if self.cab_changed {
            CabSave::Write
        } else if Some(s) == self.slot {
            CabSave::Keep
        } else if self.cab_known {
            CabSave::Write
        } else {
            CabSave::CopyFrom(self.slot.unwrap_or(s))
        };
        self.worker.send(Cmd::SavePreset(s, Box::new(p), cab));
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(c) = &self.confirm else { return };
        let (title, text, ok) = match c {
            Confirm::Discard(s) => (
                "Unsaved changes",
                format!(
                    "Preset {} has unsaved changes. Save them before switching to preset {}?",
                    self.slot.map(|x| x + 1).unwrap_or(0),
                    s + 1
                ),
                "Discard",
            ),
            Confirm::SaveTo(s) => (
                "Save preset",
                format!(
                    "Store the edited preset in slot {} (now \"{}\")?",
                    s + 1,
                    self.names
                        .get(*s as usize)
                        .map(String::as_str)
                        .unwrap_or("")
                ),
                "Save",
            ),
            Confirm::Restore => (
                "Restore",
                format!(
                    "Write {} to the pedal? A safety backup of what is overwritten is made first.",
                    self.restore_path
                ),
                "Restore",
            ),
            Confirm::Clear(s) => (
                "Clear preset",
                format!(
                    "Replace preset {} (\"{}\") with an empty preset? All its settings and its cabinet IR are lost.",
                    s + 1,
                    self.names
                        .get(*s as usize)
                        .map(String::as_str)
                        .unwrap_or("")
                ),
                "Clear",
            ),
            Confirm::WriteCab(s) => (
                "Write user cabinet",
                format!(
                    "Replace user cabinet {} (\"{}\")?",
                    s + 1,
                    self.user_cabs
                        .get(*s as usize)
                        .map(|c| c.name.as_str())
                        .unwrap_or("")
                ),
                "Write",
            ),
        };
        #[derive(PartialEq)]
        enum Choice {
            Ok,
            SaveFirst,
            Cancel,
        }
        let discard = matches!(c, Confirm::Discard(_));
        let mut result = None;
        egui::Modal::new(egui::Id::unique("confirm")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading(title);
            ui.label(text);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let size = vec2(100.0, 28.0);
                let primary = |t: &str| {
                    egui::Button::new(RichText::new(t).color(Color32::BLACK).strong())
                        .fill(AMBER)
                        .min_size(size)
                };
                if discard {
                    // Switching away from an edited preset: Save is the safe default.
                    if ui.add(primary("Save")).clicked() {
                        result = Some(Choice::SaveFirst);
                    }
                    if ui.add(egui::Button::new(ok).min_size(size)).clicked() {
                        result = Some(Choice::Ok);
                    }
                } else if ui.add(primary(ok)).clicked() {
                    result = Some(Choice::Ok);
                }
                if ui.add(egui::Button::new("Cancel").min_size(size)).clicked() {
                    result = Some(Choice::Cancel);
                }
            });
        });
        let Some(choice) = result else { return };
        let c = self.confirm.take().unwrap();
        if choice == Choice::Cancel {
            return;
        }
        match c {
            Confirm::Discard(s) => {
                if choice == Choice::SaveFirst
                    && let Some(cur) = self.slot
                {
                    self.save_to(cur);
                }
                self.loading = Some(s);
                self.worker.send(Cmd::LoadPreset(s));
            }
            Confirm::SaveTo(s) => self.save_to(s),
            Confirm::Restore => {
                let safety =
                    expand_home(&format!("{}/pre-restore-{}.abu", backup_dir(), unix_time()));
                self.worker.send(Cmd::Restore {
                    file: expand_home(&self.restore_path),
                    parts: self.parts(),
                    safety,
                });
                self.worker.send(Cmd::LoadNames);
                self.worker.send(Cmd::LoadGlobals);
                self.user_cabs.clear();
            }
            Confirm::Clear(s) => {
                if let Some(n) = self.names.get_mut(s as usize) {
                    *n = "Empty".into();
                }
                self.worker.send(Cmd::Clear(s));
            }
            Confirm::WriteCab(s) => {
                if let Some((irr, _, name)) = self.import.take() {
                    let cab = UserCab { name, ir: irr };
                    if let Some(c) = self.user_cabs.get_mut(s as usize) {
                        *c = cab.clone();
                    }
                    self.worker.send(Cmd::SaveUserCab(s, Box::new(cab)));
                }
            }
        }
    }
}

/// The main knob(s) shown in stage view for each effect block.
fn stage_knobs(code: &str) -> &'static [&'static str] {
    match code {
        "GTE" => &["Gate Thresh"],
        "CMP" => &["Thrshld"],
        "WAH" => &["Pedal"],
        "VOL" => &["Vol Pedal"],
        "BST" => &["Drive", "Level"],
        "CHO" | "FLA" => &["Mix"],
        "PHA" | "TRE" => &["Speed", "Depth"],
        "PSH" => &["Mix 1"],
        "ECO" => &["1 Mix", "1 Time"],
        "RVB" => &["Level", "Decay"],
        _ => &[],
    }
}

/// A big square button with a drawn triangle (font-independent).
fn nav_button(ui: &mut Ui, size: egui::Vec2, right: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    crate::skin::button_face(ui, rect, &r, AMBER, false);
    let c = rect.center()
        + vec2(
            0.0,
            if r.is_pointer_button_down_on() {
                1.0
            } else {
                0.0
            },
        );
    let d = if right { 1.0 } else { -1.0 };
    let pts = vec![
        egui::pos2(c.x + 14.0 * d, c.y),
        egui::pos2(c.x - 10.0 * d, c.y - 16.0),
        egui::pos2(c.x - 10.0 * d, c.y + 16.0),
    ];
    ui.painter()
        .add(egui::Shape::convex_polygon(pts, TEXT, Stroke::NONE));
    r
}

/// A small right-pointing arrow (drawn, so it does not depend on the font).
/// `double`: two parallel lines, for the stereo POST section.
fn arrow(ui: &mut Ui, color: Color32, double: bool) {
    let (r, _) = ui.allocate_exact_size(vec2(18.0, 46.0), egui::Sense::hover());
    let c = r.center();
    let st = Stroke::new(1.5, color);
    let ys: &[f32] = if double { &[-3.0, 3.0] } else { &[0.0] };
    for &dy in ys {
        ui.painter().line_segment(
            [
                egui::pos2(c.x - 7.0, c.y + dy),
                egui::pos2(c.x + 6.0, c.y + dy),
            ],
            st,
        );
    }
    ui.painter().line_segment(
        [egui::pos2(c.x + 2.0, c.y - 6.0), egui::pos2(c.x + 7.0, c.y)],
        st,
    );
    ui.painter().line_segment(
        [egui::pos2(c.x + 2.0, c.y + 6.0), egui::pos2(c.x + 7.0, c.y)],
        st,
    );
}

fn chip(
    ui: &mut Ui,
    b: &Block,
    e: &Preset,
    selected: bool,
    color: Color32,
    pick: &mut Option<Block>,
    toggle: &mut Option<Block>,
) -> egui::Response {
    let on = b.is_on(e);
    let label = if b.code == "AMP" {
        let m = blocks::value(e, b.param("Model")) as i32;
        format!("AMP\n{}", params::amp_model_name(m).unwrap_or("?"))
    } else if b.code == "CAB" {
        format!("CAB\n{}", e.cab_name)
    } else {
        format!("{}\n{}", b.code, if on { "on" } else { "off" })
    };
    let movable = b.mobility() != blocks::Mobility::Fixed;
    let big = b.code == "AMP" || b.code == "CAB";
    let size = vec2(
        if big {
            110.0
        } else if movable {
            60.0
        } else {
            52.0
        },
        46.0,
    );
    let sense = if movable {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::click()
    };
    let (rect, r) = ui.allocate_exact_size(size, sense);
    let (code, sub) = label.split_once('\n').unwrap_or((&label, ""));
    crate::skin::chain_chip(ui, rect, &r, code, sub, on, selected, color);
    if movable && r.dragged() {
        r.dnd_set_drag_payload(*b);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        // Follow the pointer with the block's code.
        if let Some(pos) = ui.ctx().pointer_interact_pos() {
            let painter = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::unique("drag-chip"),
            ));
            let rect = egui::Rect::from_center_size(pos, vec2(56.0, 30.0));
            painter.rect_filled(rect, 6.0, Color32::from_rgb(0x2A, 0x2E, 0x33));
            painter.rect_stroke(rect, 6.0, Stroke::new(2.0, color), egui::StrokeKind::Inside);
            painter.text(
                pos,
                egui::Align2::CENTER_CENTER,
                b.code,
                egui::FontId::proportional(13.0),
                TEXT,
            );
        }
    } else if movable && r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    if movable {
        // Grip dots in the top-right corner mark a draggable block.
        let c = r.rect.right_top() + vec2(-6.0, 7.0);
        for dx in [0.0, 4.0] {
            for dy in [0.0, 4.0, 8.0] {
                ui.painter().circle_filled(
                    c + vec2(dx - 2.0, dy + 1.0),
                    1.2,
                    Color32::from_black_alpha(200),
                );
                ui.painter()
                    .circle_filled(c + vec2(dx - 2.0, dy), 1.1, Color32::from_gray(120));
            }
        }
    }
    let hint = match b.mobility() {
        blocks::Mobility::PrePost => "Drag between PRE and POST",
        blocks::Mobility::WithinPre => {
            "Drag within PRE: before the effects, between effects and EQ, or after the EQ"
        }
        blocks::Mobility::Anywhere => {
            "Drag to: start of PRE, among PRE effects, end of PRE (before the amp), among POST effects, or end of POST"
        }
        blocks::Mobility::Fixed => "Fixed position in the chain",
    };
    let r = r.on_hover_text(hint);
    if r.clicked() {
        *pick = Some(*b);
    }
    if r.double_clicked() || r.secondary_clicked() {
        *toggle = Some(*b);
    }
    r
}

fn response_plot(ui: &mut Ui, curves: &[(String, Color32, Vec<(f32, f32)>)]) {
    let width = ui.available_width().max(200.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 280.0), egui::Sense::hover());
    crate::skin::lcd(ui, rect, TEAL);
    let p = ui.painter_at(rect);
    let grid = Stroke::new(1.0, TEAL.gamma_multiply(0.10));
    let x = |hz: f32| rect.left() + rect.width() * (hz / 20.0).log10() / 3.0;
    let range = 48.0;
    for hz in [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0] {
        p.line_segment(
            [
                egui::pos2(x(hz), rect.top()),
                egui::pos2(x(hz), rect.bottom()),
            ],
            grid,
        );
        let t = if hz >= 1000.0 {
            format!("{}k", hz / 1000.0)
        } else {
            format!("{hz}")
        };
        p.text(
            egui::pos2(x(hz), rect.bottom() - 4.0),
            egui::Align2::CENTER_BOTTOM,
            t,
            egui::FontId::proportional(10.0),
            MUTED,
        );
    }
    for db in (6..48).step_by(6) {
        let y = rect.top() + rect.height() * db as f32 / range;
        p.line_segment(
            [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
            grid,
        );
    }
    for (_, col, pts) in curves {
        let peak = pts.iter().map(|q| q.1).fold(f32::MIN, f32::max);
        let line: Vec<egui::Pos2> = pts
            .iter()
            .map(|&(hz, db)| {
                egui::pos2(
                    x(hz),
                    rect.top() + rect.height() * ((peak - db) / range).clamp(0.0, 1.0),
                )
            })
            .collect();
        p.add(egui::Shape::line(
            line.clone(),
            Stroke::new(7.0, col.gamma_multiply(0.10)),
        ));
        p.add(egui::Shape::line(
            line.clone(),
            Stroke::new(4.0, col.gamma_multiply(0.22)),
        ));
        p.add(egui::Shape::line(line, Stroke::new(1.8, *col)));
    }
    p.text(
        rect.left_top() + vec2(6.0, 4.0),
        egui::Align2::LEFT_TOP,
        "0 dB = each curve's peak · 6 dB / line",
        egui::FontId::proportional(10.0),
        MUTED,
    );
}

fn unix_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Where backups go by default, written with `~` for the home folder (see [`expand_home`]).
fn backup_dir() -> String {
    // HOME on Linux/macOS, USERPROFILE on Windows; see expand_home.
    if std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .is_some()
    {
        "~/Kindling backups".into()
    } else {
        "backups".into()
    }
}

/// Replace a leading `~` with the home folder.
fn expand_home(p: &str) -> PathBuf {
    match (
        p.strip_prefix("~/"),
        std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")),
    ) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(p),
    }
}

fn default_backup_path() -> String {
    format!("{}/backup-{}.abu", backup_dir(), unix_time())
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        crate::skin::backdrop(ui, ctx.content_rect());
        self.events();
        // Ctrl+S saves the current preset (in the editor and in stage view).
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::S))
            && self.dirty()
            && self.confirm.is_none()
            && let Some(s) = self.slot
        {
            self.save_to(s);
        }
        if self.stage {
            egui::Panel::bottom("stage-footer").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Changes play live; Save (or Ctrl+S) stores them. Changing preset drops unsaved tweaks. Arrow keys or Page Up/Down change preset, F11 full screen, Esc leaves.").color(MUTED).size(12.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(&self.status).color(MUTED).size(12.0));
                    });
                });
            });
            egui::CentralPanel::default().show(ui, |ui| self.stage_view(ui));
            self.confirm_dialog(&ctx);
            self.debug_screenshot(&ctx);
            if self.version.is_some()
                && self.busy.is_none()
                && self.confirm.is_none()
                && self.last_poll.elapsed().as_secs() >= 2
            {
                self.last_poll = std::time::Instant::now();
                self.worker.send(Cmd::PollPreset);
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(2));
            return;
        }
        egui::Panel::top("top").min_size(48.0).show(ui, |ui| {
            ui.add_space(6.0);
            self.top_bar(ui);
        });
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        if self.tab == Tab::Edit && self.edit.is_some() {
            egui::Panel::top("chain").show(ui, |ui| {
                ui.add_space(6.0);
                self.chain(ui);
                ui.add_space(4.0);
            });
        }
        if matches!(self.tab, Tab::Edit | Tab::Cabinets) {
            egui::Panel::left("presets")
                .default_size(250.0)
                .show(ui, |ui| self.preset_list(ui));
        }
        if self.tab == Tab::Edit {
            egui::Panel::right("changes")
                .default_size(300.0)
                .show(ui, |ui| self.changes_panel(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| match self.tab {
            Tab::Edit => self.inspector(ui),
            Tab::Cabinets => self.cabinets(ui),
            Tab::Controls => self.controls(ui),
            Tab::Globals => self.globals_tab(ui),
            Tab::Backup => self.backup_tab(ui),
        });
        self.confirm_dialog(&ctx);
        self.debug_screenshot(&ctx);
        // Follow preset changes made on the unit (footswitch, knob, MIDI).
        if self.version.is_some()
            && self.busy.is_none()
            && self.confirm.is_none()
            && self.last_poll.elapsed().as_secs() >= 2
        {
            self.last_poll = std::time::Instant::now();
            self.worker.send(Cmd::PollPreset);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(2));
    }
}
