//! Parallel Utility-AI Goal Scorer (`utility.rs`):
//! Weighs nearby opportunities simultaneously (Iron Golem, exposed ore veins, chests,
//! ruined portals, valuable drops) by distance, HP, and missing gear so Mine-Brain
//! never walks past high-value targets on rigid linear scripts.

use crate::blackboard::Blackboard;
use mb_protocol::types::BlockPos;
use mb_world::rules::{can_harvest, pickaxe_tier};

#[derive(Debug, Clone, PartialEq)]
pub enum OpportunityKind {
    IronGolem(BlockPos),
    DiamondVein(BlockPos),
    GoldVein(BlockPos),
    IronVein(BlockPos),
    ValuableDrop(BlockPos),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScoredOpportunity {
    pub kind: OpportunityKind,
    pub score: f64,
}

/// Evaluate all nearby opportunities in parallel and return the highest-scoring one
/// above `min_score` (if any).
pub fn best_opportunity(bb: &Blackboard, min_score: f64) -> Option<ScoredOpportunity> {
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
            let score = 95.0 - g.distance * 2.0;
            cands.push(ScoredOpportunity {
                kind: OpportunityKind::IronGolem(pos),
                score,
            });
        }
    }

    // 2. Exposed diamond ore within 12m (always high priority if harvestable!).
    if let Some(dpos) = bb
        .world
        .find_named(&["diamond_ore", "deepslate_diamond_ore"], cur, 12.0)
        .into_iter()
        .find(|&p| {
            !bb.bad_targets.contains(&p)
                && bb.world.has_exposed_face(p)
                && bb.world.is_safe_break(p)
                && can_harvest(bb.world.name_at(p), &bb.snap.slots)
        })
    {
        let score = 92.0 - dpos.dist(cur) * 2.5;
        cands.push(ScoredOpportunity {
            kind: OpportunityKind::DiamondVein(dpos),
            score,
        });
    }

    // 3. Exposed gold ore within 10m if we still need golden_boots.
    if !bb.has_item_or_equipped("golden_boots") && bb.count("raw_gold") + bb.count("gold_ingot") < 4
    {
        if let Some(gpos) = bb
            .world
            .find_named(&["gold_ore", "deepslate_gold_ore"], cur, 10.0)
            .into_iter()
            .find(|&p| {
                !bb.bad_targets.contains(&p)
                    && bb.world.has_exposed_face(p)
                    && bb.world.is_safe_break(p)
                    && can_harvest(bb.world.name_at(p), &bb.snap.slots)
            })
        {
            let score = 78.0 - gpos.dist(cur) * 2.0;
            cands.push(ScoredOpportunity {
                kind: OpportunityKind::GoldVein(gpos),
                score,
            });
        }
    }

    // 4. Exposed iron ore within 10m if we still need iron.
    if need_iron {
        if let Some(ipos) = bb
            .world
            .find_named(&["iron_ore", "deepslate_iron_ore"], cur, 10.0)
            .into_iter()
            .find(|&p| {
                !bb.bad_targets.contains(&p)
                    && bb.world.has_exposed_face(p)
                    && bb.world.is_safe_break(p)
                    && can_harvest(bb.world.name_at(p), &bb.snap.slots)
            })
        {
            let score = 72.0 - ipos.dist(cur) * 2.0;
            cands.push(ScoredOpportunity {
                kind: OpportunityKind::IronVein(ipos),
                score,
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
            })
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
        {
            let pos = BlockPos::from_f64(drop.pos.0, drop.pos.1, drop.pos.2);
            let score = 85.0 - drop.distance * 2.0;
            cands.push(ScoredOpportunity {
                kind: OpportunityKind::ValuableDrop(pos),
                score,
            });
        }
    }

    cands
        .into_iter()
        .filter(|c| c.score >= min_score)
        .max_by(|a, b| a.score.total_cmp(&b.score))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::MockClient;
    use serde_json::json;

    #[test]
    fn utility_scorer_weighs_nearby_iron_golem_higher_than_far_drop() {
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
        let best = best_opportunity(&bb, 50.0).expect("opportunity");
        assert!(matches!(best.kind, OpportunityKind::IronGolem(_)));
    }
}
