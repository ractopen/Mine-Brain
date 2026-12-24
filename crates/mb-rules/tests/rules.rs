use mb_core::types::InventorySlot;
use mb_rules::{
    GameRules, SUPPORTED_VERSIONS, load_goap, load_rules, parse_goap, parse_rules, parse_version,
};

fn slot(item: &str) -> InventorySlot {
    InventorySlot {
        slot: 0,
        item: item.into(),
        count: 1,
        damage: 0,
        remaining_durability: None,
        enchantments: vec![],
    }
}

#[test]
fn every_supported_version_loads_and_validates() {
    for v in SUPPORTED_VERSIONS {
        let rules = load_rules(v).unwrap_or_else(|e| panic!("rules {v}: {e}"));
        assert_eq!(rules.mc_version, *v);
        let goap = load_goap(v).unwrap_or_else(|e| panic!("goap {v}: {e}"));
        assert_eq!(goap.mc_version, *v);
        assert!(!goap.actions.is_empty());
    }
}

#[test]
fn version_parsing_accepts_prefix_and_rejects_unknown() {
    assert_eq!(parse_version("mc-1.21.11").unwrap(), "1.21.11");
    assert_eq!(parse_version(" 26.3 ").unwrap(), "26.3");
    assert!(parse_version("1.8.9").is_err());
}

#[test]
fn harvest_tier_laws_hold() {
    for v in SUPPORTED_VERSIONS {
        let rules = load_rules(v).unwrap();
        assert!(rules.check_can_harvest("diamond_ore", &[]).is_err());
        assert!(
            rules
                .check_can_harvest("diamond_ore", &[slot("stone_pickaxe")])
                .is_err()
        );
        assert!(
            rules
                .check_can_harvest("diamond_ore", &[slot("iron_pickaxe")])
                .is_ok()
        );
        assert!(
            rules
                .check_can_harvest("minecraft:obsidian", &[slot("iron_pickaxe")])
                .is_err()
        );
        assert!(
            rules
                .check_can_harvest("obsidian", &[slot("diamond_pickaxe")])
                .is_ok()
        );
        // Unregulated blocks are always allowed.
        assert!(rules.check_can_harvest("dirt", &[]).is_ok());
    }
}

#[test]
fn malformed_packs_are_rejected() {
    assert!(parse_rules("{not json").is_err());
    assert!(parse_goap("{\"schema_version\":1,\"mc_version\":\"26.3\",\"actions\":[]}").is_err());
    let rules = load_rules("26.3").unwrap();
    let mut bad: GameRules = rules;
    bad.tool_tiers.clear();
    assert!(bad.validate().is_err());
}
