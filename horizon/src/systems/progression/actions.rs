//! Spending progress (Java `Progression.unlock/rankUp/setRank/learn/unlockBestiary/equip/
//! chooseSubclass/clearSubclass` and the Attunement Table check). The `force` flag is the admin
//! command's: it skips points, level and table checks.

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{Identifier, PlayerRef, ServerHost, SoundSource, Text};

use super::{FeatChoice, FeatSource, RankUp, current, name, ranks, save, title, tree};
use crate::core::{Ability, DndClass};
use crate::d20::feats::Feat;
use crate::d20::{scores, sheet};
use crate::systems::{log, util};

/// The block players spend progress at (blocks package).
pub const ATTUNEMENT_TABLE: &str = "dndclasses:attunement_table";
const ATTUNEMENT_REACH_SQ: f64 = 8.0 * 8.0;

/// Player -> (dimension, pos) of the Attunement Table they last opened.
type Tables = HashMap<u128, (Option<Identifier>, [i32; 3])>;

static OPEN_TABLES: Mutex<Option<Tables>> = Mutex::new(None);

fn with_tables<R>(f: impl FnOnce(&mut Tables) -> R) -> R {
    f(OPEN_TABLES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new))
}

fn sound(host: &mut dyn ServerHost, player: PlayerRef, id: &str, volume: f32, pitch: f32) {
    if let (Some(level), Some(pos)) = (player.level(host), player.entity().position(host)) {
        level.play_sound(host, id, pos, SoundSource::Players, volume, pitch);
    }
}

fn bar(host: &mut dyn ServerHost, player: PlayerRef, line: impl Into<String>, color: &str) {
    util::action_bar(host, player, util::colored(line, color));
}

/// The player opened an Attunement Table (Java `Progression.openAttunement`): remember it and
/// open the screen on their client. The blocks package's table calls this.
pub fn open_attunement(host: &mut dyn ServerHost, player: PlayerRef, pos: [i32; 3]) {
    let dimension = player.dimension(host);
    with_tables(|t| t.insert(player.uuid(), (dimension, pos)));
    crate::systems::payloads::send_open_attunement(host, player);
}

/// Whether the player is within 8 blocks of the Attunement Table they last opened.
pub fn at_attunement_table(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let Some((dimension, pos)) = with_tables(|t| t.get(&player.uuid()).cloned()) else {
        return false;
    };
    if player.dimension(host) != dimension {
        return false;
    }
    let Some(level) = player.level(host) else {
        return false;
    };
    let is_table = level.block_state(host, pos).is_some_and(|state| {
        Identifier::parse(ATTUNEMENT_TABLE)
            .ok()
            .and_then(|id| host.block_key(&id.to_string()))
            == Some(state.block())
    });
    let centre = [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]) + 0.5,
        f64::from(pos[2]) + 0.5,
    ];
    let near = player.entity().position(host).is_some_and(|p| {
        (0..3).map(|i| (p[i] - centre[i]).powi(2)).sum::<f64>() <= ATTUNEMENT_REACH_SQ
    });
    is_table && near
}

pub fn forget(player: u128) {
    with_tables(|t| t.remove(&player));
}

pub fn reset() {
    with_tables(HashMap::clear);
}

/// Unlocks a node of the player's current class.
pub fn unlock(host: &mut dyn ServerHost, player: PlayerRef, id: &str, force: bool) -> bool {
    let mut progress = current(host, player.uuid());
    let Some(node) = tree::node(id) else {
        return false;
    };
    let allowed = if force {
        tree::belongs_to(&node, progress.class) && !progress.is_unlocked(id)
    } else {
        progress.can_unlock(&node)
    };
    if !allowed {
        return false;
    }
    progress.unlocked.push(id.to_owned());
    // Fill an empty slot straight away; swapping out an equipped skill needs a table.
    if !node.is_active() && progress.passives.len() < super::progress::PASSIVE_SLOTS {
        progress.passives.push(id.to_owned());
    }
    save(host, player.uuid(), progress);
    bar(host, player, format!("Unlocked {}.", node.name), "green");
    sound(
        host,
        player,
        "minecraft:block.enchantment_table.use",
        1.0,
        1.0,
    );
    true
}

/// Raises a node one rank for a skill point; needs a table and the class level for the rank.
pub fn rank_up(host: &mut dyn ServerHost, player: PlayerRef, id: &str, force: bool) -> bool {
    let progress = current(host, player.uuid());
    let Some(node) = tree::node(id) else {
        return false;
    };
    let check = progress.can_rank_up(&node);
    let rank = progress.rank(id);
    if !force {
        if !at_attunement_table(host, player) {
            bar(
                host,
                player,
                "Skills can only be ranked up at an Attunement Table.",
                "red",
            );
            return false;
        }
        if check == RankUp::Level {
            let line = format!(
                "{} {} needs {} level {}.",
                node.name,
                ranks::roman(rank + 1),
                name(progress.class),
                tree::level_for(id, rank + 1)
            );
            bar(host, player, line, "red");
            return false;
        }
        if check == RankUp::Points {
            bar(
                host,
                player,
                format!("You need a skill point to rank up {}.", node.name),
                "red",
            );
            return false;
        }
    }
    if matches!(check, RankUp::Locked | RankUp::MaxRank) {
        return false;
    }
    apply_rank(host, player, progress, &node, rank + 1)
}

/// Sets a node's rank without checking points, level or the table (admin). It must be unlocked.
pub fn set_rank(host: &mut dyn ServerHost, player: PlayerRef, id: &str, rank: i32) -> bool {
    let progress = current(host, player.uuid());
    let Some(node) = tree::node(id) else {
        return false;
    };
    if !tree::belongs_to(&node, progress.class)
        || !progress.is_unlocked(id)
        || rank < 1
        || rank > node.max_rank()
    {
        return false;
    }
    apply_rank(host, player, progress, &node, rank)
}

fn apply_rank(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    mut progress: super::ClassProgress,
    node: &tree::SkillNode,
    rank: i32,
) -> bool {
    if rank <= 1 {
        progress.ranks.remove(&node.id);
    } else {
        progress.ranks.insert(node.id.clone(), rank);
    }
    save(host, player.uuid(), progress);
    bar(
        host,
        player,
        format!("{} is now rank {}.", node.name, ranks::roman(rank)),
        "gold",
    );
    sound(host, player, "minecraft:entity.player.levelup", 0.8, 1.6);
    true
}

/// An entity type's display name (the translation of `entity.<ns>.<path>`), as text.
pub fn entity_name(entity_id: &str) -> Text {
    match entity_id.split_once(':') {
        Some((ns, path)) => Text::translate(format!("entity.{ns}.{path}"), vec![]),
        None => Text::literal(entity_id),
    }
}

/// Adds an entity to the current class's bestiary, if it has one; true if it was new.
pub fn learn(host: &mut dyn ServerHost, player: PlayerRef, entity_id: &str) -> bool {
    let mut progress = current(host, player.uuid());
    if !progress.uses_bestiary() || progress.learned.iter().any(|e| e == entity_id) {
        return false;
    }
    progress.learned.push(entity_id.to_owned());
    save(host, player.uuid(), progress);
    let line = util::colored("Learned ", "dark_green")
        .append(util::style(entity_name(entity_id), |s| {
            s.color = Some("dark_green".into())
        }))
        .append(util::colored(
            ". Unlock it at an Attunement Table.",
            "dark_green",
        ));
    util::action_bar(host, player, line);
    true
}

/// Unlocks a learned entity in the bestiary (a table and the root's rank for its tier).
pub fn unlock_bestiary(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    entity_id: &str,
    force: bool,
) -> bool {
    let mut progress = current(host, player.uuid());
    if !progress.uses_bestiary() || progress.bestiary.iter().any(|e| e == entity_id) {
        return false;
    }
    if !force {
        if !at_attunement_table(host, player) {
            bar(
                host,
                player,
                "The bestiary can only be changed at an Attunement Table.",
                "red",
            );
            return false;
        }
        if !progress.can_unlock_bestiary(entity_id) {
            return false;
        }
    }
    if !progress.learned.iter().any(|e| e == entity_id) {
        progress.learned.push(entity_id.to_owned());
    }
    progress.bestiary.push(entity_id.to_owned());
    save(host, player.uuid(), progress);
    let line = util::colored("Unlocked ", "green")
        .append(util::style(entity_name(entity_id), |s| {
            s.color = Some("green".into())
        }))
        .append(util::colored(".", "green"));
    util::action_bar(host, player, line);
    sound(
        host,
        player,
        "minecraft:block.enchantment_table.use",
        1.0,
        1.0,
    );
    true
}

/// Equips an unlocked node: an active replaces the current one, a passive toggles in or out of
/// the passive slots. Only at an Attunement Table.
pub fn equip(host: &mut dyn ServerHost, player: PlayerRef, id: &str, force: bool) -> bool {
    if !force && !at_attunement_table(host, player) {
        bar(
            host,
            player,
            "Your loadout can only be changed at an Attunement Table.",
            "red",
        );
        return false;
    }
    let mut progress = current(host, player.uuid());
    let Some(node) = tree::node(id) else {
        return false;
    };
    if !tree::belongs_to(&node, progress.class) || !progress.is_unlocked(id) {
        return false;
    }
    if node.is_active() {
        progress.active = id.to_owned();
    } else if let Some(i) = progress.passives.iter().position(|p| p == id) {
        progress.passives.remove(i);
    } else if progress.passives.len() < super::progress::PASSIVE_SLOTS {
        progress.passives.push(id.to_owned());
    } else {
        bar(
            host,
            player,
            "Both passive slots are full. Unequip one first.",
            "red",
        );
        return false;
    }
    save(host, player.uuid(), progress);
    sound(
        host,
        player,
        "minecraft:block.amethyst_block.chime",
        1.0,
        1.0,
    );
    true
}

/// Chooses a subclass of the current class (level 3, a table and none yet; `force` replaces one).
pub fn choose_subclass(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    id: &str,
    force: bool,
) -> bool {
    let mut progress = current(host, player.uuid());
    let Some(subclass) = tree::subclass(id).filter(|s| s.class == progress.class) else {
        return false;
    };
    if progress.has_subclass(id) {
        return false;
    }
    if !force {
        if !progress.subclass.is_empty() {
            bar(host, player, "You've already chosen a subclass.", "red");
            return false;
        }
        if progress.level() < super::progress::SUBCLASS_LEVEL {
            let line = format!(
                "Subclasses are chosen at {} level {}.",
                name(progress.class),
                super::progress::SUBCLASS_LEVEL
            );
            bar(host, player, line, "red");
            return false;
        }
        if !at_attunement_table(host, player) {
            bar(
                host,
                player,
                "Subclasses are chosen at an Attunement Table.",
                "red",
            );
            return false;
        }
    } else if let Some(old) = progress.chosen_subclass() {
        progress.remove_subclass_nodes(&old);
    }
    progress.subclass = id.to_owned();
    save(host, player.uuid(), progress);
    let line = format!(
        "{} has chosen a subclass: {}.",
        title(host, player),
        subclass.info().name
    );
    for p in util::players(host) {
        util::tell(host, p, util::colored(line.clone(), "light_purple"));
    }
    sound(
        host,
        player,
        "minecraft:ui.toast.challenge_complete",
        0.8,
        1.0,
    );
    true
}

/// Clears the current class's subclass, refunding the nodes only it could have; the points
/// refunded, or `None` with no subclass.
pub fn clear_subclass(host: &mut dyn ServerHost, player: PlayerRef) -> Option<i32> {
    let mut progress = current(host, player.uuid());
    let sub = progress.chosen_subclass();
    if sub.is_none() && progress.subclass.is_empty() {
        return None;
    }
    let refunded = sub.map_or(0, |s| progress.remove_subclass_nodes(&s));
    progress.subclass.clear();
    let class = progress.class;
    save(host, player.uuid(), progress);
    let line = format!(
        "Your {} subclass was cleared. {refunded} point{} refunded.",
        name(class),
        if refunded == 1 { "" } else { "s" }
    );
    util::tell(host, player, util::colored(line, "gold"));
    Some(refunded)
}

// ---- Ability score improvements and feats ----

/// Spends one ability point on +1 to `ability` in the current class (Java
/// `Progression.increaseAbility`). `force` skips the table and points checks, not the cap.
pub fn increase_ability(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    ability: Ability,
    force: bool,
) -> bool {
    let mut progress = current(host, player.uuid());
    if progress.class == DndClass::None {
        return false;
    }
    let label = Text::translate(ability.translation_key(), Vec::new());
    if !force {
        if !at_attunement_table(host, player) {
            bar(
                host,
                player,
                "Ability points can only be spent at an Attunement Table.",
                "red",
            );
            return false;
        }
        if progress.asi_points() <= 0 {
            let line = format!(
                "You have no ability points. You get {} at class levels 4 and 8.",
                super::progress::ASI_POINTS_PER_LEVEL
            );
            bar(host, player, line, "red");
            return false;
        }
    }
    if !sheet::sheet(host, player).below_cap(ability) {
        let line = Text::literal("")
            .append(label.clone())
            .append(Text::literal(format!(
                " is already {}, the most improvements can reach.",
                scores::NATURAL_CAP
            )));
        util::action_bar(
            host,
            player,
            util::style(line, |s| s.color = Some("red".into())),
        );
        return false;
    }
    *progress
        .increases
        .entry(ability.short_key().to_owned())
        .or_insert(0) += 1;
    save(host, player.uuid(), progress);
    let score = sheet::score(host, player, ability);
    let line = Text::literal("")
        .append(label)
        .append(Text::literal(format!(" is now {score}.")));
    util::action_bar(
        host,
        player,
        util::style(line, |s| s.color = Some("gold".into())),
    );
    sound(host, player, "minecraft:entity.player.levelup", 0.8, 1.4);
    true
}

/// "Resilient (CON)" or the feat's name.
fn feat_label(feat: Feat, ability: Option<Ability>) -> String {
    match ability {
        Some(a) => format!("{} ({})", feat.display_name(), a.short_key()),
        None => feat.display_name().to_owned(),
    }
}

/// Takes a feat in the current class, paid with the free level-6 slot if there is one, else
/// [`FEAT_COST`](super::progress::FEAT_COST) ability points; needs an Attunement Table (Java
/// `Progression.chooseFeat`). `force` (admin) skips the table and payment and pays it as free.
pub fn choose_feat(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    feat: Feat,
    ability: Option<Ability>,
    force: bool,
) -> bool {
    let mut progress = current(host, player.uuid());
    if progress.class == DndClass::None {
        return false;
    }
    if feat.per_ability() && ability.is_none() {
        bar(
            host,
            player,
            format!("{} needs an ability.", feat.display_name()),
            "red",
        );
        return false;
    }
    let chosen = if feat.per_ability() { ability } else { None };
    if progress.has_feat(feat.id(), chosen) {
        let suffix = chosen
            .map(|a| format!(" ({})", a.short_key()))
            .unwrap_or_default();
        bar(
            host,
            player,
            format!("You've already taken {}{suffix}.", feat.display_name()),
            "red",
        );
        return false;
    }
    let source = if force {
        FeatSource::Free
    } else {
        if !at_attunement_table(host, player) {
            bar(
                host,
                player,
                "Feats can only be chosen at an Attunement Table.",
                "red",
            );
            return false;
        }
        let Some(source) = progress.next_feat_source() else {
            let line = format!(
                "You need a feat slot (level {}) or {} ability points to take a feat.",
                super::progress::FEAT_LEVEL,
                super::progress::FEAT_COST
            );
            bar(host, player, line, "red");
            return false;
        };
        source
    };
    progress.feats.push(FeatChoice {
        feat: feat.id().to_owned(),
        ability: chosen,
        source,
    });
    save(host, player.uuid(), progress);
    let label = feat_label(feat, chosen);
    log::info!(
        "[Feats] {} took {} ({})",
        util::name(host, player),
        label,
        source.id()
    );
    let line = format!("{} has taken the feat {label}.", title(host, player));
    for p in util::players(host) {
        util::tell(host, p, util::colored(line.clone(), "gold"));
    }
    sound(host, player, "minecraft:entity.player.levelup", 0.8, 1.0);
    true
}

/// Removes feats from the current class, `None` for all of them (Java `Progression.removeFeats`:
/// admin command, Tome of Clear Thought). Slots and points come back, since they're worked out
/// from what's left. `ability` `None` removes every Resilient. Returns how many went.
pub fn remove_feats(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    feat: Option<Feat>,
    ability: Option<Ability>,
) -> usize {
    let mut progress = current(host, player.uuid());
    let before = progress.feats.len();
    progress
        .feats
        .retain(|c| feat.is_some_and(|f| !c.matches(f.id(), ability)));
    let removed = before - progress.feats.len();
    if removed > 0 {
        save(host, player.uuid(), progress);
        let which = feat.map_or("all", Feat::id);
        log::info!(
            "[Feats] {} lost {removed} feat(s) ({which})",
            util::name(host, player)
        );
    }
    removed
}
