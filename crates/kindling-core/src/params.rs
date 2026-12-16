//! Parameter map, extracted from the original editor (version 6.2.0.1) by `tools/extract_params.py`.
//!
//! Every parameter has two numbers:
//! - `key`: what the live set-parameter command (`C7`) sends. Unique.
//! - `id`: where the value is stored, in the preset params segment or in the globals
//!   segment (see [`Scope`]). Preset and global ids overlap.
//!
//! Values are in device units (`min`..`max`); a list parameter's value picks
//! `labels[value - min]`.

use std::sync::OnceLock;

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Preset,
    Global,
    /// Editor-only controls with no stored value.
    #[serde(other)]
    None,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Param {
    pub key: u16,
    pub id: Option<u32>,
    pub name: String,
    /// 0 = list/int, 1 = float.
    pub kind: u32,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub labels: Vec<String>,
    /// "", "dB", "Hz", "s", "ratio", "bits", "deg".
    pub unit: String,
    pub group: u32,
    pub scope: Scope,
    /// Display = value × scale (e.g. 0..1 amp knobs show 0..10).
    pub display_scale: f64,
    pub step: f64,
    pub index: u32,
}

impl Param {
    /// Human-readable value: list label, or number with unit.
    pub fn format(&self, v: f32) -> String {
        if !self.labels.is_empty() {
            let i = (v as f64 - self.min).round();
            if i >= 0.0
                && let Some(l) = self.labels.get(i as usize)
            {
                return l.trim().to_string();
            }
        }
        if self.name == "Model"
            && let Some(m) = amp_model_name(v as i32)
        {
            return m.to_string();
        }
        if self.name == "Cabinet" && v as i32 == -4 {
            return "FROM PRESET".into(); // embedded IR; unverified, see notes/protocol.md
        }
        let d = v as f64 * self.display_scale;
        let num = format!("{:.2}", (d * 100.0).round() / 100.0)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string();
        let num = if num.is_empty() || num == "-0" {
            "0".to_string()
        } else {
            num
        };
        match self.display_unit() {
            "" => num,
            ":1" => format!("{num}:1"),
            "%" => format!("{num}%"),
            u => format!("{num} {u}"),
        }
    }

    /// Unit of the displayed value (after `display_scale`).
    pub fn display_unit(&self) -> &'static str {
        match (self.unit.as_str(), self.display_scale) {
            ("Hz", s) if s < 1.0 => "kHz",
            ("Hz", _) => "Hz",
            ("s", s) if s > 1.0 => "ms",
            ("s", _) => "s",
            ("ratio", s) if s > 1.0 => "%",
            ("dB", _) => "dB",
            (":1", _) => ":1",
            ("bits", _) => "bits",
            ("deg", _) => "°",
            ("cents", _) => "cents",
            _ => "",
        }
    }

    /// Parse user input: a list label (case-insensitive) or a display-unit number.
    pub fn parse(&self, s: &str) -> Option<f32> {
        let t = s.trim();
        if let Some(i) = self
            .labels
            .iter()
            .position(|l| l.trim().eq_ignore_ascii_case(t))
        {
            return Some((self.min + i as f64) as f32);
        }
        let v = t
            .trim_end_matches(self.display_unit())
            .trim_end_matches(':')
            .trim()
            .parse::<f64>()
            .ok()?
            / self.display_scale;
        (self.min..=self.max).contains(&v).then_some(v as f32)
    }
}

/// Amp model ids, from the `.amp` files embedded in the original editor.
pub fn amp_model_name(id: i32) -> Option<&'static str> {
    Some(match id {
        10 => "Plexi",
        12 => "Brit 800",
        13 => "Hot Brit",
        20 => "D Luxe",
        21 => "'59 Bman",
        23 => "US Clean",
        24 => "65 Clean",
        30 => "Top Boost",
        40 => "Rumble",
        41 => "Marc IV Lead",
        42 => "Marc IV EQ",
        43 => "Rumble Brite",
        668 => "Freedman BE",
        669 => "Freedman HBE",
        70 => "Kornfield",
        72 => "Recto",
        73 => "5051",
        74 => "SLO",
        80 => "Arkhan",
        90 => "SV Tee",
        990 => "Power EL34",
        991 => "Power 6L6",
        992 => "Power EL84",
        993 => "Power KT88",
        _ => return None,
    })
}

/// UI block names for [`Param::group`].
pub fn group_name(g: u32) -> &'static str {
    match g {
        1 => "Amp",
        2 => "Cabinet",
        3 => "Boost",
        4 => "Echo",
        5 => "Reverb",
        6 => "Chorus",
        7 => "Flanger",
        8 => "Phaser",
        9 => "Tremolo",
        10 => "Noise gate",
        11 => "Compressor",
        12 => "Loop & expression",
        13 => "Wah",
        14 => "Volume",
        15 => "Graphic EQ",
        16 => "Pre EQ",
        17 => "Parametric EQ 1",
        18 => "Parametric EQ 2",
        19 => "Parametric EQ 3",
        20 => "MIDI CC",
        21 => "Footswitches",
        22 => "Options",
        23 => "Pitchshifter",
        _ => "Other",
    }
}

pub fn all() -> &'static [Param] {
    static P: OnceLock<Vec<Param>> = OnceLock::new();
    P.get_or_init(|| {
        serde_json::from_str(include_str!("../data/params.json")).expect("params.json")
    })
}

pub fn by_key(key: u16) -> Option<&'static Param> {
    all().iter().find(|p| p.key == key)
}

/// The parameter stored under `id` in a preset or the globals.
pub fn by_id(scope: Scope, id: u32) -> Option<&'static Param> {
    all().iter().find(|p| p.scope == scope && p.id == Some(id))
}

/// Find by name, optionally "Group/Name" to disambiguate (e.g. "Amp/Level"). Case-insensitive.
pub fn find(name: &str) -> Vec<&'static Param> {
    let (g, n) = match name.split_once('/') {
        Some((g, n)) => (Some(g.trim()), n.trim()),
        None => (None, name.trim()),
    };
    all()
        .iter()
        .filter(|p| p.name.trim().eq_ignore_ascii_case(n))
        .filter(|p| g.is_none_or(|g| group_name(p.group).eq_ignore_ascii_case(g)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_loads_and_keys_are_unique() {
        let a = all();
        assert_eq!(a.len(), 387);
        let mut k: Vec<u16> = a.iter().map(|p| p.key).collect();
        k.sort();
        k.dedup();
        assert_eq!(k.len(), a.len());
    }

    #[test]
    fn known_entries() {
        let c = find("Contrast")[0];
        assert_eq!((c.key, c.id, c.scope), (148, Some(23), Scope::Global));
        assert_eq!(c.format(5.0), "LEVEL 5");
        let g = by_id(Scope::Preset, 2).unwrap();
        assert_eq!(g.name, "Gain");
        assert_eq!(g.format(0.68), "6.8");
        let m = find("Main Level")[0];
        assert_eq!(m.format(-3.0), "-3 dB");
        assert_eq!(find("Rolloff")[0].format(16000.0), "16 kHz");
        assert_eq!(find("Echo/1 Time")[0].format(0.177), "177 ms");
        assert_eq!(find("Boost/Drive")[0].format(0.8), "80%");
        assert_eq!(
            by_id(Scope::Preset, 0).unwrap().format(669.0),
            "Freedman HBE"
        );
        assert_eq!(find("Boost/Drive")[0].parse("80%"), Some(0.8));
        assert_eq!(find("Echo/1 Pan")[0].format(-0.5), "-0.5");
        assert_eq!(find("Echo/1 Pan")[0].format(-0.0001), "0");
        assert_eq!(m.parse("-3 dB"), Some(-3.0));
        assert_eq!(find("Main Mode")[0].parse("dual mono l"), Some(2.0));
        assert_eq!(find("Amp/Level").len(), 1);
    }

    #[test]
    fn ids_unique_within_scope() {
        for s in [Scope::Preset, Scope::Global] {
            let mut ids: Vec<u32> = all()
                .iter()
                .filter(|p| p.scope == s)
                .filter_map(|p| p.id)
                .collect();
            let n = ids.len();
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), n, "{s:?}");
        }
    }
}
