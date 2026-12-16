//! `kindling-cli` – Kindling's command-line tool for the Atomic AmpliFire.

use std::fs::File;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use kindling_core::backup::{self, Backup};
use kindling_core::editor;
use kindling_core::params;
use kindling_core::preset::Preset;
use kindling_core::protocol::{Device, Seg, hid::HidTransport};

#[derive(Parser)]
#[command(
    version,
    about = "Kindling command-line tool for the Atomic AmpliFire (unofficial)"
)]
struct Cli {
    /// Print every USB packet to stderr.
    #[arg(long, global = true)]
    trace: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show firmware versions and the current preset.
    Info,
    /// List all preset names.
    Presets,
    /// Print one preset's parameters (slot 1-128).
    Preset {
        #[arg(value_parser = clap::value_parser!(u16).range(1..=128))]
        n: u16,
    },
    /// Switch the pedal to preset N (1-128).
    Select {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=128))]
        n: u8,
    },
    /// Set a parameter by its protocol key (raw device value).
    SetParam { id: u16, value: f32 },
    /// Show all global settings with names and values.
    Globals,
    /// Set a parameter by name, e.g. `set "Main Level" -3` or `set Amp/Gain 6.5`.
    /// Global settings are stored at once; preset parameters change the current preset until saved.
    Set { name: String, value: String },
    /// List the parameter map (from the original editor).
    Params {
        /// Only "preset" or "global".
        #[arg(long)]
        scope: Option<String>,
    },
    /// Read one raw segment and hex-dump it (index is 0-based, as on the wire).
    Raw { seg: u8, index: u16 },
    /// Save presets, user cabinets and globals to an .abu file.
    Backup { file: PathBuf },
    /// Show the contents of an .abu file.
    Inspect { file: PathBuf },
    /// Restore presets, user cabinets and/or globals from an .abu backup (or a factory set).
    /// First saves what will be overwritten to a safety backup.
    Restore {
        file: PathBuf,
        /// Preset slots, 1-128: "all", "5", "1-10,13".
        #[arg(long)]
        presets: Option<String>,
        /// User cabinet slots, 1-32: "all", "1-9".
        #[arg(long)]
        cabs: Option<String>,
        /// Also restore the global settings.
        #[arg(long)]
        globals: bool,
        /// Restore globals even if they look like they come from another model.
        #[arg(long)]
        allow_foreign_globals: bool,
        /// Where to save the safety backup. Default: backups/pre-restore-<unix time>.abu
        #[arg(long)]
        safety_backup: Option<PathBuf>,
        /// Commit each segment to flash as it is written, instead of once per type at the end
        /// (the original editor's way, the default). Slower.
        #[arg(long)]
        commit_each: bool,
        /// Actually write. Without this, only the checks and the plan are shown.
        #[arg(long)]
        yes: bool,
    },
    /// Measure USB speed: ping, name, settings and cab IR reads. Read-only.
    Bench,
    /// Print every message the pedal sends on its own (turn knobs, press switches).
    Listen {
        #[arg(long, default_value_t = 60)]
        seconds: u64,
    },
    /// Rename a stored preset (max 16 characters).
    Rename {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=128))]
        slot: u8,
        name: String,
    },
    /// Replace a preset slot with a clean "Empty" preset. Shows the plan unless --yes.
    Clear {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=128))]
        slot: u8,
        #[arg(long)]
        yes: bool,
    },
    /// Exchange two preset slots.
    Swap {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=128))]
        a: u8,
        #[arg(value_parser = clap::value_parser!(u8).range(1..=128))]
        b: u8,
    },
    /// Save a preset slot to a .pre file (same format as the original editor).
    ExportPreset {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=128))]
        slot: u8,
        file: PathBuf,
    },
    /// Write a .pre file into a preset slot. Shows the plan unless --yes.
    ImportPreset {
        file: PathBuf,
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=128))]
        slot: u8,
        #[arg(long)]
        yes: bool,
    },
    /// Save a user cabinet slot to a .cab file.
    ExportCab {
        #[arg(value_parser = clap::value_parser!(u16).range(1..=32))]
        slot: u16,
        file: PathBuf,
    },
    /// Write a .cab file into a user cabinet slot. Shows the plan unless --yes.
    ImportCab {
        file: PathBuf,
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=32))]
        slot: u16,
        #[arg(long)]
        yes: bool,
    },
    /// Write one user cabinet slot back from an .abu backup.
    RestoreCab {
        file: PathBuf,
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=32))]
        slot: u16,
    },
    /// Convert a WAV or AIFF to the pedal's IR format (48 kHz, 2 × 1024) and write it to a user cabinet slot.
    ImportIr {
        file: PathBuf,
        /// User cabinet slot, 1-32.
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=32))]
        slot: u16,
        /// Name shown on the pedal (max 15 characters). Default: the file name.
        #[arg(long)]
        name: Option<String>,
        /// Convert and report, but do not write to the pedal.
        #[arg(long)]
        dry_run: bool,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn open(trace: bool) -> Result<Device<HidTransport>, String> {
    let mut d = Device::new(HidTransport::open().map_err(|e| e.to_string())?);
    d.trace = trace;
    Ok(d)
}

fn run(cli: Cli) -> Result<(), String> {
    let e = |e: kindling_core::protocol::Error| e.to_string();
    match cli.cmd {
        Cmd::Info => {
            let mut d = open(cli.trace)?;
            println!("ready:          {}", d.ping().map_err(e)?);
            let v = d.version().map_err(e)?;
            println!("DSP firmware:   {}.{}.{}", v.dsp[0], v.dsp[1], v.dsp[2]);
            println!(
                "System fw:      {}.{}.{}",
                v.system[0], v.system[1], v.system[2]
            );
            println!("model:          {} (subtype {:?})", v.model(), v.subtype);
            println!(
                "current preset: {}",
                d.current_preset().map_err(e)? as u16 + 1
            );
        }
        Cmd::Presets => {
            let mut d = open(cli.trace)?;
            for n in 0..backup::PRESETS {
                let b = d.read_segment(Seg::PresetName, n).map_err(e)?;
                let name = kindling_core::datafile::words_to_string(
                    &kindling_core::protocol::bytes_to_words(&b),
                );
                println!("{:3}  {name}", n + 1);
            }
        }
        Cmd::Preset { n } => {
            let mut d = open(cli.trace)?;
            let f = backup::read_preset(&mut d, n - 1).map_err(e)?;
            let p = Preset::from_file(&f).ok_or("unexpected preset layout")?;
            println!(
                "name: {}\ncab:  {} (stereo IR, 2 x {} samples @ 48 kHz)",
                p.name,
                p.cab_name,
                p.cab_ir.left.len()
            );
            print_params(&p.params, params::Scope::Preset);
        }
        Cmd::Globals => {
            let b = open(cli.trace)?.read_segment(Seg::Globals, 0).map_err(e)?;
            let w = kindling_core::protocol::bytes_to_words(&b);
            print_params(
                &kindling_core::datafile::words_to_params(&w),
                params::Scope::Global,
            );
        }
        Cmd::Set { name, value } => {
            let p = match params::find(&name).as_slice() {
                [p] => *p,
                [] => {
                    return Err(format!(
                        "no parameter named '{name}' (see `kindling-cli params`)"
                    ));
                }
                many => {
                    let opts: Vec<String> = many
                        .iter()
                        .map(|p| format!("{}/{}", params::group_name(p.group), p.name.trim()))
                        .collect();
                    return Err(format!("'{name}' is ambiguous: {}", opts.join(", ")));
                }
            };
            let v = p.parse(&value).ok_or_else(|| {
                if p.labels.is_empty() {
                    format!(
                        "value out of range {}..{}",
                        p.format(p.min as f32),
                        p.format(p.max as f32)
                    )
                } else {
                    format!(
                        "choose one of: {}",
                        p.labels
                            .iter()
                            .map(|l| l.trim())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            })?;
            open(cli.trace)?.set_param(p.key, v).map_err(e)?;
            println!(
                "{}/{} = {}",
                params::group_name(p.group),
                p.name.trim(),
                p.format(v)
            );
        }
        Cmd::Params { scope } => {
            for p in params::all() {
                let sc = match p.scope {
                    params::Scope::Preset => "preset",
                    params::Scope::Global => "global",
                    params::Scope::None => continue,
                };
                if scope.as_deref().is_some_and(|s| s != sc) {
                    continue;
                }
                let range = if p.labels.is_empty() {
                    format!("{} .. {}", p.format(p.min as f32), p.format(p.max as f32))
                } else {
                    p.labels
                        .iter()
                        .map(|l| l.trim())
                        .collect::<Vec<_>>()
                        .join(" | ")
                };
                println!(
                    "{sc:6} {:18} {:14} key {:3} id {:3}  {range}",
                    params::group_name(p.group),
                    p.name.trim(),
                    p.key,
                    p.id.unwrap_or(0)
                );
            }
        }
        Cmd::Select { n } => open(cli.trace)?.select_preset(n - 1).map_err(e)?,
        Cmd::SetParam { id, value } => open(cli.trace)?.set_param(id, value).map_err(e)?,
        Cmd::Raw { seg, index } => {
            let seg = all_segs()
                .into_iter()
                .find(|s| *s as u8 == seg)
                .ok_or("unknown segment type")?;
            let b = open(cli.trace)?.read_segment(seg, index).map_err(e)?;
            for (i, c) in b.chunks(16).enumerate() {
                println!("{:04x}  {:02x?}", i * 16, c);
            }
        }
        Cmd::Backup { file } => {
            let mut d = open(cli.trace)?;
            let b = backup::backup_device(&mut d, |i, n| eprint!("\r{i}/{n}")).map_err(e)?;
            eprintln!();
            b.write(File::create(&file).map_err(|e| e.to_string())?)?;
            println!("wrote {} ({} files)", file.display(), b.files.len());
        }
        Cmd::Inspect { file } => {
            let b = Backup::read(File::open(&file).map_err(|e| e.to_string())?)?;
            for (name, f) in &b.files {
                let ok = f.segments.iter().all(|s| s.crc_ok());
                let extra = Preset::from_file(f)
                    .map(|p| format!("{} / {}", p.name, p.cab_name))
                    .unwrap_or_default();
                println!("{name:32} {} {extra}", if ok { "ok " } else { "BAD" });
            }
        }
        Cmd::Restore {
            file,
            presets,
            cabs,
            globals,
            allow_foreign_globals,
            safety_backup,
            commit_each,
            yes,
        } => {
            let b = Backup::read(File::open(&file).map_err(|e| e.to_string())?)?;
            let parts = backup::RestoreParts {
                presets: presets
                    .as_deref()
                    .map(|s| slots(s, backup::PRESETS))
                    .transpose()?
                    .unwrap_or_default(),
                cabs: cabs
                    .as_deref()
                    .map(|s| slots(s, backup::USER_CABS))
                    .transpose()?
                    .unwrap_or_default(),
                globals,
            };
            if parts.presets.is_empty() && parts.cabs.is_empty() && !parts.globals {
                return Err("nothing to restore: give --presets, --cabs and/or --globals".into());
            }
            let mut d = open(cli.trace)?;
            let pedal_ids: Option<Vec<u32>> = if parts.globals {
                let g = d.read_segment(Seg::Globals, 0).map_err(e)?;
                Some(
                    kindling_core::datafile::words_to_params(
                        &kindling_core::protocol::bytes_to_words(&g),
                    )
                    .iter()
                    .map(|&(id, _)| id)
                    .collect(),
                )
            } else {
                None
            };
            let mut fatal = false;
            for i in backup::check_restore(&b, &parts, pedal_ids.as_deref()) {
                let warn_only = matches!(i, backup::RestoreIssue::ForeignGlobals { .. })
                    && allow_foreign_globals;
                eprintln!("{}: {i}", if warn_only { "warning" } else { "error" });
                fatal |= !warn_only;
            }
            if fatal {
                return Err("backup check failed, nothing was written".into());
            }
            let list = |v: &[u16]| {
                v.iter()
                    .map(|n| (n + 1).to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            };
            println!("plan, from {}:", file.display());
            for &n in &parts.presets {
                let to = Preset::from_file(b.get(&format!("Atomic_Amplifire_{n}.pre")).unwrap())
                    .map(|p| p.name)
                    .unwrap_or_default();
                let from = kindling_core::datafile::words_to_string(
                    &kindling_core::protocol::bytes_to_words(
                        &d.read_segment(Seg::PresetName, n).map_err(e)?,
                    ),
                );
                println!("  preset {:3}: {from:16} -> {to}", n + 1);
            }
            if !parts.cabs.is_empty() {
                println!("  user cabinets: {}", list(&parts.cabs));
            }
            if parts.globals {
                println!("  global settings");
            }
            if !yes {
                println!("dry run: nothing written. Add --yes to restore.");
                return Ok(());
            }
            let safety = safety_backup.unwrap_or_else(|| {
                let t = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                PathBuf::from(format!("backups/pre-restore-{t}.abu"))
            });
            if let Some(dir) = safety.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            eprintln!("saving what will be overwritten to {}", safety.display());
            let sb =
                backup::backup_parts(&mut d, &parts, |i, n| eprint!("\r  {i}/{n}")).map_err(e)?;
            eprintln!();
            sb.write(File::create(&safety).map_err(|e| e.to_string())?)?;
            let current = d.current_preset().map_err(e)?;
            d.defer_commits = !commit_each;
            backup::restore_device(&mut d, &b, &parts, |i, n, what| {
                eprint!("\r  restoring {i}/{n} {what}        ")
            })
            .map_err(e)?;
            eprintln!();
            // Reload the pedal's edit buffer in case the current preset was overwritten.
            d.select_preset(current).map_err(e)?;
            println!(
                "restored {} presets, {} cabinets{} from {} (undo: restore from {})",
                parts.presets.len(),
                parts.cabs.len(),
                if parts.globals { " and globals" } else { "" },
                file.display(),
                safety.display()
            );
        }
        Cmd::Bench => {
            let t0 = std::time::Instant::now();
            let t = HidTransport::open().map_err(e)?;
            println!("open {:.0} ms", t0.elapsed().as_secs_f64() * 1e3);
            bench(&mut Device::new(t)).map_err(e)?;
        }
        Cmd::Listen { seconds } => {
            let mut d = open(cli.trace)?;
            // Same handshake as the editors: ping, then version.
            d.ping().map_err(e)?;
            d.version().map_err(e)?;
            let mut last = d.current_preset().map_err(e)?;
            let end = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
            println!("listening for {seconds} s…");
            while std::time::Instant::now() < end {
                if let Some(m) = d.poll(std::time::Duration::from_millis(250)).map_err(e)? {
                    let t = end
                        .saturating_duration_since(std::time::Instant::now())
                        .as_secs();
                    let mut line = format!("[{:>3}s left] {:02x} {:02x?}", t, m.cmd, m.payload);
                    // Guess: key16 + float32, like C7.
                    if m.payload.len() >= 6 {
                        let key = u16::from_le_bytes([m.payload[0], m.payload[1]]);
                        let f = f32::from_le_bytes(
                            m.payload[m.payload.len() - 4..].try_into().unwrap(),
                        );
                        if let Some(p) = params::by_key(key) {
                            line += &format!(
                                "   guess: {}/{} = {}",
                                params::group_name(p.group),
                                p.name.trim(),
                                p.format(f)
                            );
                        }
                    }
                    println!("{line}");
                } else if let Ok(p) = d.current_preset()
                    && p != last
                {
                    println!(
                        "preset changed on the unit: {} -> {}",
                        last as u16 + 1,
                        p as u16 + 1
                    );
                    last = p;
                }
            }
        }
        Cmd::Rename { slot, name } => {
            let mut d = open(cli.trace)?;
            let name =
                kindling_core::preset::clean_name(&name, kindling_core::preset::PRESET_NAME_LEN);
            editor::rename_preset(&mut d, slot - 1, &name).map_err(e)?;
            println!("preset {slot} renamed to '{name}'");
        }
        Cmd::Clear { slot, yes } => {
            let mut d = open(cli.trace)?;
            let old = editor::load_preset_quiet(&mut d, slot - 1).map_err(e)?;
            println!(
                "preset {slot}: {} -> Empty (all settings at default, all blocks off, no cab IR)",
                old.name
            );
            if !yes {
                println!("dry run: nothing written. Add --yes to clear.");
                return Ok(());
            }
            editor::write_preset(&mut d, slot - 1, &Preset::empty()).map_err(e)?;
            println!("preset {slot} cleared");
        }
        Cmd::Swap { a, b } => {
            let mut d = open(cli.trace)?;
            editor::swap_presets(&mut d, a - 1, b - 1).map_err(e)?;
            println!("swapped presets {a} and {b}");
        }
        Cmd::ExportPreset { slot, file } => {
            let f = backup::read_preset(&mut open(cli.trace)?, slot as u16 - 1).map_err(e)?;
            std::fs::write(&file, f.to_text()).map_err(|e| e.to_string())?;
            println!("wrote {}", file.display());
        }
        Cmd::ImportPreset { file, slot, yes } => {
            let f = read_datafile(&file)?;
            let p = Preset::from_file(&f).ok_or("not a preset file (expected 4 segments)")?;
            let mut d = open(cli.trace)?;
            let old = editor::load_preset_quiet(&mut d, slot - 1).map_err(e)?;
            println!(
                "preset {slot}: {} -> {} (cab {})",
                old.name, p.name, p.cab_name
            );
            if !yes {
                println!("dry run: nothing written. Add --yes to import.");
                return Ok(());
            }
            editor::save_preset(&mut d, slot - 1, &p).map_err(e)?;
            println!("imported {} into preset {slot}", file.display());
        }
        Cmd::ExportCab { slot, file } => {
            let f = backup::read_user_cab(&mut open(cli.trace)?, slot - 1).map_err(e)?;
            std::fs::write(&file, f.to_text()).map_err(|e| e.to_string())?;
            println!("wrote {}", file.display());
        }
        Cmd::ImportCab { file, slot, yes } => {
            let c = kindling_core::preset::UserCab::from_file(&read_datafile(&file)?)
                .ok_or("not a cabinet file (expected 2 segments)")?;
            let mut d = open(cli.trace)?;
            let old = editor::load_user_cab(&mut d, slot - 1).map_err(e)?;
            println!("user cab {slot}: {} -> {}", old.name, c.name);
            if !yes {
                println!("dry run: nothing written. Add --yes to import.");
                return Ok(());
            }
            editor::save_user_cab(&mut d, slot - 1, &c).map_err(e)?;
            println!("imported {} into user cab {slot}", file.display());
        }
        Cmd::RestoreCab { file, slot } => {
            let b = Backup::read(File::open(&file).map_err(|e| e.to_string())?)?;
            let idx = slot - 1;
            let f = b
                .get(&format!("Atomic_Amplifire_{idx}.cab"))
                .ok_or("slot not in backup")?;
            if !f.segments.iter().all(|s| s.crc_ok()) {
                return Err("backup file fails its checksum".into());
            }
            let mut d = open(cli.trace)?;
            for (seg, data) in backup::CAB_SEGS.iter().zip(&f.segments) {
                d.write_segment(
                    *seg,
                    idx,
                    &kindling_core::protocol::words_to_bytes(&data.words),
                )
                .map_err(e)?;
            }
            println!("restored user slot {slot} from {}", file.display());
        }
        Cmd::ImportIr {
            file,
            slot,
            name,
            dry_run,
        } => {
            let (ir, rep) =
                kindling_core::ir::import_audio(&std::fs::read(&file).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            println!(
                "{}: {} Hz, {} ch, {} samples{}{}",
                file.display(),
                rep.source_rate,
                rep.source_channels,
                rep.source_len,
                if rep.resampled {
                    " → resampled to 48000 Hz"
                } else {
                    ""
                },
                if rep.truncated > 0 {
                    format!(", {} samples cut to fit 1024", rep.truncated)
                } else {
                    String::new()
                },
            );
            let name = name.unwrap_or_else(|| {
                file.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
            let name: String = name
                .chars()
                .filter(|c| c.is_ascii() && !c.is_ascii_control())
                .take(15)
                .collect();
            let mut nw: Vec<u32> = name.chars().map(|c| c as u32).collect();
            nw.resize(Seg::UserCabName.size() / 4, 0);
            if dry_run {
                println!("dry run: would write '{name}' to user slot {slot}");
                return Ok(());
            }
            let mut d = open(cli.trace)?;
            let idx = slot - 1;
            d.write_segment(
                Seg::UserCabIr,
                idx,
                &kindling_core::protocol::words_to_bytes(&ir.to_words()),
            )
            .map_err(e)?;
            d.write_segment(
                Seg::UserCabName,
                idx,
                &kindling_core::protocol::words_to_bytes(&nw),
            )
            .map_err(e)?;
            let back = d.read_segment(Seg::UserCabIr, idx).map_err(e)?;
            if kindling_core::protocol::bytes_to_words(&back) != ir.to_words() {
                return Err("read-back of the IR does not match what was written".into());
            }
            println!("wrote '{name}' to user slot {slot}, read back OK");
        }
    }
    Ok(())
}

/// Time read-only operations and print median time per operation and per USB round trip.
fn bench<T: kindling_core::protocol::Transport>(
    d: &mut Device<T>,
) -> kindling_core::protocol::Result<()> {
    use std::time::Instant;
    fn report(label: &str, times: &mut [f64], round_trips: f64) {
        times.sort_by(f64::total_cmp);
        let med = times[times.len() / 2];
        println!(
            "  {label:28} n={:3}  median {:7.1} ms  min {:7.1}  max {:7.1}  per round trip {:5.1} ms",
            times.len(),
            med,
            times[0],
            times[times.len() - 1],
            med / round_trips
        );
    }
    d.ping()?;
    let mut t = Vec::new();
    for _ in 0..50 {
        let s = Instant::now();
        d.ping()?;
        t.push(s.elapsed().as_secs_f64() * 1e3);
    }
    report("ping (B4)", &mut t, 1.0);
    // Segment read = request + one round trip per 62-byte chunk + end.
    let rt = |bytes: usize| (bytes.div_ceil(62) + 2) as f64;
    let mut t = Vec::new();
    let mut size = 0;
    for slot in 0..20 {
        let s = Instant::now();
        size = d.read_segment(Seg::PresetName, slot)?.len();
        t.push(s.elapsed().as_secs_f64() * 1e3);
    }
    report("preset name (68 B)", &mut t, rt(size));
    let mut t = Vec::new();
    for slot in 0..3 {
        let s = Instant::now();
        size = d.read_segment(Seg::PresetParams, slot)?.len();
        t.push(s.elapsed().as_secs_f64() * 1e3);
    }
    report("preset settings (4 KB)", &mut t, rt(size));
    let s = Instant::now();
    size = d.read_segment(Seg::PresetCabIr, 0)?.len();
    report(
        "preset cab IR (8 KB)",
        &mut [s.elapsed().as_secs_f64() * 1e3],
        rt(size),
    );
    Ok(())
}

/// Read a .pre / .cab file and check its checksums.
fn read_datafile(path: &std::path::Path) -> Result<kindling_core::datafile::DataFile, String> {
    let t = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let f = kindling_core::datafile::DataFile::parse(&t)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if !f.segments.iter().all(|s| s.crc_ok()) {
        return Err(format!(
            "{}: checksum mismatch, file is damaged",
            path.display()
        ));
    }
    Ok(f)
}

/// Parse "all", "5", "1-10,13" (1-based) into 0-based slot numbers.
fn slots(s: &str, count: u16) -> Result<Vec<u16>, String> {
    if s.trim().eq_ignore_ascii_case("all") {
        return Ok((0..count).collect());
    }
    let mut out = Vec::new();
    for part in s.split(',') {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        let p = |x: &str| {
            x.trim()
                .parse::<u16>()
                .ok()
                .filter(|v| (1..=count).contains(v))
                .ok_or(format!("bad slot '{x}' (1-{count})"))
        };
        let (a, b) = (p(a)?, p(b)?);
        if a > b {
            return Err(format!("bad range '{part}'"));
        }
        out.extend((a..=b).map(|v| v - 1));
    }
    out.sort();
    out.dedup();
    Ok(out)
}

fn print_params(values: &[(u32, f32)], scope: params::Scope) {
    let mut rows: Vec<(u32, u32, String, String)> = values
        .iter()
        .map(|&(id, v)| match params::by_id(scope, id) {
            Some(p) => (p.group, p.index, p.name.trim().to_string(), p.format(v)),
            None => (999, id, format!("id {id}"), v.to_string()),
        })
        .collect();
    rows.sort_by_key(|r| (r.0, r.1));
    let mut last = u32::MAX;
    for (g, _, name, v) in rows {
        if g != last {
            println!(
                "{}",
                if g == 999 {
                    "Unknown"
                } else {
                    params::group_name(g)
                }
            );
            last = g;
        }
        println!("  {name:16} {v}");
    }
}

fn all_segs() -> Vec<Seg> {
    use Seg::*;
    vec![
        Globals,
        PresetName,
        PresetParams,
        AmpName,
        AmpData,
        AmpIr,
        AmpExtra,
        PresetCabName,
        PresetCabIr,
        UserCabName,
        UserCabIr,
        CurrentCabName,
        CurrentCabIr,
    ]
}
