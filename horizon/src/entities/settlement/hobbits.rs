//! The hobbits of the hobbit villages (Java `HobbitEntity`): peaceful halflings who wander the village by day
//! (24 blocks), stay indoors at night (3), keep away from monsters and are always snacking. Right-click one with an
//! empty hand and it shares some of its food, as often as the hobbits' feeling for you allows (Hostile: never).
//! The village elder, the Thain, is a quest giver named for its surname.

use mod_api::{Compound, EntityRef, EquipmentSlot, Hand, PlayerRef, ServerHost, Tag, Text};

use super::folk::{self, BRAINS, Kind, Race};
use crate::entities::common::spec::MobSpec;
use crate::entities::common::{self as c};
use crate::faction::effects as tiers;

pub const ID: &str = "dndclasses:hobbit";
/// Command tag of the village's elder, the Thain: a quest giver.
pub const ELDER_TAG: &str = "dndclasses.role.hobbit_elder";
/// The wait a hobbit without a saved `GiftWait` assumes (the Neutral 5 minutes).
const DEFAULT_GIFT_WAIT: i32 = 20 * 60 * 5;

const SNACKS: &[&str] = &[
    "minecraft:bread",
    "minecraft:apple",
    "minecraft:cookie",
    "minecraft:pumpkin_pie",
    "minecraft:baked_potato",
    "minecraft:carrot",
    "minecraft:cooked_chicken",
    "minecraft:sweet_berries",
    "minecraft:mushroom_stew",
    "minecraft:honey_bottle",
];
const FIRST_NAMES: &[&str] = &[
    "Bilbo",
    "Frodo",
    "Samwise",
    "Meriadoc",
    "Peregrin",
    "Rosie",
    "Lobelia",
    "Bungo",
    "Belladonna",
    "Hamfast",
    "Fredegar",
    "Lotho",
    "Primula",
    "Drogo",
    "Daisy",
    "Marigold",
    "Elanor",
    "Tolman",
    "Ponto",
    "Holman",
    "Poppy",
    "Odo",
    "Otho",
    "Mungo",
    "Ruby",
    "Pansy",
    "Hob",
    "Wilcome",
    "Dudo",
    "Esmeralda",
];
const SURNAMES: &[&str] = &[
    "Baggins",
    "Took",
    "Brandybuck",
    "Gamgee",
    "Proudfoot",
    "Bolger",
    "Cotton",
    "Boffin",
    "Bracegirdle",
    "Burrows",
    "Goodbody",
    "Hornblower",
    "Sackville",
    "Underhill",
    "Greenhand",
    "Chubb",
    "Grubb",
    "Maggot",
    "Brockhouse",
    "Twofoot",
    "Puddifoot",
    "Sandyman",
    "Banks",
    "Longhole",
];

pub static KIND: Kind = Kind {
    id: ID,
    race: Race::Hobbit,
    day_range: 24,
    night_range: 3,
    hunt_range: 0,
    attack: 0.0,
};

pub static SPEC: MobSpec = MobSpec {
    id: ID,
    attributes: &[
        ("minecraft:max_health", 14.0),
        ("minecraft:movement_speed", 0.32),
        ("minecraft:follow_range", 24.0),
    ],
    xp: 5,
    goals: || folk::folk_goals(1.4, Some((10.0, 1.3)), 0.6, Some(ID)),
    targets: Vec::new,
    keep: &["SettlementFleePlayers"],
    on_join: Some(folk::on_join),
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(folk::clear),
    register: Some(|r| folk::register_part(r, &KIND)),
    on_hit: Some(folk::on_hit),
    on_incoming: Some(folk::on_incoming),
    ..MobSpec::BASE
};

/// `giftCooldown` (ticks left of the last gift's wait) and `giftWait` (that wait).
#[derive(Clone, Copy, Debug)]
pub struct State {
    pub gift_cooldown: i32,
    pub gift_wait: i32,
}

impl Default for State {
    fn default() -> Self {
        State {
            gift_cooldown: 0,
            gift_wait: DEFAULT_GIFT_WAIT,
        }
    }
}

pub fn random_name() -> String {
    format!("{} {}", folk::pick(FIRST_NAMES), folk::pick(SURNAMES))
}

/// `initialize`: a snack in hand (it drops it), and the elder's title when the village tagged it
/// (`makeElder`: "Thain <surname>").
pub fn initialize(host: &mut dyn ServerHost, me: EntityRef, name: &str) {
    folk::equip(host, me, EquipmentSlot::MainHand, folk::pick(SNACKS));
    if me
        .tags(host)
        .unwrap_or_default()
        .iter()
        .any(|t| t == ELDER_TAG)
    {
        let surname = name.rsplit(' ').next().unwrap_or(SURNAMES[0]);
        let _ = me.set_custom_name(
            host,
            Some(Text::translate(
                "entity.dndclasses.hobbit.elder",
                vec![Text::literal(surname)],
            )),
        );
    }
}

pub fn on_join(me: EntityRef, kind: &Kind, saved: &Compound) {
    if kind.id != ID {
        return;
    }
    let wait = match saved.get(&"GiftWait".into()) {
        Some(Tag::Int(w)) => *w,
        _ => DEFAULT_GIFT_WAIT,
    };
    let cooldown = folk::int(saved, "GiftCooldown");
    BRAINS.with(me.id(), |n| {
        n.hobbit = State {
            gift_cooldown: cooldown,
            gift_wait: wait,
        }
    });
}

pub fn write(n: &folk::Npc, saved: &mut Compound) {
    if n.kind.is_some_and(|k| k.id == ID) {
        saved.insert("GiftCooldown".into(), Tag::Int(n.hobbit.gift_cooldown));
        saved.insert("GiftWait".into(), Tag::Int(n.hobbit.gift_wait));
    }
}

pub fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    let ending = BRAINS.with(me.id(), |n| {
        if n.hobbit.gift_cooldown > 0 {
            n.hobbit.gift_cooldown -= 1;
            n.hobbit.gift_cooldown == 0
        } else {
            false
        }
    });
    if ending {
        folk::save(host, me);
    }
    if c::rand_int(900) == 0 && !folk::mainhand_id(host, me).is_empty() {
        nibble(host, me);
    }
}

fn nibble(host: &mut dyn ServerHost, me: EntityRef) {
    c::sound(
        host,
        me,
        "minecraft:entity.generic.eat",
        0.6,
        folk::pitch(Race::Hobbit),
    );
    // TODO(horizon-api): `ItemStackParticleEffect` (crumbs of the held food) needs an item particle; a puff of
    // generic crumbs stands in.
    let p = c::pos(host, me);
    let y = c::eye_y(host, me) - 0.1;
    c::particles(
        host,
        me,
        "minecraft:composter",
        [p[0], y, p[2]],
        6,
        [0.1, 0.05, 0.1],
        0.05,
    );
}

/// Java `HomeBonuses.HALFLING_GIFT_COOLDOWN` and `NORMAL_GIFT_COOLDOWN`.
pub const HALFLING_GIFT_COOLDOWN: i32 = 20 * 60 * 2;
const NORMAL_GIFT_COOLDOWN: i32 = 20 * 60 * 5;

/// `interactMob`: an empty main hand gets a gift, if the wait for this player has passed. Returns whether the
/// click was the hobbit's.
pub fn interact(
    host: &mut dyn ServerHost,
    me: EntityRef,
    player: PlayerRef,
    hand: Hand,
    empty: bool,
) -> bool {
    if hand != Hand::Main || !empty {
        return false;
    }
    if let (Some(mob), Some(eye)) = (host.mob(me), player.entity().eye_position(host)) {
        mob.look_at(host, eye);
    }
    let tier_wait = tiers::gift_cooldown(tiers::tier_with_entity(host, player.uuid(), me));
    // Java `HomeBonuses.giftCooldown`: the Shire is a Halfling's home, so they wait 2 minutes where others wait 5.
    let race = crate::systems::lifecycle::active_race_of(host, player);
    let shire = crate::world::homes::HOMES
        .iter()
        .find(|h| h.structure == "hobbit_village");
    let cooldown = if shire.is_some_and(|h| h.is_home_of(race.id())) {
        (i64::from(tier_wait) * i64::from(HALFLING_GIFT_COOLDOWN) / i64::from(NORMAL_GIFT_COOLDOWN))
            as i32
    } else {
        tier_wait
    };
    if cooldown < 0 {
        let name = me.name(host).unwrap_or_default();
        let text = Text::translate(
            "entity.dndclasses.hobbit.no_gift",
            vec![Text::literal(name)],
        );
        let _ = player.action_bar(host, crate::items::colored(text, "red"));
    }
    let s = BRAINS.read(me.id(), |n| n.hobbit);
    if cooldown < 0 || s.gift_cooldown > 0 && s.gift_wait - s.gift_cooldown < cooldown {
        c::sound(
            host,
            me,
            "minecraft:entity.villager.no",
            1.0,
            folk::pitch(Race::Hobbit),
        );
        return true;
    }
    BRAINS.with(me.id(), |n| {
        n.hobbit = State {
            gift_cooldown: cooldown,
            gift_wait: cooldown,
        }
    });
    folk::save(host, me);
    if let Some(gift) = folk::item(host, folk::pick(SNACKS)) {
        let mut gift = gift;
        let _ = gift.set_count(1 + c::rand_int(3) as u32);
        crate::quest::host::give_stack(host, player.uuid(), gift);
    }
    c::sound(
        host,
        me,
        "minecraft:entity.villager.yes",
        1.0,
        folk::pitch(Race::Hobbit),
    );
    let p = c::pos(host, me);
    let y = c::eye_y(host, me) + 0.4;
    c::particles(
        host,
        me,
        "minecraft:heart",
        [p[0], y, p[2]],
        3,
        [0.3, 0.2, 0.3],
        0.0,
    );
    true
}
