//! The Moonwell's gift (Java `enclave/Moonwell`). Moonwater is a potion of Regeneration II (20 s) and Night Vision
//! (2 minutes). An Elf who fills an empty glass bottle at an enclave's Moonwell by night draws it for free, once a
//! night ([`MOONWATER_NIGHT`]); anyone else gets plain water there and has to buy Moonwater from the Speaker.

use mod_api::{
    ClipBlock, ClipFluid, Compound, Hand, LevelRef, ParticleOptions, PlayerRef, ServerHost,
    SoundSource, Text,
};

use crate::items::colored;
use crate::items::stack::{get_long, put_long};
use crate::magic::inv;
use crate::world::homes;

/// `player.raycast(5.0D, ...)`.
const REACH: f64 = 5.0;
/// How finely the view ray is stepped for water.
const STEP: f64 = 0.05;
/// Java `GameTime.DUSK` / `DAWN`.
const DUSK: i64 = 13000;
const DAWN: i64 = 23000;

/// The night (Java `GameTime.day`) the player last drew free Moonwater (Java `DndMoonwaterNight`).
pub static MOONWATER_NIGHT: mod_api::AttachmentType<Option<i64>> = mod_api::AttachmentType {
    namespace: "dndclasses",
    name: "moonwater_night",
    default: || None,
    codec: Some(mod_api::AttachmentCodec {
        encode: encode_night,
        decode: decode_night,
    }),
    copy_on_death: true,
    sync: false,
};

fn encode_night(v: &Option<i64>) -> Result<Compound, mod_api::AttachmentError> {
    let mut c = Compound::new();
    if let Some(n) = v {
        put_long(&mut c, "night", *n);
    }
    Ok(c)
}

fn decode_night(c: &Compound) -> Result<Option<i64>, mod_api::AttachmentError> {
    Ok(get_long(c, "night"))
}

/// The block id and properties string at `pos`.
fn state(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<String> {
    let s = level.block_state(host, pos)?;
    host.block_state_string(s)
}

fn id(s: &str) -> &str {
    s.split('[').next().unwrap_or_default()
}

/// `getFluidState(pos).isIn(FluidTags.WATER)`: water, or a waterlogged block.
fn is_water(s: &str) -> bool {
    matches!(id(s), "minecraft:water" | "minecraft:bubble_column") || s.contains("waterlogged=true")
}

/// The water block the player looks at within reach, before any block in the way. Steps along the view ray (no
/// fluid ray cast in the API); a block ray finds where a block stops it.
// TODO(horizon-api): `ClipFluid` has only `None`; vanilla's `raycast(..., true)` hits fluid shapes itself.
fn looked_at_water(host: &mut dyn ServerHost, player: PlayerRef) -> Option<(LevelRef, [i32; 3])> {
    let entity = player.entity();
    let (eye, look, level) = (
        entity.eye_position(host)?,
        entity.view_vector(host)?,
        entity.level(host)?,
    );
    let end = [
        eye[0] + look[0] * REACH,
        eye[1] + look[1] * REACH,
        eye[2] + look[2] * REACH,
    ];
    let stop = level
        .clip(host, eye, end, ClipBlock::Outline, ClipFluid::None)
        .filter(|h| !h.miss)
        .map_or(REACH, |h| {
            let d = [
                h.location[0] - eye[0],
                h.location[1] - eye[1],
                h.location[2] - eye[2],
            ];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
        });
    let mut last = None;
    let mut t = 0.0;
    while t <= stop {
        let p = [
            (eye[0] + look[0] * t).floor() as i32,
            (eye[1] + look[1] * t).floor() as i32,
            (eye[2] + look[2] * t).floor() as i32,
        ];
        if last != Some(p) {
            last = Some(p);
            if state(host, level, p).is_some_and(|s| is_water(&s)) {
                return Some((level, p));
            }
        }
        t += STEP;
    }
    None
}

/// Whether the water at `pos` is a Moonwell's pool: in an elven enclave, over the pool's glass floor with a sea
/// lantern under it (Java asks the start for a Moonwell piece there; the API can't read a start's pieces).
// TODO(horizon-api): `structures_at` reports no pieces, so the pool is recognised by its floor.
fn at_moonwell(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    // The pool is two deep: down through the water to its floor.
    let mut y = pos[1];
    for _ in 0..3 {
        let below = [pos[0], y - 1, pos[2]];
        match state(host, level, below) {
            Some(s) if is_water(&s) => y -= 1,
            Some(s) if id(&s) == "minecraft:glass" => {
                let lamp = state(host, level, [pos[0], y - 2, pos[2]]);
                if lamp.as_deref().map(id) != Some("minecraft:sea_lantern") {
                    return false;
                }
                return homes::home_at(host, level, pos)
                    .is_some_and(|h| h.structure == "elven_enclave");
            }
            _ => return false,
        }
    }
    false
}

/// Java `GameTime.timeOfDay`: the Underdark's clock always reads midnight.
fn time_of_day(host: &mut dyn ServerHost, player: PlayerRef) -> i64 {
    if player
        .dimension(host)
        .is_some_and(|d| d.to_string() == crate::world::underdark::LEVEL)
    {
        return 18000;
    }
    player
        .level(host)
        .and_then(|l| l.day_time(host))
        .unwrap_or(0)
}

fn hint(host: &mut dyn ServerHost, player: PlayerRef, key: &str) {
    let _ = player.action_bar(host, colored(Text::translate(key, vec![]), "gray"));
}

/// The `right_click_item` hook: a glass bottle used on a Moonwell's water. True if it drew free Moonwater (the
/// use is consumed; otherwise vanilla fills the bottle with water).
pub fn use_item(
    host: &mut dyn ServerHost,
    player: u128,
    hand: Hand,
    stack: &mod_api::ItemStack,
) -> bool {
    if !crate::items::stack::is(host, stack, "minecraft:glass_bottle") {
        return false;
    }
    let Some(player) = host.player(player) else {
        return false;
    };
    let Some((level, pos)) = looked_at_water(host, player) else {
        return false;
    };
    if !at_moonwell(host, level, pos) {
        return false;
    }
    let time = time_of_day(host, player);
    if !(DUSK..DAWN).contains(&time.rem_euclid(24000)) {
        hint(host, player, "message.dndclasses.moonwell.day");
        return false;
    }
    let race = crate::systems::lifecycle::active_race_of(host, player);
    let kin =
        homes::by_structure("dndclasses:elven_enclave").is_some_and(|h| h.is_home_of(race.id()));
    if !kin {
        hint(host, player, "message.dndclasses.moonwell.not_kin");
        return false;
    }
    let night = time.div_euclid(24000);
    if MOONWATER_NIGHT
        .get(host, mod_api::Holder::Player(player.uuid()))
        .ok()
        .flatten()
        == Some(night)
    {
        hint(host, player, "message.dndclasses.moonwell.drawn");
        return false;
    }
    let Some(moonwater) = crate::entities::settlement::merchant::moonwater(host) else {
        return false;
    };
    let _ = MOONWATER_NIGHT.set(host, mod_api::Holder::Player(player.uuid()), Some(night));
    if !player.is_creative(host).unwrap_or(false) {
        let slot = match hand {
            Hand::Main => inv::selected(host, player),
            _ => inv::OFF_HAND_SLOT,
        };
        match stack.clone().shrink(1) {
            Some(rest) => inv::write(host, player, slot, rest),
            None => inv::clear(host, player, slot),
        }
    }
    let _ = player.give_stack(host, moonwater);
    let at = [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]) + 1.0,
        f64::from(pos[2]) + 0.5,
    ];
    level.play_sound(
        host,
        "minecraft:block.amethyst_block.chime",
        [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]) + 0.5,
            f64::from(pos[2]) + 0.5,
        ],
        SoundSource::Blocks,
        1.0,
        1.2,
    );
    if let Some(rod) = crate::magic::END_ROD.get().copied() {
        level.send_particles(
            host,
            &ParticleOptions::simple(rod),
            None,
            at,
            [0.4, 0.3, 0.4],
            0.02,
            12,
        );
    }
    let line = Text::translate("message.dndclasses.moonwell.drawn_free", vec![]);
    let _ = player.action_bar(host, colored(line, "aqua"));
    log::info!(
        "[Moonwell] {} drew Moonwater at {pos:?} (night {night})",
        player.uuid()
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_includes_waterlogged_blocks() {
        assert!(is_water("minecraft:water[level=0]"));
        assert!(is_water("minecraft:oak_slab[type=bottom,waterlogged=true]"));
        assert!(!is_water("minecraft:glass"));
        assert_eq!(id("minecraft:sea_lantern"), "minecraft:sea_lantern");
    }
}
