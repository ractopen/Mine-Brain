use mb_core::types::InventorySlot;
use mb_pathfinder::{
    MiningPolicy, MoveConfig, MoveKind, PathError, PathGrid, SearchConfig, find_path,
};
use mb_rules::load_rules;

fn pick(item: &str) -> Vec<InventorySlot> {
    vec![InventorySlot {
        slot: 0,
        item: item.into(),
        count: 1,
        damage: 0,
        remaining_durability: None,
        enchantments: vec![],
    }]
}

fn mining_cfg(item: &str) -> SearchConfig {
    let rules = load_rules("26.3").expect("rules");
    SearchConfig {
        moves: MoveConfig {
            mining: Some(MiningPolicy::new(rules, pick(item))),
            ..MoveConfig::default()
        },
        ..SearchConfig::default()
    }
}

/// Floor with a solid wall (named `block`) spanning the full width at x = 10..=19.
fn walled(block: &str) -> PathGrid {
    let mut g = PathGrid::new();
    g.fill((-2, 63, -2), (40, 63, 8));
    g.fill_named((10, 64, -2), (19, 66, 8), block);
    g
}

#[test]
fn no_path_through_wall_without_mining() {
    let g = walled("stone");
    let r = find_path(&g, (0, 64, 3), (25, 64, 3), &SearchConfig::default());
    assert_eq!(r.err(), Some(PathError::NoPath));
}

#[test]
fn tunnels_through_stone_with_a_wooden_pickaxe() {
    let g = walled("stone");
    let p = find_path(&g, (0, 64, 3), (25, 64, 3), &mining_cfg("wooden_pickaxe")).expect("path");
    assert_eq!(
        p.steps.iter().filter(|s| s.kind == MoveKind::Mine).count(),
        10
    );
    assert_eq!(p.blocks_mined(), 20); // feet + head level for each of the 10 columns
    assert_eq!(p.blocks_placed(), 0);
}

#[test]
fn better_pickaxe_makes_tunnels_cheaper() {
    let g = walled("stone");
    let wood = find_path(&g, (0, 64, 3), (25, 64, 3), &mining_cfg("wooden_pickaxe")).expect("wood");
    let iron = find_path(&g, (0, 64, 3), (25, 64, 3), &mining_cfg("iron_pickaxe")).expect("iron");
    assert!(
        iron.cost < wood.cost,
        "iron {} vs wood {}",
        iron.cost,
        wood.cost
    );
}

#[test]
fn harvest_laws_block_illegal_mining() {
    // Diamond ore needs an iron pickaxe; a stone pickaxe must not path through it.
    let g = walled("diamond_ore");
    let r = find_path(&g, (0, 64, 3), (25, 64, 3), &mining_cfg("stone_pickaxe"));
    assert_eq!(r.err(), Some(PathError::NoPath));
    let ok = find_path(&g, (0, 64, 3), (25, 64, 3), &mining_cfg("iron_pickaxe"));
    assert!(ok.is_ok());
}

#[test]
fn bedrock_is_never_mined() {
    let g = walled("bedrock");
    let r = find_path(&g, (0, 64, 3), (25, 64, 3), &mining_cfg("diamond_pickaxe"));
    assert_eq!(r.err(), Some(PathError::NoPath));
}

#[test]
fn refuses_to_mine_next_to_lava() {
    let mut g = walled("stone");
    for z in -2..=8 {
        g.clear((15, 66, z));
        g.set_hazard((15, 66, z)); // lava directly above the head-level block
    }
    let r = find_path(&g, (0, 64, 3), (25, 64, 3), &mining_cfg("iron_pickaxe"));
    assert_eq!(r.err(), Some(PathError::NoPath));
}

#[test]
fn pillars_up_four_blocks() {
    let mut g = PathGrid::new();
    g.fill((-3, 63, -3), (3, 63, 3));
    let none = find_path(&g, (0, 64, 0), (0, 68, 0), &SearchConfig::default());
    assert_eq!(none.err(), Some(PathError::NoPath));

    let cfg = SearchConfig {
        moves: MoveConfig {
            pillar: true,
            ..MoveConfig::default()
        },
        ..SearchConfig::default()
    };
    let p = find_path(&g, (0, 64, 0), (0, 68, 0), &cfg).expect("path");
    assert_eq!(p.steps.len(), 4);
    assert!(p.steps.iter().all(|s| s.kind == MoveKind::Pillar));
    assert_eq!(p.blocks_placed(), 4);
}

#[test]
fn bridges_a_ten_block_chasm() {
    let mut g = PathGrid::new();
    g.fill((0, 63, 0), (3, 63, 0));
    g.fill((14, 63, 0), (17, 63, 0)); // chasm x = 4..=13 (10 blocks)
    let none = find_path(&g, (0, 64, 0), (17, 64, 0), &SearchConfig::default());
    assert_eq!(none.err(), Some(PathError::NoPath));

    let cfg = SearchConfig {
        moves: MoveConfig {
            bridge: true,
            ..MoveConfig::default()
        },
        ..SearchConfig::default()
    };
    let p = find_path(&g, (0, 64, 0), (17, 64, 0), &cfg).expect("path");
    assert!(p.blocks_placed() >= 7, "placed {}", p.blocks_placed());
    assert!(p.steps.iter().any(|s| s.kind == MoveKind::Bridge));
    assert_eq!(p.steps.last().map(|s| s.pos), Some((17, 64, 0)));
}
