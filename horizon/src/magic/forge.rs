//! Blessing of the Forge (Java `magic/ForgeBlessing`), the Forge Domain Cleric's feature: once per
//! long rest (once a day with rests off), at an Attunement Table, make the held weapon or a worn
//! armour piece +1 (at most +3).
//!
//! The item stores who blessed it (`forgeBy`) and in which rest (`forgeKey`: `rest:<long rests>`,
//! plus `/day:<day>` with rests off). Once a second a blessed item an online player carries loses
//! the +1 if its Cleric is online and has rested since, or isn't a Forge Cleric any more.

use mod_api::{
    Compound, Holder, ItemStack, ParticleOptions, PlayerRef, ServerHost, SoundSource, Text,
};

use super::registry::{self, Gear};
use super::{attunement, data, inv};
use crate::items::colored;
use crate::items::stack::{get_int, get_string, get_uuid, put_int, put_string, put_uuid};

pub const FORGE_SUBCLASS: &str = "cleric.forge";
const BY_KEY: &str = "forgeBy";
const REST_KEY: &str = "forgeKey";
const OFFHAND: u32 = 40;

/// The Cleric's side: how many long rests they've had and the rest key they last blessed in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForgeState {
    pub rests: i32,
    pub used: Option<String>,
}

pub static FORGE: mod_api::AttachmentType<ForgeState> = mod_api::AttachmentType {
    namespace: "dndclasses",
    name: "forge_blessing",
    default: ForgeState::default,
    codec: Some(mod_api::AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: false,
};

fn encode(v: &ForgeState) -> Result<Compound, mod_api::AttachmentError> {
    let mut c = Compound::new();
    put_int(&mut c, "dndForgeLongRests", v.rests);
    if let Some(used) = &v.used {
        put_string(&mut c, "dndForgeBlessingUsed", used);
    }
    Ok(c)
}

fn decode(c: &Compound) -> Result<ForgeState, mod_api::AttachmentError> {
    Ok(ForgeState {
        rests: get_int(c, "dndForgeLongRests").unwrap_or(0),
        used: get_string(c, "dndForgeBlessingUsed"),
    })
}

/// Java `DndRules.rests`: whether the rest system is on for this player.
pub fn rests_enabled(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    crate::systems::rest::rules::rests(host, player)
}

pub fn is_forge_cleric(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    crate::classes::common::class_of(host, player.uuid()) == crate::core::DndClass::Cleric
        && attunement::has_subclass(host, player.uuid(), FORGE_SUBCLASS)
}

fn state(host: &mut dyn ServerHost, player: PlayerRef) -> ForgeState {
    FORGE
        .get(host, Holder::Player(player.uuid()))
        .unwrap_or_default()
}

/// Which rest a blessing belongs to.
pub fn rest_key(rests: i32, day: Option<i64>) -> String {
    match day {
        Some(d) => format!("rest:{rests}/day:{d}"),
        None => format!("rest:{rests}"),
    }
}

fn current_key(host: &mut dyn ServerHost, player: PlayerRef) -> String {
    let rests = state(host, player).rests;
    let day = (!rests_enabled(host, player)).then(|| {
        host.level("minecraft:overworld")
            .and_then(|l| l.day_time(host))
            .map_or(0, data::day)
    });
    rest_key(rests, day)
}

fn used(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let key = current_key(host, player);
    state(host, player).used.as_deref() == Some(key.as_str())
}

/// 0 not a Forge Cleric, 1 ready, 2 used until the next long rest (the table's Items tab).
pub fn table_state(host: &mut dyn ServerHost, player: PlayerRef) -> i32 {
    if !is_forge_cleric(host, player) {
        0
    } else if used(host, player) {
        2
    } else {
        1
    }
}

/// Whether the stack in inventory slot `slot` can take the blessing: an identified, unblessed held
/// weapon or worn armour piece below +3.
pub fn can_bless(
    host: &dyn mod_api::Host,
    player: PlayerRef,
    slot: u32,
    stack: &ItemStack,
) -> bool {
    if !data::is_identified(stack)
        || data::is_forge_blessed(stack)
        || data::plus(stack) >= data::MAX_PLUS
    {
        return false;
    }
    match registry::gear_of(&crate::items::stack::item_id(host, stack)) {
        Gear::Melee | Gear::Ranged => {
            player.selected_slot(host).map(|s| s as u32) == Some(slot) || slot == OFFHAND
        }
        Gear::Armor => (36..40).contains(&slot),
        Gear::None => false,
    }
}

fn red(host: &mut dyn ServerHost, player: PlayerRef, text: &str) {
    let _ = player.tell(host, colored(Text::literal(text), "red"));
}

/// The Items tab's Bless button (Java `ForgeBlessing.bless`). Called by the Attunement Table's
/// Magic Items tab (`table_tab`).
pub fn bless(host: &mut dyn ServerHost, player: PlayerRef, slot: u32) -> bool {
    if !is_forge_cleric(host, player) {
        return false;
    }
    let rests = rests_enabled(host, player);
    if !attunement::at_attunement_table(host, player) {
        red(
            host,
            player,
            "The Blessing of the Forge is given at an Attunement Table.",
        );
        return false;
    }
    if used(host, player) {
        let text = if rests {
            "You've used the Blessing of the Forge. It returns after a long rest."
        } else {
            "You've used the Blessing of the Forge today."
        };
        red(host, player, text);
        return false;
    }
    let Some(mut stack) = inv::slots(host, player)
        .into_iter()
        .find(|(s, _)| *s == slot)
        .map(|(_, st)| st)
    else {
        return false;
    };
    if !can_bless(host, player, slot, &stack) {
        red(
            host,
            player,
            "Bless an identified weapon in your hand or a piece of armor you wear, below +3.",
        );
        return false;
    }
    let key = current_key(host, player);
    data::set_forge_blessed(&mut stack, true);
    data::edit(&mut stack, |c| {
        put_uuid(c, BY_KEY, player.uuid());
        put_string(c, REST_KEY, &key);
    });
    let mut s = state(host, player);
    s.used = Some(key);
    let _ = FORGE.set(host, Holder::Player(player.uuid()), s);
    let name = stack.display_name_plain(host).unwrap_or_default();
    let until = if rests {
        " until your next long rest."
    } else {
        " until tomorrow."
    };
    let line = format!(
        "Blessing of the Forge: {name} is now +{}{until}",
        data::display_plus(&stack)
    );
    inv::write(host, player, slot, stack);
    let _ = player.tell(host, colored(Text::literal(line), "gold"));
    let entity = player.entity();
    if let (Some(level), Some(pos)) = (entity.level(host), entity.position(host)) {
        level.play_sound(
            host,
            "minecraft:block.anvil.use",
            pos,
            SoundSource::Players,
            0.7,
            1.3,
        );
        if let Some(flame) = FLAME.get().copied() {
            level.send_particles(
                host,
                &ParticleOptions::simple(flame),
                None,
                [pos[0], pos[1] + 1.2, pos[2]],
                [0.4, 0.3, 0.4],
                0.01,
                15,
            );
        }
    }
    true
}

static FLAME: std::sync::OnceLock<mod_api::ParticleKey> = std::sync::OnceLock::new();

pub fn register(r: &mut dyn mod_api::Registrar) {
    let _ = FLAME.set(r.particle_key("minecraft:flame"));
}

/// Whether a blessing is over: its Cleric is online and has rested since, or isn't a Forge
/// Cleric any more. An old blessing with no Cleric recorded ends too.
fn stale(host: &mut dyn ServerHost, magic: &Compound) -> bool {
    let Some(by) = get_uuid(magic, BY_KEY) else {
        return true;
    };
    let Some(cleric) = host.player(by) else {
        return false;
    };
    !is_forge_cleric(host, cleric)
        || get_string(magic, REST_KEY).unwrap_or_default() != current_key(host, cleric)
}

fn end(stack: &mut ItemStack) {
    data::set_forge_blessed(stack, false);
    data::edit(stack, |c| {
        c.remove(&BY_KEY.into());
        c.remove(&REST_KEY.into());
    });
}

/// Once a second: ends stale blessings on what the player carries, and clears the Cleric's used
/// mark once their blessing is back.
pub fn second_tick(host: &mut dyn ServerHost, holder: PlayerRef) {
    for (slot, mut stack) in inv::slots(host, holder) {
        if !data::is_forge_blessed(&stack) || !data::get(&stack).is_some_and(|m| stale(host, &m)) {
            continue;
        }
        end(&mut stack);
        let name = stack.display_name_plain(host).unwrap_or_default();
        inv::write(host, holder, slot, stack);
        let line = format!("The Blessing of the Forge on {name} fades.");
        let _ = holder.tell(host, colored(Text::literal(line), "gray"));
    }
    let s = state(host, holder);
    if s.used.is_some() && !used(host, holder) {
        let _ = FORGE.set(
            host,
            Holder::Player(holder.uuid()),
            ForgeState { used: None, ..s },
        );
    }
}

/// After a long rest: one more rest counted, then this Cleric's blessings on what they carry end.
/// Called by `magic::after_rest`.
pub fn long_rest(host: &mut dyn ServerHost, player: PlayerRef) {
    let mut s = state(host, player);
    s.rests += 1;
    let _ = FORGE.set(host, Holder::Player(player.uuid()), s);
    second_tick(host, player);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rest_keys_match_java() {
        assert_eq!(rest_key(3, None), "rest:3");
        assert_eq!(rest_key(0, Some(12)), "rest:0/day:12");
    }
}
