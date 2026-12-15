//! Attunement (Java `Attunement`, design section 3.5): a player bonds with up to three items (an
//! Artificer more) at an Attunement Table, channelling for 3 s. Items that need attunement only
//! work for the bonded player. Bonds live on the player (`BONDS`); the item records its bond id
//! and owner in its magic data.

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, Holder, ItemStack, PlayerRef,
    ServerHost, Tag, Text,
};

use super::registry::{self, Info};
use super::{curse, data, fresh_uuid, inv};
use crate::core::{CHARACTER, DndClass};
use crate::items::colored;
use crate::items::stack::{get_bool, get_string, get_uuid, put_bool, put_string, put_uuid};

pub const BASE_SLOTS: usize = 3;
pub const ARTIFICER_ADEPT_LEVEL: i32 = 5;
pub const ARTIFICER_MASTER_LEVEL: i32 = 10;
pub const THIEF_SUBCLASS: &str = "rogue.thief";
pub const CHANNEL_TICKS: i64 = 60;

/// One bond (Java `AttunementSnapshot.Bond`). `name` is the item's custom name, or its translation
/// key when it has none (see [`bond_name`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bond {
    pub uuid: u128,
    pub item: String,
    pub name: String,
    pub cursed: bool,
    pub curse: String,
    pub tier: String,
}

#[allow(clippy::ptr_arg)] // the codec's signature
fn encode(bonds: &Vec<Bond>) -> Result<Compound, AttachmentError> {
    let list = bonds
        .iter()
        .map(|b| {
            let mut c = Compound::new();
            put_uuid(&mut c, "uuid", b.uuid);
            put_string(&mut c, "item", &b.item);
            put_string(&mut c, "name", &b.name);
            put_bool(&mut c, "cursed", b.cursed);
            put_string(&mut c, "curse", &b.curse);
            put_string(&mut c, "tier", &b.tier);
            Tag::Compound(c)
        })
        .collect();
    let mut root = Compound::new();
    root.insert("bonds".into(), Tag::List(list));
    Ok(root)
}

fn decode(data: &Compound) -> Result<Vec<Bond>, AttachmentError> {
    let Some(Tag::List(list)) = data.get(&"bonds".into()) else {
        return Ok(Vec::new());
    };
    Ok(list
        .iter()
        .filter_map(|t| match t {
            Tag::Compound(c) => Some(Bond {
                uuid: get_uuid(c, "uuid")?,
                item: get_string(c, "item").unwrap_or_default(),
                name: get_string(c, "name").unwrap_or_default(),
                cursed: get_bool(c, "cursed").unwrap_or(false),
                curse: get_string(c, "curse").unwrap_or_default(),
                tier: get_string(c, "tier").unwrap_or_default(),
            }),
            _ => None,
        })
        .collect())
}

/// The player's bonds (Java persistent data `dndAttunement`): saved, kept on death, synced so
/// the client can show "Attuned" and the table's Items tab.
pub static BONDS: AttachmentType<Vec<Bond>> = AttachmentType {
    namespace: "dndclasses",
    name: "attunement",
    default: Vec::new,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: true,
};

pub fn bonds(host: &mut dyn ServerHost, player: u128) -> Vec<Bond> {
    BONDS.get(host, Holder::Player(player)).unwrap_or_default()
}

fn save_bonds(host: &mut dyn ServerHost, player: PlayerRef, bonds: Vec<Bond>) {
    let _ = BONDS.set(host, Holder::Player(player.uuid()), bonds);
    curse::on_bonds_changed(host, player);
}

pub fn bond(host: &mut dyn ServerHost, player: u128, uuid: u128) -> Option<Bond> {
    bonds(host, player).into_iter().find(|b| b.uuid == uuid)
}

/// The bond's name as text.
pub fn bond_name(bond: &Bond) -> Text {
    if bond.name.starts_with("item.") || bond.name.starts_with("block.") {
        Text::translate(bond.name.clone(), vec![])
    } else {
        Text::literal(bond.name.clone())
    }
}

fn stack_bond_name(host: &dyn mod_api::Host, stack: &ItemStack) -> String {
    if let Some(custom) = stack.display_name_plain(host) {
        return custom;
    }
    let id = crate::items::stack::item_id(host, stack);
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", &id));
    format!("item.{ns}.{path}")
}

pub fn is_bonded_to(host: &mut dyn ServerHost, player: u128, stack: &ItemStack) -> bool {
    let Some(uuid) = data::uuid(stack) else {
        return false;
    };
    data::attuned_to(stack) == Some(player) && bond(host, player, uuid).is_some()
}

fn class_of(host: &mut dyn ServerHost, player: u128) -> DndClass {
    CHARACTER
        .get(host, Holder::Player(player))
        .map(|c| c.class)
        .unwrap_or_default()
}

/// The player's class level (Java `Progression.current(player).level()`).
fn class_level(host: &mut dyn ServerHost, player: u128) -> i32 {
    crate::systems::progression::current(host, player).level()
}

/// Whether the player took `subclass` (`rogue.thief`, `bard.lore`).
pub fn has_subclass(host: &mut dyn ServerHost, player: u128, subclass: &str) -> bool {
    crate::systems::progression::current(host, player).has_subclass(subclass)
}

/// Whether Anti-Magic suppresses the player's items (Java `AntiMagicEffect.isSuppressed`: the
/// `dndclasses:anti_magic` effect, which the Beholder's cone gives).
pub fn suppressed(host: &mut dyn ServerHost, player: u128) -> bool {
    let Some(key) = host.effect_key("dndclasses:anti_magic") else {
        return false;
    };
    host.player(player)
        .and_then(|p| host.living(p.entity()))
        .and_then(|l| l.effect(host, key))
        .is_some()
}

/// Java `Progression.atAttunementTable`: the player has the table open and is in reach.
pub fn at_attunement_table(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    crate::systems::progression::actions::at_attunement_table(host, player)
}

/// Java `Attunement.slots`: three, an Artificer one more at level 5 and two at level 10.
pub fn slots_for(class: DndClass, level: i32) -> usize {
    if class == DndClass::Artificer {
        if level >= ARTIFICER_MASTER_LEVEL {
            return BASE_SLOTS + 2;
        }
        if level >= ARTIFICER_ADEPT_LEVEL {
            return BASE_SLOTS + 1;
        }
    }
    BASE_SLOTS
}

pub fn slots(host: &mut dyn ServerHost, player: u128) -> usize {
    let class = class_of(host, player);
    let level = class_level(host, player);
    slots_for(class, level)
}

/// Java `Attunement.classAllowed`: no class list, the player's class is on it, or a Thief.
pub fn class_allowed(host: &mut dyn ServerHost, player: u128, info: &Info) -> bool {
    info.classes.is_empty()
        || info.classes.contains(&class_of(host, player))
        || has_subclass(host, player, THIEF_SUBCLASS)
}

/// Java `Attunement.isActive`: identified, not suppressed, the class may use it and, if it needs
/// attunement, the player is bonded to it.
pub fn is_active(host: &mut dyn ServerHost, player: u128, stack: &ItemStack) -> bool {
    let Some(info) = registry::info(host, stack) else {
        return false;
    };
    if data::is_dormant(stack) || suppressed(host, player) || !class_allowed(host, player, &info) {
        return false;
    }
    !info.attunement || is_bonded_to(host, player, stack)
}

/// "Wizards", "Clerics or Paladins".
pub fn class_list(classes: &[DndClass]) -> String {
    let names: Vec<String> = classes
        .iter()
        .map(|c| format!("{}s", super::names::class_name(*c)))
        .collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

/// Why the player can't attune to `stack` (Java `Attunement.refusal`), or None.
pub fn refusal(host: &mut dyn ServerHost, player: PlayerRef, stack: &ItemStack) -> Option<Text> {
    let me = player.uuid();
    let info = registry::info(host, stack).filter(|i| i.attunement);
    let Some(info) = info else {
        return Some(Text::literal("That item doesn't need attunement."));
    };
    let uuid = data::uuid(stack);
    if uuid.is_some_and(|u| bond(host, me, u).is_some()) {
        return Some(Text::literal("You're already attuned to that."));
    }
    if let Some(owner) = data::attuned_to(stack)
        && owner != me
    {
        let other = host.player(owner);
        // A bond the owner released while the item was away from them is stale and can be taken over.
        let stale = other.is_some() && uuid.is_none_or(|u| bond(host, owner, u).is_none());
        if !stale {
            let name = other
                .and_then(|o| o.name(host))
                .unwrap_or_else(|| data::attuned_name(stack));
            let name = if name.is_empty() {
                "someone else".to_owned()
            } else {
                name
            };
            return Some(Text::literal(format!("That item is attuned to {name}.")));
        }
    }
    if !class_allowed(host, me, &info) {
        return Some(Text::literal(format!(
            "Only {} can attune to that.",
            class_list(info.classes)
        )));
    }
    let slots = slots(host, me);
    if bonds(host, me).len() >= slots {
        return Some(Text::literal(format!(
            "You can only be attuned to {slots} items."
        )));
    }
    if suppressed(host, me) {
        return Some(Text::translate(
            "effect.dndclasses.anti_magic.blocked",
            vec![],
        ));
    }
    None
}

fn tell(host: &mut dyn ServerHost, player: PlayerRef, line: Text) {
    let _ = player.tell(host, line);
}

pub(crate) fn play(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    sound: &str,
    volume: f32,
    pitch: f32,
) {
    let entity = player.entity();
    if let (Some(level), Some(pos)) = (entity.level(host), entity.position(host)) {
        level.play_sound(
            host,
            sound,
            pos,
            mod_api::SoundSource::Players,
            volume,
            pitch,
        );
    }
}

/// Java `Attunement.attune` on the stack in `slot`: checks the refusal, bonds, reports, and puts
/// the stack back. Whether it bonded.
pub fn attune(host: &mut dyn ServerHost, player: PlayerRef, slot: u32) -> bool {
    let Some(mut stack) = inv::get(host, player, slot) else {
        return false;
    };
    if let Some(why) = refusal(host, player, &stack) {
        tell(host, player, colored(why, "red"));
        return false;
    }
    let curse = curse::Curse::by_id(&data::curse(&stack));
    let count = add_bond(host, player, &mut stack);
    let name = inv::name(host, &stack);
    inv::write(host, player, slot, stack);
    let slots = slots(host, player.uuid());
    let line = colored(Text::literal("You attune to "), "aqua")
        .append(name.clone())
        .append(colored(
            Text::literal(format!(". ({count}/{slots} bonds)")),
            "aqua",
        ));
    tell(host, player, line);
    if let Some(curse) = curse {
        curse::announce(host, player, name, curse);
    }
    play(
        host,
        player,
        "minecraft:block.enchantment_table.use",
        1.0,
        0.8,
    );
    true
}

/// Java `Attunement.addBond`: marks the stack identified and bonded (and its curse known and
/// binding), and records the bond. Returns how many bonds the player has now.
pub fn add_bond(host: &mut dyn ServerHost, player: PlayerRef, stack: &mut ItemStack) -> usize {
    let me = player.uuid();
    let uuid = data::ensure_uuid(stack, fresh_uuid);
    data::set_identified(stack, true);
    let curse = curse::Curse::by_id(&data::curse(stack));
    if curse.is_some() {
        data::set_curse_known(stack, true);
        curse::add_binding(host, stack);
    }
    let name = player.name(host).unwrap_or_default();
    data::set_attuned_to(stack, Some((me, &name)));
    let tier = registry::info(host, stack)
        .map(|i| i.tier.id().to_owned())
        .unwrap_or_default();
    let mut list = bonds(host, me);
    list.retain(|b| b.uuid != uuid);
    list.push(Bond {
        uuid,
        item: crate::items::stack::item_id(host, stack),
        name: stack_bond_name(host, stack),
        cursed: curse.is_some(),
        curse: curse.map(|c| c.id().to_owned()).unwrap_or_default(),
        tier,
    });
    let count = list.len();
    save_bonds(host, player, list);
    count
}

/// Every inventory stack carrying bond `uuid`, edited by `f` and written back.
fn edit_bonded_stacks(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    uuid: u128,
    mut f: impl FnMut(&mut dyn ServerHost, u32, &mut ItemStack),
) {
    for (slot, mut stack) in inv::slots(host, player) {
        if data::uuid(&stack) == Some(uuid) {
            f(host, slot, &mut stack);
            inv::write(host, player, slot, stack);
        }
    }
}

/// Java `Attunement.breakCurse`: Remove Curse ends a cursed bond. The item stays cursed but
/// unbound; held or worn, it's moved into the main inventory (or dropped when that's full).
pub fn break_curse(host: &mut dyn ServerHost, player: PlayerRef, uuid: u128) -> Option<Bond> {
    let me = player.uuid();
    let bond = bond(host, me, uuid)?;
    let mut list = bonds(host, me);
    list.retain(|b| b.uuid != uuid);
    save_bonds(host, player, list);
    let selected = inv::selected(host, player);
    for (slot, mut stack) in inv::slots(host, player) {
        if data::uuid(&stack) != Some(uuid) {
            continue;
        }
        data::set_attuned_to(&mut stack, None);
        curse::remove_binding(host, &mut stack);
        let equipped = slot == selected || slot >= inv::MAIN_SIZE;
        if !equipped {
            inv::write(host, player, slot, stack);
            continue;
        }
        inv::clear(host, player, slot);
        let used: Vec<u32> = inv::slots(host, player)
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        match (inv::HOTBAR_SIZE..inv::MAIN_SIZE).find(|s| !used.contains(s)) {
            Some(free) => {
                let _ = player.set_inventory_slot(host, free, Some(stack));
            }
            None => {
                let _ = player.drop_stack(host, stack, false);
            }
        }
    }
    Some(bond)
}

/// Java `Attunement.cursedBond`: the cursed bond of the main-hand item, else the first one.
pub fn cursed_bond(host: &mut dyn ServerHost, player: PlayerRef) -> Option<Bond> {
    let list = bonds(host, player.uuid());
    let held = inv::get(host, player, inv::selected(host, player)).and_then(|s| data::uuid(&s));
    list.iter()
        .find(|b| b.cursed && Some(b.uuid) == held)
        .or_else(|| list.iter().find(|b| b.cursed))
        .cloned()
}

/// Java `Attunement.uncurseBond`: the stack's curse was lifted for good; its bond stops being
/// cursed, or ends for an item that doesn't need attunement. Edits `stack` in place.
pub fn uncurse_bond(host: &mut dyn ServerHost, player: PlayerRef, stack: &mut ItemStack) {
    let me = player.uuid();
    let Some(uuid) = data::uuid(stack) else {
        return;
    };
    let Some(old) = bond(host, me, uuid) else {
        return;
    };
    let attunement = registry::info(host, stack).is_some_and(|i| i.attunement);
    let mut list = bonds(host, me);
    list.retain(|b| b.uuid != uuid);
    if attunement {
        list.push(Bond {
            cursed: false,
            curse: String::new(),
            ..old
        });
    } else {
        data::set_attuned_to(stack, None);
    }
    save_bonds(host, player, list);
}

/// Java `Attunement.release`: ends a bond. Unless `force`d, only at the table and never a cursed
/// bond.
pub fn release(host: &mut dyn ServerHost, player: PlayerRef, uuid: u128, force: bool) -> bool {
    let me = player.uuid();
    let Some(bond) = bond(host, me, uuid) else {
        return false;
    };
    if !force {
        if !at_attunement_table(host, player) {
            tell(
                host,
                player,
                colored(
                    Text::literal("Bonds can only be released at an Attunement Table."),
                    "red",
                ),
            );
            return false;
        }
        if bond.cursed {
            let line = Text::literal("A curse binds you to ")
                .append(bond_name(&bond))
                .append(Text::literal(". Only Remove Curse can break it."));
            tell(host, player, colored(line, "red"));
            return false;
        }
    }
    let mut list = bonds(host, me);
    list.retain(|b| b.uuid != uuid);
    save_bonds(host, player, list);
    edit_bonded_stacks(host, player, uuid, |_, _, s| data::set_attuned_to(s, None));
    let line = colored(Text::literal("You end your bond with "), "gray")
        .append(bond_name(&bond))
        .append(colored(Text::literal("."), "gray"));
    tell(host, player, line);
    play(
        host,
        player,
        "minecraft:block.amethyst_block.chime",
        1.0,
        0.6,
    );
    true
}

// --- channelling ---

#[derive(Clone, Copy)]
struct Channel {
    slot: u32,
    item: u128,
    end: i64,
}

static CHANNELS: Mutex<Option<HashMap<u128, Channel>>> = Mutex::new(None);

fn channels<R>(f: impl FnOnce(&mut HashMap<u128, Channel>) -> R) -> R {
    let mut guard = CHANNELS.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
}

fn now(host: &mut dyn ServerHost) -> i64 {
    host.level("minecraft:overworld")
        .and_then(|l| l.game_time(host))
        .unwrap_or(0)
}

/// Java `Attunement.startChannel`: begins the 3 s channel for the stack in `slot`.
pub fn start_channel(host: &mut dyn ServerHost, player: PlayerRef, slot: u32) {
    if !at_attunement_table(host, player) {
        tell(
            host,
            player,
            colored(
                Text::literal("Items are attuned at an Attunement Table."),
                "red",
            ),
        );
        return;
    }
    let Some(mut stack) = inv::get(host, player, slot) else {
        return;
    };
    if let Some(why) = refusal(host, player, &stack) {
        tell(host, player, colored(why, "red"));
        return;
    }
    let had = data::uuid(&stack).is_some();
    let uuid = data::ensure_uuid(&mut stack, fresh_uuid);
    let name = inv::name(host, &stack);
    if !had {
        inv::write(host, player, slot, stack);
    }
    let end = now(host) + CHANNEL_TICKS;
    channels(|c| {
        c.insert(
            player.uuid(),
            Channel {
                slot,
                item: uuid,
                end,
            },
        )
    });
    let line = colored(Text::literal("Attuning to "), "light_purple")
        .append(name)
        .append(colored(Text::literal("..."), "light_purple"));
    let _ = player.action_bar(host, line);
    play(host, player, "minecraft:block.beacon.ambient", 1.0, 1.4);
}

/// Java `Attunement.tickChannels`, at server tick end: interrupts, particles every 4 ticks, and
/// the bond when the channel completes.
pub fn server_tick_end(host: &mut dyn ServerHost) {
    let active: Vec<(u128, Channel)> = channels(|c| c.iter().map(|(k, v)| (*k, *v)).collect());
    if active.is_empty() {
        return;
    }
    let now = now(host);
    for (uuid, channel) in active {
        let Some(player) = host.player(uuid) else {
            channels(|c| c.remove(&uuid));
            continue;
        };
        let stack = inv::get(host, player, channel.slot);
        let alive = host
            .living(player.entity())
            .is_some_and(|l| l.alive(host).unwrap_or(false));
        let interrupted = if !at_attunement_table(host, player) {
            Some("Attunement interrupted: you left the table.")
        } else if stack.as_ref().and_then(data::uuid) != Some(channel.item) {
            Some("Attunement interrupted: the item left your hands.")
        } else if !alive {
            Some("Attunement interrupted.")
        } else {
            None
        };
        if let Some(why) = interrupted {
            channels(|c| c.remove(&uuid));
            tell(host, player, colored(Text::literal(why), "red"));
            continue;
        }
        if now % 4 == 0 {
            let entity = player.entity();
            if let (Some(level), Some(pos), Some(key)) = (
                entity.level(host),
                entity.position(host),
                super::ENCHANT.get(),
            ) {
                let at = [pos[0], pos[1] + 1.2, pos[2]];
                level.send_particles(
                    host,
                    &mod_api::ParticleOptions::simple(*key),
                    None,
                    at,
                    [0.5, 0.6, 0.5],
                    0.6,
                    6,
                );
            }
        }
        if now >= channel.end {
            channels(|c| c.remove(&uuid));
            attune(host, player, channel.slot);
        }
    }
}

pub fn forget(player: u128) {
    channels(|c| c.remove(&player));
}

/// The remaining channel ticks and slot, for the Magic Items tab.
pub fn channel_of(host: &mut dyn ServerHost, player: u128) -> Option<(u32, i64)> {
    let now = now(host);
    channels(|c| c.get(&player).map(|ch| (ch.slot, (ch.end - now).max(0))))
}

/// Java `Attunement.shortRestAttune`: after a short rest, attunes to the first carried item that
/// needs it and can be bonded. Called by `magic::after_rest`.
pub fn short_rest_attune(host: &mut dyn ServerHost, player: PlayerRef) {
    for (slot, stack) in inv::rest_order(host, player) {
        let needs = registry::info(host, &stack).is_some_and(|i| i.attunement);
        if !needs || refusal(host, player, &stack).is_some() {
            continue;
        }
        tell(
            host,
            player,
            colored(
                Text::literal("While you rest, you study your gear."),
                "gray",
            ),
        );
        attune(host, player, slot);
        return;
    }
}

/// Java `Attunement.secondTick`: clears the owner from items whose bond the player no longer has.
pub fn second_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    let me = player.uuid();
    let mut list: Option<Vec<Bond>> = None;
    for (slot, mut stack) in inv::slots(host, player) {
        if data::attuned_to(&stack) != Some(me) {
            continue;
        }
        let list = list.get_or_insert_with(|| bonds(host, me));
        let uuid = data::uuid(&stack);
        if uuid.is_none_or(|u| list.iter().all(|b| b.uuid != u)) {
            data::set_attuned_to(&mut stack, None);
            inv::write(host, player, slot, stack);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artificers_get_more_slots() {
        assert_eq!(slots_for(DndClass::Wizard, 20), 3);
        assert_eq!(slots_for(DndClass::Artificer, 4), 3);
        assert_eq!(slots_for(DndClass::Artificer, 5), 4);
        assert_eq!(slots_for(DndClass::Artificer, 10), 5);
    }

    #[test]
    fn bonds_round_trip() {
        let bonds = vec![Bond {
            uuid: 0x0123_4567_89ab_cdef_0011_2233_4455_6677,
            item: "dndclasses:vorpal_sword".into(),
            name: "item.dndclasses.vorpal_sword".into(),
            cursed: true,
            curse: "frailty".into(),
            tier: "legendary".into(),
        }];
        assert_eq!(decode(&encode(&bonds).unwrap()).unwrap(), bonds);
    }

    #[test]
    fn class_lists_read_naturally() {
        assert_eq!(class_list(&[DndClass::Wizard]), "Wizards");
        assert_eq!(
            class_list(&[DndClass::Cleric, DndClass::Paladin]),
            "Clerics or Paladins"
        );
        assert_eq!(
            class_list(&[DndClass::Wizard, DndClass::Necromancer, DndClass::Warlock]),
            "Wizards, Necromancers or Warlocks"
        );
    }
}
