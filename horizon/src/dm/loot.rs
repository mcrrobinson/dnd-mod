//! The DM's treasure commands (Java `DmLoot`):
//!
//! ```text
//! /dm loot give <players> magic <rarity>          a magic item of that rarity from `dndclasses:magic/<rarity>`
//! /dm loot give <players> <table>                 roll a loot table straight into their inventories
//! /dm loot plant <table> [<pos>] [dc <dc>]        (op only) a chest with that un-rolled loot table
//! /dm loot plant mimic [<table>] [<pos>]          (op only) a dormant Mimic disguised as a chest
//! ```

use mod_api::{
    Command, CommandArgumentValue, CommandInvocation, CommandSource, ServerHost, SoundSource,
};

use crate::quest::host as qh;
use crate::quest::util::{self, Color, TextExt, lit};

pub const DEFAULT_MIMIC_LOOT: &str = "minecraft:chests/simple_dungeon";
const RAYCAST: f64 = 64.0;
/// The tiers that have a `dndclasses:magic/<tier>` table (no Common table yet).
pub const MAGIC_TIERS: [&str; 4] = ["uncommon", "rare", "very_rare", "legendary"];

pub fn register(commands: &mut Vec<Command>) {
    commands.push(Command::new(
        "dm loot give <players:players> magic <rarity:word>",
    ));
    commands.push(Command::new("dm loot give <players:players> <table:id>"));
    for usage in [
        "dm loot plant <table:id>",
        "dm loot plant <table:id> dc <dc:integer>",
        "dm loot plant <table:id> <pos:block_pos>",
        "dm loot plant <table:id> <pos:block_pos> dc <dc:integer>",
        "dm loot plant mimic",
        "dm loot plant mimic <pos:block_pos>",
        "dm loot plant mimic <table:id>",
        "dm loot plant mimic <table:id> <pos:block_pos>",
    ] {
        commands.push(Command::op(usage, 2));
    }
}

/// Handles `loot ...`; false for anything else.
pub fn run(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
    words: &[&str],
) -> bool {
    match words {
        ["loot", "give", "magic"] => give_magic(host, command),
        ["loot", "give"] => {
            let table = qh::arg_string(command, "table").unwrap_or_default();
            give(host, command, &table, &table);
        }
        ["loot", "plant", "mimic"] => plant_mimic(host, source, command),
        ["loot", "plant", ..] => plant(host, source, command),
        _ => return false,
    }
    true
}

fn give_magic(host: &mut dyn ServerHost, command: &CommandInvocation) {
    let rarity = qh::arg_string(command, "rarity").unwrap_or_default();
    if !MAGIC_TIERS.contains(&rarity.as_str()) {
        qh::feedback_error(host, lit(format!("Unknown rarity {rarity}")));
        return;
    }
    give(
        host,
        command,
        &format!("dndclasses:magic/{rarity}"),
        &format!("a {rarity} magic item"),
    );
}

fn give(host: &mut dyn ServerHost, command: &CommandInvocation, table: &str, what: &str) {
    for p in qh::arg_players(command, "players") {
        let (Some(level), Some(pos)) = (p.level(host), p.entity().position(host)) else {
            continue;
        };
        let stacks = match level.roll_loot(host, table, pos, None, Some(p.entity())) {
            Ok(Some(stacks)) => stacks,
            _ => {
                qh::feedback_error(host, lit(format!("Unknown loot table {table}")));
                return;
            }
        };
        let mut names = lit("");
        let mut plain = Vec::new();
        for stack in stacks.into_iter().filter(|s| s.count() > 0) {
            let id = qh::item_id(host, &stack);
            if !plain.is_empty() {
                names = names.append(lit(", "));
            }
            names = names
                .append(lit(format!("{} ", stack.count())))
                .append(util::item_name(&id));
            plain.push(format!("{} {id}", stack.count()));
            qh::give_stack(host, p.uuid(), stack);
        }
        p.play_sound(
            host,
            "minecraft:entity.item.pickup",
            SoundSource::Players,
            0.4,
            1.2,
        );
        let name = p.name(host).unwrap_or_default();
        util::log_info(
            "DM",
            format!("loot give {name} from {table}: {}", plain.join(", ")),
        );
        let got = if plain.is_empty() {
            lit("nothing (the roll came up empty)")
        } else {
            names
        };
        qh::feedback(
            host,
            lit(format!("Gave {name} {what}: "))
                .append(got)
                .color(Color::Gold),
        );
    }
}

/// The given position, or the block in front of the face the player looks at (64 blocks).
fn where_(
    host: &dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
) -> Option<[i32; 3]> {
    if let Some(CommandArgumentValue::BlockPos(p)) = command.argument("pos") {
        return Some(*p);
    }
    let hit = qh::source_player(source)?.entity().pick(host, RAYCAST)?;
    if hit.miss {
        return None;
    }
    let [x, y, z] = hit.block;
    Some(match hit.face {
        mod_api::BlockFace::Down => [x, y - 1, z],
        mod_api::BlockFace::Up => [x, y + 1, z],
        mod_api::BlockFace::North => [x, y, z - 1],
        mod_api::BlockFace::South => [x, y, z + 1],
        mod_api::BlockFace::West => [x - 1, y, z],
        mod_api::BlockFace::East => [x + 1, y, z],
        _ => [x, y, z],
    })
}

/// Faces the chest (or mimic) towards whoever planted it.
pub fn facing_towards(yaw: f32) -> &'static str {
    let i = (((yaw / 90.0).round() as i32) % 4 + 4) % 4;
    ["north", "east", "south", "west"][i as usize]
}

fn facing(host: &dyn ServerHost, source: &CommandSource) -> &'static str {
    qh::source_player(source)
        .and_then(|p| p.entity().rotation(host))
        .map_or("north", |[yaw, _]| facing_towards(yaw))
}

fn free(host: &dyn ServerHost, level: mod_api::LevelRef, pos: [i32; 3]) -> bool {
    // TODO(horizon-api): no `BlockState.isReplaceable`; air or no collision without fluid stands in.
    let air = level
        .block(host, pos)
        .is_some_and(|b| b.id(host).ends_with("air"));
    let aabb = [
        f64::from(pos[0]),
        f64::from(pos[1]),
        f64::from(pos[2]),
        f64::from(pos[0] + 1),
        f64::from(pos[1] + 1),
        f64::from(pos[2] + 1),
    ];
    air || level
        .collision_boxes(host, aabb)
        .is_some_and(|b| b.is_empty())
}

fn place(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
) -> Option<(mod_api::LevelRef, String, [i32; 3])> {
    let Some(pos) = where_(host, source, command) else {
        qh::feedback_error(
            host,
            lit(format!(
                "Look at a block within {RAYCAST} blocks, or give a position"
            )),
        );
        return None;
    };
    let level = match qh::source_player(source) {
        Some(p) => p.level(host),
        None => host.level("minecraft:overworld"),
    }?;
    let dim = level.dimension().id(host)?;
    if !free(host, level, pos) {
        qh::feedback_error(
            host,
            lit(format!("{}, {}, {} isn't free", pos[0], pos[1], pos[2])),
        );
        return None;
    }
    Some((level, dim, pos))
}

fn plant(host: &mut dyn ServerHost, source: &CommandSource, command: &CommandInvocation) {
    let table = qh::arg_string(command, "table").unwrap_or_default();
    let dc = qh::arg_int(command, "dc").unwrap_or(0);
    if command.argument("dc").is_some() && !(1..=30).contains(&dc) {
        qh::feedback_error(
            host,
            lit(format!("DC must be between 1 and 30, found {dc}")),
        );
        return;
    }
    let Some((_, dim, pos)) = place(host, source, command) else {
        return;
    };
    let facing = facing(host, source);
    let seed = util::random_u64() as i64;
    // TODO(horizon-api): no block placement with block-entity data; placed with /setblock.
    let lock_dc = if dc > 0 { format!(",{}:{dc}", crate::d20::lockpicking::NBT_KEY) } else { String::new() };
    host.commands().run_command(&format!(
        "execute in {dim} run setblock {} {} {} minecraft:chest[facing={facing}]{{LootTable:\"{table}\",LootTableSeed:{seed}L{lock_dc}}}",
        pos[0], pos[1], pos[2]
    ));
    // Java `Lockpicking.isLocked` and `dcAt` for the lock line.
    let level = host.level(&dim);
    let locked = level.is_some_and(|l| crate::d20::lockpicking::is_locked(host, l, pos));
    let lock = if locked {
        let set = level.map_or(0, |l| crate::d20::lockpicking::dc_override_at(host, l, pos));
        format!("locked, DC {}", if set > 0 { set } else { crate::d20::lockpicking::dc_for(&table) })
    } else {
        "not locked".to_owned()
    };
    util::log_info("DM", format!("loot plant {table} at {}, {}, {} ({lock})", pos[0], pos[1], pos[2]));
    qh::feedback(
        host,
        lit(format!(
            "Planted a chest of {table} at {}, {}, {} ({lock})",
            pos[0], pos[1], pos[2]
        ))
        .color(Color::Gold),
    );
}

fn plant_mimic(host: &mut dyn ServerHost, source: &CommandSource, command: &CommandInvocation) {
    let table = qh::arg_string(command, "table").unwrap_or_else(|| DEFAULT_MIMIC_LOOT.to_owned());
    let Some((_, dim, pos)) = place(host, source, command) else {
        return;
    };
    // TODO(merge): entities — Java `MimicEntity.disguised(world, pos, facing, table)`; summoned here with the
    // entities package's expected NBT (`Dormant`, `LootTable`) until that contract exists.
    let at = [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]),
        f64::from(pos[2]) + 0.5,
    ];
    let mut nbt = mod_api::Compound::new();
    nbt.insert("Dormant".into(), mod_api::Tag::Byte(1));
    nbt.insert("PersistenceRequired".into(), mod_api::Tag::Byte(1));
    nbt.insert(
        "DeathLootTable".into(),
        mod_api::Tag::String(table.as_str().into()),
    );
    if host.summon(&dim, "dndclasses:mimic", at, nbt).is_none() {
        qh::feedback_error(
            host,
            lit(format!("{}, {}, {} isn't free", pos[0], pos[1], pos[2])),
        );
        return;
    }
    util::log_info(
        "DM",
        format!(
            "loot plant mimic at {}, {}, {} with {table}",
            pos[0], pos[1], pos[2]
        ),
    );
    qh::feedback(
        host,
        lit(format!(
            "Planted a dormant Mimic ({table}) at {}, {}, {}",
            pos[0], pos[1], pos[2]
        ))
        .color(Color::Gold),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_the_planter() {
        // The chest's front faces the player: the opposite of the way they look (yaw 0 looks south).
        assert_eq!(facing_towards(0.0), "north");
        assert_eq!(facing_towards(90.0), "east");
        assert_eq!(facing_towards(180.0), "south");
        assert_eq!(facing_towards(-90.0), "west");
    }
}
