//! Creature study (Java `Study`, `MobSaveInfo`): the Search/Study key (V) on a mob rolls the lore skill for its
//! kind (Religion for undead, Insight for humanoids, Arcana for monsters, Nature for beasts) against DC 10 (vanilla),
//! 13 (this mod's) or 15 (bosses). Success remembers the kind for good and prints its card in chat (a natural 20
//! also reveals weaknesses); a failure locks that kind out for a minute. Known kinds show their card at once.

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

use mod_api::{
    AttachmentType, Command, CommandArgumentValue, CommandInvocation, Compound, EntityRef, Holder,
    PlayerRef, ServerHost, SoundSource, Tag, Text,
};

use super::conditions::effects::colored;
use super::dice::{Outcome, RollKind};
use super::label::Label;
use super::saves::{self, MobSave};
use super::scores::{Skill, short_translation_key};
use super::{Creature, checks, hud, log, perception, persuasion, sheet};

pub const DC_VANILLA: i32 = 10;
pub const DC_MOD: i32 = 13;
pub const DC_BOSS: i32 = 15;
pub const FAIL_COOLDOWN: u64 = 20 * 60;
pub const KNOWN: i8 = 1;
pub const KNOWN_WEAKNESS: i8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lore {
    Undead,
    Humanoid,
    Arcane,
    Beasts,
}

impl Lore {
    pub const ALL: [Lore; 4] = [Lore::Undead, Lore::Humanoid, Lore::Arcane, Lore::Beasts];

    pub fn skill(self) -> Skill {
        match self {
            Lore::Undead => Skill::Religion,
            Lore::Humanoid => Skill::Insight,
            Lore::Arcane => Skill::Arcana,
            Lore::Beasts => Skill::Nature,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Lore::Undead => "undead",
            Lore::Humanoid => "humanoid",
            Lore::Arcane => "arcane",
            Lore::Beasts => "beasts",
        }
    }

    /// `#dndclasses:lore/<id>` puts an entity type in this lore.
    pub fn tag(self) -> String {
        format!("dndclasses:lore/{}", self.id())
    }
}

/// Extra card lines for humanoids (a villager's mood, a dwarf's grudge).
pub type InsightReader = fn(&mut dyn ServerHost, PlayerRef, EntityRef) -> Vec<Label>;

static WEAKNESSES: RwLock<Vec<(String, Label)>> = RwLock::new(Vec::new());
static INSIGHT_READERS: RwLock<Vec<InsightReader>> = RwLock::new(Vec::new());
/// Player to entity type to the tick they can try again.
static FAILED: Mutex<Option<HashMap<u128, HashMap<String, u64>>>> = Mutex::new(None);

/// A weakness line shown on a critical study of this entity type.
// TODO(merge): entities — register the Frost Drake, Lich, Basilisk, Owlbear, Troll and Mind Flayer weaknesses
// (`study.dndclasses.weakness.*` with their numbers) from the entity modules.
pub fn register_weakness(entity_type: &str, line: Label) {
    if let Ok(mut v) = WEAKNESSES.write() {
        v.push((entity_type.to_string(), line));
    }
}

pub fn register_insight(f: InsightReader) {
    if let Ok(mut v) = INSIGHT_READERS.write() {
        v.push(f);
    }
}

/// Player data: entity type id to KNOWN / KNOWN_WEAKNESS. Copied on death.
pub static KNOWN_CREATURES: AttachmentType<Compound> = AttachmentType {
    namespace: "dndclasses",
    name: "known_creatures",
    default: Compound::new,
    codec: Some(mod_api::AttachmentCodec {
        encode: sheet::encode_raw,
        decode: sheet::decode_raw,
    }),
    copy_on_death: true,
    sync: false,
};

pub(crate) fn register() {
    perception::register_target_handler(handle);
    register_insight(|host, player, target| {
        if target
            .kind(host)
            .is_none_or(|k| k.id(host) != "minecraft:villager")
        {
            return Vec::new();
        }
        // TODO(horizon-api): no villager reputation read (`Villager.getPlayerReputation`); the mood line is left out.
        let key = if !persuasion::has_trade(host, target) {
            "study.dndclasses.insight.unpersuadable"
        } else if persuasion::tried_today(host, player.uuid(), target) {
            "study.dndclasses.insight.persuaded"
        } else {
            "study.dndclasses.insight.persuadable"
        };
        vec![Label::tr(key)]
    });
}

pub fn forget(player: u128) {
    if let Ok(mut f) = FAILED.lock()
        && let Some(f) = f.as_mut()
    {
        f.remove(&player);
    }
}

fn kind_id(host: &mut dyn ServerHost, e: EntityRef) -> String {
    e.kind(host).map(|k| k.id(host)).unwrap_or_default()
}

pub fn lore_of(host: &mut dyn ServerHost, target: EntityRef) -> Lore {
    let kind = kind_id(host, target);
    if let Some(l) = Lore::ALL
        .into_iter()
        .find(|l| host.entity_type_in_tag(&kind, &l.tag()))
    {
        return l;
    }
    if host.entity_type_in_tag(&kind, "minecraft:undead") {
        return Lore::Undead;
    }
    if host.entity_type_in_tag(&kind, "minecraft:illager") || host.merchant(target).is_some() {
        return Lore::Humanoid;
    }
    if host.entity_type_is_enemy(&kind) {
        Lore::Arcane
    } else {
        Lore::Beasts
    }
}

pub fn dc(host: &mut dyn ServerHost, target: EntityRef) -> i32 {
    let kind = kind_id(host, target);
    let vanilla_boss = matches!(
        kind.as_str(),
        "minecraft:ender_dragon"
            | "minecraft:wither"
            | "minecraft:warden"
            | "minecraft:elder_guardian"
    );
    if vanilla_boss
        || super::conditions::immunities::is_boss(
            host,
            Creature {
                entity: target,
                player: None,
            },
        )
    {
        DC_BOSS
    } else if kind.starts_with("dndclasses:") {
        DC_MOD
    } else {
        DC_VANILLA
    }
}

pub fn knowledge(host: &mut dyn ServerHost, player: u128, kind: &str) -> i8 {
    let known = KNOWN_CREATURES
        .get(host, Holder::Player(player))
        .unwrap_or_default();
    match known.get(&kind.into()) {
        Some(Tag::Byte(b)) => *b,
        _ => 0,
    }
}

pub fn learn(host: &mut dyn ServerHost, player: u128, kind: &str, level: i8) {
    let mut known = KNOWN_CREATURES
        .get(host, Holder::Player(player))
        .unwrap_or_default();
    let current = match known.get(&kind.into()) {
        Some(Tag::Byte(b)) => *b,
        _ => 0,
    };
    if current < level {
        known.insert(kind.into(), Tag::Byte(level));
        let _ = KNOWN_CREATURES.set(host, Holder::Player(player), known);
    }
}

pub fn cooldown(player: u128, kind: &str) -> u64 {
    let until = FAILED.lock().ok().and_then(|f| {
        f.as_ref()
            .and_then(|f| f.get(&player).and_then(|m| m.get(kind).copied()))
    });
    until.map_or(0, |u| u.saturating_sub(sheet::now_ticks()))
}

fn type_name(kind: &str) -> Label {
    let (ns, path) = kind.split_once(':').unwrap_or(("minecraft", kind));
    Label::tr(format!("entity.{ns}.{path}"))
}

fn handle(host: &mut dyn ServerHost, player: PlayerRef, target: EntityRef) -> bool {
    if host.mob(target).is_none() {
        return false; // players, armour stands: Search instead
    }
    let kind = kind_id(host, target);
    let lore = lore_of(host, target);
    let known = knowledge(host, player.uuid(), &kind);
    let name = Creature::player(player).name(host);
    if known > 0 {
        log(format!("[Study] {name} recalls {kind} (known {known})"));
        send_card(host, player, target, lore, known >= KNOWN_WEAKNESS);
        return true;
    }
    let wait = cooldown(player.uuid(), &kind);
    if wait > 0 {
        let msg = Label::tr_args(
            "study.dndclasses.cooldown",
            vec![
                type_name(&kind),
                Label::literal(wait.div_ceil(20).to_string()),
            ],
        );
        let _ = player.action_bar(host, msg.to_text());
        return true;
    }
    let dc = dc(host, target);
    let roll = checks::skill(host, player, lore.skill(), dc, &["study", lore.id()])
        .kind(RollKind::Study)
        .roll(host);
    log(format!(
        "[Study] {name} studies {kind} with {}: {} vs DC {dc} -> {:?}",
        lore.skill().id(),
        roll.total(),
        roll.outcome
    ));
    if roll.succeeded() {
        let critical = roll.outcome == Outcome::Critical;
        learn(
            host,
            player.uuid(),
            &kind,
            if critical { KNOWN_WEAKNESS } else { KNOWN },
        );
        let key = if critical {
            "study.dndclasses.critical"
        } else {
            "study.dndclasses.success"
        };
        hud::show(
            host,
            player,
            &roll,
            Label::tr_args(key, vec![type_name(&kind)]),
        );
        send_card(host, player, target, lore, critical);
    } else {
        if let Ok(mut f) = FAILED.lock() {
            f.get_or_insert_with(HashMap::new)
                .entry(player.uuid())
                .or_default()
                .insert(kind.clone(), sheet::now_ticks() + FAIL_COOLDOWN);
        }
        let key = if roll.outcome == Outcome::Fumble {
            "study.dndclasses.fumble"
        } else {
            "study.dndclasses.failure"
        };
        hud::show(
            host,
            player,
            &roll,
            Label::tr_args(key, vec![type_name(&kind)]),
        );
    }
    true
}

/// "Save line" of a mob save, as the card shows it.
pub fn describe(save: &MobSave) -> Label {
    Label::tr_args(
        "save.dndclasses.info",
        vec![
            Label::tr(save.label_key.clone()),
            Label::tr(short_translation_key(save.ability)),
            Label::literal(save.dc.to_string()),
            Label::tr(save.effect_key.clone()),
        ],
    )
}

/// The card's lines with their colours.
pub fn card(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    target: EntityRef,
    lore: Lore,
    weakness: bool,
) -> Vec<(Label, &'static str)> {
    let kind = kind_id(host, target);
    let mut lines = Vec::new();
    let display = target
        .name(host)
        .map_or_else(|| type_name(&kind), Label::literal);
    lines.push((
        Label::tr_args(
            "study.dndclasses.card.title",
            vec![display, Label::tr(lore.skill().translation_key())],
        ),
        "gold",
    ));
    let living = host.living(target);
    let hp = living.and_then(|l| l.health(host)).unwrap_or(0.0).ceil() as i32;
    let max = living
        .and_then(|l| l.max_health(host))
        .unwrap_or(0.0)
        .ceil() as i32;
    let armor = living
        .and_then(|l| l.attribute_value(host, "minecraft:armor"))
        .unwrap_or(0.0) as i32;
    lines.push((
        Label::tr_args(
            "study.dndclasses.card.stats",
            [hp, max, armor]
                .iter()
                .map(|n| Label::literal(n.to_string()))
                .collect(),
        ),
        "gray",
    ));
    let saves = saves::mob_saves(&kind);
    if saves.is_empty() {
        lines.push((Label::tr("study.dndclasses.card.no_saves"), "gray"));
    }
    for s in saves {
        lines.push((
            Label::tr_args("%s%s", vec![Label::literal(" - "), describe(&s)]),
            "yellow",
        ));
    }
    let immune = immunities(host, target);
    if !immune.is_empty() {
        let mut args = vec![Label::tr("study.dndclasses.card.immune")];
        for (i, l) in immune.into_iter().enumerate() {
            args.push(Label::literal(if i == 0 { " " } else { ", " }));
            args.push(l);
        }
        let fmt = "%s".repeat(args.len());
        lines.push((Label::tr_args(fmt, args), "aqua"));
    }
    if weakness {
        let mut weak: Vec<Label> = WEAKNESSES
            .read()
            .map(|v| {
                v.iter()
                    .filter(|(k, _)| *k == kind)
                    .map(|(_, l)| l.clone())
                    .collect()
            })
            .unwrap_or_default();
        if host.entity_type_in_tag(&kind, "minecraft:undead") {
            weak.push(Label::tr("study.dndclasses.weakness.undead"));
        }
        if weak.is_empty() {
            lines.push((Label::tr("study.dndclasses.card.no_weakness"), "gray"));
        }
        for w in weak {
            lines.push((
                Label::tr_args("study.dndclasses.card.weakness", vec![w]),
                "red",
            ));
        }
    }
    if lore == Lore::Humanoid {
        let readers = INSIGHT_READERS
            .read()
            .map(|v| v.clone())
            .unwrap_or_default();
        for r in readers {
            for l in r(host, player, target) {
                lines.push((
                    Label::tr_args("%s%s", vec![Label::literal(" "), l]),
                    "light_purple",
                ));
            }
        }
    }
    lines
}

fn send_card(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    target: EntityRef,
    lore: Lore,
    weakness: bool,
) {
    for (line, color) in card(host, player, target, lore, weakness) {
        let _ = player.tell(host, colored(line.to_text(), color));
    }
    if let (Some(l), Some(pos)) = (player.entity().level(host), player.entity().position(host)) {
        l.play_sound(
            host,
            "minecraft:item.book.page_turn",
            pos,
            SoundSource::Players,
            0.8,
            1.0,
        );
    }
}

fn immunities(host: &mut dyn ServerHost, target: EntityRef) -> Vec<Label> {
    let mut list = Vec::new();
    let kind = kind_id(host, target);
    if target.fire_immune(host) == Some(true)
        || target.invulnerable_to_damage(host, "minecraft:in_fire") == Some(true)
    {
        list.push(Label::tr("study.dndclasses.immunity.fire"));
    }
    if target.invulnerable_to_damage(host, "minecraft:freeze") == Some(true)
        || host.entity_type_in_tag(&kind, "minecraft:freeze_immune_entity_types")
    {
        list.push(Label::tr("study.dndclasses.immunity.freezing"));
    }
    let living = host.living(target);
    if living.and_then(|l| l.can_breathe_underwater(host)) == Some(true) {
        list.push(Label::tr("study.dndclasses.immunity.drowning"));
    }
    for (effect, key) in [
        ("minecraft:poison", "study.dndclasses.immunity.poison"),
        ("minecraft:wither", "study.dndclasses.immunity.wither"),
    ] {
        if let (Some(l), Some(k)) = (living, host.effect_key(effect))
            && !l.potion_affected(host, k)
        {
            list.push(Label::tr(key));
        }
    }
    list
}

// ---------------------------------------------------------------- /dndclass lore

pub(crate) fn commands(out: &mut Vec<Command>) {
    out.push(Command::op("dndclass lore <player:player> list", 2));
    out.push(Command::op(
        "dndclass lore <player:player> forget [entity:id]",
        2,
    ));
}

/// `/dndclass lore <player> list|forget [entity]`. True when handled.
pub(crate) fn run(host: &mut dyn ServerHost, cmd: &CommandInvocation) -> bool {
    if cmd.literals.len() < 3
        || cmd.literals[0].trim_start_matches('/') != "dndclass"
        || cmd.literals[1] != "lore"
    {
        return false;
    }
    let Some(CommandArgumentValue::Player(p)) = cmd.argument("player") else {
        return false;
    };
    let p = *p;
    let name = Creature::player(p).name(host);
    let known = KNOWN_CREATURES
        .get(host, Holder::Player(p.uuid()))
        .unwrap_or_default();
    match cmd.literals[2].as_str() {
        "list" => {
            if known.is_empty() {
                let _ = host
                    .commands()
                    .feedback(Text::literal(format!("{name} knows no creatures")));
            } else {
                let list: Vec<String> = known
                    .iter()
                    .map(|(k, v)| {
                        format!(
                            "{}{}",
                            k.to_string_lossy(),
                            if matches!(v, Tag::Byte(b) if *b >= KNOWN_WEAKNESS) {
                                " (weakness)"
                            } else {
                                ""
                            }
                        )
                    })
                    .collect();
                let _ = host.commands().feedback(Text::literal(format!(
                    "{name} knows {}: {}",
                    list.len(),
                    list.join(", ")
                )));
            }
        }
        "forget" => {
            let entity = match cmd.argument("entity") {
                Some(CommandArgumentValue::String(s)) => Some(s.clone()),
                _ => None,
            };
            let mut known = known;
            match &entity {
                Some(e) => {
                    known.remove(&e.as_str().into());
                }
                None => known.clear(),
            }
            let _ = KNOWN_CREATURES.set(host, Holder::Player(p.uuid()), known);
            forget(p.uuid());
            let what = entity.unwrap_or_else(|| "every creature".into());
            let _ = host
                .commands()
                .feedback(Text::literal(format!("{name} forgot {what}")));
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lore_skills() {
        assert_eq!(Lore::Undead.skill(), Skill::Religion);
        assert_eq!(Lore::Beasts.tag(), "dndclasses:lore/beasts");
    }
}
