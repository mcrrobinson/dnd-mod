//! Class progression (Java `Progression/`): XP and levels, skill trees, ranks, subclasses at
//! level 3, ability score improvements and feats bookkeeping.
//!
//! State lives in the synced [`PROGRESSION`] attachment, one [`ClassProgress`] per class, so the
//! client's attunement table and HUD read the same data the server writes. Change progress only
//! through [`save`] (or helpers here), which writes the attachment.

pub mod actions;
pub mod events;
pub mod feat_command;
pub mod progress;
pub mod ranks;
pub mod tree;

pub use progress::{
    AllProgress, ClassProgress, FeatChoice, FeatSource, PROGRESSION, RankUp, SubclassLock,
};
pub use ranks::Ranks;
pub use tree::{Kind, SkillNode, Subclass};

use mod_api::{Holder, PlayerRef, ServerHost, SoundSource};

use crate::core::{self, DndClass};

use super::util;

/// Everyone with a class gets this much XP a minute just for playing.
pub const TRICKLE_XP: i32 = 1;
pub const TRICKLE_TICKS: u64 = 60 * 20;

/// The player's progress in a class (fresh if none is saved). Progress saved before subclasses
/// gets one picked from its furthest branch the first time it is read.
pub fn get(host: &mut dyn ServerHost, player: u128, class: DndClass) -> ClassProgress {
    let all = PROGRESSION
        .get(host, Holder::Player(player))
        .unwrap_or_default();
    let progress = all.get(class);
    if all.classes.contains_key(&class.value())
        && progress.subclass.is_empty()
        && !tree::subclasses(class).is_empty()
    {
        return migrate_subclass(host, player, progress);
    }
    progress
}

/// The class the player is playing.
pub fn class_of(host: &mut dyn ServerHost, player: u128) -> DndClass {
    core::CHARACTER
        .get(host, Holder::Player(player))
        .map(|c| c.class)
        .unwrap_or_default()
}

/// Progress in the player's current class.
pub fn current(host: &mut dyn ServerHost, player: u128) -> ClassProgress {
    let class = class_of(host, player);
    get(host, player, class)
}

/// Whether the player has this passive equipped in their current class.
pub fn has_passive(host: &mut dyn ServerHost, player: u128, id: &str) -> bool {
    current(host, player).has_passive(id)
}

/// Writes one class's progress (synced to the owner at the end of the tick). A change to what the
/// character sheet reads (level, ability score improvements, feats) in the current class rebuilds
/// the sheet.
pub fn save(host: &mut dyn ServerHost, player: u128, progress: ClassProgress) {
    let mut all = PROGRESSION
        .get(host, Holder::Player(player))
        .unwrap_or_default();
    let before = all.get(progress.class);
    let sheet_changed = progress.class == class_of(host, player)
        && (before.level() != progress.level()
            || before.increases != progress.increases
            || before.feats != progress.feats);
    all.put(progress);
    let _ = PROGRESSION.set(host, Holder::Player(player), all);
    if sheet_changed && let Some(p) = host.player(player) {
        crate::d20::sheet::invalidate(host, p);
    }
}

/// Wipes a class's progress.
pub fn reset(host: &mut dyn ServerHost, player: u128, class: DndClass) {
    save(host, player, ClassProgress::new(class));
}

pub fn set_xp(host: &mut dyn ServerHost, player: u128, class: DndClass, xp: i32) {
    let mut progress = get(host, player, class);
    progress.xp = xp.max(0);
    save(host, player, progress);
}

fn migrate_subclass(
    host: &mut dyn ServerHost,
    player: u128,
    mut progress: ClassProgress,
) -> ClassProgress {
    let refunded = progress.migrate_subclass();
    // Saved even with no subclass picked, so this only runs once per class... unless nothing was
    // ever spent in a branch; then there is nothing to migrate and reading again is cheap.
    if refunded < 0 {
        return progress;
    }
    save(host, player, progress.clone());
    if refunded > 0
        && let (Some(chosen), Some(p)) = (progress.chosen_subclass(), host.player(player))
    {
        let line = format!(
            "Your {} tree now follows the subclass {}. {refunded} point{} refunded.",
            name(progress.class),
            chosen.info().name,
            if refunded == 1 { "" } else { "s" }
        );
        util::tell(host, p, util::colored(line, "gold"));
    }
    progress
}

/// Hooks other packages add to XP gains (Human Ambitious +10%): each maps the amount.
pub type XpModifier = fn(&mut dyn ServerHost, PlayerRef, i32) -> i32;

static XP_MODIFIERS: std::sync::RwLock<Vec<XpModifier>> = std::sync::RwLock::new(Vec::new());

pub fn add_xp_modifier(modifier: XpModifier) {
    XP_MODIFIERS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(modifier);
}

/// Gives XP in the player's current class, announcing any level-up (Java `Progression.addXp`).
pub fn add_xp(host: &mut dyn ServerHost, player: PlayerRef, amount: i32) {
    let class = class_of(host, player.uuid());
    if class == DndClass::None || amount <= 0 {
        return;
    }
    let mut amount = amount;
    for modifier in XP_MODIFIERS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        amount = modifier(host, player, amount);
    }
    let mut progress = get(host, player.uuid(), class);
    let old_level = progress.level();
    progress.xp = progress.xp.saturating_add(amount);
    let new_level = progress.level();
    save(host, player.uuid(), progress.clone());
    if new_level <= old_level {
        return;
    }
    let class_name = name(class);
    let points = progress.points();
    let line = if tree::has(class) {
        format!(
            "{class_name} level {new_level}! You have {points} skill point{} to spend (O).",
            if points == 1 { "" } else { "s" }
        )
    } else {
        format!("{class_name} level {new_level}! Its skill tree is coming soon.")
    };
    util::tell(host, player, util::colored(line, "gold"));
    if let (Some(level), Some(pos)) = (player.level(host), player.entity().position(host)) {
        level.play_sound(
            host,
            "minecraft:entity.player.levelup",
            pos,
            SoundSource::Players,
            0.8,
            1.2,
        );
    }
    if old_level < progress::SUBCLASS_LEVEL && progress.can_choose_subclass() {
        util::tell(
            host,
            player,
            util::colored(
                "You can now choose a subclass at an Attunement Table.",
                "light_purple",
            ),
        );
    }
    let reached_asi = progress::ASI_LEVELS
        .iter()
        .any(|l| old_level < *l && new_level >= *l);
    let asi = progress.asi_points();
    if reached_asi && asi > 0 {
        let line = format!(
            "You have {asi} ability point{}: spend them at an Attunement Table (Character tab){}",
            if asi == 1 { "" } else { "s" },
            if asi >= progress::FEAT_COST {
                ", or take one feat instead."
            } else {
                "."
            }
        );
        util::tell(host, player, util::colored(line, "aqua"));
    }
    if old_level < progress::FEAT_LEVEL
        && new_level >= progress::FEAT_LEVEL
        && progress.free_feat_slots_left() > 0
    {
        util::tell(
            host,
            player,
            util::colored(
                "You can choose a feat at an Attunement Table (Character tab).",
                "aqua",
            ),
        );
    }
}

/// Every second the classes' `second_tick`; the trickle: every player with a class gets
/// [`TRICKLE_XP`] a minute (not spectators).
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    if tick.is_multiple_of(20) {
        events::second_tick(host);
    }
    if !tick.is_multiple_of(TRICKLE_TICKS) {
        return;
    }
    for player in util::players(host) {
        if player.is_spectator(host) != Some(true) {
            add_xp(host, player, TRICKLE_XP);
        }
    }
}

/// The class's display name ("Blood Hunter").
pub fn name(class: DndClass) -> String {
    super::class_info::class(class).map_or_else(|| class.id().to_owned(), |c| c.name.clone())
}

/// "Matt the Battle Master Fighter", or "Matt the Fighter" before a subclass.
pub fn title(host: &mut dyn ServerHost, player: PlayerRef) -> String {
    let progress = current(host, player.uuid());
    let who = util::name(host, player);
    match progress
        .chosen_subclass()
        .map(|s| s.info().title)
        .filter(|t| !t.is_empty())
    {
        Some(title) => format!("{who} the {title}"),
        None => format!("{who} the {}", name(progress.class)),
    }
}
