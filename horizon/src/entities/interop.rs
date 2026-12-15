//! The entities package's calls into the d20, systems, dm and faction packages, in the shape the mob
//! modules use (one call per Java `SavingThrow` / `Conditions` / `Grapple` use), plus the hooks this
//! package registers with them ([`register`]).

/// The d20 package: saves, conditions, grapple and perception.
pub mod d20 {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use mod_api::{EntityRef, PlayerRef, ServerHost};

    use crate::core::Ability;
    use crate::d20::Creature;
    use crate::d20::conditions as cond;

    pub use crate::d20::conditions::Condition;

    /// What a save is for (Java `MobSaveInfo.Entry` + `SavingThrow` builder): the lang keys the
    /// lane shows and the tags advantage filters read.
    #[derive(Clone, Copy, Debug)]
    pub struct SaveContext<'a> {
        /// `save.dndclasses.owlbear_hug`.
        pub key: &'a str,
        /// `save.dndclasses.effect.owlbear_hug`: what a success spares, for the Study card.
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

    /// `SavingThrow.of(target, entry).label(..).tags(..).roll()`.
    pub fn roll_save(
        host: &mut dyn ServerHost,
        target: EntityRef,
        ability: Ability,
        dc: i32,
        cx: SaveContext<'_>,
    ) -> SaveResult {
        let creature = Creature::of(host, target);
        let result = crate::d20::saves::of(creature, ability, dc)
            .label(cx.key)
            .source(cx.source)
            .tags(cx.tags)
            .roll(host);
        SaveResult {
            roll: result.roll.natural,
            total: result.roll.total(),
            succeeded: result.succeeded(),
        }
    }

    /// Conditions are indefinite with this many ticks (Java `Conditions.INDEFINITE`).
    pub const INDEFINITE: i32 = cond::INDEFINITE;

    fn builder(
        host: &mut dyn ServerHost,
        target: EntityRef,
        condition: Condition,
        source: Option<EntityRef>,
        key: &str,
        ticks: i32,
    ) -> cond::Builder {
        let creature = Creature::of(host, target);
        let mut b = cond::of(creature, condition)
            .source(host, source)
            .ticks(ticks);
        if !key.is_empty() {
            b = b.key(key);
        }
        b
    }

    /// `Conditions.of(target, condition).source(source).key(key).ticks(ticks).apply()`.
    pub fn apply_condition(
        host: &mut dyn ServerHost,
        target: EntityRef,
        condition: Condition,
        source: Option<EntityRef>,
        key: &str,
        ticks: i32,
    ) {
        builder(host, target, condition, source, key, ticks).apply(host);
    }

    /// Ends `condition` on `target` (only `source`'s, when given).
    pub fn remove_condition(
        host: &mut dyn ServerHost,
        target: EntityRef,
        condition: Condition,
        source: Option<EntityRef>,
    ) {
        let creature = Creature::of(host, target);
        match source.and_then(|s| s.uuid(host)) {
            Some(uuid) => {
                cond::remove_from(host, creature, condition, Some(uuid));
            }
            None => {
                cond::remove(host, creature, condition);
            }
        }
    }

    pub fn has_condition(
        _host: &dyn mod_api::Host,
        target: EntityRef,
        condition: Condition,
    ) -> bool {
        cond::has(cond::creature_cached(target), condition)
    }

    /// `ConditionEffects.hasFrom(target, condition, source)`.
    pub fn has_condition_from(
        host: &mut dyn ServerHost,
        target: EntityRef,
        condition: Condition,
        source: EntityRef,
    ) -> bool {
        let Some(uuid) = source.uuid(host) else {
            return false;
        };
        cond::has_from(cond::creature_cached(target), condition, Some(uuid))
    }

    /// `Conditions.of(..).source(source).endsWithSource().ticks(INDEFINITE)`: lasts until its source
    /// is gone. Returns whether it took (not immune).
    pub fn apply_until_source_gone(
        host: &mut dyn ServerHost,
        target: EntityRef,
        condition: Condition,
        source: EntityRef,
    ) -> bool {
        builder(host, target, condition, Some(source), "", INDEFINITE)
            .ends_with_source()
            .apply(host)
            .is_some()
    }

    /// A condition with a repeat save that ends it (`repeatSave(ability, dc, every)`).
    #[allow(clippy::too_many_arguments)]
    pub fn apply_with_repeat_save(
        host: &mut dyn ServerHost,
        target: EntityRef,
        condition: Condition,
        source: Option<EntityRef>,
        ticks: i32,
        ability: Ability,
        dc: i32,
        every: i32,
    ) {
        builder(host, target, condition, source, "", ticks)
            .repeat_save(ability, dc, every)
            .apply(host);
    }

    /// A condition instance of `condition` with key `key` is on `target`.
    pub fn has_condition_key(
        _host: &dyn mod_api::Host,
        target: EntityRef,
        condition: Condition,
        key: &str,
    ) -> bool {
        cond::get(cond::creature_cached(target), condition).is_some_and(|i| i.key == key)
    }

    /// Not Stunned, Paralyzed, Petrified or Incapacitated.
    pub fn can_act(_host: &dyn mod_api::Host, target: EntityRef) -> bool {
        cond::can_act(cond::creature_cached(target))
    }

    pub fn is_immune(
        host: &mut dyn ServerHost,
        target: EntityRef,
        condition: Condition,
        source: Option<EntityRef>,
    ) -> bool {
        let creature = Creature::of(host, target);
        cond::is_immune(host, creature, condition, source)
    }

    /// `condition` (key `key`, indefinite) that a save of `ability` against `dc` every `repeat_ticks`
    /// ends; a failed repeat escalates to `escalate` for `escalate_ticks` (Java
    /// `Conditions.of(..).repeatSave(..).escalateOnFailure(..)`).
    #[allow(clippy::too_many_arguments)]
    pub fn apply_repeating(
        host: &mut dyn ServerHost,
        target: EntityRef,
        condition: Condition,
        source: Option<EntityRef>,
        key: &str,
        ability: Ability,
        dc: i32,
        repeat_ticks: i32,
        save_label: &str,
        escalate: Condition,
        escalate_ticks: i32,
    ) {
        builder(host, target, condition, source, key, INDEFINITE)
            .repeat_save(ability, dc, repeat_ticks)
            .save_label(save_label)
            .escalate_on_failure(escalate, escalate_ticks)
            .apply(host);
    }

    /// `PerceptionService.noticesPassively(player, Skill.PERCEPTION, dc)`.
    pub fn notices_passively(host: &mut dyn ServerHost, player: PlayerRef, dc: i32) -> bool {
        crate::d20::perception::notices_passively(
            host,
            player,
            crate::d20::scores::Skill::Perception,
            dc,
        )
    }

    pub use crate::d20::perception::Mark as PerceptionMark;

    /// `Perception.mark(player, entity, mark, ticks)`: shows `player` the tell on `entity`.
    pub fn perception_mark(
        host: &mut dyn ServerHost,
        player: PlayerRef,
        entity: EntityRef,
        mark: PerceptionMark,
        ticks: i32,
    ) {
        crate::d20::perception::mark_entity(host, player, entity, mark, ticks);
    }

    /// A mob holding a creature, for `d20::grapple`: asks the mob's module through
    /// [`crate::entities::grapple_holding`] and lets go through [`crate::entities::grapple_broken`].
    struct MobHolder(EntityRef);

    impl crate::d20::grapple::Holder for MobHolder {
        fn is_holding(&self, host: &mut dyn ServerHost, victim: Creature) -> bool {
            crate::entities::common::is_alive(host, self.0)
                && crate::entities::grapple_holding(self.0.id(), victim.entity.id())
        }
        fn break_free(&self, _host: &mut dyn ServerHost, victim: Creature) {
            crate::entities::grapple_broken(self.0.id(), victim.entity.id());
        }
        fn entity(&self) -> Option<EntityRef> {
            Some(self.0)
        }
    }

    /// One holder per mob, so a release names the same holder as its hold.
    static HOLDERS: Mutex<Option<HashMap<u32, Arc<dyn crate::d20::grapple::Holder>>>> =
        Mutex::new(None);

    fn holder(mob: EntityRef) -> Arc<dyn crate::d20::grapple::Holder> {
        let mut g = HOLDERS.lock().unwrap_or_else(|e| e.into_inner());
        g.get_or_insert_with(HashMap::new)
            .entry(mob.id())
            .or_insert_with(|| Arc::new(MobHolder(mob)))
            .clone()
    }

    /// The mob left its level: forget its holder.
    pub fn forget_holder(mob: u32) {
        let mut g = HOLDERS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(m) = g.as_mut() {
            m.remove(&mob);
        }
    }

    pub fn clear_holders() {
        let mut g = HOLDERS.lock().unwrap_or_else(|e| e.into_inner());
        *g = None;
    }

    /// `Grapple.hold(victim, holder, dc, nameKey)`: the victim may struggle free against `dc`.
    pub fn grapple_hold(
        host: &mut dyn ServerHost,
        victim: EntityRef,
        holder_mob: EntityRef,
        dc: i32,
        key: &str,
    ) {
        let creature = Creature::of(host, victim);
        crate::d20::grapple::hold(host, creature, holder(holder_mob), dc, key);
    }

    /// `Grapple.release(victim, holder)`.
    pub fn grapple_release(host: &mut dyn ServerHost, victim: EntityRef, holder_mob: EntityRef) {
        let creature = Creature::of(host, victim);
        crate::d20::grapple::release(host, creature, &holder(holder_mob));
    }
}

/// The systems package: party and downed.
pub mod systems {
    use mod_api::{PlayerRef, ServerHost};

    /// The player's party, themselves included.
    pub fn party_members(host: &mut dyn ServerHost, player: PlayerRef) -> Vec<PlayerRef> {
        let mut out: Vec<PlayerRef> = crate::systems::party::members_loaded(player.uuid())
            .into_iter()
            .filter_map(|uuid| host.player(uuid))
            .collect();
        if !out.iter().any(|p| p.uuid() == player.uuid()) {
            out.push(player);
        }
        out
    }

    /// The player is Downed (crawling, making death saves).
    pub fn is_downed(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
        let _ = host;
        crate::systems::downed::is_downed_now(player.uuid())
    }

    /// A Dungeon Master, who neither starts nor keeps up boss fights.
    pub fn is_dm(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
        crate::dm::is_dm(host, player.uuid())
    }
}

/// What this package registers with the d20 package: Study weaknesses and the boss-fight query
/// feats read (Java `Study.register`, the mobs' `registerWeakness` calls, `BossFight.isNear`).
pub fn register() {
    use crate::d20::label::Label;
    use crate::d20::study::register_weakness;
    use crate::entities::{beasts, kobolds, lich, underdark};

    register_weakness(
        beasts::owlbear::ID,
        Label::tr_args(
            "study.dndclasses.weakness.owlbear_hug",
            vec![Label::literal(
                (beasts::owlbear::HUG_BREAK_DAMAGE as i32).to_string(),
            )],
        ),
    );
    register_weakness(
        beasts::basilisk::ID,
        Label::tr("study.dndclasses.weakness.basilisk_shield"),
    );
    register_weakness(
        beasts::troll::ID,
        Label::tr("study.dndclasses.weakness.troll"),
    );
    register_weakness(
        underdark::mind_flayer::ID,
        Label::tr("study.dndclasses.weakness.mind_flayer"),
    );
    register_weakness(
        beasts::rust_monster::ID,
        Label::tr("study.dndclasses.weakness.rust_monster"),
    );
    for kind in [
        kobolds::KOBOLD,
        kobolds::SLINGER,
        kobolds::TRAPMAKER,
        kobolds::DRAGONSHIELD,
    ] {
        register_weakness(kind, Label::tr("study.dndclasses.weakness.kobold"));
    }
    register_weakness(
        kobolds::DRAGONSHIELD,
        Label::tr("study.dndclasses.weakness.kobold_dragonshield"),
    );
    register_weakness(
        lich::LICH,
        Label::tr("study.dndclasses.weakness.phylactery"),
    );
    register_weakness(
        lich::LICH,
        Label::tr_args(
            "study.dndclasses.weakness.necromancer",
            vec![Label::literal(
                ((lich::NECROMANCER_DAMAGE_BONUS - 1.0) * 100.0)
                    .round()
                    .to_string(),
            )],
        ),
    );
    crate::d20::perception::register_provider(beasts::mimic::perceivables);
    kobolds::register_attack_modes();
    lich::register_saves();
    crate::entities::beholder::register_saves();
    crate::entities::medusa::register_saves();
    register_weakness(
        crate::entities::medusa::ID,
        Label::tr("study.dndclasses.weakness.medusa"),
    );
    for kind in crate::entities::settlement::duergar::KINDS {
        register_weakness(kind, Label::tr("study.dndclasses.weakness.duergar"));
    }
    underdark::drow::register();
    crate::d20::lockpicking::on_opened(|host, player, pos| {
        let block = player
            .entity()
            .level(host)
            .and_then(|l| l.block_state(host, pos))
            .and_then(|s| host.block_state_string(s))
            .unwrap_or_default();
        crate::entities::settlement::grudges::offence(
            host,
            player,
            pos,
            &block,
            crate::entities::settlement::grudges::Offence::Open,
        );
    });
    crate::obstacles::arcane_seal::set_anti_magic(crate::entities::beholder::anti_magic_blocks);
    crate::d20::conditions::immunities::set_boss_check(|_host, c| {
        crate::entities::boss::is_boss(c.entity.id())
    });
    crate::d20::feats::set_boss_fight_near(|host, player| {
        crate::entities::boss::fight_near(host, player).is_some()
    });
}

pub mod faction {
    use mod_api::{EntityRef, PlayerRef, ServerHost};

    /// Java `TierEffects.goblinMayTarget`: Hostile standing, provoked, or Unfriendly and engaged or
    /// within parley range (through `faction::effects`). Provoked here is the goblin's attacker or a
    /// camp grudge; the Java's "hit another of its faction in the last 10 s" isn't checked.
    pub fn goblin_may_target(
        host: &mut dyn ServerHost,
        goblin: EntityRef,
        player: PlayerRef,
        engaged: bool,
    ) -> bool {
        let tier = crate::faction::effects::tier_with_entity(host, player.uuid(), goblin);
        let attacked = mod_api::LivingRef::new(goblin)
            .last_attacker(host)
            .is_some_and(|a| a.id() == player.entity().id());
        let provoked =
            attacked || crate::entities::goblins::provoked_by(host, goblin, player.uuid());
        let at = crate::entities::common::pos(host, goblin);
        let d = crate::entities::common::dist_sq(
            at,
            crate::entities::common::pos(host, player.entity()),
        );
        crate::faction::effects::goblin_may_target(tier, provoked, engaged, d)
    }
}
