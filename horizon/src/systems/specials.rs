//! The class specials contract and the power-up key (Java `ClassSkills`, `ClassTrees.ALL`,
//! `PowerUpRequests`, `Abilities`).
//!
//! The classes package implements [`ClassSpecial`] once per class and calls [`register`] from
//! `Hooks::register`. Systems only reach a class's behaviour through [`get`]. Other packages that
//! can stop a power (conditions, the DM's freeze, anti-magic) add a [`PowerGate`] with
//! [`add_gate`] instead of editing the dispatch.

use std::sync::RwLock;

use mod_api::{EntityRef, PlayerRef, ServerHost};

use crate::core::{self, DndClass, mana};

use super::progression::{self, ClassProgress, Ranks, SkillNode};

/// How a class gets its charges back from rests (Java `RechargeGroup`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RechargeGroup {
    /// Refill on any rest.
    Short,
    /// One charge back from a short rest, but more charges.
    Long,
}

impl RechargeGroup {
    pub fn label(self) -> &'static str {
        match self {
            RechargeGroup::Short => "short rest",
            RechargeGroup::Long => "long rest",
        }
    }

    /// The 5e-style default (Java `Charges.defaultGroup`).
    pub fn default_for(class: DndClass) -> Self {
        match class {
            DndClass::Fighter
            | DndClass::Monk
            | DndClass::Warlock
            | DndClass::Druid
            | DndClass::Bard
            | DndClass::Rogue
            | DndClass::BloodHunter => RechargeGroup::Short,
            _ => RechargeGroup::Long,
        }
    }
}

/// A passive that is just an attribute modifier (Java `AttributeBonus`): added while `skill` (a
/// passive node id, or a subclass id for a subclass feature) is on, removed otherwise.
#[derive(Clone, Debug, PartialEq)]
pub struct AttributeBonus {
    pub skill: String,
    /// "minecraft:movement_speed"
    pub attribute: String,
    pub amount: f64,
    pub operation: mod_api::AttributeOperation,
}

impl AttributeBonus {
    /// The modifier id, stable per skill.
    pub fn modifier_id(&self) -> String {
        format!(
            "dndclasses:skill/{}",
            self.skill
                .replace(|c: char| !c.is_ascii_alphanumeric() && c != '_', "_")
        )
    }
}

/// One class's skill tree and everything its skills do (Java `ClassSkills` plus its
/// `PowerUpEffect` branch and the class rules systems call into).
///
/// Hooks are only called for players whose current class this is, with that class's progress,
/// except [`ClassSpecial::forget`] and [`ClassSpecial::on_class_reset`], which run for every
/// class. Defaults are the Java defaults.
pub trait ClassSpecial: Send + Sync {
    fn class(&self) -> DndClass;

    /// The tree, root first; empty while the class has no tree. See `progression::tree` for
    /// the shape it must have.
    fn nodes(&self) -> Vec<SkillNode> {
        Vec::new()
    }

    /// The two subclass ids: right branch (column 2) then left. Empty without a tree.
    fn subclass_ids(&self) -> Vec<&'static str> {
        Vec::new()
    }

    /// Rank tables for nodes with more than one rank.
    fn ranks(&self) -> Vec<Ranks> {
        Vec::new()
    }

    /// The root special: the class's power-up at full mana (Java `PowerUpEffect.play`).
    /// Returns false if nothing happened, so no mana is spent.
    fn root_special(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        progress: &ClassProgress,
    ) -> bool;

    /// Fires a non-root active skill. False if nothing happened.
    fn activate(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        progress: &ClassProgress,
        node: &SkillNode,
    ) -> bool {
        let _ = (host, player, progress, node);
        false
    }

    /// The mana an active costs this player (subclass features can lower it). Both sides.
    fn mana_cost(&self, progress: &ClassProgress, node: &SkillNode) -> i32 {
        let _ = progress;
        node.mana_cost
    }

    /// After the equipped active (the root included) fired and its mana was spent.
    fn after_activate(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        progress: &ClassProgress,
        node: Option<&SkillNode>,
    ) {
        let _ = (host, player, progress, node);
    }

    /// Takes the power-up key before the mana check (Java `DruidRules.cycleForm`: sneak + key
    /// cycles the Wild Shape form, free). True when it handled the press.
    fn power_key_override(&self, host: &mut dyn ServerHost, player: PlayerRef) -> bool {
        let _ = (host, player);
        false
    }

    /// XP on top of the hostile-kill XP every class gets.
    fn kill_xp(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        killed: EntityRef,
        damage_type: &str,
    ) -> i32 {
        let _ = (host, player, killed, damage_type);
        0
    }

    /// After the player kills something.
    fn on_kill(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        progress: &ClassProgress,
        killed: EntityRef,
        damage_type: &str,
    ) {
        let _ = (host, player, progress, killed, damage_type);
    }

    /// Changes damage the player deals, before armor.
    fn modify_dealt_damage(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        progress: &ClassProgress,
        target: EntityRef,
        damage_type: &str,
        amount: f32,
    ) -> f32 {
        let _ = (host, player, progress, target, damage_type);
        amount
    }

    /// Changes damage the player takes, before armor.
    fn modify_taken_damage(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        progress: &ClassProgress,
        damage_type: &str,
        amount: f32,
    ) -> f32 {
        let _ = (host, player, progress, damage_type);
        amount
    }

    /// Once a second.
    fn second_tick(&self, host: &mut dyn ServerHost, player: PlayerRef, progress: &ClassProgress) {
        let _ = (host, player, progress);
    }

    /// Drops this class's per-player state and undoes anything that wouldn't end by itself.
    /// Called for every class on a class change and on disconnect; must be safe for players who
    /// never were this class. Keep cooldowns that are still running.
    fn forget(&self, host: &mut dyn ServerHost, player: u128) {
        let _ = (host, player);
    }

    /// Called for every class when a player's class is (re)set, before the new class applies
    /// (Java `DruidRules.onClassReset`).
    fn on_class_reset(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let _ = (host, player);
    }

    /// After `class_stats::apply` set this class's base values (the Druid's animal hearts).
    fn after_stats_applied(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let _ = (host, player);
    }

    /// Kills while playing it are learned, and unlocked at an Attunement Table.
    fn uses_bestiary(&self) -> bool {
        false
    }

    /// Whether killing this entity adds it to the bestiary.
    fn learns_from(&self, host: &mut dyn ServerHost, killed: EntityRef) -> bool {
        let _ = (host, killed);
        true
    }

    /// Rank of the root special needed to unlock this learned entity type id. Both sides.
    fn bestiary_rank(&self, entity_type: &str) -> i32 {
        let _ = entity_type;
        1
    }

    fn recharge_group(&self) -> RechargeGroup {
        RechargeGroup::default_for(self.class())
    }

    /// Charges a short rest gives back (the caller caps it at `max`).
    fn short_rest_charges(&self, host: &mut dyn ServerHost, player: PlayerRef, max: i32) -> i32 {
        let _ = (host, player);
        if self.recharge_group() == RechargeGroup::Short {
            max
        } else {
            1
        }
    }

    /// After a short rest's benefits, with everyone resting together (the player included).
    fn on_short_rest(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        companions: &[PlayerRef],
    ) {
        let _ = (host, player, companions);
    }

    /// Passives that are just an attribute bonus.
    fn attribute_bonuses(&self) -> Vec<AttributeBonus> {
        Vec::new()
    }
}

static SPECIALS: RwLock<Vec<&'static dyn ClassSpecial>> = RwLock::new(Vec::new());

/// Registers a class's specials (replacing an earlier one for the same class) and indexes its
/// tree. Call from `Hooks::register`; panics on a tree that doesn't fit the shape.
pub fn register(special: &'static dyn ClassSpecial) {
    progression::tree::insert(
        special.class(),
        special.nodes(),
        &special.subclass_ids(),
        special.ranks(),
    );
    let mut all = SPECIALS.write().unwrap_or_else(|e| e.into_inner());
    all.retain(|s| s.class() != special.class());
    all.push(special);
}

/// The class's specials, or `None` for no class or one the classes package hasn't registered.
pub fn get(class: DndClass) -> Option<&'static dyn ClassSpecial> {
    SPECIALS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .copied()
        .find(|s| s.class() == class)
}

/// Every registered class's specials.
pub fn all() -> Vec<&'static dyn ClassSpecial> {
    SPECIALS.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The mana an active costs for this progress (Java `ClassSkills.manaCostFor`).
pub fn mana_cost_for(progress: &ClassProgress, node: &SkillNode) -> i32 {
    get(progress.class).map_or(node.mana_cost, |s| s.mana_cost(progress, node))
}

/// A check that can stop a power-up press: true lets it through. Gates run in order before any
/// mana is looked at; a gate that refuses tells the player itself if it wants to.
pub type PowerGate = fn(&mut dyn ServerHost, PlayerRef) -> bool;

static GATES: RwLock<Vec<PowerGate>> = RwLock::new(Vec::new());
/// Checks after the mana and charge checks (Java: the Beholder's anti-magic cone keeps the mana).
static LATE_GATES: RwLock<Vec<PowerGate>> = RwLock::new(Vec::new());

/// Adds a gate that runs before the mana check (frozen by the DM, Downed, can't act...).
pub fn add_gate(gate: PowerGate) {
    GATES.write().unwrap_or_else(|e| e.into_inner()).push(gate);
}

/// Adds a gate that runs after the mana and charge checks (anti-magic: the power fizzles).
pub fn add_late_gate(gate: PowerGate) {
    LATE_GATES
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(gate);
}

fn gates_pass(
    gates: &RwLock<Vec<PowerGate>>,
    host: &mut dyn ServerHost,
    player: PlayerRef,
) -> bool {
    let list = gates.read().unwrap_or_else(|e| e.into_inner()).clone();
    list.into_iter().all(|g| g(host, player))
}

/// Fires an active: the root is the class's power-up, the rest are the class's (Java
/// `Abilities.activate`).
pub fn activate(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    progress: &ClassProgress,
    node: &SkillNode,
) -> bool {
    if node.is_root() {
        return root_special(host, player, progress);
    }
    let Some(skills) = get(progress.class) else {
        return false;
    };
    progression::tree::belongs_to(node, progress.class)
        && skills.activate(host, player, progress, node)
}

/// The class's power-up: the registered [`ClassSpecial`]'s, else the classes package's root special
/// (`classes::special_for`) at the root node's rank. The mana is spent by [`power_up`].
fn root_special(host: &mut dyn ServerHost, player: PlayerRef, progress: &ClassProgress) -> bool {
    if let Some(skills) = get(progress.class) {
        return skills.root_special(host, player, progress);
    }
    let Some(special) = crate::classes::special_for(progress.class) else {
        return false;
    };
    special(host, player.uuid(), root_rank(progress))
}

/// The rank of the class's root special, 1 when the class has no tree.
pub fn root_rank(progress: &ClassProgress) -> u8 {
    progression::tree::root(progress.class)
        .map_or(1, |r| u8::try_from(progress.rank(&r.id)).unwrap_or(1))
}

/// What a power-up press did, for the client's effects and for tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerUpOutcome {
    Fired,
    Blocked,
    NotEnoughMana,
    NoCharges,
    Fizzled,
    Failed,
    Overridden,
}

/// The power-up key (Java `PowerUpRequests.handle`): fires the equipped active skill (or the
/// class's power-up for a class without a tree) if the player can.
pub fn power_up(host: &mut dyn ServerHost, player: PlayerRef) -> PowerUpOutcome {
    if !gates_pass(&GATES, host, player) {
        return PowerUpOutcome::Blocked;
    }
    // Firing a power gets you up from a short rest.
    super::rest::cancel_session(host, player, "you used a power");
    let class = core::CHARACTER
        .get(host, mod_api::Holder::Player(player.uuid()))
        .map(|c| c.class)
        .unwrap_or_default();
    let progress = progression::get(host, player.uuid(), class);
    let skill = progress.active_node();
    let cost = skill
        .as_ref()
        .map_or(core::mana::MANA_ICONS, |s| mana_cost_for(&progress, s));
    // Sneak + power-up picks the Druid's Wild Shape form; free, so before the mana check.
    if let Some(skills) = get(class)
        && skills.power_key_override(host, player)
    {
        return PowerUpOutcome::Overridden;
    }
    let current = mana::get(host, player.uuid());
    if current < cost {
        return PowerUpOutcome::NotEnoughMana;
    }
    // Major actives also cost charges, which only rests restore.
    if !super::rest::charges::can_afford(host, player, skill.as_ref()) {
        super::util::action_bar(
            host,
            player,
            super::util::colored("No charges left: rest to recover", "red"),
        );
        return PowerUpOutcome::NoCharges;
    }
    if !gates_pass(&LATE_GATES, host, player) {
        return PowerUpOutcome::Fizzled;
    }
    // Heals the skill lands on others count as outside heals: they revive Downed players.
    let success = super::downed::as_healer(host, player, |host| match &skill {
        Some(node) => activate(host, player, &progress, node),
        None => root_special(host, player, &progress),
    });
    if !success {
        return PowerUpOutcome::Failed;
    }
    mana::set(host, player.uuid(), current - cost);
    super::rest::charges::spend(host, player, skill.as_ref());
    if let Some(skills) = get(class) {
        skills.after_activate(host, player, &progress, skill.as_ref());
    }
    super::payloads::send_powerup_effects(host, player);
    PowerUpOutcome::Fired
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recharge_defaults() {
        assert_eq!(
            RechargeGroup::default_for(DndClass::Fighter),
            RechargeGroup::Short
        );
        assert_eq!(
            RechargeGroup::default_for(DndClass::Wizard),
            RechargeGroup::Long
        );
        assert_eq!(RechargeGroup::Short.label(), "short rest");
    }

    #[test]
    fn bonus_ids_are_identifiers() {
        let b = AttributeBonus {
            skill: "monk.fast.feet".into(),
            attribute: "minecraft:movement_speed".into(),
            amount: 0.1,
            operation: mod_api::AttributeOperation::AddMultipliedBase,
        };
        assert_eq!(b.modifier_id(), "dndclasses:skill/monk_fast_feet");
    }
}
