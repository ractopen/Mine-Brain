//! Named mining profiles (`MineAll` vs `MineValuable`) and resource counterpart value scoring.

use crate::blocks::{is_air_like, is_liquid, is_unbreakable};
use mb_protocol::types::clean_block_name;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MineMode {
    MineAll,
    MineValuable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MineProfile {
    pub name: String,
    pub mode: MineMode,
    pub extra_targets: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceCounterpart {
    pub resource: &'static str,
    pub units: u32,
    pub is_storage_block: bool,
}

/// Normalizes `mine-a`..`mine-z`, `mine-1`..`mine-z`, and custom `[a-z0-9_-]` profile names.
/// Rejects empty strings, whitespace, or unsupported characters.
pub fn normalize_profile_name(raw: &str) -> Option<String> {
    let ok = !raw.is_empty()
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && raw.bytes().any(|b| b.is_ascii_alphanumeric());
    ok.then(|| raw.to_ascii_lowercase())
}

impl MineProfile {
    pub fn new(name: impl Into<String>, mode: MineMode) -> Self {
        let raw = name.into();
        let name = normalize_profile_name(&raw).unwrap_or(raw);
        Self {
            name,
            mode,
            extra_targets: Vec::new(),
        }
    }

    pub fn matches_block(&self, raw_block: &str) -> bool {
        let b = clean_block_name(raw_block);
        if is_air_like(b) || is_liquid(b) || is_unbreakable(b) {
            return false;
        }
        match self.mode {
            MineMode::MineAll => true,
            MineMode::MineValuable => {
                is_valuable_block(b) || self.extra_targets.iter().any(|t| clean_block_name(t) == b)
            }
        }
    }
}

/// Maps compressed storage blocks and raw ores to their underlying resource counterpart.
pub fn resource_counterpart(raw_block: &str) -> Option<ResourceCounterpart> {
    let (resource, units, is_storage_block) = match clean_block_name(raw_block) {
        "netherite_block" => ("netherite_ingot", 9, true),
        "diamond_block" => ("diamond", 9, true),
        "emerald_block" => ("emerald", 9, true),
        "gold_block" => ("gold_ingot", 9, true),
        "iron_block" => ("iron_ingot", 9, true),
        "raw_iron_block" => ("raw_iron", 9, true),
        "raw_gold_block" => ("raw_gold", 9, true),
        "raw_copper_block" => ("raw_copper", 9, true),
        "coal_block" => ("coal", 9, true),
        "redstone_block" => ("redstone", 9, true),
        "lapis_block" => ("lapis_lazuli", 9, true),
        "copper_block" => ("copper_ingot", 9, true),
        "hay_block" => ("wheat", 9, true),
        "bone_block" => ("bone_meal", 9, true),
        "dried_kelp_block" => ("dried_kelp", 9, true),
        "slime_block" => ("slime_ball", 9, true),
        "honey_block" => ("honey_bottle", 4, true),
        "melon" => ("melon_slice", 5, true),
        "ancient_debris" => ("netherite_scrap", 1, false),
        "diamond_ore" | "deepslate_diamond_ore" => ("diamond", 1, false),
        "emerald_ore" | "deepslate_emerald_ore" => ("emerald", 1, false),
        "gold_ore" | "deepslate_gold_ore" => ("raw_gold", 1, false),
        "nether_gold_ore" => ("gold_nugget", 4, false),
        "iron_ore" | "deepslate_iron_ore" => ("raw_iron", 1, false),
        "coal_ore" | "deepslate_coal_ore" => ("coal", 1, false),
        "lapis_ore" | "deepslate_lapis_ore" => ("lapis_lazuli", 6, false),
        "redstone_ore" | "deepslate_redstone_ore" => ("redstone", 4, false),
        "copper_ore" | "deepslate_copper_ore" => ("raw_copper", 3, false),
        "nether_quartz_ore" => ("quartz", 1, false),
        "gilded_blackstone" => ("gold_nugget", 3, false),
        _ => return None,
    };
    Some(ResourceCounterpart {
        resource,
        units,
        is_storage_block,
    })
}

/// Scores valuable storage blocks, raw ores, and single resource units; returns `0` for filler.
pub fn block_value_score(raw_block: &str) -> u32 {
    match clean_block_name(raw_block) {
        "netherite_block" => 10_000,
        "diamond_block" => 4_500,
        "emerald_block" => 3_600,
        "gold_block" => 2_700,
        "raw_gold_block" => 2_200,
        "iron_block" => 1_800,
        "raw_iron_block" => 1_500,
        "netherite_ingot" => 1_100,
        "ancient_debris" => 1_000,
        "netherite_scrap" | "lapis_block" => 900,
        "redstone_block" => 720,
        "copper_block" => 630,
        "raw_copper_block" | "coal_block" => 540,
        "diamond_ore" | "deepslate_diamond_ore" => 500,
        "diamond" | "slime_block" => 450,
        "emerald_ore" | "deepslate_emerald_ore" => 400,
        "emerald" | "honey_block" => 360,
        "gold_ingot" | "lapis_ore" | "deepslate_lapis_ore" => 300,
        "hay_block" => 270,
        "gold_ore" | "deepslate_gold_ore" => 240,
        "raw_gold" => 220,
        "iron_ingot" | "redstone_ore" | "deepslate_redstone_ore" => 200,
        "bone_block" | "dried_kelp_block" => 180,
        "iron_ore" | "deepslate_iron_ore" => 160,
        "raw_iron" | "melon" => 150,
        "nether_gold_ore" | "gilded_blackstone" | "copper_ore" | "deepslate_copper_ore" => 120,
        "lapis_lazuli" | "nether_quartz_ore" | "honey_bottle" => 80,
        "copper_ingot" | "quartz" => 70,
        "coal_ore" | "deepslate_coal_ore" | "redstone" => 60,
        "raw_copper" => 55,
        "coal" | "slime_ball" => 50,
        "gold_nugget" | "wheat" | "melon_slice" => 30,
        "bone_meal" | "dried_kelp" => 20,
        _ => 0,
    }
}

pub fn is_valuable_block(raw_block: &str) -> bool {
    block_value_score(raw_block) > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_named_and_custom_profiles_and_rejects_invalid() {
        for name in ["mine-a", "mine-z", "mine-1", "mine-9", "Mine-A", "vein_01"] {
            assert_eq!(
                normalize_profile_name(name).as_deref(),
                Some(name.to_ascii_lowercase().as_str())
            );
        }
        for bad in [
            "", " ", "mine a", " mine-a", "mine-a ", "mine/a", "---", "_",
        ] {
            assert_eq!(normalize_profile_name(bad), None);
        }
    }

    #[test]
    fn mine_all_vs_mine_valuable_and_extra_targets() {
        let all = MineProfile::new("mine-a", MineMode::MineAll);
        assert!(all.matches_block("minecraft:stone"));
        assert!(all.matches_block("minecraft:diamond_ore[lit=false]"));
        assert!(!all.matches_block("minecraft:air"));
        assert!(!all.matches_block("minecraft:water[level=0]"));
        assert!(!all.matches_block("minecraft:bedrock"));

        let mut val = MineProfile::new("mine-1", MineMode::MineValuable);
        assert!(!val.matches_block("minecraft:stone"));
        assert!(!val.matches_block("minecraft:netherrack"));
        assert!(val.matches_block("minecraft:deepslate_diamond_ore"));
        assert!(val.matches_block("minecraft:hay_block"));
        assert!(!val.matches_block("minecraft:obsidian"));
        val.extra_targets.push("minecraft:obsidian".into());
        assert!(val.matches_block("obsidian"));
    }

    #[test]
    fn counterpart_and_value_rankings_hold() {
        for (blk, res, units, storage) in [
            ("minecraft:diamond_block", "diamond", 9, true),
            ("minecraft:deepslate_iron_ore", "raw_iron", 1, false),
            ("honey_block", "honey_bottle", 4, true),
            ("melon", "melon_slice", 5, true),
        ] {
            let cp = resource_counterpart(blk);
            assert_eq!(
                cp.map(|c| (c.resource, c.units, c.is_storage_block)),
                Some((res, units, storage))
            );
        }
        for (hi, lo) in [
            ("diamond_block", "diamond_ore"),
            ("iron_block", "raw_iron_block"),
            ("raw_iron_block", "iron_ore"),
            ("gold_block", "raw_gold_block"),
            ("raw_gold_block", "gold_ore"),
            ("coal_block", "coal_ore"),
            ("hay_block", "wheat"),
        ] {
            assert!(block_value_score(hi) > block_value_score(lo));
        }
        for filler in ["stone", "netherrack", "dirt"] {
            assert_eq!(block_value_score(filler), 0);
            assert!(!is_valuable_block(filler));
        }
        assert!(is_valuable_block("ancient_debris"));
    }
}
