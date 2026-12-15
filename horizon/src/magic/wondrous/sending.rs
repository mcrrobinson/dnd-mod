//! Sending Stones (Java `SendingStoneItem`, `SendingStones`, `SendingStonePairLootFunction`): they
//! come as a stack of two sharing a pair id. Right-click opens a one-line message box (at most 25
//! words) that goes to every other online player carrying the twin, in any dimension (main
//! inventory or offhand). 3 charges, all back at dawn and on a long rest; a receiver may reply once
//! for free within a minute.
//!
//! The Java's own screen becomes a vanilla dialog with a text input whose button sends a
//! `dndclasses:sending_stone` custom click action (`custom_click_action`).

use mod_api::{
    Compound, CustomClickActionEvent, Flow, HostSide, InteractionResult, ItemBarEvent, ItemKey,
    ItemPart, ItemStack, LootStack, PlayerRef, ServerHost, SoundSource, Tag, Text, TooltipEvent,
    UseItemEvent,
};
use std::sync::OnceLock;

use super::{charges, creative, ready, say};
use crate::items::colored;
use crate::items::stack::{get_long, get_uuid, put_long, put_uuid};
use crate::magic::data;

pub const STONE: &str = "dndclasses:sending_stone";
pub const MAX_CHARGES: i32 = 3;
pub const MAX_WORDS: usize = 25;
pub const MAX_CHARS: usize = 256;
pub const FREE_REPLY_TICKS: i64 = 1200;
pub const PAIR_FUNCTION: &str = "dndclasses:sending_stone_pair";
pub const ACTION: &str = "dndclasses:sending_stone";
const PAIR: &str = "Pair";
const REPLY_UNTIL: &str = "ReplyUntil";
const BAR_COLOR: u32 = 0x7FDFFF;
/// Java `PlayerInventory.OFF_HAND_SLOT`.
const OFFHAND: u32 = 40;

static KEY: OnceLock<ItemKey> = OnceLock::new();

pub fn pair(stack: &ItemStack) -> Option<u128> {
    data::get(stack).and_then(|c| get_uuid(&c, PAIR))
}

pub fn set_pair(stack: &mut ItemStack, pair: u128) {
    data::edit(stack, |c| put_uuid(c, PAIR, pair));
}

fn reply_until(stack: &ItemStack) -> Option<i64> {
    data::get(stack).and_then(|c| get_long(&c, REPLY_UNTIL))
}

/// All charges back (dawn, long rest).
pub fn recharge(stack: &mut ItemStack) {
    if charges(stack, MAX_CHARGES) < MAX_CHARGES {
        data::set_charges(stack, MAX_CHARGES);
    }
}

/// Words in a message: runs of non-whitespace.
pub fn words(text: &str) -> usize {
    text.split_whitespace().count()
}

/// The message as sent: trimmed, runs of whitespace made one space.
pub fn normalize(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The pair's mark in the tooltip: the first 4 hex digits of the pair id, upper case.
pub fn mark(pair: u128) -> String {
    format!("{pair:032X}")[..4].to_owned()
}

/// The loot function `dndclasses:sending_stone_pair`: a rolled stone becomes a pair, a stack of 2
/// sharing a new pair id. Other items pass through.
pub fn loot_function(kind: &str, stack: &mut LootStack) {
    if kind != PAIR_FUNCTION || KEY.get() != Some(&stack.item) {
        return;
    }
    stack.count = 2;
    let id = crate::magic::fresh_uuid();
    crate::magic::loot::edit_custom_data(stack, |s| set_pair(s, id));
}

fn is_stone(host: &dyn mod_api::Host, stack: &ItemStack) -> bool {
    crate::items::stack::is(host, stack, STONE)
}

/// The stones of `pair` the player carries where they work: the main inventory and the offhand
/// (Java `carriedTwins`), as (slot, stack).
fn carried_twins(host: &dyn mod_api::Host, player: PlayerRef, pair: u128) -> Vec<(u32, ItemStack)> {
    crate::magic::inv::slots(host, player)
        .into_iter()
        .filter(|(slot, s)| {
            (*slot < 36 || *slot == OFFHAND) && is_stone(host, s) && self::pair(s) == Some(pair)
        })
        .collect()
}

fn game_time(host: &dyn mod_api::Host, player: PlayerRef) -> i64 {
    player
        .entity()
        .level(host)
        .and_then(|l| l.game_time(host))
        .unwrap_or(0)
}

fn translate(key: &str) -> Tag {
    let mut c = Compound::new();
    c.insert("translate".into(), Tag::String(key.into()));
    Tag::Compound(c)
}

/// The message box: a notice dialog with one text input and a Send button.
fn dialog(slot: u32) -> Compound {
    let mut input = Compound::new();
    input.insert("type".into(), Tag::String("minecraft:text".into()));
    input.insert("key".into(), Tag::String("message".into()));
    input.insert(
        "label".into(),
        translate("item.dndclasses.sending_stone.screen.label"),
    );
    input.insert("width".into(), Tag::Int(300));
    input.insert("max_length".into(), Tag::Int(MAX_CHARS as i32));
    let mut additions = Compound::new();
    additions.insert("slot".into(), Tag::Int(slot as i32));
    let mut click = Compound::new();
    click.insert(
        "type".into(),
        Tag::String("minecraft:dynamic/custom".into()),
    );
    click.insert("id".into(), Tag::String(ACTION.into()));
    click.insert("additions".into(), Tag::Compound(additions));
    let mut button = Compound::new();
    button.insert(
        "label".into(),
        translate("item.dndclasses.sending_stone.screen.send"),
    );
    button.insert("action".into(), Tag::Compound(click));
    let mut d = Compound::new();
    d.insert("type".into(), Tag::String("minecraft:notice".into()));
    d.insert(
        "title".into(),
        translate("item.dndclasses.sending_stone.screen.title"),
    );
    d.insert("inputs".into(), Tag::List(vec![Tag::Compound(input)]));
    d.insert("action".into(), Tag::Compound(button));
    d
}

/// The `dndclasses:sending_stone` click from the message box (Java `SendingStones.send` +
/// `deliver`). TODO(horizon-api): no server chat filter for the text (Java filters it like a sign).
pub fn custom_click_action(
    host: &mut dyn ServerHost,
    event: &mut CustomClickActionEvent<'_>,
) -> Flow {
    if event.id != ACTION {
        return Flow::Continue;
    }
    let Some(Tag::Compound(payload)) = event.payload else {
        return Flow::Cancel;
    };
    let slot = crate::core::nbt::int(payload, "slot").unwrap_or(-1);
    let text = crate::core::nbt::string(payload, "message").unwrap_or_default();
    if let Some(player) = host.player(event.player)
        && slot >= 0
    {
        send(host, player, slot as u32, &text);
    }
    Flow::Cancel
}

fn send(host: &mut dyn ServerHost, player: PlayerRef, slot: u32, raw: &str) {
    let entity = player.entity();
    let alive = host
        .living(entity)
        .and_then(|l| l.alive(host))
        .unwrap_or(false);
    let Some(mut stone) = player
        .inventory_slots(host)
        .and_then(|s| s.into_iter().find(|(i, _)| *i == slot).map(|(_, st)| st))
    else {
        return;
    };
    if !is_stone(host, &stone)
        || !alive
        || entity.spectator(host) == Some(true)
        || !ready(host, player, &stone)
    {
        return;
    }
    let text = normalize(raw);
    let count = words(&text);
    if count == 0 {
        return;
    }
    if count > MAX_WORDS || text.chars().count() > MAX_CHARS {
        say(
            host,
            player,
            "item.dndclasses.sending_stone.too_long",
            vec![],
            "red",
        );
        return;
    }
    let name = player.name(host).unwrap_or_default();
    let now = game_time(host, player);
    let free = reply_until(&stone).is_some_and(|until| now <= until);
    if !free && charges(&stone, MAX_CHARGES) <= 0 {
        say(
            host,
            player,
            "item.dndclasses.sending_stone.empty",
            vec![],
            "gray",
        );
        log::info!("[Sending] {name}: no charges left");
        return;
    }
    let pair = match pair(&stone) {
        Some(p) => p,
        None => {
            let p = crate::magic::fresh_uuid();
            set_pair(&mut stone, p);
            p
        }
    };
    let receivers: Vec<PlayerRef> = host
        .players()
        .server_players()
        .into_iter()
        .filter(|o| o.uuid() != player.uuid() && !carried_twins(host, *o, pair).is_empty())
        .collect();
    if receivers.is_empty() {
        if stone.count() > 1 || carried_twins(host, player, pair).len() > 1 {
            say(
                host,
                player,
                "item.dndclasses.sending_stone.hum",
                vec![],
                "aqua",
            );
            log::info!("[Sending] {name}: holds both stones");
        } else {
            say(
                host,
                player,
                "item.dndclasses.sending_stone.cold",
                vec![],
                "gray",
            );
            log::info!("[Sending] {name}: no one holds the twin");
        }
        crate::magic::inv::write(host, player, slot, stone);
        return;
    }
    if free {
        data::edit(&mut stone, |c| {
            c.remove(&REPLY_UNTIL.into());
        });
    } else if !creative(host, player) {
        let left = charges(&stone, MAX_CHARGES) - 1;
        data::set_charges(&mut stone, left);
    }
    let sender = Text::literal(name.clone());
    for receiver in &receivers {
        let mut line = colored(
            Text::translate(
                "item.dndclasses.sending_stone.received",
                vec![sender.clone(), Text::literal(text.clone())],
            ),
            "aqua",
        );
        line.style.italic = Some(true);
        let _ = receiver.tell(host, line);
        let e = receiver.entity();
        if let (Some(level), Some(at)) = (e.level(host), e.position(host)) {
            // TODO(horizon-api): Java plays it to the receiver alone (`playSound` on the player).
            level.play_sound(
                host,
                "minecraft:block.amethyst_block.chime",
                at,
                SoundSource::Players,
                1.0,
                1.4,
            );
        }
        let until = game_time(host, *receiver) + FREE_REPLY_TICKS;
        for (twin_slot, mut twin) in carried_twins(host, *receiver, pair) {
            data::edit(&mut twin, |c| put_long(c, REPLY_UNTIL, until));
            crate::magic::inv::write(host, *receiver, twin_slot, twin);
        }
        let to = receiver.name(host).unwrap_or_default();
        log::info!(
            "[Sending] {name} -> {to} ({count} words{})",
            if free { ", free reply" } else { "" }
        );
    }
    let left = charges(&stone, MAX_CHARGES);
    crate::magic::inv::write(host, player, slot, stone);
    say(
        host,
        player,
        "item.dndclasses.sending_stone.sent",
        vec![],
        "aqua",
    );
    if let Some(at) = entity.position(host)
        && let Some(level) = entity.level(host)
    {
        level.play_sound(
            host,
            "minecraft:block.amethyst_block.chime",
            at,
            SoundSource::Players,
            0.6,
            1.0,
        );
    }
    if !free {
        log::info!("[Sending] {name}: {left} charges left");
    }
}

pub struct Stone;

#[mod_api::horizon_part]
impl ItemPart for Stone {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        let slot = if event.hand == mod_api::Hand::Main {
            player.selected_slot(host).unwrap_or(0) as u32
        } else {
            OFFHAND
        };
        if pair(event.stack).is_none() {
            let mut stack = event.stack.clone();
            set_pair(&mut stack, crate::magic::fresh_uuid());
            crate::magic::inv::write(host, player, slot, stack);
        }
        if !ready(host, player, event.stack) {
            return Some(InteractionResult::Fail);
        }
        if data::is_identified(event.stack) {
            player.show_dialog(host, &dialog(slot));
        }
        Some(InteractionResult::Success)
    }

    fn item_bar(&self, _host: &dyn mod_api::ClientHost, event: &mut ItemBarEvent<'_>) {
        if let Some(bar) = super::charge_bar(event.stack, MAX_CHARGES, BAR_COLOR) {
            *event.bar = Some(bar);
        }
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        if !data::is_identified(event.stack) {
            return;
        }
        let args = vec![
            Text::literal(charges(event.stack, MAX_CHARGES).to_string()),
            Text::literal(MAX_CHARGES.to_string()),
        ];
        event.lines.push((
            colored(
                Text::translate("item.dndclasses.sending_stone.charges", args),
                "aqua",
            ),
            u32::MAX,
        ));
        if let Some(p) = pair(event.stack) {
            let line = Text::translate(
                "item.dndclasses.sending_stone.mark",
                vec![Text::literal(mark(p))],
            );
            event.lines.push((colored(line, "dark_aqua"), u32::MAX));
        }
        // TODO(horizon-api): Java splits the translated description at each newline; no client
        // translation lookup here, so it's one line.
        event.lines.push((
            colored(
                Text::translate("item.dndclasses.sending_stone.tooltip", vec![]),
                "gray",
            ),
            u32::MAX,
        ));
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let key = r.item_key(STONE);
    let _ = KEY.set(key);
    r.item_part(key, Stone);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_marks() {
        assert_eq!(words("  hello   there  friend "), 3);
        assert_eq!(words("   "), 0);
        assert_eq!(normalize(" a \t b  c "), "a b c");
        assert_eq!(mark(0xabcd_0000_0000_0000_0000_0000_0000_0000), "ABCD");
    }
}
