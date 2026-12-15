//! Magic loot (Java `MagicItemLootFunction`, `MagicLoot`): the `dndclasses:magic_item` loot
//! function (tier, +N, identified, curse roll), and the placement table that adds magic pools to
//! the mod's and vanilla's loot tables as they load.

use std::sync::OnceLock;

use mod_api::serde_json::{Value, json};
use mod_api::{Compound, ItemKey, ItemStack, LootStack, Tag};

use super::curse::{self, Curse};
use super::registry::{self, Gear};
use super::tier::{MagicKind, MagicTier};
use super::{data, fresh_uuid};
use crate::items::armor;

pub const FUNCTION: &str = "dndclasses:magic_item";

/// Every item the loot function needs to tell apart without a host: the defs, the mod's armor and
/// vanilla's +N-able gear. Filled at registration.
static KEYS: OnceLock<Vec<(ItemKey, String)>> = OnceLock::new();

fn vanilla_gear() -> Vec<String> {
    let mut ids = Vec::new();
    for m in [
        "wooden",
        "stone",
        "copper",
        "iron",
        "golden",
        "diamond",
        "netherite",
    ] {
        ids.push(format!("minecraft:{m}_sword"));
        ids.push(format!("minecraft:{m}_axe"));
    }
    for m in [
        "leather",
        "chainmail",
        "copper",
        "iron",
        "golden",
        "diamond",
        "netherite",
    ] {
        for p in ["helmet", "chestplate", "leggings", "boots"] {
            ids.push(format!("minecraft:{m}_{p}"));
        }
    }
    for id in ["turtle_helmet", "trident", "bow", "crossbow"] {
        ids.push(format!("minecraft:{id}"));
    }
    ids
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let mut ids: Vec<String> = registry::DEFS.iter().map(|d| d.item.to_owned()).collect();
    for set in armor::SETS {
        for (piece, _) in armor::PIECES {
            ids.push(format!("dndclasses:{}_{piece}", set.id));
        }
    }
    ids.extend(vanilla_gear());
    let keys = ids.into_iter().map(|id| (r.item_key(&id), id)).collect();
    let _ = KEYS.set(keys);
}

fn id_of(key: ItemKey) -> Option<&'static str> {
    KEYS.get()?
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, id)| id.as_str())
}

fn roll() -> f32 {
    (fresh_uuid() % 1_000_000) as f32 / 1_000_000.0
}

/// The parsed function JSON (Java `MagicItemLootFunction.Serializer.fromJson`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Params {
    pub tier: Option<MagicTier>,
    pub plus: Option<i32>,
    pub identified: bool,
    /// Negative: the tier's default chance.
    pub curse_chance: f32,
}

pub fn parse(data: &Value) -> Params {
    let tier = data
        .get("tier")
        .or_else(|| data.get("rarity"))
        .and_then(Value::as_str)
        .and_then(MagicTier::by_id);
    Params {
        tier,
        plus: data.get("plus").and_then(Value::as_i64).map(|p| p as i32),
        identified: data
            .get("identified")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        curse_chance: data
            .get("curse_chance")
            .and_then(Value::as_f64)
            .map_or(-1.0, |c| c as f32),
    }
}

/// Java `MagicItemLootFunction.apply`.
pub fn apply(
    item_id: &str,
    stack: &mut ItemStack,
    tier: Option<MagicTier>,
    plus: Option<i32>,
    identified: bool,
) {
    let def = registry::def_for(item_id);
    let stored = data::stored_tier(stack);
    let can_plus = registry::gear_of(item_id) != Gear::None;
    // No tier given and the stack already has one (an outer pass over a tier table): keep it.
    if tier.is_none() && def.is_none() && stored.is_some() {
        if let Some(p) = plus.filter(|_| can_plus) {
            data::set_plus(stack, p.min(data::MAX_PLUS));
        }
        data::set_identified(stack, identified);
        return;
    }
    let effective = tier.or(def.map(|d| d.tier)).unwrap_or(MagicTier::Uncommon);
    if tier.is_some() || def.is_none() {
        data::set_tier(stack, effective);
    }
    if def.is_none() && can_plus {
        let n = plus.unwrap_or(effective.default_plus());
        if n > 0 {
            data::set_plus(stack, n.min(data::MAX_PLUS));
        }
    }
    data::set_identified(stack, identified);
}

fn can_curse(item_id: &str, stack: &ItemStack) -> bool {
    registry::info_of(item_id, stack).is_some_and(|i| {
        !matches!(
            i.kind,
            MagicKind::Potion | MagicKind::Scroll | MagicKind::Consumable
        )
    })
}

/// Java `MagicItemLootFunction.rollCurse`, with `roll` in `0..1`.
pub fn roll_curse(
    item_id: &str,
    stack: &mut ItemStack,
    chance: f32,
    identified: bool,
    roll: f32,
    pick: f64,
) {
    if !can_curse(item_id, stack) {
        return;
    }
    let def = registry::def_for(item_id);
    let fixed = def.and_then(|d| d.fixed_curse).and_then(Curse::by_id);
    if !data::curse(stack).is_empty() {
        // Already rolled (an outer function over a tier table): identified loot is known goods.
        if identified {
            if fixed.is_none() && chance < 0.0 {
                data::set_curse(stack, "");
            }
            data::set_curse_known(stack, true);
        }
        return;
    }
    let curse = match fixed {
        Some(c) => c,
        None => {
            if identified && chance < 0.0 {
                return;
            }
            let p = if chance >= 0.0 {
                chance
            } else {
                registry::info_of(item_id, stack).map_or(0.0, |i| curse::default_chance(i.tier))
            };
            if p <= 0.0 || roll >= p {
                return;
            }
            Curse::random(pick)
        }
    };
    data::set_curse(stack, curse.id());
    data::set_curse_known(stack, identified);
}

/// `loot_function` for `dndclasses:magic_item`.
pub fn loot_function(kind: &str, json: &Value, stack: &mut LootStack) {
    if kind != FUNCTION {
        return;
    }
    let params = parse(json);
    // Unknown items (not a def, mod armor or vanilla gear) still get a tier, as in the Java.
    let item_id = id_of(stack.item).unwrap_or("");
    edit_custom_data(stack, |scratch| {
        apply(
            item_id,
            scratch,
            params.tier,
            params.plus,
            params.identified,
        );
        roll_curse(
            item_id,
            scratch,
            params.curse_chance,
            params.identified,
            roll(),
            f64::from(roll()),
        );
    });
}

/// Runs `f` on a scratch stack carrying the loot stack's custom data, then writes that data back
/// (loot functions see a `LootStack`, not an `ItemStack`).
pub fn edit_custom_data(stack: &mut LootStack, f: impl FnOnce(&mut ItemStack)) {
    let mut scratch = ItemStack::of(stack.item);
    let existing = stack
        .components
        .iter()
        .rev()
        .find(|(id, _)| id == "minecraft:custom_data")
        .cloned();
    if let Some((_, Some(tag))) = existing {
        let mut patch = Compound::new();
        patch.insert("minecraft:custom_data".into(), tag);
        let _ = scratch.apply_components(&patch);
    }
    f(&mut scratch);
    let custom = crate::items::stack::component(&scratch, "minecraft:custom_data").cloned();
    stack
        .components
        .retain(|(id, _)| id != "minecraft:custom_data");
    stack.components.push((
        "minecraft:custom_data".into(),
        custom.or(Some(Tag::Compound(Compound::new()))),
    ));
}

// --- placements (design 3.7 sources and 3.8 pools) ---

#[derive(Clone, Copy)]
enum Entry {
    Tier(MagicTier, u32),
    Named(&'static str),
    Plain(&'static str, u32, u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Chest,
    Entity,
    Gameplay { identified: bool },
    Vanilla,
}

struct Placement {
    source: Source,
    table: &'static str,
    chance: f32,
    entries: &'static [Entry],
}

use Entry::{Named, Plain, Tier};
use MagicTier::{Legendary as L, Rare as R, Uncommon as U, VeryRare as VR};

const fn chest(table: &'static str, chance: f32, entries: &'static [Entry]) -> Placement {
    Placement {
        source: Source::Chest,
        table,
        chance,
        entries,
    }
}
const fn entity(table: &'static str, chance: f32, entries: &'static [Entry]) -> Placement {
    Placement {
        source: Source::Entity,
        table,
        chance,
        entries,
    }
}
const fn gameplay(
    table: &'static str,
    chance: f32,
    identified: bool,
    entries: &'static [Entry],
) -> Placement {
    Placement {
        source: Source::Gameplay { identified },
        table,
        chance,
        entries,
    }
}
const fn vanilla(table: &'static str, chance: f32, entries: &'static [Entry]) -> Placement {
    Placement {
        source: Source::Vanilla,
        table,
        chance,
        entries,
    }
}

const DF_ROOMS: &[Entry] = &[Tier(U, 75), Tier(R, 25)];
const LAIR: &[Entry] = &[Tier(R, 70), Tier(VR, 30)];
const STRONGHOLD: &[Entry] = &[Tier(U, 40), Tier(R, 50), Tier(VR, 10)];
const LIBRARY: &[Entry] = &[Tier(R, 70), Tier(VR, 30)];
const SCROLLS: &[Entry] = &[Plain("dndclasses:scroll_of_identify", 1, 2)];
const ONE_U: &[Entry] = &[Tier(U, 1)];

static PLACEMENTS: &[Placement] = &[
    chest("goblin_camp", 0.25, ONE_U),
    chest(
        "goblin_camp",
        0.03,
        &[Named("dndclasses:wand_of_magic_missiles")],
    ),
    chest("goblin_camp", 0.01, &[Named("dndclasses:burglars_ring")]),
    chest("goblin_camp_supplies", 0.10, ONE_U),
    chest("dwarven_fortress_forge", 0.15, DF_ROOMS),
    chest("dwarven_fortress_mine", 0.15, DF_ROOMS),
    chest("dwarven_fortress_barracks", 0.15, DF_ROOMS),
    chest("dwarven_fortress_brewhall", 0.15, DF_ROOMS),
    chest(
        "dwarven_fortress_forge",
        0.03,
        &[Named("dndclasses:immovable_rod")],
    ),
    chest(
        "dwarven_fortress_barracks",
        0.03,
        &[Named("dndclasses:periapt_of_wound_closure")],
    ),
    chest(
        "dwarven_fortress_brewhall",
        0.03,
        &[Named("dndclasses:doss_lute")],
    ),
    chest(
        "dwarven_fortress_treasury",
        0.60,
        &[Tier(U, 50), Tier(R, 45), Tier(VR, 5)],
    ),
    chest(
        "dwarven_fortress_treasury",
        0.03,
        &[Named("dndclasses:bag_of_holding")],
    ),
    chest(
        "dwarven_fortress_treasury",
        0.03,
        &[Named("dndclasses:amulet_of_health")],
    ),
    chest("dragon_lair", 1.0, LAIR),
    chest(
        "dragon_lair",
        0.06,
        &[Named("dndclasses:storm_chaser_boots")],
    ),
    chest("frost_lair", 1.0, LAIR),
    chest("frost_lair", 0.08, &[Named("dndclasses:frostbrand")]),
    chest(
        "beholder_lair",
        1.0,
        &[Tier(R, 40), Tier(VR, 45), Tier(L, 15)],
    ),
    chest("beholder_lair", 0.04, &[Named("dndclasses:immovable_rod")]),
    chest(
        "beholder_lair",
        0.02,
        &[Named("dndclasses:eye_of_the_tyrant")],
    ),
    chest("beholder_lair", 0.04, &[Named("dndclasses:portable_hole")]),
    chest(
        "ancient_red_hoard",
        1.0,
        &[Tier(R, 50), Tier(VR, 40), Tier(L, 10)],
    ),
    chest(
        "ancient_red_hoard_coffer",
        1.0,
        &[Tier(VR, 50), Tier(L, 50)],
    ),
    chest(
        "ancient_red_hoard_coffer",
        0.25,
        &[Named("dndclasses:tome_of_clear_thought")],
    ),
    chest(
        "ancient_red_hoard_coffer",
        0.10,
        &[Named("dndclasses:deck_of_many_things")],
    ),
    chest(
        "ancient_red_hoard_coffer",
        0.15,
        &[Named("dndclasses:vorpal_sword")],
    ),
    chest("dragon_temple_cell", 0.08, ONE_U),
    chest("dragon_temple_reliquary", 1.0, &[Tier(R, 90), Tier(VR, 10)]),
    chest("orc_stronghold_yurt", 0.05, ONE_U),
    chest("orc_stronghold_armory", 0.15, DF_ROOMS),
    chest("orc_stronghold_hoard", 0.60, STRONGHOLD),
    chest("brimstone_sanctum_refuge", 0.05, ONE_U),
    chest("brimstone_sanctum_market", 0.05, ONE_U),
    chest("brimstone_sanctum_den", 0.12, &[Tier(U, 80), Tier(R, 20)]),
    chest("brimstone_sanctum_altar", 0.60, STRONGHOLD),
    chest("cogsdeep_commons", 0.05, ONE_U),
    chest("cogsdeep_workshop", 0.05, ONE_U),
    chest("cogsdeep_gems", 0.12, &[Tier(U, 80), Tier(R, 20)]),
    chest("cogsdeep_vault", 0.60, STRONGHOLD),
    chest("cogsdeep_vault", 0.06, &[Named("dndclasses:portable_hole")]),
    chest("drow_shrine", 0.03, &[Named("dndclasses:piwafwi")]),
    chest("drow_spire_cells", 0.10, &[Tier(U, 70), Tier(R, 30)]),
    chest("drow_spire_loft", 1.0, &[Tier(R, 60), Tier(VR, 40)]),
    chest("drow_spire_loft", 0.15, &[Named("dndclasses:piwafwi")]),
    chest(
        "hobbit_harvest",
        0.02,
        &[Named("dndclasses:decanter_of_endless_water")],
    ),
    entity("goblin_warlord", 0.50, &[Tier(R, 1)]),
    entity("magmamuncher_alpha", 0.50, &[Tier(R, 1)]),
    entity("orc_war_chief", 0.50, &[Tier(R, 1)]),
    entity("lich", 1.0, &[Tier(VR, 80), Tier(L, 20)]),
    entity("lich", 0.10, &[Named("dndclasses:tome_of_clear_thought")]),
    entity("beholder", 1.0, &[Tier(VR, 80), Tier(L, 20)]),
    entity(
        "beholder",
        0.10,
        &[Named("dndclasses:tome_of_clear_thought")],
    ),
    entity("drow_matron", 0.15, &[Tier(L, 1)]),
    entity("ancient_red_dragon", 1.0, &[Tier(VR, 60), Tier(L, 40)]),
    entity(
        "river_pikehorn",
        0.05,
        &[Named("dndclasses:decanter_of_endless_water")],
    ),
    entity("kobold_dragonshield", 0.15, ONE_U),
    chest(
        "ancient_red_hoard",
        1.0,
        &[Plain("dndclasses:kobold_trinket", 1, 3)],
    ),
    chest("kobold_hoard", 0.20, &[Tier(U, 85), Tier(R, 15)]),
    chest("kobold_hoard", 0.02, &[Named("dndclasses:sending_stone")]),
    gameplay("bounty_minor", 0.10, true, ONE_U),
    gameplay(
        "bounty_minor",
        0.05,
        true,
        &[Named("dndclasses:wand_of_magic_missiles")],
    ),
    gameplay(
        "bounty_minor",
        0.03,
        true,
        &[Named("dndclasses:sending_stone")],
    ),
    gameplay("bounty_major", 0.35, true, &[Tier(U, 60), Tier(R, 40)]),
    gameplay(
        "bounty_major",
        0.03,
        true,
        &[Named("dndclasses:periapt_of_wound_closure")],
    ),
    gameplay("bounty_major", 0.03, true, &[Named("dndclasses:doss_lute")]),
    gameplay("goblin_raid_hobbit_village", 0.20, false, ONE_U),
    gameplay("goblin_raid_dwarven_fortress", 0.20, false, ONE_U),
    gameplay("goblin_raid_elven_enclave", 0.20, false, ONE_U),
    gameplay("goblin_raid_dragon_temple", 0.20, false, ONE_U),
    gameplay("goblin_raid_wilds", 0.20, false, ONE_U),
    gameplay(
        "goblin_raid_hobbit_village",
        0.02,
        false,
        &[Named("dndclasses:burglars_ring")],
    ),
    vanilla("simple_dungeon", 0.08, ONE_U),
    vanilla("abandoned_mineshaft", 0.08, ONE_U),
    vanilla("desert_pyramid", 0.08, ONE_U),
    vanilla("jungle_temple", 0.08, ONE_U),
    vanilla(
        "simple_dungeon",
        0.02,
        &[Named("dndclasses:wand_of_magic_missiles")],
    ),
    vanilla(
        "abandoned_mineshaft",
        0.02,
        &[Named("dndclasses:wand_of_magic_missiles")],
    ),
    vanilla("stronghold_library", 0.20, LIBRARY),
    vanilla("stronghold_library", 0.25, SCROLLS),
    vanilla("woodland_mansion", 0.20, LIBRARY),
    vanilla("woodland_mansion", 0.25, SCROLLS),
    vanilla("bastion_treasure", 0.20, LIBRARY),
    vanilla("bastion_treasure", 0.25, SCROLLS),
    vanilla("ancient_city", 0.20, LIBRARY),
    vanilla("ancient_city", 0.25, SCROLLS),
    vanilla(
        "stronghold_library",
        0.10,
        &[Plain("dndclasses:scroll_of_remove_curse", 1, 1)],
    ),
    vanilla(
        "stronghold_library",
        0.04,
        &[Named("dndclasses:amulet_of_health")],
    ),
    vanilla(
        "stronghold_library",
        0.03,
        &[Named("dndclasses:mace_of_disruption")],
    ),
    vanilla(
        "stronghold_library",
        0.02,
        &[Named("dndclasses:tome_of_clear_thought")],
    ),
    vanilla("end_city_treasure", 0.15, &[Tier(VR, 85), Tier(L, 15)]),
    vanilla(
        "woodland_mansion",
        0.02,
        &[Named("dndclasses:deck_of_many_things")],
    ),
];

fn table_id(p: &Placement) -> String {
    match p.source {
        Source::Chest => format!("dndclasses:chests/{}", p.table),
        Source::Entity => format!("dndclasses:entities/{}", p.table),
        Source::Gameplay { .. } => format!("dndclasses:gameplay/{}", p.table),
        Source::Vanilla => format!("minecraft:chests/{}", p.table),
    }
}

fn magic_function(identified: bool) -> Value {
    json!({ "function": FUNCTION, "identified": identified })
}

/// One placement as a loot pool (Java `MagicLoot.build`).
fn pool_json(p: &Placement) -> Value {
    let identified = matches!(p.source, Source::Gameplay { identified: true });
    let mut conditions = Vec::new();
    if p.source == Source::Entity {
        conditions.push(json!({ "condition": "minecraft:killed_by_player" }));
    }
    if p.chance < 1.0 {
        conditions.push(json!({ "condition": "minecraft:random_chance", "chance": p.chance }));
    }
    let entries: Vec<Value> = p
        .entries
        .iter()
        .map(|e| match *e {
            Tier(tier, weight) => {
                let mut entry = json!({
                    "type": "minecraft:loot_table",
                    "value": format!("dndclasses:magic/{}", tier.id()),
                    "weight": weight,
                });
                if identified {
                    entry["functions"] = json!([magic_function(true)]);
                }
                entry
            }
            Named(item) => {
                let mut functions = vec![];
                if item == "dndclasses:sending_stone" {
                    // Always a pair: a stack of 2 sharing one pair id (`wondrous::sending`).
                    functions.push(json!({ "function": "dndclasses:sending_stone_pair" }));
                }
                functions.push(magic_function(identified));
                json!({ "type": "minecraft:item", "name": item, "functions": functions })
            }
            Plain(item, min, max) => {
                let mut entry = json!({ "type": "minecraft:item", "name": item });
                if max > 1 {
                    entry["functions"] = json!([{
                        "function": "minecraft:set_count",
                        "count": { "type": "minecraft:uniform", "min": min, "max": max },
                    }]);
                }
                entry
            }
        })
        .collect();
    json!({ "rolls": 1, "conditions": conditions, "entries": entries })
}

// --- boss and monster drops (Java `BossItemDrops`) ---

/// (mob, item, chance, chance per Looting level): one pool each on `dndclasses:entities/<mob>`,
/// needing a player kill, the item unidentified.
pub const BOSS_DROPS: &[(&str, &str, f32, f32)] = &[
    ("goblin_warlord", "dndclasses:warlords_warhorn", 0.35, 0.0),
    (
        "magmamuncher_alpha",
        "dndclasses:heart_of_the_furnace",
        0.20,
        0.05,
    ),
    (
        "lightning_chaser",
        "dndclasses:storm_chaser_boots",
        0.12,
        0.03,
    ),
    ("wyvern", "dndclasses:wyvern_scale_cloak", 0.08, 0.0),
    ("ember_wyvern", "dndclasses:wyvern_scale_cloak", 0.08, 0.0),
    ("owlbear", "dndclasses:belt_of_owlbear_might", 0.08, 0.02),
    (
        "mind_flayer",
        "dndclasses:tome_of_clear_thought",
        0.08,
        0.02,
    ),
    ("frost_drake", "dndclasses:frostbrand", 0.10, 0.05),
    ("lich", "dndclasses:mace_of_disruption", 0.25, 0.0),
    ("lich", "dndclasses:phylactery_locket", 0.20, 0.0),
    ("beholder", "dndclasses:eye_of_the_tyrant", 0.12, 0.03),
    ("medusa", "dndclasses:gorgons_gaze", 0.25, 0.05),
    // The Matron Mother always drops her Scourge; the Ancient Red Dragon its Scale Mail.
    ("drow_matron", "dndclasses:matrons_scourge", 1.0, 0.0),
    (
        "ancient_red_dragon",
        "dndclasses:red_dragon_scale_mail",
        1.0,
        0.0,
    ),
    // Troll: only on its true (burned) death, since its table only rolls then.
    ("troll", "dndclasses:periapt_of_wound_closure", 0.06, 0.02),
];

/// Java `RandomChanceWithLootingLootCondition(chance, perLooting)`: `chance + perLooting x level`.
fn looting_chance(chance: f32, per_looting: f32) -> Value {
    if per_looting == 0.0 {
        return json!({ "condition": "minecraft:random_chance", "chance": chance });
    }
    json!({
        "condition": "minecraft:random_chance_with_enchanted_bonus",
        "enchantment": "minecraft:looting",
        "unenchanted_chance": chance,
        "enchanted_chance": {
            "type": "minecraft:linear",
            "base": chance + per_looting,
            "per_level_above_first": per_looting
        }
    })
}

fn boss_pools(id: &str) -> Vec<Value> {
    let Some(mob) = id.strip_prefix("dndclasses:entities/") else {
        return Vec::new();
    };
    BOSS_DROPS
        .iter()
        .filter(|d| d.0 == mob)
        .map(|&(_, item, chance, per)| {
            json!({
                "rolls": 1,
                "conditions": [{ "condition": "minecraft:killed_by_player" }, looting_chance(chance, per)],
                "entries": [{ "type": "minecraft:item", "name": item, "functions": [magic_function(false)] }]
            })
        })
        .collect()
}

/// `loot_table_load`: appends this table's magic pools. Java skips vanilla tables a datapack
/// replaced; the hook can't tell (see GAPS.md).
pub fn loot_table_load(id: &str, table: &mut Value) {
    let pools: Vec<Value> = PLACEMENTS
        .iter()
        .filter(|p| table_id(p) == id)
        .map(pool_json)
        .chain(boss_pools(id))
        .collect();
    if pools.is_empty() {
        return;
    }
    let Some(obj) = table.as_object_mut() else {
        return;
    };
    let list = obj
        .entry("pools")
        .or_insert_with(|| Value::Array(Vec::new()));
    if let Some(list) = list.as_array_mut() {
        list.extend(pools);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boss_drops_need_a_player_kill_and_scale_with_looting() {
        let mut beholder = json!({});
        loot_table_load("dndclasses:entities/beholder", &mut beholder);
        let pools = beholder["pools"].as_array().unwrap();
        let pool = pools
            .iter()
            .find(|p| p["entries"][0]["name"] == "dndclasses:eye_of_the_tyrant")
            .unwrap();
        assert_eq!(
            pool["conditions"][1]["enchanted_chance"]["per_level_above_first"]
                .as_f64()
                .unwrap() as f32,
            0.03
        );
        assert_eq!(boss_pools("dndclasses:entities/lich").len(), 2);
    }

    #[test]
    fn placements_build_pools() {
        let mut table = json!({ "pools": [] });
        loot_table_load("minecraft:chests/stronghold_library", &mut table);
        let pools = table["pools"].as_array().unwrap();
        assert_eq!(pools.len(), 6);
        assert_eq!(
            pools[0]["conditions"][0]["chance"].as_f64().unwrap() as f32,
            0.20
        );
        assert_eq!(pools[0]["entries"][0]["value"], "dndclasses:magic/rare");
        let mut lich = json!({});
        loot_table_load("dndclasses:entities/lich", &mut lich);
        assert_eq!(
            lich["pools"][0]["conditions"][0]["condition"],
            "minecraft:killed_by_player"
        );
        let mut none = json!({ "pools": [] });
        loot_table_load("minecraft:blocks/stone", &mut none);
        assert!(none["pools"].as_array().unwrap().is_empty());
    }

    #[test]
    fn params_parse_like_the_java() {
        let p = parse(&json!({ "rarity": "very_rare", "plus": 2, "identified": true }));
        assert_eq!(
            p,
            Params {
                tier: Some(VR),
                plus: Some(2),
                identified: true,
                curse_chance: -1.0
            }
        );
        assert_eq!(parse(&json!({})).curse_chance, -1.0);
    }
}
