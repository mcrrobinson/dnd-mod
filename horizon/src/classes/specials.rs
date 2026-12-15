//! The classes' `systems::specials::ClassSpecial`s: each class's skill tree (`classes::trees`), its
//! root special (`classes::<class>::activate`), its tree actives (`classes::skills::activate`) and the
//! hooks systems asks a class (mana costs, Bard bestiary, Song of Rest).
//!
//! Damage, kills, the per-second rules and the attribute bonuses stay on the classes' own hooks
//! (`classes::skills`), so they're not repeated here.

use mod_api::{EntityRef, PlayerRef, ServerHost};

use super::{barbarian, bard, common, fx, skills, special_for, trees};
use crate::core::{Ability, DndClass};
use crate::d20;
use crate::systems::progression::{self, ClassProgress, Ranks, SkillNode};
use crate::systems::specials::{self, ClassSpecial};

pub struct Special(pub DndClass);

static SPECIALS: [Special; 15] = [
    Special(DndClass::Barbarian),
    Special(DndClass::Bard),
    Special(DndClass::Cleric),
    Special(DndClass::Druid),
    Special(DndClass::Fighter),
    Special(DndClass::Monk),
    Special(DndClass::Paladin),
    Special(DndClass::Ranger),
    Special(DndClass::Rogue),
    Special(DndClass::Warlock),
    Special(DndClass::Wizard),
    Special(DndClass::Necromancer),
    Special(DndClass::Artificer),
    Special(DndClass::BloodHunter),
    Special(DndClass::Alchemist),
];

/// Registers every class with systems, and the class and race providers d20 and systems ask
/// (from `Hooks::register`).
pub fn register() {
    for special in &SPECIALS {
        specials::register(special);
    }
    d20::class_features::set_rage_source(barbarian::is_raging);
    d20::class_features::set_aura_source(aura_of_protection);
    d20::conditions::class_features::set_courage_source(aura_of_courage);
    d20::conditions::class_features::set_berserker_check(|host, player| {
        common::class_of(host, player) == DndClass::Barbarian
            && common::has_subclass(host, player, barbarian::BERSERKER)
    });
    d20::conditions::class_features::register_poison_immunity(poison_immune);
    d20::feats::set_bolt(magic_missile);
    d20::dice::register_reroll(|host, player, _, _| {
        skills::warlock::dark_ones_luck(host, player).then(|| "Dark One's Own Luck".to_string())
    });
    d20::attacks::register_auto_crit(|host, player, _| {
        skills::rogue::assassinate_crit(host, player.uuid()).then(|| "Assassinate".to_string())
    });
    progression::add_xp_modifier(|host, p, amount| {
        crate::races::passives::ambitious_xp(host, p.uuid(), amount)
    });
    crate::races::passives::register_sheet();
    crate::systems::downed::saves::add_modifier(&DEATH_SAVES);
    crate::systems::downed::add_after_downed(|_, p, _| {
        skills::fighter::reset_indomitable_reroll(p.uuid());
    });
}

/// Aura of Protection's +2 on death saves and the Fighter's Indomitable reroll.
static DEATH_SAVES: crate::systems::downed::saves::DeathSaveModifier =
    crate::systems::downed::saves::DeathSaveModifier {
        bonus: |host, p| skills::paladin::aura_death_save_bonus(host, p.uuid()),
        mode: crate::systems::downed::saves::DeathSaveModifier::normal,
        reroll_failure: |host, p| skills::fighter::indomitable_reroll(host, p.uuid()),
    };

/// Aura of Protection for d20 saves: the best Paladin's CHA modifier (at least 1), read from their
/// cached sheet so two Paladins never rebuild each other's.
fn aura_of_protection(host: &mut dyn ServerHost, player: PlayerRef) -> Option<(i32, u128, String)> {
    let (paladin, min) = skills::paladin::aura_save(host, player.uuid())?;
    let cha = d20::sheet::peek(paladin).map_or(0, |s| s.modifier(Ability::Cha));
    let name = host
        .player(paladin)
        .map(|p| crate::systems::util::name(host, p))
        .unwrap_or_default();
    Some((cha.max(min), paladin, name))
}

/// The standing Paladin with Aura of Courage within 8 blocks (the player included).
fn aura_of_courage(host: &mut dyn ServerHost, player: PlayerRef) -> Option<(u128, String)> {
    let r = d20::conditions::class_features::AURA_OF_COURAGE_RADIUS;
    skills::players_near(host, player, r)
        .into_iter()
        .find(|pal| {
            let id = pal.uuid();
            common::class_of(host, id) == DndClass::Paladin
                && common::has_passive(host, id, skills::paladin::AURA_OF_COURAGE)
                && !crate::systems::downed::is_downed(host, id)
        })
        .map(|pal| (pal.uuid(), crate::systems::util::name(host, pal)))
}

/// Players whose class keeps poison off them: Rogues, Devotion Paladins, Iron Stomach Alchemists.
fn poison_immune(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let id = player.uuid();
    common::class_of(host, id) == DndClass::Rogue
        || common::has_subclass(host, id, skills::paladin::DEVOTION)
        || skills::owns(host, id, skills::alchemist::IRON_STOMACH)
}

/// War Caster's opportunity bolt: one Magic Missile dart (Java `MagicMissiles.fire`), always hits,
/// as magic damage.
fn magic_missile(host: &mut dyn ServerHost, caster: PlayerRef, target: EntityRef, damage: f32) {
    let me = caster.entity();
    let (Some(eye), Some(look), Some(centre)) = (
        me.eye_position(host),
        me.view_vector(host),
        skills::center_of(host, target),
    ) else {
        return;
    };
    let from = [
        eye[0] + look[0] * 0.6,
        eye[1] + look[1] * 0.6 - 0.2,
        eye[2] + look[2] * 0.6,
    ];
    skills::beam(host, me, "minecraft:enchanted_hit", from, centre);
    fx::sound_pitched(host, me, "minecraft:entity.evoker.cast_spell", 0.8, 1.6);
    fx::sound_pitched(host, target, "minecraft:block.amethyst_block.hit", 1.0, 1.2);
    let _ = target.hurt(host, "minecraft:indirect_magic", damage, Some(me), Some(me));
}

impl ClassSpecial for Special {
    fn class(&self) -> DndClass {
        self.0
    }

    fn nodes(&self) -> Vec<SkillNode> {
        trees::nodes(self.0)
    }

    fn subclass_ids(&self) -> Vec<&'static str> {
        trees::subclass_ids(self.0)
    }

    fn ranks(&self) -> Vec<Ranks> {
        trees::ranks(self.0)
    }

    fn root_special(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        progress: &ClassProgress,
    ) -> bool {
        let Some(special) = special_for(self.0) else {
            return false;
        };
        let rank = progression::tree::root(self.0).map_or(1, |root| progress.rank(&root.id));
        special(host, player.uuid(), u8::try_from(rank.max(1)).unwrap_or(1))
    }

    fn activate(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        _progress: &ClassProgress,
        node: &SkillNode,
    ) -> bool {
        skills::activate(host, player.uuid(), &node.id)
    }

    fn mana_cost(&self, progress: &ClassProgress, node: &SkillNode) -> i32 {
        if node.id == skills::bloodhunter::CURSE_OF_BINDING
            && progress.has_subclass(skills::bloodhunter::PROFANE_SOUL)
        {
            skills::bloodhunter::RITE_FOCUS_BINDING_MANA
        } else {
            node.mana_cost
        }
    }

    fn after_activate(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        _progress: &ClassProgress,
        _node: Option<&SkillNode>,
    ) {
        skills::after_activate(host, player.uuid());
    }

    fn second_tick(&self, host: &mut dyn ServerHost, player: PlayerRef, progress: &ClassProgress) {
        // The Bard starts with a wolf in the bestiary.
        if self.0 == DndClass::Bard && !progress.bestiary.iter().any(|e| e == bard::STARTER_ANIMAL)
        {
            progression::actions::unlock_bestiary(host, player, bard::STARTER_ANIMAL, true);
        }
    }

    fn uses_bestiary(&self) -> bool {
        self.0 == DndClass::Bard
    }

    /// Bards learn animals by charming them with music, not by killing them.
    fn learns_from(&self, _host: &mut dyn ServerHost, _killed: EntityRef) -> bool {
        self.0 != DndClass::Bard
    }

    fn bestiary_rank(&self, entity_type: &str) -> i32 {
        bard::tier(entity_type).map_or(i32::MAX, i32::from)
    }

    /// Song of Rest heals everyone resting near a Bard, whatever their class.
    fn on_short_rest(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        companions: &[PlayerRef],
    ) {
        let companions: Vec<u128> = companions.iter().map(|c| c.uuid()).collect();
        let _ = skills::bard::song_of_rest(host, player.uuid(), &companions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::systems::progression::tree;

    #[test]
    fn every_tree_fits_the_shape() {
        for special in &SPECIALS {
            let nodes = special.nodes();
            assert!(!nodes.is_empty(), "{:?}", special.0);
            let subs = special.subclass_ids();
            assert_eq!(subs.len(), 2, "{:?}", special.0);
            tree::build_subclasses(special.0, &nodes, &subs)
                .unwrap_or_else(|e| panic!("{:?}: {e}", special.0));
            for r in special.ranks() {
                r.validate().unwrap();
            }
        }
    }

    #[test]
    fn tree_actives_are_handled() {
        // Every non-root active is named in its class's skills file (its `activate` match).
        let sources = [
            include_str!("skills/barbarian.rs"),
            include_str!("skills/bard.rs"),
            include_str!("skills/cleric.rs"),
            include_str!("skills/druid.rs"),
            include_str!("skills/fighter.rs"),
            include_str!("skills/monk.rs"),
            include_str!("skills/paladin.rs"),
            include_str!("skills/ranger.rs"),
            include_str!("skills/rogue.rs"),
            include_str!("skills/warlock.rs"),
            include_str!("skills/wizard.rs"),
            include_str!("skills/necromancer.rs"),
            include_str!("skills/artificer.rs"),
            include_str!("skills/bloodhunter.rs"),
            include_str!("skills/alchemist.rs"),
        ];
        for (special, source) in SPECIALS.iter().zip(sources) {
            for node in special.nodes() {
                if node.is_active() && !node.is_root() {
                    let quoted = format!("\"{}\"", node.id);
                    assert!(source.contains(&quoted), "{} not ported", node.id);
                }
            }
        }
    }
}
