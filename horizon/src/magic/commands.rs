//! `/dndmagic` (Java `MagicCommands`, docs/systems/magic-items.md): give, identify, curse,
//! uncurse, info, attune, release, bonds and deck. Operator level 2.

use mod_api::{Command, CommandArgumentValue, CommandInvocation, PlayerRef, ServerHost, Text};

use super::curse::Curse;
use super::tier::MagicTier;
use super::{attunement, data, fresh_uuid, identify, inv, registry};
use crate::items::colored;

const LEVEL: u8 = 2;

pub fn register_commands(commands: &mut Vec<Command>) {
    for usage in [
        "dndmagic give <player:player> <item:item> [tier:word] [plus:integer] [flag:word]",
        "dndmagic identify <player:player>",
        "dndmagic curse <player:player> <curse:word> [known:word]",
        "dndmagic uncurse <player:player>",
        "dndmagic info <player:player>",
        "dndmagic attune <player:player>",
        "dndmagic release <player:player> [which:word]",
        "dndmagic bonds <player:player>",
        "dndmagic deck <player:player> next <card:word>",
        "dndmagic deck <player:player> clear",
    ] {
        commands.push(Command::op(usage, LEVEL));
    }
}

fn say(host: &mut dyn ServerHost, line: Text) {
    let _ = host.commands().feedback(line);
}

fn fail(host: &mut dyn ServerHost, line: &str) {
    say(host, colored(Text::literal(line), "red"));
}

fn word<'a>(cmd: &'a CommandInvocation, name: &str) -> Option<&'a str> {
    match cmd.argument(name)? {
        CommandArgumentValue::String(s) => Some(s.as_str()),
        _ => None,
    }
}

/// Runs `/dndmagic ...`. Whether it was ours.
pub fn run(host: &mut dyn ServerHost, cmd: &CommandInvocation) -> bool {
    if cmd.literals.first().map(|l| l.trim_start_matches('/')) != Some("dndmagic") {
        return false;
    }
    let Some(CommandArgumentValue::Player(player)) = cmd.argument("player").cloned() else {
        return true;
    };
    let sub = cmd.literals.get(1).map(String::as_str).unwrap_or("");
    match sub {
        "give" => give(host, cmd, player),
        "bonds" => bonds(host, player),
        "release" => release(host, player, word(cmd, "which")),
        "deck" => deck(host, cmd, player),
        _ => held(host, cmd, sub, player),
    }
    true
}

fn give(host: &mut dyn ServerHost, cmd: &CommandInvocation, player: PlayerRef) {
    let Some(CommandArgumentValue::Item(mut stack)) = cmd.argument("item").cloned() else {
        return;
    };
    let mut tier = None;
    if let Some(t) = word(cmd, "tier") {
        match MagicTier::by_id(t) {
            Some(found) => tier = Some(found),
            None => return fail(host, &format!("Unknown tier '{t}'.")),
        }
    }
    let plus = match cmd.argument("plus") {
        Some(CommandArgumentValue::Integer(n)) => (*n).clamp(0, data::MAX_PLUS),
        _ => 0,
    };
    let unidentified = word(cmd, "flag") == Some("unidentified");
    let id = crate::items::stack::item_id(host, &stack);
    let info = registry::info_of(&id, &stack);
    let tier = tier
        .or(info.map(|i| i.tier))
        .or_else(|| (plus > 0).then_some(MagicTier::Uncommon));
    if let Some(t) = tier
        && (info.is_none_or(|i| i.def.is_none()) || word(cmd, "tier").is_some())
    {
        data::set_tier(&mut stack, t);
    }
    if plus > 0 && registry::gear_of(&id) != registry::Gear::None {
        data::set_plus(&mut stack, plus);
    }
    if unidentified {
        data::set_identified(&mut stack, false);
    }
    let name = inv::name(host, &stack);
    let _ = player.give_stack(host, stack);
    say(host, Text::literal("Gave ").append(name));
}

/// `/dndmagic deck <player> next <card>` rigs the next card of the held deck; `clear` lifts every
/// deck curse.
fn deck(host: &mut dyn ServerHost, cmd: &CommandInvocation, player: PlayerRef) {
    use super::wondrous::deck::{self, Card};
    if cmd.literals.get(2).map(String::as_str) == Some("clear") {
        deck::clear(host, player);
        return say(host, Text::literal("Deck curses lifted."));
    }
    let Some(card) = word(cmd, "card").and_then(Card::by_id) else {
        return fail(host, "Unknown card.");
    };
    let slot = inv::selected(host, player);
    let Some(mut stack) =
        inv::get(host, player, slot).filter(|s| crate::items::stack::is(host, s, deck::DECK))
    else {
        return fail(host, "The player isn't holding a Deck of Many Things.");
    };
    deck::rig(&mut stack, card);
    inv::write(host, player, slot, stack);
    say(
        host,
        Text::literal(format!("The next card is {}.", card.id())),
    );
}

/// The subcommands acting on the main-hand item.
fn held(host: &mut dyn ServerHost, cmd: &CommandInvocation, sub: &str, player: PlayerRef) {
    let slot = inv::selected(host, player);
    let Some(mut stack) = inv::get(host, player, slot) else {
        return fail(host, "The player's main hand is empty.");
    };
    match sub {
        "identify" => {
            identify::reveal(host, player, slot, stack, "scroll");
        }
        "curse" => {
            let Some(curse) = word(cmd, "curse").and_then(Curse::by_id) else {
                return fail(host, "Unknown curse.");
            };
            if registry::info(host, &stack).is_none() {
                data::set_tier(&mut stack, MagicTier::Uncommon);
            }
            data::set_curse(&mut stack, curse.id());
            data::set_curse_known(&mut stack, word(cmd, "known") == Some("known"));
            inv::write(host, player, slot, stack);
            say(
                host,
                Text::literal(format!("Cursed the item with {}.", curse.id())),
            );
        }
        "uncurse" => {
            if attunement::bond(host, player.uuid(), data::uuid(&stack).unwrap_or(0)).is_some() {
                attunement::uncurse_bond(host, player, &mut stack);
            }
            super::curse::remove_binding(host, &mut stack);
            data::set_curse(&mut stack, "");
            data::set_curse_known(&mut stack, false);
            inv::write(host, player, slot, stack);
            super::curse::on_bonds_changed(host, player);
            say(host, Text::literal("Lifted the item's curse."));
        }
        "info" => {
            let info = registry::info(host, &stack);
            let active = attunement::is_active(host, player.uuid(), &stack);
            let raw = data::get(&stack)
                .map(|c| format!("{c:?}"))
                .unwrap_or_else(|| "{}".into());
            let tier = info.map_or("none", |i| i.tier.id());
            say(
                host,
                Text::literal(format!(
                    "tier={tier} identified={} plus={} active={active} data={raw}",
                    data::is_identified(&stack),
                    data::plus(&stack)
                )),
            );
        }
        "attune" => {
            if let Some(why) = attunement::refusal(host, player, &stack) {
                return say(host, colored(why, "red"));
            }
            let _ = data::ensure_uuid(&mut stack, fresh_uuid);
            inv::write(host, player, slot, stack);
            attunement::attune(host, player, slot);
        }
        _ => {}
    }
}

fn release(host: &mut dyn ServerHost, player: PlayerRef, which: Option<&str>) {
    let bonds = attunement::bonds(host, player.uuid());
    let targets: Vec<u128> = match which {
        Some("all") => bonds.iter().map(|b| b.uuid).collect(),
        Some(n) => match n
            .parse::<usize>()
            .ok()
            .and_then(|i| bonds.get(i.wrapping_sub(1)))
        {
            Some(b) => vec![b.uuid],
            None => return fail(host, "No such bond."),
        },
        None => {
            let slot = inv::selected(host, player);
            match inv::get(host, player, slot).and_then(|s| data::uuid(&s)) {
                Some(u) => vec![u],
                None => return fail(host, "The main-hand item has no bond."),
            }
        }
    };
    let released = targets
        .into_iter()
        .filter(|u| attunement::release(host, player, *u, true))
        .count();
    say(host, Text::literal(format!("Released {released} bond(s).")));
}

fn bonds(host: &mut dyn ServerHost, player: PlayerRef) {
    let list = attunement::bonds(host, player.uuid());
    let slots = attunement::slots(host, player.uuid());
    say(
        host,
        Text::literal(format!("Bonds {}/{slots}:", list.len())),
    );
    let carried: Vec<u128> = inv::slots(host, player)
        .iter()
        .filter_map(|(_, s)| data::uuid(s))
        .collect();
    for (i, bond) in list.iter().enumerate() {
        let state = if carried.contains(&bond.uuid) {
            "carried"
        } else {
            "missing"
        };
        let cursed = if bond.cursed {
            format!(", cursed ({})", bond.curse)
        } else {
            String::new()
        };
        let line = Text::literal(format!("{}. ", i + 1))
            .append(attunement::bond_name(bond))
            .append(Text::literal(format!(" ({state}{cursed})")));
        say(host, line);
    }
}
