//! `horizon-mine-rs`: Modular, layered Rust Game-AI & automation core for Horizon (Minecraft 26.3).

pub mod actions;
pub mod ai;
pub mod core;

// Clean crate-root re-exports for ergonomic imports.
pub use actions::{baritone, craft, dragon_run, inventory, storage, tasks, tools};
pub use ai::{brain, combat, goap, task_engine};
pub use core::{ctl, memory, runlog, types};

#[cfg(test)]
mod tests {
    use crate::baritone::{BaritonePrefix, parse_locate_coords};
    use crate::combat::{CombatAction, decide_combat_action};
    use crate::dragon_run::{DragonPhase, detect_phase};
    use crate::memory::WorldMemory;
    use crate::tools::{
        estimate_task_seconds, format_eta, pick_best_tool_in_hotbar, should_craft_tool,
        should_sprint, should_sprint_jump, should_upgrade_to_iron, tool_type_for_block,
        tool_will_break_soon,
    };
    use crate::types::{
        BlockPos, InventorySlot, PlayerState, Preset, effective_durability, remaining_durability,
    };

    fn make_slot(slot: i32, item: &str, count: i32) -> InventorySlot {
        InventorySlot {
            slot,
            item: item.into(),
            count,
            damage: 0,
            remaining_durability: None,
            enchantments: vec![],
        }
    }

    fn base_state(dim: &str) -> PlayerState {
        PlayerState {
            health: 20.0,
            food: 20,
            pos: (0.0, 64.0, 0.0),
            block_pos: BlockPos { x: 0, y: 64, z: 0 },
            yaw: 0.0,
            pitch: 0.0,
            dimension: dim.into(),
            screen: "playing".into(),
            held: None,
            busy: None,
            time_of_day: 6000,
        }
    }

    #[test]
    fn baritone_prefix_and_locate_parser() {
        assert_eq!(BaritonePrefix::parse("/b"), BaritonePrefix::SlashB);
        assert_eq!(BaritonePrefix::parse("#"), BaritonePrefix::Hash);
        assert_eq!(
            BaritonePrefix::SlashB.format_command("mine 16 diamond_ore"),
            "/b mine 16 diamond_ore"
        );
        assert_eq!(
            BaritonePrefix::Hash.format_command("goto 10 64 -20"),
            "#goto 10 64 -20"
        );

        assert_eq!(
            parse_locate_coords(
                "The nearest minecraft:fortress is at [128, ~, -352] (412 blocks away)"
            ),
            Some((128, None, -352))
        );
        assert_eq!(
            parse_locate_coords("The nearest minecraft:stronghold is at [-944, 34, 1120]"),
            Some((-944, Some(34), 1120))
        );
        assert_eq!(parse_locate_coords("Could not find structure"), None);
    }

    #[test]
    fn tactical_combat_decision_crit_vs_block_vs_avoid() {
        // Armed + armored + healthy 1v1 against zombie -> CritFight
        assert_eq!(
            decide_combat_action("zombie", 20.0, true, 3, 1, true),
            CombatAction::CritFight
        );
        // Unarmed + healthy -> Avoid (never bare-hand a 20 HP zombie)
        assert_eq!(
            decide_combat_action("zombie", 20.0, false, 0, 1, false),
            CombatAction::Avoid
        );
        // Naked (0 armor) vs skeleton or 2+ mobs -> BlockOff (if blocks) or Avoid (never rush naked!)
        assert_eq!(
            decide_combat_action("skeleton", 20.0, true, 0, 1, true),
            CombatAction::BlockOff
        );
        assert_eq!(
            decide_combat_action("zombie", 20.0, true, 0, 2, false),
            CombatAction::Avoid
        );
        // Outnumbered (3+ hostiles) with blocks -> BlockOff
        assert_eq!(
            decide_combat_action("zombie", 18.0, true, 4, 3, true),
            CombatAction::BlockOff
        );
        // Low HP with blocks -> BlockOff; without blocks -> Avoid
        assert_eq!(
            decide_combat_action("skeleton", 9.0, true, 4, 1, true),
            CombatAction::BlockOff
        );
        assert_eq!(
            decide_combat_action("skeleton", 9.0, true, 4, 1, false),
            CombatAction::Avoid
        );
        // Creeper / Warden -> Avoid
        assert_eq!(
            decide_combat_action("creeper", 20.0, true, 4, 1, true),
            CombatAction::Avoid
        );

        // Tactical threat-score (16m aggro sight):
        use crate::combat::evaluate_tactical_threat;
        // Spider + skeleton@7.7m + creeper@11.9m unarmored -> Avoid (never lock into 1v1!)
        assert_eq!(
            evaluate_tactical_threat(
                &[("spider", 4.9), ("skeleton", 7.7), ("creeper", 11.9)],
                20.0,
                Some("stone_sword"),
                0,
                false,
                true
            ),
            CombatAction::Avoid
        );
        // 3 zombies closing in while unarmored with cobble -> BlockOff!
        assert_eq!(
            evaluate_tactical_threat(
                &[("zombie", 4.0), ("zombie", 6.0), ("zombie", 9.0)],
                20.0,
                Some("stone_sword"),
                0,
                false,
                true
            ),
            CombatAction::BlockOff
        );
        // Full diamond armor + shield + diamond_sword vs 2 zombies -> CritFight!
        assert_eq!(
            evaluate_tactical_threat(
                &[("zombie", 4.0), ("zombie", 7.0)],
                20.0,
                Some("diamond_sword"),
                4,
                true,
                true
            ),
            CombatAction::CritFight
        );
    }

    #[test]
    fn all_json_task_specs_parse_and_chain_cleanly() {
        let dir = crate::task_engine::find_tasks_dir();
        let specs = crate::task_engine::list_json_tasks(&dir);
        assert!(
            specs.len() >= 10,
            "expected >= 10 JSON task specs, found {}",
            specs.len()
        );
        // Verify chain from 00_get_wood walks all the way to 09_end_crystals_and_dragon without cycles
        let mut cur = Some("00_get_wood".to_string());
        let mut visited = 0;
        while let Some(id) = cur {
            let spec = crate::task_engine::load_task_spec(&dir, &id).expect("task spec must exist");
            visited += 1;
            assert!(visited <= 12, "cycle in JSON task chain");
            cur = spec.next;
        }
        assert_eq!(visited, 10);
    }

    #[test]
    fn economical_pickaxe_conserves_iron_and_diamond() {
        // Healthy diamond + iron + stone -> uses diamond_pickaxe (8.0 speed, 1561 dur) instead of slow stone!
        let healthy = vec![
            InventorySlot {
                slot: 1,
                item: "stone_pickaxe".into(),
                count: 1,
                damage: 0,
                remaining_durability: Some(131),
                enchantments: vec![],
            },
            InventorySlot {
                slot: 2,
                item: "iron_pickaxe".into(),
                count: 1,
                damage: 0,
                remaining_durability: Some(250),
                enchantments: vec![],
            },
            InventorySlot {
                slot: 3,
                item: "diamond_pickaxe".into(),
                count: 1,
                damage: 0,
                remaining_durability: Some(1561),
                enchantments: vec![],
            },
        ];
        assert_eq!(
            crate::tools::pick_economical_pickaxe(&healthy, "stone", 0, 0, false),
            Some("diamond_pickaxe")
        );
        assert_eq!(
            crate::tools::pick_economical_pickaxe(&healthy, "obsidian", 0, 0, false),
            Some("diamond_pickaxe")
        );

        // Nearly-worn diamond (80 uses left, 0 spare diamonds):
        // - In legit mode: switches to iron_pickaxe for stone, saves diamond for obsidian.
        // - In X-Ray fast-burn mode: still uses diamond_pickaxe because replacement diamonds are seconds away!
        let low_dia = vec![
            InventorySlot {
                slot: 1,
                item: "stone_pickaxe".into(),
                count: 1,
                damage: 0,
                remaining_durability: Some(131),
                enchantments: vec![],
            },
            InventorySlot {
                slot: 2,
                item: "iron_pickaxe".into(),
                count: 1,
                damage: 0,
                remaining_durability: Some(200),
                enchantments: vec![],
            },
            InventorySlot {
                slot: 3,
                item: "diamond_pickaxe".into(),
                count: 1,
                damage: 1481,
                remaining_durability: Some(80),
                enchantments: vec![],
            },
        ];
        assert_eq!(
            crate::tools::pick_economical_pickaxe(&low_dia, "stone", 0, 0, false),
            Some("iron_pickaxe")
        );
        assert_eq!(
            crate::tools::pick_economical_pickaxe(&low_dia, "stone", 0, 0, true),
            Some("diamond_pickaxe")
        );
        assert_eq!(
            crate::tools::pick_economical_pickaxe(&low_dia, "obsidian", 0, 0, false),
            Some("diamond_pickaxe")
        );
        assert_eq!(
            crate::tools::pick_economical_pickaxe(&low_dia, "stone", 0, 6, false),
            Some("diamond_pickaxe")
        );

        // Nearly-worn iron (30 uses, 0 spare iron) + healthy stone -> saves iron in legit mode, burns iron in X-Ray mode!
        let low_iron = vec![
            InventorySlot {
                slot: 1,
                item: "stone_pickaxe".into(),
                count: 1,
                damage: 0,
                remaining_durability: Some(131),
                enchantments: vec![],
            },
            InventorySlot {
                slot: 2,
                item: "iron_pickaxe".into(),
                count: 1,
                damage: 220,
                remaining_durability: Some(30),
                enchantments: vec![],
            },
        ];
        assert_eq!(
            crate::tools::pick_economical_pickaxe(&low_iron, "stone", 0, 0, false),
            Some("stone_pickaxe")
        );
        assert_eq!(
            crate::tools::pick_economical_pickaxe(&low_iron, "stone", 0, 0, true),
            Some("iron_pickaxe")
        );
        assert_eq!(
            crate::tools::pick_economical_pickaxe(&low_iron, "diamond_ore", 0, 0, false),
            Some("iron_pickaxe")
        );
    }

    #[test]
    fn smart_death_recovery_filters_lava_void_tnt_despawn_and_cheap_gear() {
        use crate::baritone::{RecoveryDecision, evaluate_death_recovery};
        let spawn = BlockPos { x: 0, y: 64, z: 0 };
        let near = BlockPos {
            x: 30,
            y: 55,
            z: -20,
        };
        let deep_far = BlockPos {
            x: 90,
            y: -35,
            z: 60,
        };

        // Lava / Void / TNT -> Skip immediately
        assert!(matches!(
            evaluate_death_recovery(spawn, near, "Player tried to swim in lava", 5, true),
            RecoveryDecision::Skip { .. }
        ));
        assert!(matches!(
            evaluate_death_recovery(spawn, near, "Player fell out of the world", 5, true),
            RecoveryDecision::Skip { .. }
        ));
        assert!(matches!(
            evaluate_death_recovery(spawn, near, "Player was blown up by TNT", 5, true),
            RecoveryDecision::Skip { .. }
        ));
        // Only basic tools lost -> Skip
        assert!(matches!(
            evaluate_death_recovery(spawn, near, "Player was slain by Zombie", 5, false),
            RecoveryDecision::Skip { .. }
        ));
        // Elapsed too close to 300s despawn -> Skip
        assert!(matches!(
            evaluate_death_recovery(spawn, near, "Player was slain by Zombie", 260, true),
            RecoveryDecision::Skip { .. }
        ));
        // Deep far cave -> Skip
        assert!(matches!(
            evaluate_death_recovery(spawn, deep_far, "Player was blown up by Creeper", 10, true),
            RecoveryDecision::Skip { .. }
        ));
        // Nearby surface/shallow cave with valuable gear & fresh timer -> Recover!
        assert!(matches!(
            evaluate_death_recovery(spawn, near, "Player was blown up by Creeper", 10, true),
            RecoveryDecision::Recover { .. }
        ));
    }

    #[test]
    fn stuck_vs_reset_calculator_prefers_fastest_path() {
        use crate::baritone::{StuckDecision, evaluate_stuck_vs_reset};
        // Trapped 15 stone blocks deep with NO pickaxe, NO blocks, NO valuable gear -> 113s bare-hand vs 55s re-gear -> ResetFaster!
        assert!(matches!(
            evaluate_stuck_vs_reset(false, 0, 15, false),
            StuckDecision::ResetFaster { .. }
        ));
        // Same trap WITH a pickaxe (23s) or building blocks (17s) -> Unstick!
        assert!(matches!(
            evaluate_stuck_vs_reset(true, 0, 15, false),
            StuckDecision::Unstick { .. }
        ));
        assert!(matches!(
            evaluate_stuck_vs_reset(false, 20, 15, false),
            StuckDecision::Unstick { .. }
        ));
        // Carrying valuable diamond/iron gear -> NEVER reset, always Unstick!
        assert!(matches!(
            evaluate_stuck_vs_reset(false, 0, 25, true),
            StuckDecision::Unstick { .. }
        ));
    }

    #[test]
    fn hardline_game_rules_json_blocks_illegal_harvest_and_arbitrates_reflex() {
        use crate::brain::{GameRules, ReflexDecision, arbitrate_combat_reflex};
        let rules = GameRules::load_default().expect("rules/minecraft_26_3.json must load");

        // Hardline harvest law: cannot mine diamond_ore with wooden/stone pickaxe or bare hands!
        assert!(rules.check_can_harvest("diamond_ore", &[]).is_err());
        assert!(
            rules
                .check_can_harvest("diamond_ore", &[make_slot(1, "wooden_pickaxe", 1)])
                .is_err()
        );
        assert!(
            rules
                .check_can_harvest("diamond_ore", &[make_slot(1, "stone_pickaxe", 1)])
                .is_err()
        );
        assert!(
            rules
                .check_can_harvest("diamond_ore", &[make_slot(1, "iron_pickaxe", 1)])
                .is_ok()
        );
        // Cannot mine obsidian with iron_pickaxe; requires diamond_pickaxe!
        assert!(
            rules
                .check_can_harvest("obsidian", &[make_slot(1, "iron_pickaxe", 1)])
                .is_err()
        );
        assert!(
            rules
                .check_can_harvest("obsidian", &[make_slot(1, "diamond_pickaxe", 1)])
                .is_ok()
        );
        // Cannot mine iron_ore with wooden_pickaxe; requires stone+!
        assert!(
            rules
                .check_can_harvest("iron_ore", &[make_slot(1, "wooden_pickaxe", 1)])
                .is_err()
        );
        assert!(
            rules
                .check_can_harvest("iron_ore", &[make_slot(1, "stone_pickaxe", 1)])
                .is_ok()
        );
        // Soft logs always legal bare-handed!
        assert!(rules.check_can_harvest("oak_log", &[]).is_ok());

        // Layer-1 Reflex Arbiter:
        let hist = std::collections::HashMap::new();
        // Spider + skeleton + creeper unshielded -> LeaveImmediately!
        assert!(matches!(
            arbitrate_combat_reflex(
                &rules,
                &[("spider", 4.9), ("skeleton", 7.7), ("creeper", 11.9)],
                20.0,
                Some("stone_sword"),
                0,
                false,
                true,
                &hist
            ),
            ReflexDecision::LeaveImmediately { .. }
        ));
        // Full iron armor + shield + iron_sword vs lone skeleton -> EngageWin!
        assert!(matches!(
            arbitrate_combat_reflex(
                &rules,
                &[("skeleton", 5.0)],
                20.0,
                Some("iron_sword"),
                4,
                true,
                true,
                &hist
            ),
            ReflexDecision::EngageWin { .. }
        ));
        // Creeper at 4m unshielded -> ImmediateEvade!
        assert!(matches!(
            arbitrate_combat_reflex(
                &rules,
                &[("creeper", 4.0)],
                20.0,
                Some("iron_sword"),
                4,
                false,
                true,
                &hist
            ),
            ReflexDecision::ImmediateEvade { .. }
        ));
    }

    #[test]
    fn goap_planner_solves_iron_armor_and_dragon_from_scratch_and_skips_owned() {
        use crate::goap::{GoapLibrary, GoapPlanner};
        let lib = GoapLibrary::load_default().expect("rules/goap_actions.json must load");

        // From empty hands -> iron_armor: must automatically plan wood -> planks -> sticks -> table -> wooden_pick -> cobble -> stone_pick -> furnace -> coal -> iron -> smelt -> iron_armor!
        let empty = std::collections::BTreeMap::new();
        let plan_iron = lib
            .plan(&empty, "iron_armor", 1)
            .expect("GOAP must solve iron_armor");
        let ids: Vec<&str> = plan_iron
            .steps
            .iter()
            .map(|s| s.action_id.as_str())
            .collect();
        assert!(ids.contains(&"chop_wood"));
        assert!(ids.contains(&"craft_wooden_pickaxe"));
        assert!(ids.contains(&"craft_stone_pickaxe"));
        assert!(ids.contains(&"smelt_iron"));
        assert_eq!(ids.last().copied(), Some("craft_iron_armor"));

        // From empty hands -> dragon_defeated: full end-to-end plan solves cleanly!
        let plan_dragon = lib
            .plan(&empty, "dragon_defeated", 1)
            .expect("GOAP must solve dragon_defeated");
        assert!(
            plan_dragon
                .steps
                .iter()
                .any(|s| s.action_id == "mine_obsidian")
        );
        assert!(
            plan_dragon
                .steps
                .iter()
                .any(|s| s.action_id == "farm_blaze_rods")
        );
        assert_eq!(
            plan_dragon.steps.last().map(|s| s.action_id.as_str()),
            Some("kill_ender_dragon")
        );

        // With iron_pickaxe + furnace + crafting_table + coal + raw_iron already in bag -> skips wood/stone completely!
        let mid_state = GoapLibrary::state_from_inventory(
            &[
                make_slot(1, "iron_pickaxe", 1),
                make_slot(2, "crafting_table", 1),
                make_slot(3, "furnace", 1),
                make_slot(4, "coal", 10),
                make_slot(5, "raw_iron", 24),
            ],
            &[],
            None,
        );
        let fast_plan = lib
            .plan(&mid_state, "iron_armor", 1)
            .expect("GOAP must adapt to live bag");
        assert!(!fast_plan.steps.iter().any(|s| s.action_id == "chop_wood"));
        assert!(
            !fast_plan
                .steps
                .iter()
                .any(|s| s.action_id == "craft_stone_pickaxe")
        );
        assert!(fast_plan.total_cost_s < plan_iron.total_cost_s);
    }

    #[test]
    fn dragon_run_phase_detection_from_scratch_to_end() {
        let ow = base_state("overworld");
        let nether = base_state("the_nether");
        let end = base_state("the_end");

        // Empty hands -> G0
        assert_eq!(
            detect_phase(&ow, &[], &[], None),
            DragonPhase::G0WoodAndStone
        );

        // Stone pickaxe, no food -> G1
        assert_eq!(
            detect_phase(&ow, &[make_slot(1, "stone_pickaxe", 1)], &[], None),
            DragonPhase::G1FoodAndBed
        );

        // Stone pickaxe + food -> G2 Iron Age
        assert_eq!(
            detect_phase(
                &ow,
                &[
                    make_slot(1, "stone_pickaxe", 1),
                    make_slot(4, "cooked_beef", 16)
                ],
                &[],
                None
            ),
            DragonPhase::G2IronAge
        );

        // Full iron armor + shield + bucket + flint & steel + iron pick -> G3 Diamond & Obsidian
        let full_iron_armor = vec![
            (500, Some("iron_helmet".into())),
            (501, Some("iron_chestplate".into())),
            (502, Some("iron_leggings".into())),
            (503, Some("iron_boots".into())),
        ];
        let g2_bag = vec![
            make_slot(1, "iron_pickaxe", 1),
            make_slot(4, "cooked_beef", 16),
            make_slot(7, "water_bucket", 1),
            make_slot(8, "flint_and_steel", 1),
        ];
        assert_eq!(
            detect_phase(&ow, &g2_bag, &full_iron_armor, Some("shield")),
            DragonPhase::G3DiamondAndObsidian
        );

        // Diamond pickaxe + 10 obsidian -> G4 Build Nether Portal
        let mut g3_bag = g2_bag.clone();
        g3_bag.push(make_slot(9, "diamond_pickaxe", 1));
        g3_bag.push(make_slot(10, "obsidian", 10));
        assert_eq!(
            detect_phase(&ow, &g3_bag, &full_iron_armor, Some("shield")),
            DragonPhase::G4BuildNetherPortal
        );

        // In Nether -> G6 Blaze Rods -> G7 Pearls -> G8 Return & Craft Eyes
        assert_eq!(
            detect_phase(&nether, &g3_bag, &full_iron_armor, Some("shield")),
            DragonPhase::G6FarmBlazeRods
        );
        let mut g6_bag = g3_bag.clone();
        g6_bag.push(make_slot(11, "blaze_rod", 7));
        assert_eq!(
            detect_phase(&nether, &g6_bag, &full_iron_armor, Some("shield")),
            DragonPhase::G7GatherEnderPearls
        );
        g6_bag.push(make_slot(12, "ender_pearl", 14));
        assert_eq!(
            detect_phase(&nether, &g6_bag, &full_iron_armor, Some("shield")),
            DragonPhase::G8CraftEyesOfEnder
        );

        // 12+ Eyes of Ender -> G9 Stronghold
        let eyes_bag = vec![make_slot(0, "ender_eye", 14)];
        assert_eq!(
            detect_phase(&ow, &eyes_bag, &full_iron_armor, Some("shield")),
            DragonPhase::G9FindAndOpenEndPortal
        );

        // In The End -> G10 End Crystals / G11 Dragon
        assert_eq!(
            detect_phase(&end, &eyes_bag, &full_iron_armor, Some("shield")),
            DragonPhase::G10DestroyEndCrystals
        );
    }

    #[test]
    fn negative_coords_floor_and_durability_selection() {
        assert_eq!(
            BlockPos::from_f64(-10.3, 64.9, -0.1),
            BlockPos {
                x: -11,
                y: 64,
                z: -1
            }
        );
        assert_eq!(remaining_durability("iron_pickaxe", Some(248)), Some(2));
        assert_eq!(remaining_durability("copper_pickaxe", Some(10)), Some(180));

        let slots = vec![
            InventorySlot {
                slot: 0,
                item: "iron_pickaxe".into(),
                count: 1,
                damage: 248,
                remaining_durability: Some(2),
                enchantments: vec![],
            },
            InventorySlot {
                slot: 1,
                item: "stone_pickaxe".into(),
                count: 1,
                damage: 10,
                remaining_durability: Some(121),
                enchantments: vec![],
            },
        ];
        assert_eq!(
            pick_best_tool_in_hotbar(&slots, "pickaxe"),
            Some("stone_pickaxe")
        );

        // Unbreaking III multiplies effective durability by 4x (2 * 4 = 8)
        let unb_slot = InventorySlot {
            slot: 2,
            item: "iron_pickaxe".into(),
            count: 1,
            damage: 248,
            remaining_durability: Some(2),
            enchantments: vec![("unbreaking".into(), 3)],
        };
        assert_eq!(effective_durability(&unb_slot), Some(8));
        assert!(tool_will_break_soon(&[unb_slot], "pickaxe", 8));
    }

    #[test]
    fn toolset_and_world_memory_cost_benefit() {
        assert_eq!(tool_type_for_block("dirt", "pickaxe"), "shovel");
        assert_eq!(tool_type_for_block("poplar_log", "pickaxe"), "axe");
        assert_eq!(tool_type_for_block("cobweb", "pickaxe"), "sword");

        let preset = Preset::builtins().remove("iron-exposed").unwrap();
        let mut mem = WorldMemory::default();
        assert!(!should_craft_tool(&preset, &mem, "default", "shovel", 1));
        assert!(should_craft_tool(&preset, &mem, "default", "shovel", 10));

        mem.record_break("default", "iron_ore", "fist", 40.0, false);
        assert!(should_craft_tool(&preset, &mem, "default", "shovel", 2));
    }

    #[test]
    fn hunger_aware_sprint_and_jump_calculation() {
        // Low food (9) and no spare food in bag -> conserve hunger, don't sprint or sprint-jump
        assert!(!should_sprint(9, 20.0, false, 15.0, true));
        assert!(!should_sprint_jump(9, 20.0, false, true));
        // Tiny 1.5-block hop -> don't waste sprint
        assert!(!should_sprint(20, 20.0, true, 1.5, true));
        // Healthy food (16) or spare food in bag -> sprint & sprint-jump allowed
        assert!(should_sprint(10, 20.0, true, 12.0, true));
        assert!(should_sprint_jump(14, 20.0, false, true));

        // ETA estimation scales with mode and tool tier
        let eta_dia = estimate_task_seconds(10, 6.0, "exposed_only", Some("diamond_pickaxe"), true);
        let eta_xray = estimate_task_seconds(10, 6.0, "xray_tunnel", Some("stone_pickaxe"), true);
        assert!(eta_xray > eta_dia);
        assert!(format_eta(135) == "~2m 15s");
        // With 3 iron_ingots in bag and 30 blocks left, upgrading stone -> iron_pickaxe is faster
        assert!(should_upgrade_to_iron(
            30,
            "exposed_only",
            Some("stone_pickaxe"),
            3,
            0,
            true
        ));
        // For only 3 blocks left, crafting iron_pickaxe is slower than finishing with stone_pickaxe
        assert!(!should_upgrade_to_iron(
            3,
            "exposed_only",
            Some("stone_pickaxe"),
            3,
            0,
            true
        ));
    }

    #[test]
    fn station_reuse_distance_scales_with_abundance() {
        use crate::craft::max_station_reuse_distance;
        assert_eq!(
            max_station_reuse_distance("crafting_table", true, 0, 0),
            6.0
        );
        assert_eq!(
            max_station_reuse_distance("crafting_table", false, 24, 0),
            10.0
        );
        assert_eq!(
            max_station_reuse_distance("crafting_table", false, 8, 0),
            16.0
        );
        assert_eq!(
            max_station_reuse_distance("crafting_table", false, 0, 0),
            28.0
        );
        assert_eq!(max_station_reuse_distance("furnace", false, 0, 32), 12.0);
        assert_eq!(max_station_reuse_distance("furnace", false, 0, 4), 28.0);
    }

    #[test]
    fn risk_aware_chest_stashing_and_persistent_ledger() {
        use crate::storage::{RiskLevel, select_items_to_stash};
        use std::collections::BTreeMap;

        let slots = vec![
            make_slot(0, "diamond_sword", 1),
            make_slot(1, "diamond_pickaxe", 1),
            make_slot(2, "water_bucket", 1),
            make_slot(3, "cooked_beef", 16),
            make_slot(9, "diamond", 12),
            make_slot(10, "iron_ingot", 20),
            make_slot(11, "blaze_rod", 6),
            make_slot(12, "iron_pickaxe", 1), // spare pickaxe when we have diamond_pickaxe
        ];
        // Low risk -> stash nothing
        assert!(select_items_to_stash(&slots, RiskLevel::Low).is_empty());
        // High risk -> stashes diamonds, iron_ingot, blaze_rod, and spare iron_pickaxe,
        // while KEEPING active diamond_sword, diamond_pickaxe, water_bucket, and food!
        let high = select_items_to_stash(&slots, RiskLevel::High);
        let names: Vec<&str> = high.iter().map(|(_, n, _)| n.as_str()).collect();
        assert!(names.contains(&"diamond"));
        assert!(names.contains(&"iron_ingot"));
        assert!(names.contains(&"blaze_rod"));
        assert!(names.contains(&"iron_pickaxe"));
        assert!(!names.contains(&"diamond_sword"));
        assert!(!names.contains(&"diamond_pickaxe"));
        assert!(!names.contains(&"water_bucket"));
        assert!(!names.contains(&"cooked_beef"));

        // Persistent WorldMemory chest ledger tracks totals across chests + live inventory
        let mut mem = WorldMemory::default();
        let mut chest_items = BTreeMap::new();
        chest_items.insert("diamond".into(), 12);
        chest_items.insert("iron_ingot".into(), 20);
        mem.record_chest(
            "DragonRun",
            [-24, 65, 2],
            "minecraft:overworld",
            "base",
            chest_items,
        );
        assert_eq!(mem.total_stored_item("DragonRun", "diamond"), 12);
        assert_eq!(mem.total_available_item("DragonRun", &slots, "diamond"), 24);
        let hits = mem.find_chests_with_item("DragonRun", "minecraft:overworld", "iron_ingot");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].pos, [-24, 65, 2]);
    }
}
