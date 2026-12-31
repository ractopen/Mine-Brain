//! Parallel Utility-AI Goal Scorer (`utility.rs`):
//! Weighs nearby opportunities simultaneously (Iron Golem, exposed ore veins, valuable drops)
//! with a `>= 2s` poll cooldown and `in_opportunity` / `active_opportunity` exclusion guards
//! preventing mid-loop recursion and target ping-pong.

use crate::blackboard::Blackboard;
use mb_protocol::types::BlockPos;
use mb_world::rules::{can_harvest, pickaxe_tier};
use mb_world::value::block_value_score;
use std::time::{Duration, Instant};

const OPPORTUNITY_COOLDOWN: Duration = Duration::from_secs(2);
const ACTIVE_TARGET_TTL: Duration = Duration::from_secs(10);
const STORAGE_BLOCKS: &str = "netherite_block diamond_block emerald_block gold_block raw_gold_block \
    iron_block raw_iron_block lapis_block redstone_block copper_block raw_copper_block \
    coal_block hay_block bone_block dried_kelp_block slime_block honey_block melon";

#[derive(Debug, Clone, PartialEq)]
pub enum OpportunityKind {
    IronGolem(BlockPos),
    DiamondVein(BlockPos),
    GoldVein(BlockPos),
    IronVein(BlockPos),
    ValuableDrop(BlockPos),
}

impl OpportunityKind {
    pub fn pos(&self) -> BlockPos {
        match *self {
            Self::IronGolem(p)
            | Self::DiamondVein(p)
            | Self::GoldVein(p)
            | Self::IronVein(p)
            | Self::ValuableDrop(p) => p,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScoredOpportunity {
    pub kind: OpportunityKind,
    pub score: f64,
}

fn is_excluded(bb: &Blackboard, pos: BlockPos) -> bool {
    bb.bad_targets.contains(&pos)
        || bb
            .active_opportunity
            .is_some_and(|(ap, t)| t.elapsed() < ACTIVE_TARGET_TTL && ap.dist(pos) <= 1.5)
}

fn is_harvestable_cand(bb: &Blackboard, p: BlockPos) -> bool {
    !is_excluded(bb, p)
        && bb.world.has_exposed_face(p)
        && bb.world.is_safe_break(p)
        && can_harvest(bb.world.name_at(p), &bb.snap.slots)
}

/// Evaluate all nearby opportunities in parallel and return the highest-scoring one
/// above `min_score`, respecting `in_opportunity`, `>= 2s` cooldown, and `active_opportunity`.
pub fn best_opportunity(bb: &Blackboard, min_score: f64) -> Option<ScoredOpportunity> {
    if bb.in_opportunity || bb.last_opportunity_poll.elapsed() < OPPORTUNITY_COOLDOWN {
        return None;
    }

    let mut cands: Vec<ScoredOpportunity> = Vec::with_capacity(8);
    let cur = bb.snap.state.block_pos;
    let hp = bb.snap.state.health;
    let best_pick = bb
        .snap
        .slots
        .iter()
        .map(|s| pickaxe_tier(&s.item))
        .max()
        .unwrap_or(0);

    // 1. Village Iron Golem (fast 3-5 iron ingots if we need iron & have >= 3 blocks & stone+ weapon).
    let need_iron = bb.count("iron_ingot") + bb.count("raw_iron") < 6 && best_pick < 3;
    if need_iron
        && hp >= 12.0
        && best_pick >= 2
        && bb.throwaway_block().is_some_and(|b| bb.count(&b) >= 3)
    {
        if let Some(g) = bb.nearest_entity(&["iron_golem"], 24.0) {
            let pos = BlockPos::from_f64(g.pos.0, g.pos.1, g.pos.2);
            if !is_excluded(bb, pos) {
                cands.push(ScoredOpportunity {
                    kind: OpportunityKind::IronGolem(pos),
                    score: 95.0 - g.distance * 2.0,
                });
            }
        }
    }

    // 1b. Exposed compressed/storage blocks within 12m, ranked via `block_value_score`.
    if bb.free_slots() >= 1 {
        let names: Vec<&str> = STORAGE_BLOCKS.split_whitespace().collect();
        if let Some(best_storage) = bb
            .world
            .find_named(&names, cur, 12.0)
            .into_iter()
            .filter(|&p| is_harvestable_cand(bb, p))
            .filter_map(|p| {
                let name = bb.world.name_at(p);
                let val = block_value_score(name);
                (val > 0).then(|| {
                    let score = 54.0 + (val as f64).log10() * 13.0 - p.dist(cur) * 2.0;
                    let kind = match name {
                        "netherite_block" | "diamond_block" | "emerald_block" | "lapis_block"
                        | "redstone_block" => OpportunityKind::DiamondVein(p),
                        "gold_block" | "raw_gold_block" => OpportunityKind::GoldVein(p),
                        _ => OpportunityKind::IronVein(p),
                    };
                    ScoredOpportunity { kind, score }
                })
            })
            .max_by(|a, b| a.score.total_cmp(&b.score))
        {
            cands.push(best_storage);
        }
    }

    // 2. Exposed diamond ore within 12m (always high priority if harvestable!).
    if let Some(dpos) = bb
        .world
        .find_named(&["diamond_ore", "deepslate_diamond_ore"], cur, 12.0)
        .into_iter()
        .find(|&p| is_harvestable_cand(bb, p))
    {
        cands.push(ScoredOpportunity {
            kind: OpportunityKind::DiamondVein(dpos),
            score: 92.0 - dpos.dist(cur) * 2.5,
        });
    }

    // 3. Exposed gold ore within 10m if we still need golden_boots.
    if !bb.has_item_or_equipped("golden_boots") && bb.count("raw_gold") + bb.count("gold_ingot") < 4
    {
        if let Some(gpos) = bb
            .world
            .find_named(&["gold_ore", "deepslate_gold_ore"], cur, 10.0)
            .into_iter()
            .find(|&p| is_harvestable_cand(bb, p))
        {
            cands.push(ScoredOpportunity {
                kind: OpportunityKind::GoldVein(gpos),
                score: 78.0 - gpos.dist(cur) * 2.0,
            });
        }
    }

    // 4. Exposed iron ore within 10m if we still need iron.
    if need_iron {
        if let Some(ipos) = bb
            .world
            .find_named(&["iron_ore", "deepslate_iron_ore"], cur, 10.0)
            .into_iter()
            .find(|&p| is_harvestable_cand(bb, p))
        {
            cands.push(ScoredOpportunity {
                kind: OpportunityKind::IronVein(ipos),
                score: 72.0 - ipos.dist(cur) * 2.0,
            });
        }
    }

    // 5. Valuable item drop within 14m (e.g., slid on ice).
    if bb.free_slots() >= 2 {
        if let Some(drop) = bb
            .snap
            .entities
            .iter()
            .filter(|e| {
                e.kind == "item"
                    && e.distance <= 14.0
                    && matches!(
                        e.mob_type.as_str(),
                        "diamond"
                            | "iron_ingot"
                            | "raw_iron"
                            | "obsidian"
                            | "blaze_rod"
                            | "ender_pearl"
                    )
                    && !is_excluded(bb, BlockPos::from_f64(e.pos.0, e.pos.1, e.pos.2))
            })
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
        {
            let pos = BlockPos::from_f64(drop.pos.0, drop.pos.1, drop.pos.2);
            cands.push(ScoredOpportunity {
                kind: OpportunityKind::ValuableDrop(pos),
                score: 85.0 - drop.distance * 2.0,
            });
        }
    }

    cands
        .into_iter()
        .filter(|c| c.score >= min_score)
        .max_by(|a, b| a.score.total_cmp(&b.score))
}

/// Poll `best_opportunity` and update `last_opportunity_poll` / `active_opportunity`.
pub fn poll_opportunity(bb: &mut Blackboard, min_score: f64) -> Option<ScoredOpportunity> {
    if bb.in_opportunity || bb.last_opportunity_poll.elapsed() < OPPORTUNITY_COOLDOWN {
        return None;
    }
    let found = best_opportunity(bb, min_score);
    let now = Instant::now();
    bb.last_opportunity_poll = now;
    if let Some(ref opp) = found {
        bb.active_opportunity = Some((opp.kind.pos(), now));
    }
    found
}

pub fn enter_opportunity(bb: &mut Blackboard, pos: BlockPos) {
    let now = Instant::now();
    bb.in_opportunity = true;
    bb.active_opportunity = Some((pos, now));
    bb.last_opportunity_poll = now;
}

pub fn exit_opportunity(bb: &mut Blackboard) {
    bb.in_opportunity = false;
    bb.last_opportunity_poll = Instant::now();
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::MockClient;
    use serde_json::json;

    fn setup_opportunity_bb() -> Blackboard {
        let mock = MockClient::default();
        mock.set_response(
            "state",
            json!({"x": 0.0, "y": 64.0, "z": 0.0, "health": 20.0, "food": 20}),
        );
        mock.set_response(
            "inventory",
            json!({
                "slots": [
                    {"slot": 1, "item": "minecraft:stone_pickaxe", "count": 1},
                    {"slot": 5, "item": "minecraft:cobblestone", "count": 8}
                ]
            }),
        );
        mock.set_response(
            "entities",
            json!({
                "entities": [
                    {"id": "g1", "type": "minecraft:iron_golem", "x": 6.0, "y": 64.0, "z": 0.0, "distance": 6.0},
                    {"id": "d1", "kind": "item", "item": {"item": "minecraft:raw_iron"}, "x": 12.0, "y": 64.0, "z": 0.0, "distance": 12.0}
                ]
            }),
        );
        let mut bb = Blackboard::new(true, 8.0);
        bb.refresh(&mock).expect("refresh");
        bb
    }

    #[test]
    fn utility_scorer_weighs_nearby_iron_golem_higher_than_far_drop() {
        let bb = setup_opportunity_bb();
        let best = best_opportunity(&bb, 50.0).expect("opportunity");
        assert!(matches!(best.kind, OpportunityKind::IronGolem(_)));
    }

    #[test]
    fn cooldown_prevents_opportunity_ping_pong() {
        let mut bb = setup_opportunity_bb();
        let first = poll_opportunity(&mut bb, 50.0).expect("initial opportunity");
        assert!(matches!(first.kind, OpportunityKind::IronGolem(_)));
        // Immediate re-poll must be suppressed by >= 2s cooldown.
        assert!(best_opportunity(&bb, 50.0).is_none());
        assert!(poll_opportunity(&mut bb, 50.0).is_none());

        // Even after cooldown expires, recursion (`in_opportunity`) blocks re-entry.
        bb.last_opportunity_poll = Instant::now() - Duration::from_secs(3);
        enter_opportunity(&mut bb, first.kind.pos());
        bb.last_opportunity_poll = Instant::now() - Duration::from_secs(3);
        assert!(best_opportunity(&bb, 50.0).is_none());

        // After exiting opportunity, `active_opportunity` excludes the same target so it picks the next valid candidate instead of ping-ponging!
        exit_opportunity(&mut bb);
        bb.last_opportunity_poll = Instant::now() - Duration::from_secs(3);
        let second = poll_opportunity(&mut bb, 50.0).expect("fallback to drop");
        assert!(matches!(second.kind, OpportunityKind::ValuableDrop(_)));
    }

    #[test]
    fn storage_blocks_rank_above_equidistant_raw_ores() {
        let mock = MockClient::default();
        mock.set_response(
            "state",
            json!({"x": 0.0, "y": 64.0, "z": 0.0, "health": 20.0, "food": 20}),
        );
        mock.set_response(
            "inventory",
            json!({"slots": [{"slot": 1, "item": "minecraft:stone_pickaxe", "count": 1}]}),
        );
        let mut bb = Blackboard::new(true, 8.0);
        bb.refresh(&mock).expect("refresh");
        bb.last_opportunity_poll = Instant::now() - Duration::from_secs(3);

        let iron_ore_pos = BlockPos::new(3, 64, 0);
        let iron_blk_pos = BlockPos::new(-3, 64, 0);
        bb.world.set_block(iron_ore_pos, "minecraft:iron_ore");
        bb.world.set_block(iron_blk_pos, "minecraft:iron_block");
        let pick_iron = best_opportunity(&bb, 50.0).expect("iron storage opportunity");
        assert_eq!(pick_iron.kind.pos(), iron_blk_pos);

        mock.set_response(
            "inventory",
            json!({"slots": [{"slot": 1, "item": "minecraft:iron_pickaxe", "count": 1}]}),
        );
        bb.refresh(&mock).expect("refresh with iron pickaxe");
        bb.last_opportunity_poll = Instant::now() - Duration::from_secs(3);
        let dia_ore_pos = BlockPos::new(0, 64, 3);
        let dia_blk_pos = BlockPos::new(0, 64, -3);
        bb.world.set_block(dia_ore_pos, "minecraft:diamond_ore");
        bb.world.set_block(dia_blk_pos, "minecraft:diamond_block");
        let pick_dia = best_opportunity(&bb, 50.0).expect("diamond storage opportunity");
        assert_eq!(pick_dia.kind.pos(), dia_blk_pos);
    }
}
