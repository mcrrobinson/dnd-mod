//! Extradimensional storage (Java `BagOfHoldingItem`, `PortableHoleItem`, `AstralRift`):
//!
//! - Bag of Holding (Uncommon): right-click opens a private 27-slot inventory kept in the bag. A
//!   Bag can't go inside a Bag, and the open bag's own slot is locked while it's open.
//! - Portable Hole (Rare): right-click opens a 54-slot (9x6) pocket. Sneak + right-click a block
//!   lays it as a passage (`passages`).
//! - A Bag inside a Hole, or a Hole inside a Bag, tears an Astral rift: both are lost, with
//!   everything in them, and every creature within 4 blocks takes 8 magic damage and is pulled
//!   2 blocks in.
//!
//! Both open a blockless mod menu (`dndclasses:bag_of_holding`, `dndclasses:portable_hole`)
//! whose slots are backed by the held item's own container (`MenuSlotPlace::HeldItem`), which
//! also locks the held slot. TODO(horizon-api): the Java Hole keeps its contents in world saved
//! data under the cloth's uuid, so two cloths of one hole share them; here they're in the cloth
//! (no journalled mod storage a menu can show without a `PlaceProvider` transaction journal).

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use mod_api::{
    Hand, Host, HostSide, InteractionResult, ItemPart, ItemStack, MenuKey, MenuPart, MenuReplace,
    MenuScreenEvent, MenuSlotPlace, MenuSlotRulesEvent, ParticleKey, ParticleOptions, PlayerRef,
    Screen, ServerHost, SoundSource, Text, TooltipEvent, UseItemEvent, UseOnEvent,
};

use super::{passages, ready, say};
use crate::items::colored;
use crate::items::stack::is;

pub const BAG: &str = "dndclasses:bag_of_holding";
pub const HOLE: &str = "dndclasses:portable_hole";
pub const BAG_SIZE: usize = 27;
pub const HOLE_SIZE: usize = 54;
pub const COOLDOWN_TICKS: i32 = 40;
pub const RIFT_RADIUS: f64 = 4.0;
pub const RIFT_DAMAGE: f32 = 8.0;
pub const RIFT_PULL: f64 = 2.0;
pub const RIFT_MESSAGE_RANGE: f64 = 16.0;
/// Java `AstralRift.ADVANCEMENT`.
pub const RIFT_ADVANCEMENT: &str = "dndclasses:astral_accident";

static PARTICLES: OnceLock<[ParticleKey; 2]> = OnceLock::new();
/// Players whose rift is due at the end of the tick (Java `AstralRift.PENDING`).
static PENDING: Mutex<Vec<u128>> = Mutex::new(Vec::new());
/// Players with a Bag or Hole open, checked each tick for the other one inside.
static OPEN: Mutex<Option<HashSet<u128>>> = Mutex::new(None);

pub fn is_bag(host: &dyn Host, stack: &ItemStack) -> bool {
    is(host, stack, BAG)
}

pub fn is_hole(host: &dyn Host, stack: &ItemStack) -> bool {
    is(host, stack, HOLE)
}

fn menu_key(host: &dyn Host, id: &str) -> Option<MenuKey> {
    host.menu_keys().into_iter().find(|k| k.id(host) == id)
}

/// The item ids inside an item with slots, one per filled slot (its `minecraft:container`
/// component: a list of `{slot, item: {id, count}}`).
pub fn contents(stack: &ItemStack) -> Vec<String> {
    let Some(mod_api::Tag::List(list)) =
        crate::items::stack::component(stack, "minecraft:container")
    else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|e| match e {
            mod_api::Tag::Compound(c) => match c.get(&"item".into()) {
                Some(mod_api::Tag::Compound(item)) => crate::core::nbt::string(item, "id"),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Opens the item's menu with its slots backed by the item in `hand`.
fn open(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
    stack: &ItemStack,
    menu: &str,
    size: usize,
) -> bool {
    let Some(key) = menu_key(host, menu) else {
        log::warn!("[Magic] menu type {menu} isn't declared");
        return false;
    };
    let title = stack
        .display_name(host)
        .unwrap_or_else(|| Text::translate(format!("item.{}", menu.replace(':', ".")), vec![]));
    let Ok(Some(window)) =
        player.open_mod_menu(host, key, title, Vec::new(), None, MenuReplace::CloseFirst)
    else {
        return false;
    };
    let places = (0..size)
        .map(|slot| MenuSlotPlace::HeldItem { hand, slot })
        .collect();
    if let Err(e) = player.back_mod_menu_slots(host, window, places) {
        log::warn!("[Magic] couldn't back the {menu} slots: {e:?}");
        if let Some(menu) = player.container_menu(host) {
            let _ = menu.close_container(host);
        }
        return false;
    }
    if let Ok(mut open) = OPEN.lock() {
        open.get_or_insert_with(HashSet::new).insert(player.uuid());
    }
    true
}

fn play(host: &mut dyn ServerHost, player: PlayerRef, sound: &str, volume: f32, pitch: f32) {
    let e = player.entity();
    if let (Some(level), Some(at)) = (e.level(host), e.position(host)) {
        level.play_sound(host, sound, at, SoundSource::Players, volume, pitch);
    }
}

pub struct Bag;

#[mod_api::horizon_part]
impl ItemPart for Bag {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        if !ready(host, player, event.stack) {
            return Some(InteractionResult::Fail);
        }
        if open(host, player, event.hand, event.stack, BAG, BAG_SIZE) {
            play(
                host,
                player,
                "minecraft:item.bundle.drop_contents",
                0.8,
                0.7,
            );
        }
        Some(InteractionResult::Success)
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        let used = contents(event.stack).len();
        let args = vec![
            Text::literal(used.to_string()),
            Text::literal(BAG_SIZE.to_string()),
        ];
        event.lines.push((
            colored(
                Text::translate("item.dndclasses.bag_of_holding.tooltip", args),
                "gray",
            ),
            u32::MAX,
        ));
    }
}

pub struct Hole;

#[mod_api::horizon_part]
impl ItemPart for Hole {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        if !ready(host, player, event.stack) {
            return Some(InteractionResult::Fail);
        }
        let id = ensure_uuid(host, player, event.hand, event.stack);
        let group = host.item_cooldown_group(event.stack);
        let name = player.name(host).unwrap_or_default();
        if passages::close_hole(host, id, &format!("{name} used the cloth")) {
            say(
                host,
                player,
                "item.dndclasses.portable_hole.folded",
                vec![],
                "gray",
            );
            player.set_item_cooldown(host, &group, COOLDOWN_TICKS);
            return Some(InteractionResult::Success);
        }
        if open(host, player, event.hand, event.stack, HOLE, HOLE_SIZE) {
            play(host, player, "minecraft:item.armor.equip_leather", 0.8, 0.5);
            play(host, player, "minecraft:block.portal.ambient", 0.1, 2.0);
        }
        Some(InteractionResult::Success)
    }

    /// Sneak + right-click a block: lay the hole on it.
    fn use_on(&self, host: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return None;
        };
        let player = host.player(event.player)?;
        if player.entity().is_crouching(host) != Some(true) {
            return None;
        }
        if !ready(host, player, event.stack) {
            return Some(InteractionResult::Fail);
        }
        let id = ensure_uuid(host, player, event.hand, event.stack);
        let group = host.item_cooldown_group(event.stack);
        player.set_item_cooldown(host, &group, COOLDOWN_TICKS);
        let name = player.name(host).unwrap_or_default();
        if passages::close_hole(host, id, &format!("{name} used the cloth")) {
            say(
                host,
                player,
                "item.dndclasses.portable_hole.folded",
                vec![],
                "gray",
            );
            return Some(InteractionResult::Success);
        }
        Some(passages::lay(host, player, id, event.pos, event.face))
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        super::plain_tooltip(event, HOLE);
    }
}

/// The cloth's uuid (the hole's id), given one the first time.
fn ensure_uuid(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
    stack: &ItemStack,
) -> u128 {
    if let Some(id) = crate::magic::data::uuid(stack) {
        return id;
    }
    let mut stack = stack.clone();
    let id = crate::magic::data::ensure_uuid(&mut stack, crate::magic::fresh_uuid);
    if let Some(living) = host.living(player.entity()) {
        let _ = living.set_hand_item(host, hand, Some(stack));
    }
    id
}

/// The chest-like screen of a blockless menu with `rows` rows of 9 (vanilla's generic container).
pub fn chest_screen(rows: usize) -> Screen {
    let slots = (0..rows * 9)
        .map(|i| Some([8.0 + (i % 9) as f32 * 18.0, 18.0 + (i / 9) as f32 * 18.0]))
        .collect();
    Screen {
        width: 176.0,
        height: 114.0 + rows as f32 * 18.0,
        slots,
        inventory_y: 103.0 + (rows as f32 - 4.0) * 18.0,
        inventory_x: 8.0,
        ..Screen::default()
    }
}

/// The Bag's and Hole's menus: the chest screen, and a Bag refuses Bags and a Hole refuses Holes.
pub struct HoldingMenu {
    rows: usize,
    refuses: &'static str,
}

#[mod_api::horizon_part]
impl MenuPart for HoldingMenu {
    fn menu_screen(
        &self,
        _host: &dyn mod_api::ClientHost,
        _event: &mut MenuScreenEvent<'_>,
    ) -> Option<Screen> {
        Some(chest_screen(self.rows))
    }

    fn menu_slot_rules(&self, host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        // TODO(horizon-api): the rule hook can't write, so the Java's "That would tear a hole in
        // space." isn't shown.
        if event.container == mod_api::MenuContainer::Main && is(host, event.stack, self.refuses) {
            event.may_place = false;
        }
    }
}

/// Each tick for players with a Bag or Hole open: a Hole in the held Bag, or a Bag in the held
/// Hole, tears a rift at the end of the tick.
pub fn player_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    let watching = OPEN
        .lock()
        .ok()
        .is_some_and(|o| o.as_ref().is_some_and(|s| s.contains(&player.uuid())));
    if !watching {
        return;
    }
    if player.container_menu(host).is_none() {
        if let Ok(mut open) = OPEN.lock()
            && let Some(set) = open.as_mut()
        {
            set.remove(&player.uuid());
        }
        return;
    }
    let Some(living) = host.living(player.entity()) else {
        return;
    };
    for hand in [Hand::Main, Hand::Off] {
        let Some(held) = living.hand_item(host, hand) else {
            continue;
        };
        let inside = contents(&held);
        let rift = (is_bag(host, &held) && inside.iter().any(|s| s == HOLE))
            || (is_hole(host, &held) && inside.iter().any(|s| s == BAG));
        if rift && let Ok(mut pending) = PENDING.lock() {
            if !pending.contains(&player.uuid()) {
                pending.push(player.uuid());
            }
            return;
        }
    }
}

/// End of the server tick: tears the rifts due (Java `AstralRift.tick`).
pub fn server_tick_end(host: &mut dyn ServerHost) {
    let due: Vec<u128> = PENDING
        .lock()
        .map(|mut p| std::mem::take(&mut *p))
        .unwrap_or_default();
    for uuid in due {
        if let Some(player) = host.player(uuid) {
            tear(host, player);
        }
    }
}

fn tear(host: &mut dyn ServerHost, player: PlayerRef) {
    if let Some(menu) = player.container_menu(host) {
        let _ = menu.close_container(host);
    }
    let Some(living) = host.living(player.entity()) else {
        return;
    };
    let mut lost = 0;
    let mut cause = "";
    for hand in [Hand::Main, Hand::Off] {
        let Some(held) = living.hand_item(host, hand) else {
            continue;
        };
        if !is_bag(host, &held) && !is_hole(host, &held) {
            continue;
        }
        let inside = contents(&held);
        if !inside.iter().any(|s| s == BAG || s == HOLE) {
            continue;
        }
        cause = if is_bag(host, &held) {
            "HOLE_IN_BAG"
        } else {
            "BAG_IN_HOLE"
        };
        lost += inside.len() + 1;
        // The held Hole's passages close; a Hole inside a Bag has its id in the nested stack's
        // components, which aren't read here, so its passages close on their timer.
        if is_hole(host, &held)
            && let Some(id) = crate::magic::data::uuid(&held)
        {
            passages::close_hole(host, id, "astral rift");
        }
        let _ = living.set_hand_item(host, hand, None);
    }
    if lost == 0 {
        return;
    }
    let e = player.entity();
    let (Some(level), Some(pos)) = (e.level(host), e.position(host)) else {
        return;
    };
    let centre = [pos[0], pos[1] + 1.0, pos[2]];
    let r = RIFT_RADIUS;
    let near = level
        .entities_in(
            host,
            [pos[0] - r, pos[1] - r, pos[2] - r],
            [pos[0] + r, pos[1] + 2.0 + r, pos[2] + r],
        )
        .unwrap_or_default();
    for victim in near {
        let Some(l) = host.living(victim) else {
            continue;
        };
        let Some(at) = victim.position(host) else {
            continue;
        };
        let d = [centre[0] - at[0], centre[1] - at[1], centre[2] - at[2]];
        if l.alive(host) != Some(true) || d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > r * r * 1.5 {
            continue;
        }
        let _ = victim.hurt(host, "minecraft:magic", RIFT_DAMAGE, None, None);
        let flat = (d[0] * d[0] + d[2] * d[2]).sqrt();
        if victim != e && flat > 0.01 {
            let step = RIFT_PULL.min(flat) / flat;
            let _ = victim.teleport_to(
                host,
                [at[0] + d[0] * step, at[1], at[2] + d[2] * step],
                None,
            );
        }
    }
    if let Some([reverse, portal]) = PARTICLES.get().copied() {
        level.send_particles(
            host,
            &ParticleOptions::simple(reverse),
            None,
            centre,
            [1.5, 1.5, 1.5],
            0.4,
            200,
        );
        level.send_particles(
            host,
            &ParticleOptions::simple(portal),
            None,
            centre,
            [2.0, 1.0, 2.0],
            1.0,
            120,
        );
    }
    level.play_sound(
        host,
        "minecraft:block.end_portal.spawn",
        pos,
        SoundSource::Players,
        0.8,
        1.3,
    );
    let message = colored(
        Text::translate("item.dndclasses.portable_hole.rift", vec![]),
        "dark_purple",
    );
    for other in host.players().server_players() {
        let oe = other.entity();
        let close = oe.level(host) == Some(level)
            && oe.position(host).is_some_and(|o| {
                let d = [o[0] - pos[0], o[1] - pos[1], o[2] - pos[2]];
                d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= RIFT_MESSAGE_RANGE * RIFT_MESSAGE_RANGE
            });
        if close {
            let _ = other.tell(host, message.clone());
        }
    }
    // TODO(merge): campaign — Java `BossFight.grantAdvancement(player, RIFT_ADVANCEMENT)`.
    log::info!(
        "[Magic] Astral rift at {:?} ({cause}): {lost} stacks lost",
        pos.map(|c| c.floor() as i32)
    );
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let _ = PARTICLES.set([
        r.particle_key("minecraft:reverse_portal"),
        r.particle_key("minecraft:portal"),
    ]);
    let key = r.item_key(BAG);
    r.item_part(key, Bag);
    let key = r.item_key(HOLE);
    r.item_part(key, Hole);
    r.menu_part(
        BAG,
        HoldingMenu {
            rows: 3,
            refuses: BAG,
        },
    );
    r.menu_part(
        HOLE,
        HoldingMenu {
            rows: 6,
            refuses: HOLE,
        },
    );
    passages::register(r);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chest_screens_match_vanilla() {
        let three = chest_screen(3);
        assert_eq!(three.slots.len(), 27);
        assert_eq!(three.inventory_y, 85.0);
        assert_eq!(three.height, 168.0);
        let six = chest_screen(6);
        assert_eq!(six.slots[53], Some([8.0 + 8.0 * 18.0, 18.0 + 5.0 * 18.0]));
        assert_eq!(six.inventory_y, 139.0);
    }
}
