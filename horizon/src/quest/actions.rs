//! Running one per-hero quest action for an online player (Java `QuestAction.run`), and quest
//! drops. Per-instance actions (start_quest, set_flag, complete_stage) are the manager's.

use mod_api::{Compound, LevelRef, ServerHost, StructureSearch, Tag};

use super::host as qh;
use super::manager::DropRoll;
use super::model::{Action, IdOrTag, QuestDefinition, dimension_name};
use super::util::{self, Color, PlayerId, TextExt, lit, tr};

/// Quest drops vanish after 2 minutes (items normally last 5).
const QUEST_DROP_LIFETIME: i32 = 20 * 120;

pub fn run(host: &mut dyn ServerHost, player: PlayerId, quest: &QuestDefinition, action: &Action) {
    if host.player(player).is_none() {
        return;
    }
    match action {
        Action::Give { item, count, nbt } => give(host, player, item, *count, nbt.as_deref()),
        Action::Loot { table } => loot(host, player, table),
        Action::MagicItem { rarity } => match super::contracts::magic_item(host, player, rarity) {
            Some(stack) => qh::give_stack(host, player, stack),
            None => loot(
                host,
                player,
                &format!("dndclasses:gameplay/quest_reward_{rarity}"),
            ),
        },
        Action::Emeralds { count } => {
            qh::give(host, player, "minecraft:emerald", *count);
        }
        Action::Xp { amount } => {
            if let Some(p) = host.player(player) {
                p.give_experience_points(host, (*amount).max(0) as u32);
            }
        }
        Action::ClassXp { amount } => super::contracts::add_class_xp(host, player, *amount),
        Action::Rep { deltas, race } => {
            if race.is_some_and(|r| qh::race(host, player) != r) {
                return;
            }
            let mut entries = Vec::new();
            for (faction, delta) in deltas {
                if crate::faction::get(faction).is_none() {
                    util::log_warn(
                        "Quests",
                        format!("{}: rep action names unknown faction {faction}", quest.id),
                    );
                    continue;
                }
                entries.push(crate::faction::Entry {
                    faction: faction.clone(),
                    delta: *delta,
                    cap: crate::faction::Cap::None,
                    limit: 0,
                });
            }
            crate::faction::change(host, player, crate::faction::Source::Quest, &entries);
        }
        Action::Reveal {
            structure,
            radius,
            fallback,
            dimension,
        } => reveal(
            host,
            player,
            quest,
            structure,
            *radius,
            fallback.clone(),
            dimension.as_deref(),
        ),
        Action::Narrate { text } => {
            qh::tell(
                host,
                player,
                lit("✦ ").append(text.clone()).color(Color::Gold).italic(),
            );
            qh::sound(host, player, "minecraft:item.book.page_turn", 1.0, 1.0);
        }
        Action::Advancement { advancement } => grant_advancement(host, player, advancement),
        Action::StartQuest { .. } | Action::SetFlag { .. } | Action::CompleteStage { .. } => {}
    }
}

fn give(host: &mut dyn ServerHost, player: PlayerId, item: &str, count: i32, nbt: Option<&str>) {
    match nbt {
        // 1.19.4 item NBT: read it as a saved stack's components where it still parses.
        Some(snbt) => {
            let text = format!("{{id:\"{item}\",count:{count},components:{snbt}}}");
            match host
                .item_from_snbt(&text)
                .or_else(|| qh::stack(host, item, count))
            {
                Some(stack) => qh::give_stack(host, player, stack),
                None => util::log_warn("Quests", format!("give: unknown item {item}")),
            }
        }
        None => {
            qh::give(host, player, item, count);
        }
    }
}

/// Rolls a loot table at the player (Java `QuestAction.loot`, the GIFT context).
pub fn loot(host: &mut dyn ServerHost, player: PlayerId, table: &str) {
    let Some(p) = host.player(player) else { return };
    let (Some(level), Some(pos)) = (p.level(host), p.entity().position(host)) else {
        return;
    };
    match level.roll_loot(host, table, pos, None, Some(p.entity())) {
        Ok(Some(stacks)) if !stacks.is_empty() => {
            for s in stacks {
                qh::give_stack(host, player, s);
            }
        }
        _ => util::log_warn("Quests", format!("loot table {table} is missing or empty")),
    }
}

/// `/advancement grant <player> only <id>` (Java `BossFight.grantAdvancement`).
pub fn grant_advancement(host: &mut dyn ServerHost, player: PlayerId, advancement: &str) {
    let name = qh::name(host, player);
    host.commands()
        .run_command(&format!("advancement grant {name} only {advancement}"));
}

/// An explorer map to the nearest matching structure, searching `radius` chunks.
fn reveal(
    host: &mut dyn ServerHost,
    player: PlayerId,
    quest: &QuestDefinition,
    structure: &IdOrTag,
    radius: i32,
    fallback: Option<mod_api::Text>,
    dimension: Option<&str>,
) {
    let Some(p) = host.player(player) else { return };
    let Some(here) = p.level(host) else { return };
    let here_dim = p.dimension(host).map(|d| d.to_string()).unwrap_or_default();
    let target_dim = dimension.unwrap_or(&here_dim).to_owned();
    let Some(world) = (if target_dim == here_dim {
        Some(here)
    } else {
        host.level(&target_dim)
    }) else {
        util::log_warn(
            "Quests",
            format!("{}: reveal names unknown dimension {target_dim}", quest.id),
        );
        none(host, player, quest, structure, radius, fallback);
        return;
    };
    let pos = p.entity().block_position(host).unwrap_or([0, 64, 0]);
    let from = if target_dim == here_dim {
        pos
    } else {
        [pos[0], 64, pos[2]]
    };
    // TODO(horizon-api): one synchronous search is capped at 100 rings (`StructureSearch::MAX_RADIUS`);
    // the Java searched up to 300 chunks (the Eye Below's 150, the Drow Spire's 250).
    let search = StructureSearch::new(from, radius.min(StructureSearch::MAX_RADIUS));
    let found = world.find_nearest_structure(host, &structure.to_string(), search);
    let Some(found) = found else {
        none(host, player, quest, structure, radius, fallback);
        return;
    };
    let at = found.position;
    if target_dim != here_dim {
        let line = tr(
            "quest.dndclasses.reveal.below",
            vec![
                structure.structure_name(),
                dimension_name(&target_dim),
                lit(at[0].to_string()),
                lit(at[2].to_string()),
            ],
        )
        .color(Color::Gray);
        qh::tell(host, player, line);
        let map = if target_dim == crate::world::underdark::LEVEL {
            crate::world::underdark::maps::rift_map(host, here, pos, structure.structure_name(), at)
        } else {
            None
        };
        let got = if map.is_some() { "rift map" } else { "no map" };
        util::log_info(
            "Quests",
            format!(
                "{}: revealed {structure} at {at:?} in {target_dim} ({got})",
                quest.id
            ),
        );
        if let Some(map) = map {
            qh::give_stack(host, player, map);
        }
        return;
    }
    give_explorer_map(host, player, here, at, structure);
    let name = qh::name(host, player);
    util::log_info(
        "Quests",
        format!("{}: revealed {structure} at {at:?} for {name}", quest.id),
    );
}

/// Hands over a map named "Map to <structure>" centred on the target.
// TODO(horizon-api): no map decoration API (the Java's explorer map with a red X `TARGET_X` icon via
// `FilledMapItem.create` + `MapState.addDecorationsNbt`). The port gives a filled map at the target
// with the name and tells the coordinates.
pub fn give_explorer_map(
    host: &mut dyn ServerHost,
    player: PlayerId,
    level: LevelRef,
    at: [i32; 3],
    structure: &IdOrTag,
) {
    let title = tr(
        "quest.dndclasses.reveal.map",
        vec![structure.structure_name()],
    );
    let map_id = level.new_map(host, [at[0], at[2]], 2, &[]);
    let snbt = match map_id {
        Some(id) => format!(
            "{{id:\"minecraft:filled_map\",count:1,components:{{\"minecraft:map_id\":{id}}}}}"
        ),
        None => "{id:\"minecraft:map\",count:1}".to_owned(),
    };
    if let Some(mut stack) = host.item_from_snbt(&snbt) {
        let _ = stack.set_display(host, Some(&title.clone().not_italic()), &[]);
        qh::give_stack(host, player, stack);
    }
    qh::tell(
        host,
        player,
        title
            .append(lit(format!(" ({}, {})", at[0], at[2])))
            .color(Color::Gray),
    );
}

fn none(
    host: &mut dyn ServerHost,
    player: PlayerId,
    quest: &QuestDefinition,
    structure: &IdOrTag,
    radius: i32,
    fallback: Option<mod_api::Text>,
) {
    let name = qh::name(host, player);
    util::log_info(
        "Quests",
        format!(
            "{}: no {structure} within {radius} chunks of {name}",
            quest.id
        ),
    );
    let line = fallback.unwrap_or_else(|| {
        tr(
            "quest.dndclasses.reveal.none",
            vec![structure.structure_name()],
        )
        .color(Color::Gray)
    });
    qh::tell(host, player, line);
}

/// Rolls a quest drop: only the killer can pick it up, and it vanishes after 2 minutes.
pub fn roll_quest_drop(
    host: &mut dyn ServerHost,
    killer: PlayerId,
    level: Option<LevelRef>,
    at: [f64; 3],
    drop: &DropRoll,
) {
    if util::random_f64() >= drop.chance {
        return;
    }
    let (Some(level), Some(stack)) = (level, qh::stack(host, &drop.item, 1)) else {
        return;
    };
    let Ok(Some(entity)) = level.spawn_item(host, at[0], at[1] + 0.5, at[2], stack, 10) else {
        return;
    };
    let mut age = Compound::new();
    age.insert(
        "Age".into(),
        Tag::Short((6000 - QUEST_DROP_LIFETIME) as i16),
    );
    let _ = entity.merge_nbt(host, age);
    if let Some(item) = host.item_entity(entity) {
        item.set_target(host, Some(killer));
    }
}
