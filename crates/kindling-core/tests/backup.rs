use std::io::Read;

use kindling_core::datafile::DataFile;
use kindling_core::preset::Preset;

// These tests use Atomic's factory preset set, which is not in git (third-party content).
// Put `AF Final Prod Backup 12-2-16.abu` from `oldapp/AF-Final-Prod-Backup-12-2-16.zip`
// at `tests/data/backup-2016.abu` to run them; without it they pass without checking.

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/backup-2016.abu");

/// Skip the calling test when the factory set is not present.
macro_rules! need_data {
    () => {
        if !std::path::Path::new(DATA).exists() {
            eprintln!("skipped: {DATA} not present");
            return;
        }
    };
}

fn entries() -> Vec<(String, String)> {
    let f = std::fs::File::open(DATA).unwrap();
    let mut z = zip::ZipArchive::new(f).unwrap();
    (0..z.len())
        .map(|i| {
            let mut e = z.by_index(i).unwrap();
            let mut s = String::new();
            e.read_to_string(&mut s).unwrap();
            (e.name().unwrap().to_string(), s)
        })
        .collect()
}

#[test]
fn every_file_round_trips_byte_exact() {
    need_data!();
    let all = entries();
    assert_eq!(all.len(), 161);
    for (name, text) in &all {
        let f = DataFile::parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(&f.to_text(), text, "{name}");
        assert!(
            f.segments.iter().all(|s| s.crc_ok()),
            "{name}: checksum mismatch"
        );
    }
}

#[test]
fn preset_zero_decodes() {
    need_data!();
    let (_, text) = entries()
        .into_iter()
        .find(|(n, _)| n == "Atomic_Amplifire_0.pre")
        .unwrap();
    let p = Preset::from_file(&DataFile::parse(&text).unwrap()).unwrap();
    assert_eq!(p.name, "Hot Rod Brit");
    assert_eq!(p.cab_name, "Freedman HBE");
    assert_eq!((p.cab_ir.left.len(), p.cab_ir.right.len()), (1024, 1024));
    assert_eq!(p.params[0], (0, 669.0));
}

#[test]
fn restore_check_accepts_valid_parts_and_flags_problems() {
    need_data!();
    use kindling_core::backup::{Backup, RestoreIssue, RestoreParts, check_restore};
    let f = std::fs::File::open(DATA).unwrap();
    let b = Backup::read(f).unwrap();
    let all = RestoreParts {
        presets: (0..128).collect(),
        cabs: (0..32).collect(),
        globals: false,
    };
    assert!(check_restore(&b, &all, None).is_empty());

    // Globals from the 2016 unit lack ids 108-110 that an AmpliFire 6 stores.
    let af6: Vec<u32> = (0..=110).filter(|&i| i != 4 && i != 28).collect();
    let g = RestoreParts {
        globals: true,
        ..Default::default()
    };
    assert!(matches!(
        check_restore(&b, &g, Some(&af6))[..],
        [RestoreIssue::ForeignGlobals { .. }]
    ));

    let missing = RestoreParts {
        presets: vec![200],
        ..Default::default()
    };
    assert!(matches!(
        check_restore(&b, &missing, None)[..],
        [RestoreIssue::Missing(_)]
    ));
}

#[test]
fn presets_and_cabs_rebuild_exactly() {
    need_data!();
    use kindling_core::preset::{Preset, UserCab};
    for (name, text) in entries() {
        let f = DataFile::parse(&text).unwrap();
        let idx: u16 = name
            .trim_start_matches("Atomic_Amplifire_")
            .split('.')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        if name.ends_with(".pre") {
            let p = Preset::from_file(&f).unwrap();
            assert_eq!(p.to_file(idx), f, "{name}");
        } else if name.ends_with(".cab") {
            let c = UserCab::from_file(&f).unwrap();
            assert_eq!(c.to_file(idx), f, "{name}");
        }
    }
}

#[test]
fn preset_set_updates_and_appends() {
    need_data!();
    use kindling_core::preset::Preset;
    let (_, text) = entries()
        .into_iter()
        .find(|(n, _)| n == "Atomic_Amplifire_0.pre")
        .unwrap();
    let mut p = Preset::from_file(&DataFile::parse(&text).unwrap()).unwrap();
    let n = p.params.len();
    p.set(2, 0.75);
    assert_eq!((p.get(2), p.params.len()), (Some(0.75), n));
    p.set(9999, 1.0);
    assert_eq!(p.params.len(), n + 1);
    let w = p.params_words();
    assert_eq!(w.len(), 1024);
    assert_eq!(&w[2 * n..2 * n + 2], &[9999, 1.0f32.to_bits()]);
    assert_eq!(&w[2 * n + 2..2 * n + 4], &[0xffff_ffff, 0]);
}

#[test]
fn empty_preset_is_clean() {
    use kindling_core::blocks::{AMP, BLOCKS};
    use kindling_core::preset::{Preset, is_empty_name};
    let p = Preset::empty();
    assert!(is_empty_name(&p.name) && is_empty_name(" EMPTY ") && !is_empty_name("Empty Room"));
    assert_eq!(p.params.len(), 273);
    for b in BLOCKS.iter().chain([&AMP]) {
        assert!(!b.is_on(&p), "{} should be off", b.code);
    }
    // Round-trips through the file format.
    let f = p.to_file(5);
    assert!(f.segments.iter().all(|s| s.crc_ok()));
    assert_eq!(Preset::from_file(&f).unwrap(), p);
}
