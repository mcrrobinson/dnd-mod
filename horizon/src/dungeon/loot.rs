//! Dungeon loot (Java `DungeonLoot`, `HoardCofferBlock`, `HoardCofferBlockEntity`). Table names carry the
//! theme, the room and the Challenge tier, so a chest needs nothing but its loot table id:
//!
//! - `dndclasses:chests/dungeon/<theme>_<room>_t<tier>`: room chests, locked with the tier's lock DC
//! - `dndclasses:chests/dungeon/vault_t<tier>` and `vault_salvage`: the Hoard Coffer, plus
//!   `<theme>_vault_t<tier>` on a full roll
//! - `dndclasses:gameplay/dungeon_elite_t<tier>`: one extra roll from each Veteran a player kills

use mod_api::{EntityRef, InteractionResult, LevelRef, ServerHost, SoundSource, UseItemOnEvent, UseWithoutItemEvent};

use super::access;
use super::state::{CofferClaim, Theme};
use crate::quest::util::{Color, TextExt, tr};

pub const HOARD_COFFER: &str = "dndclasses:hoard_coffer";
pub const CHEST_PREFIX: &str = "chests/dungeon/";
/// Lock DC by tier, and the extra for a class-gated side vault.
const TIER_DC: [i32; 4] = [12, 13, 15, 17];
pub const SIDE_VAULT_DC_BONUS: i32 = 2;

/// The theme's word in loot table names: crypt, warren, ruin.
pub fn prefix(theme: Theme) -> &'static str {
    match theme {
        Theme::Crypt => "crypt",
        Theme::GoblinWarren => "warren",
        Theme::DwarvenRuin => "ruin",
    }
}

pub fn chest_table(theme: Theme, room: &str, tier: i32) -> String {
    format!("dndclasses:{CHEST_PREFIX}{}_{room}_t{}", prefix(theme), tier.clamp(1, 4))
}

pub fn vault_table(tier: i32) -> String {
    format!("dndclasses:{CHEST_PREFIX}vault_t{}", tier.clamp(1, 4))
}

/// The theme's extra roll on top of a full Hoard Coffer roll (a theme without one rolls the empty table).
pub fn theme_vault_table(theme: Theme, tier: i32) -> String {
    format!("dndclasses:{CHEST_PREFIX}{}_vault_t{}", prefix(theme), tier.clamp(1, 4))
}

pub fn salvage_table() -> String {
    format!("dndclasses:{CHEST_PREFIX}vault_salvage")
}

pub fn elite_table(tier: i32) -> String {
    format!("dndclasses:gameplay/dungeon_elite_t{}", tier.clamp(1, 4))
}

pub fn tier_dc(tier: i32) -> i32 {
    TIER_DC[(tier.clamp(1, 4) - 1) as usize]
}

/// The lock DC of a dungeon chest table: 12/13/15/17 by tier, +2 for a side vault. None for any other table.
pub fn lock_dc(table: &str) -> Option<i32> {
    let path = table.strip_prefix("dndclasses:")?;
    if !path.starts_with(CHEST_PREFIX) {
        return None;
    }
    let tier = path
        .rsplit_once("_t")
        .and_then(|(_, t)| t.parse::<i32>().ok())
        .filter(|t| (1..=4).contains(t))
        .unwrap_or(1);
    let dc = tier_dc(tier);
    Some(if path.contains("side_vault") { dc + SIDE_VAULT_DC_BONUS } else { dc })
}

fn roll(host: &mut dyn ServerHost, level: LevelRef, table: &str, origin: [f64; 3], entity: Option<EntityRef>) -> Vec<mod_api::ItemStack> {
    level.roll_loot(host, table, origin, None, entity).ok().flatten().unwrap_or_default()
}

/// A Veteran's extra roll, dropped where it died, when a player killed it.
// TODO(horizon-api): the `doMobLoot` game rule isn't readable; the drop always happens.
pub fn drop_elite_loot(host: &mut dyn ServerHost, level: LevelRef, dim: &str, mob: EntityRef, tags: &[String], killer: u32) {
    let Some(killer) = host.entity(killer).filter(|k| k.uuid(host).is_some_and(|u| host.player(u).is_some())) else {
        return;
    };
    let at = mob.position(host).unwrap_or_default();
    let tier = super::encounters::room_of(tags)
        .and_then(|(key, _)| super::get(dim, key))
        .or_else(|| super::containing(dim, access::block_of(at)))
        .map_or(1, |s| s.tier());
    let table = elite_table(tier);
    let drops = roll(host, level, &table, at, Some(killer));
    let n = drops.len();
    for stack in drops {
        let _ = level.spawn_item(host, at[0], at[1] + 0.5, at[2], stack, 10);
    }
    log::info!("[DungeonLoot] Veteran dropped {n} extra stack(s) from {table}");
}

// ------------------------------------------------------------------ the Hoard Coffer

/// The coffer's dungeon: its start key from worldgen, else the dungeon it stands in.
fn coffer_dungeon(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<i64> {
    let dim = super::dim_of(host, level);
    let data = host.block_entity(level, pos).and_then(|b| b.data(host)).unwrap_or_default();
    match data.get(&"StartKey".into()) {
        Some(mod_api::Tag::Long(k)) if super::get(&dim, *k).is_some() => Some(*k),
        _ => super::find(&dim, pos).map(|s| s.start_key),
    }
}

/// A player opens the coffer: shut while the dungeon stands; otherwise the player's first roll
/// (`vault_t<tier>` and the theme's extra), or after a repopulation and fresh clear the salvage roll, straight
/// into their inventory.
fn open(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], player: mod_api::PlayerRef) {
    let uuid = player.uuid();
    let dim = super::dim_of(host, level);
    let Some(key) = coffer_dungeon(host, level, pos) else {
        crate::quest::host::action_bar(host, uuid, tr("dungeon.dndclasses.coffer.none", vec![]).color(Color::Gray));
        return;
    };
    let Some((claim, theme, tier)) = super::edit(&dim, key, |s| (s.claim_coffer(uuid), s.theme, s.tier())) else { return };
    let centre = access::centre(pos);
    match claim {
        CofferClaim::Locked => {
            crate::quest::host::action_bar(host, uuid, tr("dungeon.dndclasses.coffer.locked", vec![]).color(Color::Red));
            access::sound(host, level, centre, "minecraft:block.chest.locked", SoundSource::Blocks, 1.0, 0.8);
        }
        CofferClaim::None => {
            crate::quest::host::action_bar(host, uuid, tr("dungeon.dndclasses.coffer.claimed", vec![]).color(Color::Gray));
            access::sound(host, level, centre, "minecraft:block.chest.locked", SoundSource::Blocks, 0.6, 1.2);
        }
        CofferClaim::Full | CofferClaim::Salvage => {
            let full = claim == CofferClaim::Full;
            let table = if full { vault_table(tier) } else { salvage_table() };
            let mut loot = roll(host, level, &table, centre, Some(player.entity()));
            if full {
                loot.extend(roll(host, level, &theme_vault_table(theme, tier), centre, Some(player.entity())));
            }
            let stacks = loot.len();
            let items: u32 = loot.iter().map(|s| s.count()).sum();
            for stack in loot {
                crate::quest::host::give_stack(host, uuid, stack);
            }
            log::info!("[DungeonLoot] {} took a {claim:?} roll from the Hoard Coffer of {key} ({table}): {stacks} stack(s)", crate::quest::host::name(host, uuid));
            let key = if full { "dungeon.dndclasses.coffer.full" } else { "dungeon.dndclasses.coffer.salvage" };
            let message = tr(key, vec![crate::quest::util::lit(items.to_string())]).color(if full { Color::Gold } else { Color::Yellow });
            crate::quest::host::action_bar(host, uuid, message);
            access::sound(host, level, centre, "minecraft:block.chest.open", SoundSource::Blocks, 1.0, 0.9);
            if full {
                access::sound(host, level, centre, "minecraft:entity.player.levelup", SoundSource::Blocks, 0.7, 1.2);
            }
            let (particle, count) = if full { ("minecraft:totem_of_undying", 30) } else { ("minecraft:wax_off", 10) };
            access::particles(host, level, particle, [centre[0], centre[1] + 0.5, centre[2]], [0.3, 0.3, 0.3], 0.2, count);
        }
    }
}

fn on_use(host: &mut dyn ServerHost, click: &mod_api::BlockClick<'_>) -> Option<InteractionResult> {
    if click.hand == mod_api::Hand::Main
        && let Some(player) = host.player(click.player)
        && let Some(level) = player.level(host)
    {
        open(host, level, click.pos, player);
    }
    Some(InteractionResult::Consume)
}

struct CofferPart;

#[mod_api::horizon_part]
impl mod_api::BlockPart for CofferPart {
    fn use_without_item(&self, host: &mut dyn ServerHost, event: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        on_use(host, event.click)
    }

    fn use_item_on(&self, host: &mut dyn ServerHost, event: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        on_use(host, event.click)
    }
}

struct CofferEntity;

#[mod_api::horizon_part]
impl mod_api::BlockPart for CofferEntity {}

#[mod_api::horizon_part]
impl mod_api::BlockEntityPart for CofferEntity {}

pub fn register(r: &mut dyn mod_api::Registrar) {
    crate::d20::lockpicking::set_dungeon_dc(lock_dc);
    let coffer = r.block_key(HOARD_COFFER);
    r.block_part(coffer, CofferPart);
    // The coffer keeps its dungeon's start key (worldgen's `StartKey`) in its own data.
    let kind = r.block_entity_type("hoard_coffer").blocks(&["hoard_coffer"]).build();
    if let Err(e) = r.block_entity_part(&kind, CofferEntity) {
        log::warn!("[Dungeon] coffer part refused: {e:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_and_locks() {
        assert_eq!(chest_table(Theme::GoblinWarren, "encounter", 9), "dndclasses:chests/dungeon/warren_encounter_t4");
        assert_eq!(lock_dc("dndclasses:chests/dungeon/crypt_encounter_t3"), Some(15));
        assert_eq!(lock_dc("dndclasses:chests/dungeon/ruin_side_vault_t2"), Some(15));
        assert_eq!(lock_dc("dndclasses:chests/dungeon/vault_salvage"), Some(12));
        assert_eq!(lock_dc("minecraft:chests/simple_dungeon"), None);
    }

    #[test]
    fn shipped_tables_exist() {
        let root = format!("{}/data/dndclasses/loot_table/", env!("CARGO_MANIFEST_DIR"));
        for tier in 1..=4 {
            for table in [vault_table(tier), elite_table(tier), chest_table(Theme::Crypt, "encounter", tier)] {
                let path = format!("{root}{}.json", table.trim_start_matches("dndclasses:"));
                assert!(std::path::Path::new(&path).exists(), "{path}");
            }
        }
        assert!(std::path::Path::new(&format!("{root}{}.json", salvage_table().trim_start_matches("dndclasses:"))).exists());
    }
}
