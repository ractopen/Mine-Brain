//! Horizon JSON response parsers (`state`, `inventory`, `entities`, `events`, `simulation`, `menu`).

use crate::types::{
    BlockPos, CtlError, CtlResult, EntityInfo, EventBatch, HorizonEvent, InventoryData,
    InventorySlot, PlayerState, ProjectileInfo, clean_block_name, strip_mc_prefix,
};
use serde_json::Value;

fn check_err(v: &Value) -> CtlResult<()> {
    v["error"]
        .as_str()
        .map_or(Ok(()), |e| Err(CtlError(e.to_string())))
}
fn non_air(raw: Option<&str>) -> Option<&str> {
    raw.filter(|s| !s.is_empty() && *s != "air" && *s != "minecraft:air")
}
fn str2<'a>(a: &'a Value, b: &'a Value) -> Option<&'a str> {
    a.as_str().or_else(|| b.as_str())
}
fn vec3(v: &Value) -> Option<(f64, f64, f64)> {
    let a = v.as_array().filter(|a| a.len() >= 3)?;
    Some((
        a[0].as_f64().unwrap_or(0.0),
        a[1].as_f64().unwrap_or(0.0),
        a[2].as_f64().unwrap_or(0.0),
    ))
}
fn bpos(v: &Value) -> Option<BlockPos> {
    let a = v.as_array().filter(|a| a.len() >= 3)?;
    Some(BlockPos::new(
        a[0].as_i64()? as i32,
        a[1].as_i64()? as i32,
        a[2].as_i64()? as i32,
    ))
}

pub fn parse_state(v: &Value) -> CtlResult<PlayerState> {
    check_err(v)?;
    let p = v.get("player").unwrap_or(v);
    let pos = vec3(&p["position"])
        .or_else(|| vec3(&p["pos"]))
        .unwrap_or((0.0, 64.0, 0.0));
    let vel = vec3(&p["velocity"])
        .or_else(|| vec3(&p["vel"]))
        .unwrap_or((0.0, 0.0, 0.0));
    let (blk, ent) = (&v["looking_at"]["block"], &v["looking_at"]["entity"]);
    let looking_at_block = bpos(&blk["pos"]).map(|bp| {
        let raw = str2(&blk["state"], &blk["block"]).unwrap_or("air");
        (
            bp,
            clean_block_name(raw).to_string(),
            blk["distance"].as_f64().unwrap_or(0.0),
        )
    });
    let looking_at_entity = str2(&ent["type"], &ent["kind"]).map(|raw| {
        (
            strip_mc_prefix(raw).to_string(),
            ent["distance"].as_f64().unwrap_or(0.0),
        )
    });
    let (inp, using, tm) = (&v["input"], &v["using"], &v["time"]);
    let last_user_age_s = inp["last_user_age_s"].as_f64();
    let world_name = str2(&v["world"]["name"], &v["world"])
        .unwrap_or("default")
        .to_string();
    let held =
        non_air(str2(&v["held"]["item"], &v["held"])).map(|s| strip_mc_prefix(s).to_string());
    let has_night_vision = p["effects"].as_array().is_some_and(|a| {
        a.iter().any(|e| {
            e["id"]
                .as_str()
                .is_some_and(|id| id.contains("night_vision"))
        })
    });
    let time_of_day = tm["time_of_day"]
        .as_i64()
        .or_else(|| tm["day_time"].as_i64())
        .or_else(|| tm.as_i64())
        .unwrap_or(1000);
    Ok(PlayerState {
        health: p["health"].as_f64().unwrap_or(20.0),
        food: p["food"].as_i64().unwrap_or(20) as i32,
        air: p["air"].as_i64().unwrap_or(300) as i32,
        pos,
        vel,
        block_pos: bpos(&p["block_pos"]).unwrap_or_else(|| BlockPos::from_f64(pos.0, pos.1, pos.2)),
        yaw: p["yaw"].as_f64().unwrap_or(0.0),
        pitch: p["pitch"].as_f64().unwrap_or(0.0),
        on_ground: p["on_ground"].as_bool().unwrap_or(true),
        dimension: v["dimension"]
            .as_str()
            .unwrap_or("minecraft:overworld")
            .to_string(),
        world_name,
        screen: v["screen"].as_str().unwrap_or("playing").to_string(),
        held,
        selected: v["selected"].as_i64().unwrap_or(0) as i32,
        busy: v["busy"].as_str().map(str::to_string),
        mining: !v["mining"].is_null(),
        using_slot: using["slot"].as_i64().map(|s| s as i32),
        using_ticks: using["ticks"].as_u64().unwrap_or(0) as u32,
        shield_cooldown: p["shield_cooldown"].as_u64().unwrap_or(0) as u32,
        user_takeover_active: last_user_age_s.is_some_and(|age| age < 2.5),
        has_night_vision,
        time_of_day,
        ticks: v["ticks"].as_u64().unwrap_or(0),
        hurt_time: p["hurt_time"].as_u64().unwrap_or(0) as u32,
        sneaking: p["sneaking"].as_bool().unwrap_or(false),
        sprinting: p["sprinting"].as_bool().unwrap_or(false),
        looking_at_block,
        looking_at_entity,
        last_input_origin: inp["last_origin"].as_str().unwrap_or("").to_string(),
        last_user_age_s,
        user_since_agent: inp["user_since_agent"].as_u64().unwrap_or(0),
    })
}

fn mk_slot(slot: i32, item: String, count: i32, damage: i32) -> InventorySlot {
    InventorySlot {
        slot,
        item,
        count,
        damage,
    }
}

fn parse_slot_entry(s: &Value) -> Option<InventorySlot> {
    let slot = s["slot"].as_i64()? as i32;
    let st = if s["stack"].is_object() {
        &s["stack"]
    } else {
        s
    };
    let item = strip_mc_prefix(non_air(st["item"].as_str())?).to_string();
    Some(mk_slot(
        slot,
        item,
        st["count"].as_i64().unwrap_or(1) as i32,
        st["damage"].as_i64().unwrap_or(0) as i32,
    ))
}

pub fn parse_inventory(v: &Value) -> CtlResult<InventoryData> {
    check_err(v)?;
    let mut slots: Vec<InventorySlot> = ["hotbar", "main", "slots", "inventory"]
        .iter()
        .filter_map(|k| v[k].as_array())
        .flat_map(|a| a.iter().filter_map(parse_slot_entry))
        .collect();
    let mut armor = Vec::new();
    for s in v["armor"].as_array().into_iter().flatten() {
        let sid = s["slot"].as_i64().unwrap_or(560) as i32;
        let item = non_air(s["item"].as_str()).map(|x| strip_mc_prefix(x).to_string());
        if let Some(ref it) = item {
            slots.push(mk_slot(
                sid,
                it.clone(),
                1,
                s["damage"].as_i64().unwrap_or(0) as i32,
            ));
        }
        armor.push((sid, item));
    }
    let offhand =
        non_air(str2(&v["offhand"]["item"], &v["offhand"])).map(|x| strip_mc_prefix(x).to_string());
    if let Some(ref oh) = offhand {
        slots.push(mk_slot(564, oh.clone(), 1, 0));
    }
    Ok((slots, armor, offhand))
}

pub fn parse_menu_carried(v: &Value) -> Option<(String, i32)> {
    let c = Some(&v["carried"]).filter(|c| !c.is_null())?;
    if let Some(item) = non_air(c.as_str()) {
        return Some((strip_mc_prefix(item).to_string(), 1));
    }
    Some((
        strip_mc_prefix(non_air(c["item"].as_str())?).to_string(),
        c["count"].as_i64().unwrap_or(1) as i32,
    ))
}

pub fn parse_menu_slots(v: &Value) -> Vec<InventorySlot> {
    v["slots"]
        .as_array()
        .map(|a| a.iter().filter_map(parse_slot_entry).collect())
        .unwrap_or_default()
}

fn parse_entity(e: &Value) -> EntityInfo {
    let id = e["id"]
        .as_i64()
        .map(|n| n.to_string())
        .or_else(|| e["id"].as_str().map(str::to_string))
        .unwrap_or_default();
    let kind = e["kind"].as_str().unwrap_or("mob").to_string();
    let raw = if kind == "item" {
        str2(&e["item"]["item"], &e["type"]).unwrap_or("item")
    } else {
        e["type"].as_str().unwrap_or("")
    };
    let pos = vec3(&e["pos"]).or_else(|| vec3(&e["position"])).unwrap_or((
        e["x"].as_f64().unwrap_or(0.0),
        e["y"].as_f64().unwrap_or(0.0),
        e["z"].as_f64().unwrap_or(0.0),
    ));
    EntityInfo {
        id,
        kind,
        mob_type: strip_mc_prefix(raw).to_string(),
        pos,
        distance: e["distance"].as_f64().unwrap_or(999.0),
        health: e["health"].as_f64().unwrap_or(20.0),
    }
}

pub fn parse_entities(v: &Value) -> CtlResult<Vec<EntityInfo>> {
    check_err(v)?;
    Ok(v["entities"]
        .as_array()
        .into_iter()
        .flatten()
        .map(parse_entity)
        .collect())
}

fn parse_event_entry(e: &Value) -> HorizonEvent {
    let (seq, tick) = (
        e["seq"].as_u64().unwrap_or(0),
        e["tick"].as_u64().unwrap_or(0),
    );
    let s = |k: &str| e[k].as_str().unwrap_or("").to_string();
    let f = |k: &str| e[k].as_f64().unwrap_or(0.0);
    let i = |k: &str| e[k].as_i64().unwrap_or(0) as i32;
    let (pos, cause) = (
        vec3(&e["position"]).or_else(|| vec3(&e["pos"])),
        e["cause"].as_str().map(str::to_string),
    );
    macro_rules! ev { ($v:ident ( $($k:ident : $x:expr),* )) => { HorizonEvent::$v { seq, tick, $($k: $x),* } }; }
    match str2(&e["event"], &e["type"]).unwrap_or("") {
        "screen" => ev!(Screen(from: s("from"), to: s("to"))),
        "item" => ev!(Item(item: strip_mc_prefix(&s("item")).to_string(), delta: i("delta"))),
        "hurt" => ev!(Hurt(amount: f("amount"), cause: cause, health: f("health"), position: pos)),
        "heal" => ev!(Heal(amount: f("amount"), health: f("health"))),
        "food" => ev!(Food(food: i("food"), delta: i("delta"))),
        "death" => ev!(Death(cause: cause, position: pos)),
        "respawn" => ev!(Respawn()),
        "dimension" => ev!(Dimension(from: s("from"), to: s("to"))),
        "world" => ev!(World(name: s("name"), state: s("state"))),
        "chat" => ev!(Chat(text: s("text"))),
        "user-input" => ev!(UserInput(input: s("input"))),
        other => ev!(Other(kind: other.to_string())),
    }
}

pub fn parse_events(v: &Value) -> CtlResult<EventBatch> {
    check_err(v)?;
    let events = v["events"]
        .as_array()
        .into_iter()
        .flatten()
        .map(parse_event_entry)
        .collect();
    Ok(EventBatch {
        events,
        last: v["last"]
            .as_u64()
            .or_else(|| v["last_seq"].as_u64())
            .unwrap_or(0),
        skipped: v["skipped"].as_u64().unwrap_or(0),
    })
}

pub fn parse_simulation(v: &Value) -> CtlResult<Vec<ProjectileInfo>> {
    check_err(v)?;
    Ok(v["projectiles"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| ProjectileInfo {
            kind: str2(&p["type"], &p["kind"])
                .map(strip_mc_prefix)
                .unwrap_or("")
                .to_string(),
            pos: vec3(&p["pos"])
                .or_else(|| vec3(&p["position"]))
                .unwrap_or((0.0, 0.0, 0.0)),
            vel: vec3(&p["vel"])
                .or_else(|| vec3(&p["velocity"]))
                .unwrap_or((0.0, 0.0, 0.0)),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn j(raw: &str) -> Value {
        serde_json::from_str(raw).expect("valid json")
    }

    #[test]
    fn parses_events_simulation_and_looking_at() {
        let st = parse_state(&j(r#"{"ticks":43472,"player":{"health":18.5,"hurt_time":6,"sneaking":true,"sprinting":false},"looking_at":{"kind":"block","block":{"pos":[3,62,1],"state":"minecraft:netherrack","distance":1.6},"entity":{"type":"minecraft:blaze","distance":4.2}}}"#)).expect("state");
        assert!(st.ticks == 43472 && st.hurt_time == 6 && st.sneaking && !st.sprinting);
        assert!(st.looking_at_block == Some((BlockPos::new(3, 62, 1), "netherrack".into(), 1.6)));
        assert!(st.looking_at_entity == Some(("blaze".into(), 4.2)));

        let ev = parse_events(&j(r#"{"last":1680,"skipped":2,"events":[{"seq":1,"tick":10,"event":"hurt","amount":4.0,"cause":"minecraft:hot_floor","health":16.0,"position":[1.5,64.0,-2.5]},{"seq":2,"tick":11,"event":"death","cause":"minecraft:lava","position":[1.5,63.0,-2.5]},{"seq":3,"tick":12,"event":"screen","from":"inventory","to":"playing"},{"seq":4,"tick":13,"event":"dimension","from":"minecraft:overworld","to":"minecraft:the_nether"},{"seq":5,"tick":14,"event":"chat","text":"fortress at [10, ~, 20]"},{"seq":6,"tick":15,"event":"user-input","input":"key"},{"seq":7,"tick":16,"event":"item","item":"minecraft:cobblestone","delta":2}]}"#)).expect("events");
        assert!((ev.last, ev.skipped, ev.events.len()) == (1680, 2, 7));
        assert!(
            matches!(&ev.events[0], HorizonEvent::Hurt { cause: Some(c), position: Some(_), .. } if c == "minecraft:hot_floor")
        );
        assert!(
            matches!(&ev.events[2], HorizonEvent::Screen { from, to, .. } if from == "inventory" && to == "playing")
        );
        assert!(matches!(&ev.events[5], HorizonEvent::UserInput { input, .. } if input == "key"));

        let projs = parse_simulation(&j(r#"{"projectiles":[{"type":"minecraft:small_fireball","pos":[1.0,2.0,3.0],"vel":[0.1,0.0,-0.2]}]}"#)).expect("sim");
        assert!(projs.len() == 1 && projs[0].kind == "small_fireball");

        let menu = j(
            r#"{"carried":{"item":"minecraft:oak_planks","count":4},"slots":[{"slot":0,"stack":{"item":"minecraft:diamond_sword","count":1,"damage":2}},{"slot":1,"item":"minecraft:torch","count":8}]}"#,
        );
        assert!(parse_menu_carried(&menu) == Some(("oak_planks".into(), 4)));
        let slots = parse_menu_slots(&menu);
        assert!(slots.len() == 2 && slots[0].item == "diamond_sword" && slots[1].item == "torch");
    }

    #[test]
    fn user_takeover_respects_last_user_age_even_when_origin_agent() {
        let active = parse_state(&j(
            r#"{"input":{"last_origin":"agent","last_user_age_s":1.2,"user_since_agent":0}}"#,
        ))
        .expect("active");
        assert!(active.user_takeover_active && active.last_input_origin == "agent");
        let expired = parse_state(&j(
            r#"{"input":{"last_origin":"user","last_user_age_s":2.5,"user_since_agent":5}}"#,
        ))
        .expect("expired");
        assert!(!expired.user_takeover_active);
    }
}
