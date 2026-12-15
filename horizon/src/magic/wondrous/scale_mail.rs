//! Red Dragon Scale Mail (Java `RedDragonScaleMailItem`): halves fire damage (see
//! `effects::incoming`), advantage on saves against dragons (d20 contract), and Dragon Sense: sneak
//! still for 3 s, once a day, to learn the direction and distance of the nearest ancient lair.
//! Its armor values (8 armor, 3 toughness, 0.1 knockback resistance, 592 durability, repaired with
//! an Ancient Red Scale) are the declaration's.

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{PlayerRef, ServerHost, SoundSource, StructureSearch, Text};

use crate::items::colored;
use crate::items::stack::{get_long, put_long};
use crate::magic::{data, inv};

pub const SCALE_MAIL: &str = "dndclasses:red_dragon_scale_mail";
pub const FIRE_MULTIPLIER: f32 = 0.5;
pub const SENSE_SECONDS: i32 = 3;
pub const SENSE_RANGE: i32 = 3000;
pub const ANCIENT_LAIRS: &str = "#dndclasses:ancient_dragon_lairs";
const SENSE_DAY: &str = "DragonSenseDay";

/// Where each player last stood and for how many seconds, sneaking.
type Stillness = HashMap<u128, ([f64; 3], i32)>;

static STILL: Mutex<Option<Stillness>> = Mutex::new(None);

/// The 8-point compass name of a horizontal offset (Java `compass`), north being -z.
pub fn compass(dx: f64, dz: f64) -> &'static str {
    const NAMES: [&str; 8] = [
        "north",
        "north_east",
        "east",
        "south_east",
        "south",
        "south_west",
        "west",
        "north_west",
    ];
    let angle = dx.atan2(-dz).to_degrees();
    NAMES[((angle / 45.0).round() as i64).rem_euclid(8) as usize]
}

/// Once a second while the mail is active and worn (from `effects::second_tick`).
pub fn dragon_sense(host: &mut dyn ServerHost, player: PlayerRef) {
    let entity = player.entity();
    let Some(pos) = entity.position(host) else {
        return;
    };
    let sneaking = entity.is_shift_key_down(host).unwrap_or(false);
    let seconds = {
        let mut guard = STILL.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(HashMap::new);
        let last = map.get(&player.uuid()).copied();
        let still =
            last.is_some_and(|(p, _)| (0..3).map(|i| (p[i] - pos[i]).powi(2)).sum::<f64>() <= 0.01);
        let n = if sneaking && still {
            last.map_or(0, |(_, n)| n) + 1
        } else {
            0
        };
        map.insert(player.uuid(), (pos, n));
        n
    };
    if seconds != SENSE_SECONDS {
        return;
    }
    let Some(level) = entity.level(host) else {
        return;
    };
    let day = data::day(level.day_time(host).unwrap_or(0));
    const CHEST_SLOT: u32 = 38;
    let Some(mut mail) =
        inv::get(host, player, CHEST_SLOT).filter(|s| crate::items::stack::is(host, s, SCALE_MAIL))
    else {
        return;
    };
    let used = data::get(&mail).and_then(|c| get_long(&c, SENSE_DAY));
    if used == Some(day) {
        let line = colored(
            Text::translate("item.dndclasses.red_dragon_scale_mail.sense_spent", vec![]),
            "gray",
        );
        let _ = player.action_bar(host, line);
        return;
    }
    data::edit(&mut mail, |c| put_long(c, SENSE_DAY, day));
    inv::write(host, player, CHEST_SLOT, mail);
    level.play_sound(
        host,
        "minecraft:block.beacon.ambient",
        pos,
        SoundSource::Players,
        0.6,
        0.6,
    );
    let origin = pos.map(|c| c.floor() as i32);
    // TODO(horizon-api): the search radius is capped at 100 chunks; Java searched 3000 blocks (187).
    let search = StructureSearch::new(origin, (SENSE_RANGE / 16).min(StructureSearch::MAX_RADIUS));
    let found = level.find_nearest_structure(host, ANCIENT_LAIRS, search);
    let (dx, dz) = match found {
        Some(lair) => (
            f64::from(lair.position[0]) + 0.5 - pos[0],
            f64::from(lair.position[2]) + 0.5 - pos[2],
        ),
        None => (f64::INFINITY, 0.0),
    };
    let dist = (dx * dx + dz * dz).sqrt();
    if !dist.is_finite() || dist > f64::from(SENSE_RANGE) {
        let line = colored(
            Text::translate("item.dndclasses.red_dragon_scale_mail.sense_none", vec![]),
            "gold",
        );
        let _ = player.action_bar(host, line);
        return;
    }
    let rounded = (((dist / 100.0).round() * 100.0) as i32).max(100);
    let direction = Text::translate(format!("direction.dndclasses.{}", compass(dx, dz)), vec![]);
    let line = Text::translate(
        "item.dndclasses.red_dragon_scale_mail.sense",
        vec![direction, Text::literal(rounded.to_string())],
    );
    let _ = player.action_bar(host, colored(line, "gold"));
}

pub fn forget(player: u128) {
    if let Some(map) = STILL.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        map.remove(&player);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compass_points() {
        assert_eq!(compass(0.0, -10.0), "north");
        assert_eq!(compass(10.0, 0.0), "east");
        assert_eq!(compass(0.0, 10.0), "south");
        assert_eq!(compass(-10.0, -10.0), "north_west");
    }
}
