//! Effect blocks and signal-chain layout, from the manual and the parameter map.

use crate::params::{self, Param, Scope};
use crate::preset::Preset;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Block {
    /// Short code shown in the chain, as in the original editor.
    pub code: &'static str,
    pub name: &'static str,
    /// Parameter group in the parameter map.
    pub group: u32,
    /// Name of the on/off parameter within the group.
    pub enable: &'static str,
    /// Name of the PRE/POST parameter, if the block can move.
    pub insert: Option<&'static str>,
    /// Where the block sits when it cannot move.
    pub fixed: Side,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Pre,
    Amp,
    Post,
}

const fn b(
    code: &'static str,
    name: &'static str,
    group: u32,
    enable: &'static str,
    insert: Option<&'static str>,
    fixed: Side,
) -> Block {
    Block {
        code,
        name,
        group,
        enable,
        insert,
        fixed,
    }
}

/// In signal order within each side (manual, "Effects and signal chain").
pub const BLOCKS: &[Block] = &[
    b("GTE", "Noise gate", 10, "Gate", None, Side::Pre),
    b("CMP", "Compressor", 11, "Enable", Some("Insert"), Side::Pre),
    b("PRE", "Pre EQ", 16, "Enable", None, Side::Pre),
    b("WAH", "Wah", 13, "Enable", None, Side::Pre),
    b("VOL", "Volume", 14, "Volume", Some("Vol Insrt"), Side::Pre),
    b("BST", "Boost", 3, "Enable", Some("Insert"), Side::Pre),
    b(
        "GEQ",
        "Graphic EQ",
        15,
        "Enable",
        Some("Insert"),
        Side::Post,
    ),
    b(
        "PQ1",
        "Parametric EQ 1",
        17,
        "Enable",
        Some("Insert"),
        Side::Post,
    ),
    b(
        "PQ2",
        "Parametric EQ 2",
        18,
        "Enable",
        Some("Insert"),
        Side::Post,
    ),
    b(
        "PQ3",
        "Parametric EQ 3",
        19,
        "Enable",
        Some("Insert"),
        Side::Post,
    ),
    b("CHO", "Chorus", 6, "Enable", Some("Insert"), Side::Post),
    b("FLA", "Flanger", 7, "Enable", Some("Insert"), Side::Post),
    b("PHA", "Phaser", 8, "Enable", Some("Insert"), Side::Post),
    b(
        "TRE",
        "Tremolo / panner",
        9,
        "Enable",
        Some("Insert"),
        Side::Post,
    ),
    b(
        "PSH",
        "Pitchshifter",
        23,
        "Enable",
        Some("Insert"),
        Side::Post,
    ),
    b("ECO", "Echo", 4, "Enable", Some("Insert"), Side::Post),
    b("RVB", "Reverb", 5, "Enable", None, Side::Post),
    b("LOP", "FX loop", 12, "Enable", Some("Insert"), Side::Post),
];

pub const AMP: Block = b("AMP", "Amp", 1, "Enable", None, Side::Amp);
/// The cabinet has no per-preset on/off (cabinet output is global); "Cabinet" = NONE (-3) means off.
pub const CAB: Block = b("CAB", "Cabinet", 2, "Cabinet", None, Side::Amp);

impl Block {
    pub fn param(&self, name: &str) -> Option<&'static Param> {
        params::all()
            .iter()
            .find(|p| p.group == self.group && p.scope == Scope::Preset && p.name.trim() == name)
    }

    pub fn enable_param(&self) -> Option<&'static Param> {
        self.param(self.enable)
    }

    pub fn is_on(&self, p: &Preset) -> bool {
        let v = value(p, self.enable_param());
        if self.code == "CAB" {
            v > -2.5
        } else {
            v >= 0.5
        }
    }

    /// PRE or POST for this preset. Volume's "AMP" position counts as PRE; the loop's
    /// "WITH POST-FX" and "AT OUTPUT" count as POST.
    pub fn side(&self, p: &Preset) -> Side {
        let Some(ins) = self.insert.and_then(|n| self.param(n)) else {
            return self.fixed;
        };
        match ins.format(value(p, Some(ins))).as_str() {
            "POST" | "WITH POST-FX" | "AT OUTPUT" => Side::Post,
            _ => Side::Pre,
        }
    }

    /// Value of the Insert parameter (index into its labels), if the block has one.
    pub fn insert_index(&self, p: &Preset) -> Option<usize> {
        let ins = self.insert.and_then(|n| self.param(n))?;
        Some((value(p, Some(ins)) as f64 - ins.min).round().max(0.0) as usize)
    }

    /// How the block can be moved by dragging.
    pub fn mobility(&self) -> Mobility {
        match self.code {
            "BST" => Mobility::WithinPre,
            "LOP" => Mobility::Anywhere,
            _ if self.insert.is_some() => Mobility::PrePost,
            _ => Mobility::Fixed,
        }
    }

    /// The preset-scope parameters shown when editing this block.
    pub fn params(&self) -> Vec<&'static Param> {
        params::all()
            .iter()
            .filter(|p| p.group == self.group && p.scope == Scope::Preset)
            .collect()
    }
}

/// Stored value of `param` in `p`, or its default.
pub fn value(p: &Preset, param: Option<&Param>) -> f32 {
    param
        .map(|q| q.id.and_then(|id| p.get(id)).unwrap_or(q.default as f32))
        .unwrap_or(0.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mobility {
    /// Fixed place.
    Fixed,
    /// PRE or POST (place within each is fixed).
    PrePost,
    /// Boost: before the effects, between effects and EQ, or after the EQ (PRE only).
    WithinPre,
    /// FX loop: at input, with PRE effects, before amp, with POST effects, at output.
    Anywhere,
}

/// Modulation / time effects ("FX" in Boost's position names).
pub const FX: &[&str] = &["CHO", "FLA", "PHA", "TRE", "PSH", "ECO"];
/// Equalisers ("EQ" in Boost's position names).
pub const EQ: &[&str] = &["GEQ", "PQ1", "PQ2", "PQ3"];

fn find(code: &str) -> Block {
    *BLOCKS.iter().find(|b| b.code == code).expect("block")
}

/// The chain for a preset: PRE blocks, then AMP and CAB, then POST blocks, in signal order.
/// Boost sits before, between or after the PRE effects and EQs per its Insert setting; the
/// FX loop at one of its five positions.
pub fn chain(p: &Preset) -> (Vec<Block>, Vec<Block>) {
    let on_side = |side: Side, codes: &[&str]| -> Vec<Block> {
        BLOCKS
            .iter()
            .filter(|b| codes.contains(&b.code) && b.side(p) == side)
            .copied()
            .collect()
    };
    let head: Vec<Block> = BLOCKS
        .iter()
        .filter(|b| ["GTE", "CMP", "PRE", "WAH", "VOL"].contains(&b.code) && b.side(p) == Side::Pre)
        .copied()
        .collect();
    let (fx, eq) = (on_side(Side::Pre, FX), on_side(Side::Pre, EQ));
    let bst = vec![find("BST")];
    let mut pre: Vec<Block> = head;
    match find("BST").insert_index(p).unwrap_or(0) {
        1 => pre.extend([fx, bst, eq].concat()),
        2 => pre.extend([fx, eq, bst].concat()),
        _ => pre.extend([bst, fx, eq].concat()),
    }
    let mut post: Vec<Block> = BLOCKS
        .iter()
        .filter(|b| b.code != "LOP" && b.code != "BST" && b.side(p) == Side::Post)
        .copied()
        .collect();
    let lop = find("LOP");
    match lop.insert_index(p).unwrap_or(3) {
        0 => pre.insert(0, lop),
        1 => {
            // With the PRE effects: after the last PRE FX block, else before BOOST's group end.
            let at = pre
                .iter()
                .rposition(|b| FX.contains(&b.code))
                .map(|i| i + 1)
                .unwrap_or(pre.len());
            pre.insert(at, lop);
        }
        2 => pre.push(lop),
        3 => {
            let at = post
                .iter()
                .rposition(|b| FX.contains(&b.code))
                .map(|i| i + 1)
                .unwrap_or(post.len().saturating_sub(1));
            post.insert(at, lop);
        }
        _ => post.push(lop),
    }
    (pre, post)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boost_and_loop_positions() {
        let mut p = Preset {
            name: String::new(),
            params: vec![],
            cab_ir: crate::ir::CabIr::identity(),
            cab_name: String::new(),
        };
        let set = |p: &mut Preset, code: &str, name: &str, v: f32| {
            let id = find(code).param(name).unwrap().id.unwrap();
            p.set(id, v);
        };
        set(&mut p, "CHO", "Insert", 0.0); // chorus PRE
        set(&mut p, "GEQ", "Insert", 0.0); // graphic EQ PRE
        let codes = |v: &[Block]| v.iter().map(|b| b.code).collect::<Vec<_>>();
        for (boost, want) in [
            (0.0, ["BST", "CHO", "GEQ"]),
            (1.0, ["CHO", "BST", "GEQ"]),
            (2.0, ["CHO", "GEQ", "BST"]),
        ] {
            set(&mut p, "BST", "Insert", boost);
            let (pre, _) = chain(&p);
            let c: Vec<_> = codes(&pre)
                .into_iter()
                .filter(|c| want.contains(c))
                .collect();
            assert_eq!(c, want, "boost {boost}");
        }
        set(&mut p, "LOP", "Insert", 0.0);
        assert_eq!(chain(&p).0[0].code, "LOP");
        set(&mut p, "LOP", "Insert", 4.0);
        assert_eq!(chain(&p).1.last().unwrap().code, "LOP");
        assert_eq!(find("LOP").side(&p), Side::Post);
    }

    #[test]
    fn every_block_has_its_parameters() {
        for b in BLOCKS.iter().chain([&AMP, &CAB]) {
            assert!(b.enable_param().is_some(), "{} enable", b.code);
            if let Some(i) = b.insert {
                assert!(b.param(i).is_some(), "{} insert", b.code);
            }
            assert!(!b.params().is_empty(), "{} params", b.code);
        }
    }
}
