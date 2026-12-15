//! The smallest stand-ins for other packages' APIs the mobs call, so this package builds alone.
//! Each is replaced by the real module when the branches merge.

/// TODO(merge): d20 — `d20::saves`, `d20::conditions`, `d20::grapple`.
pub mod d20 {
    use mod_api::{EntityRef, ServerHost};

    use crate::core::Ability;

    /// What a save is for (Java `MobSaveInfo.Entry` + `SavingThrow` builder): the lang keys the
    /// lane shows and the tags advantage filters read.
    #[derive(Clone, Copy, Debug)]
    pub struct SaveContext<'a> {
        /// `save.dndclasses.owlbear_hug`.
        pub key: &'a str,
        /// `save.dndclasses.effect.owlbear_hug` (`.failure` appended on a failure).
        pub effect_key: &'a str,
        pub source: Option<EntityRef>,
        pub tags: &'a [&'a str],
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct SaveResult {
        pub roll: i32,
        pub total: i32,
        pub succeeded: bool,
    }

    /// TODO(merge): d20 — `d20::saves::roll_save`. Until then a plain d20 against the DC with no
    /// modifier, from the mobs' random, so the mobs' grabs and shoves still resolve.
    pub fn roll_save(
        host: &mut dyn ServerHost,
        target: EntityRef,
        _ability: Ability,
        dc: i32,
        _cx: SaveContext<'_>,
    ) -> SaveResult {
        let _ = (host, target);
        let roll = crate::entities::common::rand_int(20) + 1;
        SaveResult {
            roll,
            total: roll,
            succeeded: roll >= dc,
        }
    }

    /// Java `Condition` in sync-bit order.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Condition {
        Prone,
        Frightened,
        Restrained,
        Blinded,
        Stunned,
        Petrified,
        Poisoned,
        Charmed,
        Incapacitated,
        Paralyzed,
    }

    /// TODO(merge): d20 — `d20::conditions::apply(host, target, condition, source, key, ticks)`.
    pub fn apply_condition(
        _host: &mut dyn ServerHost,
        target: EntityRef,
        condition: Condition,
        source: Option<EntityRef>,
        key: &str,
        ticks: i32,
    ) {
        log::debug!(
            "[dndclasses] condition {condition:?} on {} from {:?} ({key}, {ticks} ticks): d20 not merged",
            target.id(),
            source.map(EntityRef::id)
        );
    }

    /// TODO(merge): d20 — `d20::conditions::remove(host, target, condition, source)`.
    pub fn remove_condition(_host: &mut dyn ServerHost, _target: EntityRef, _condition: Condition, _source: Option<EntityRef>) {}

    /// Conditions are indefinite with this many ticks (Java `Conditions.INDEFINITE`).
    pub const INDEFINITE: i32 = -1;

    /// TODO(merge): d20 — `d20::conditions::has(target, condition)`.
    pub fn has_condition(_host: &dyn mod_api::Host, _target: EntityRef, _condition: Condition) -> bool {
        false
    }

    /// TODO(merge): d20 — `ConditionEffects.hasFrom(target, condition, source)`.
    pub fn has_condition_from(_host: &dyn mod_api::Host, _target: EntityRef, _condition: Condition, _source: EntityRef) -> bool {
        false
    }

    /// TODO(merge): d20 — `Conditions.of(..).source(source).endsWithSource().ticks(INDEFINITE)`:
    /// a condition that lasts until its source is gone. Returns whether it took.
    pub fn apply_until_source_gone(host: &mut dyn ServerHost, target: EntityRef, condition: Condition, source: EntityRef) -> bool {
        apply_condition(host, target, condition, Some(source), "", INDEFINITE);
        true
    }

    /// TODO(merge): d20 — the repeat save of a condition (`repeatSave(entry, every)`) that ends it.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_with_repeat_save(
        host: &mut dyn ServerHost,
        target: EntityRef,
        condition: Condition,
        source: Option<EntityRef>,
        ticks: i32,
        _ability: Ability,
        _dc: i32,
        _every: i32,
    ) {
        apply_condition(host, target, condition, source, "", ticks);
    }

    /// TODO(merge): d20 — a condition instance of `condition` with key `key` is on `target`.
    pub fn has_condition_key(_host: &dyn mod_api::Host, _target: EntityRef, _condition: Condition, _key: &str) -> bool {
        false
    }

    /// TODO(merge): d20 — `d20::conditions::can_act(target)` (not Stunned, Paralyzed, Petrified,
    /// Incapacitated).
    pub fn can_act(_host: &dyn mod_api::Host, _target: EntityRef) -> bool {
        true
    }

    /// TODO(merge): d20 — `d20::conditions::is_immune(host, target, condition, source)`.
    pub fn is_immune(_host: &mut dyn ServerHost, _target: EntityRef, _condition: Condition, _source: Option<EntityRef>) -> bool {
        false
    }

    /// TODO(merge): d20 — a condition with a repeat save: `condition` (key `key`, indefinite) that a
    /// save of `ability` against `dc` every `repeat_ticks` ends; a failed repeat escalates to
    /// `escalate` for `escalate_ticks` (Java `Conditions.of(..).repeatSave(..).escalateOnFailure(..)`).
    #[allow(clippy::too_many_arguments)]
    pub fn apply_repeating(
        host: &mut dyn ServerHost,
        target: EntityRef,
        condition: Condition,
        source: Option<EntityRef>,
        key: &str,
        _ability: Ability,
        _dc: i32,
        _repeat_ticks: i32,
        _save_label: &str,
        _escalate: Condition,
        _escalate_ticks: i32,
    ) {
        apply_condition(host, target, condition, source, key, INDEFINITE);
    }

    /// TODO(merge): d20 — `PerceptionService.noticesPassively(player, Skill.PERCEPTION, dc)`.
    pub fn notices_passively(_host: &mut dyn ServerHost, _player: mod_api::PlayerRef, _dc: i32) -> bool {
        false
    }

    /// Java `Perception.Mark`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum PerceptionMark {
        Breath,
        Outline,
    }

    /// TODO(merge): d20 — `Perception.mark(player, entity, mark, ticks)`: shows `player` the
    /// tell on `entity` (breath puffs, an outline).
    pub fn perception_mark(_host: &mut dyn ServerHost, _player: mod_api::PlayerRef, _entity: EntityRef, _mark: PerceptionMark, _ticks: i32) {}

    /// TODO(merge): d20 — `d20::grapple::hold(host, victim, holder, dc, lang_key)` (Java
    /// `Grapple.hold`): the victim may struggle free with jump against `dc`; when it does the d20
    /// package calls back [`crate::entities::grapple_broken`].
    pub fn grapple_hold(_host: &mut dyn ServerHost, _victim: EntityRef, _holder: EntityRef, _dc: i32, _key: &str) {}

    /// TODO(merge): d20 — `d20::grapple::release(host, victim, holder)`.
    pub fn grapple_release(_host: &mut dyn ServerHost, _victim: EntityRef, _holder: EntityRef) {}
}

/// TODO(merge): systems — `systems::party`.
pub mod systems {
    use mod_api::{Host, PlayerRef};

    /// TODO(merge): systems — `systems::party::members(host, player)`: the player's party,
    /// themselves included. Until then everyone is their own party.
    pub fn party_members(_host: &dyn Host, player: PlayerRef) -> Vec<PlayerRef> {
        vec![player]
    }

    /// TODO(merge): systems — `systems::downed::is(host, player)`: the player is Downed
    /// (crawling, making death saves). Until then nobody is.
    pub fn is_downed(_host: &dyn Host, _player: PlayerRef) -> bool {
        false
    }

    /// A Dungeon Master, who neither starts nor keeps up boss fights (`dm::is_dm`).
    pub fn is_dm(host: &mut dyn mod_api::ServerHost, player: PlayerRef) -> bool {
        crate::dm::is_dm(host, player.uuid())
    }
}

pub mod faction {
    use mod_api::{EntityRef, PlayerRef, ServerHost};

    /// Java `TierEffects.goblinMayTarget`: Hostile standing, provoked, or Unfriendly and engaged or
    /// within parley range (through `faction::effects`). Provoked here is the goblin's attacker or a
    /// camp grudge; the Java's "hit another of its faction in the last 10 s" isn't checked.
    pub fn goblin_may_target(host: &mut dyn ServerHost, goblin: EntityRef, player: PlayerRef, engaged: bool) -> bool {
        let tier = crate::faction::effects::tier_with_entity(host, player.uuid(), goblin);
        let attacked = mod_api::LivingRef::new(goblin).last_attacker(host).is_some_and(|a| a.id() == player.entity().id());
        let provoked = attacked || crate::entities::goblins::provoked_by(host, goblin, player.uuid());
        let at = crate::entities::common::pos(host, goblin);
        let d = crate::entities::common::dist_sq(at, crate::entities::common::pos(host, player.entity()));
        crate::faction::effects::goblin_may_target(tier, provoked, engaged, d)
    }
}
