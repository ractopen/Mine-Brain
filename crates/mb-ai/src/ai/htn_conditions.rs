//! HTN condition evaluation.

use super::htn_runner::TaskEngine;
use super::htn_steps::Condition;
use crate::ctl::{CtlClient, CtlResult};
use crate::types::strip_mc_prefix;

impl TaskEngine {
    pub fn eval_condition(&self, ctl: &dyn CtlClient, cond: &Condition) -> CtlResult<bool> {
        match cond {
            Condition::CheatLocateEnabled(want) => Ok(self.allow_cheat_locate == *want),
            Condition::IsDaytime => {
                let tod = ctl.state()?.time_of_day;
                Ok(!(12500..=23500).contains(&tod))
            }
            Condition::IsNighttime => {
                let tod = ctl.state()?.time_of_day;
                Ok((12500..=23500).contains(&tod))
            }
            Condition::DimensionIs(dim) => {
                let st = ctl.state()?;
                Ok(st.dimension.contains(dim.as_str()))
            }
            Condition::ItemSumGte { items, count } => {
                let (slots, armor, offhand) = ctl.inventory()?;
                let mut sum: i32 = slots
                    .iter()
                    .filter(|s| items.iter().any(|it| strip_mc_prefix(it) == s.item))
                    .map(|s| s.count)
                    .sum();
                sum += armor
                    .iter()
                    .filter_map(|(_, it)| it.as_deref())
                    .filter(|w| items.iter().any(|it| strip_mc_prefix(it) == *w))
                    .count() as i32;
                if let Some(ref oh) = offhand
                    && items.iter().any(|it| strip_mc_prefix(it) == oh.as_str())
                {
                    sum += 1;
                }
                Ok(sum >= *count)
            }
            Condition::ItemSumLt { items, count } => {
                let (slots, armor, offhand) = ctl.inventory()?;
                let mut sum: i32 = slots
                    .iter()
                    .filter(|s| items.iter().any(|it| strip_mc_prefix(it) == s.item))
                    .map(|s| s.count)
                    .sum();
                sum += armor
                    .iter()
                    .filter_map(|(_, it)| it.as_deref())
                    .filter(|w| items.iter().any(|it| strip_mc_prefix(it) == *w))
                    .count() as i32;
                if let Some(ref oh) = offhand
                    && items.iter().any(|it| strip_mc_prefix(it) == oh.as_str())
                {
                    sum += 1;
                }
                Ok(sum < *count)
            }
            Condition::HasOffhand(item) => {
                let (_, _, offhand) = ctl.inventory()?;
                Ok(offhand.as_deref() == Some(strip_mc_prefix(item)))
            }
            Condition::HasFullArmorTier(tier) => {
                let (_, armor, _) = ctl.inventory()?;
                let tiers: &[&str] = match tier.as_str() {
                    "diamond" => &["diamond", "netherite"],
                    _ => &["iron", "diamond", "netherite"],
                };
                let ok = [500, 501, 502, 503].iter().all(|slot| {
                    armor
                        .iter()
                        .find(|(s, _)| s == slot)
                        .and_then(|(_, it)| it.as_deref())
                        .map(|it| tiers.iter().any(|t| it.contains(t)))
                        .unwrap_or(false)
                });
                Ok(ok)
            }
            Condition::BlockNearby { block, radius } => {
                Ok(!ctl.find_block(block, *radius)?.is_empty())
            }
            Condition::All(list) => {
                for c in list {
                    if !self.eval_condition(ctl, c)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Condition::Any(list) => {
                for c in list {
                    if self.eval_condition(ctl, c)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Condition::Not(inner) => Ok(!self.eval_condition(ctl, inner)?),
        }
    }
}
