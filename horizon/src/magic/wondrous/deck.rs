//! The Deck of Many Things (Java `DeckOfManyThingsItem`, `DeckCards`, `DeckCurses`, `DonjonCell`):
//! a Legendary deck, the 13-card deck 75% of the time and all 22 otherwise, dealt the first time
//! it's held. Sneak + right-click before the first draw declares how many cards you'll draw (1-4);
//! right-click draws. Once the declared cards are drawn the deck vanishes; cards left undrawn
//! 1200 ticks after the first draw fly out and draw themselves, one a second.
//!
//! What a card leaves on the player (Balance, Euryale, the Idiot, the Star, Fates, Moon wishes,
//! the Flames' nights, the Comet, the Throne, the Vizier) is kept in the `dndDeck` player data.
//! The sheet reads it through [`sheet`]; the d20 rolls spend wishes through [`spend_wish`].

use std::sync::OnceLock;

use mod_api::HostBlockStates;
use mod_api::{
    ActiveEffect, Compound, Holder, HostSide, InteractionResult, ItemPart, ItemStack, ParticleKey,
    ParticleOptions, PlayerRef, ServerHost, SoundSource, StructureSearch, Tag, Text, TooltipEvent,
    UseItemEvent,
};

use super::{creative, die, ready, say};
use crate::core::Ability;
use crate::d20::Creature;
use crate::d20::conditions::{self, Condition};
use crate::items::colored;
use crate::magic::{attunement, data, inv, registry, tier::MagicTier};

pub const DECK: &str = "dndclasses:deck_of_many_things";
pub const MAX_DECLARED: i32 = 4;
pub const AUTO_DRAW_TICKS: i64 = 1200;
pub const DRAW_COOLDOWN: i32 = 20;
pub const FULL_DECK_CHANCE: f32 = 0.25;

pub const BOSS_LAIRS: &str = "#dndclasses:boss_lairs";
pub const RUIN_WEALTH: &str = "dndclasses:deck_ruin_wealth";
pub const KEY_TABLE: &str = "dndclasses:magic/deck_key";
pub const SUN_TABLE: &str = "dndclasses:magic/deck_sun";
pub const RARE_TABLE: &str = "dndclasses:magic/rare";
pub const VIZIER_RANGE: i32 = 2000;
pub const VIZIER_TICKS: i64 = 24000;
pub const ROGUE_LOSS: i32 = 300;
pub const THRONE_GAIN: i32 = 250;
pub const FLAMES_FLOOR: i32 = -600;
pub const BRIMSTONE_COVENANT: &str = "dndclasses:brimstone_covenant";
pub const GEM_DIAMONDS: u32 = 20;
pub const GEM_EMERALDS: u32 = 10;

pub const EURYALE_SAVE_PENALTY: i32 = -2;
pub const STAR_BONUS: i32 = 2;
pub const STAR_CEILING: i32 = 24;
pub const IDIOT_FLOOR: i32 = 3;
pub const FATES_RESISTANCE_TICKS: i32 = 40;
pub const FLAMES_NIGHTS: i32 = 3;
pub const FLAMES_BLAZES: i32 = 3;
pub const VOID_KEY: &str = "deck_void";
pub const VOID_TICKS: i32 = 24000;

pub const DONJON_INSIDE: i32 = 3;
pub const DONJON_WALL: i32 = 2;
pub const DONJON_DEPTH: i32 = 24;

static PARTICLES: OnceLock<[ParticleKey; 2]> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card {
    Sun,
    Moon,
    Star,
    Throne,
    Key,
    Knight,
    Void,
    Flames,
    Skull,
    Ruin,
    Euryale,
    Rogue,
    Jester,
    // The 22-card deck adds these.
    Vizier,
    Comet,
    Fates,
    Gem,
    Talons,
    Idiot,
    Donjon,
    Balance,
    Fool,
}

impl Card {
    pub const ALL: [Card; 22] = [
        Card::Sun,
        Card::Moon,
        Card::Star,
        Card::Throne,
        Card::Key,
        Card::Knight,
        Card::Void,
        Card::Flames,
        Card::Skull,
        Card::Ruin,
        Card::Euryale,
        Card::Rogue,
        Card::Jester,
        Card::Vizier,
        Card::Comet,
        Card::Fates,
        Card::Gem,
        Card::Talons,
        Card::Idiot,
        Card::Donjon,
        Card::Balance,
        Card::Fool,
    ];
    pub const SMALL_DECK: usize = 13;

    pub fn id(self) -> String {
        format!("{self:?}").to_lowercase()
    }

    pub fn bad(self) -> bool {
        matches!(
            self,
            Card::Void
                | Card::Flames
                | Card::Skull
                | Card::Ruin
                | Card::Euryale
                | Card::Rogue
                | Card::Talons
                | Card::Idiot
                | Card::Donjon
                | Card::Balance
                | Card::Fool
        )
    }

    /// The Fool and the Jester leave the deck when drawn; the rest go back in.
    pub fn leaves_deck(self) -> bool {
        matches!(self, Card::Fool | Card::Jester)
    }

    pub fn by_id(id: &str) -> Option<Card> {
        Card::ALL.iter().copied().find(|c| c.id() == id)
    }

    fn index(self) -> i32 {
        Card::ALL.iter().position(|c| *c == self).unwrap_or(0) as i32
    }

    fn title(self) -> Text {
        Text::translate(format!("deck.dndclasses.card.{}", self.id()), vec![])
    }

    fn line(self) -> Text {
        Text::translate(format!("deck.dndclasses.card.{}.line", self.id()), vec![])
    }
}

/// What a draw did to the deck itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Normal,
    /// The Fool: one more card, not counted against the declared number.
    ExtraDraw,
    /// The Donjon: the remaining draws are lost and the deck vanishes.
    DeckEnds,
}

// ---- The deck's stack data (in the magic compound, under the Java's names) ----

fn get_c(stack: &ItemStack) -> Compound {
    data::get(stack).unwrap_or_default()
}

fn int(stack: &ItemStack, key: &str) -> i32 {
    crate::core::nbt::int(&get_c(stack), key).unwrap_or(0)
}

fn cards(stack: &ItemStack) -> Option<Vec<i32>> {
    match get_c(stack).get(&"Cards".into()) {
        Some(Tag::IntArray(v)) => Some(v.clone()),
        _ => None,
    }
}

/// Deals the deck the first time: 13 cards (75%) or all 22.
pub fn deal(stack: &mut ItemStack) -> bool {
    if cards(stack).is_some() {
        return false;
    }
    let full = (die(1000) as f32 / 1000.0) <= FULL_DECK_CHANCE;
    let size = if full {
        Card::ALL.len()
    } else {
        Card::SMALL_DECK
    };
    data::edit(stack, |c| {
        c.insert("Cards".into(), Tag::IntArray((0..size as i32).collect()));
    });
    true
}

/// Rigs the next card drawn from this deck (admin).
pub fn rig(stack: &mut ItemStack, card: Card) {
    data::edit(stack, |c| {
        crate::core::nbt::put_string(c, "Next", &card.id())
    });
}

// ---- The player's deck data ----

fn encode(c: &Compound) -> Result<Compound, mod_api::AttachmentError> {
    Ok(c.clone())
}
fn decode(c: &Compound) -> Result<Compound, mod_api::AttachmentError> {
    Ok(c.clone())
}

/// Java `DeckCurses.KEY` (`dndDeck`) persistent data, copied on respawn.
pub static DECK_DATA: mod_api::AttachmentType<Compound> = mod_api::AttachmentType {
    namespace: "dndclasses",
    name: "deck",
    default: Compound::new,
    codec: Some(mod_api::AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: false,
};

fn load(host: &mut dyn ServerHost, player: u128) -> Compound {
    DECK_DATA
        .get(host, Holder::Player(player))
        .unwrap_or_default()
}

/// Saves the deck data and rebuilds the sheet, which reads it (Java `changed`).
fn store(host: &mut dyn ServerHost, player: u128, d: Compound) {
    let _ = DECK_DATA.set(host, Holder::Player(player), d);
    if let Some(p) = host.player(player) {
        crate::d20::sheet::invalidate(host, p);
    }
}

fn d_int(d: &Compound, key: &str) -> i32 {
    crate::core::nbt::int(d, key).unwrap_or(0)
}

fn d_bool(d: &Compound, key: &str) -> bool {
    d_int(d, key) != 0
}

fn d_long(d: &Compound, key: &str) -> i64 {
    crate::items::stack::get_long(d, key).unwrap_or(0)
}

/// What the deck adds to the character sheet (Java `DeckCurses.contribute`); [`contribute`] hands it
/// to the d20 sheet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sheet {
    /// (ability, shift, floor, ceiling, source).
    pub shifts: Vec<(Ability, i32, i32, i32, &'static str)>,
    /// A bonus to every save.
    pub save_bonus: i32,
    /// Expertise in Persuasion (the Throne).
    pub persuasion_expertise: bool,
    /// Advantage on all ability checks (the Vizier).
    pub check_advantage: bool,
}

fn ability(i: i32) -> Ability {
    Ability::ALL
        .get(i.max(0) as usize)
        .copied()
        .unwrap_or(Ability::Str)
}

pub fn sheet(host: &mut dyn ServerHost, player: PlayerRef) -> Sheet {
    let d = load(host, player.uuid());
    let mut s = Sheet::default();
    if d.contains_key(&"BalanceHigh".into()) {
        let gap = d_int(&d, "BalanceGap");
        s.shifts.push((
            ability(d_int(&d, "BalanceHigh")),
            -gap,
            1,
            30,
            "Balance (Deck of Many Things)",
        ));
        s.shifts.push((
            ability(d_int(&d, "BalanceLow")),
            gap,
            1,
            30,
            "Balance (Deck of Many Things)",
        ));
    }
    if d_bool(&d, "Euryale") {
        s.save_bonus += EURYALE_SAVE_PENALTY;
    }
    let loss = d_int(&d, "IntLoss");
    if loss > 0 {
        s.shifts.push((
            Ability::Int,
            -loss,
            IDIOT_FLOOR,
            30,
            "The Idiot (Deck of Many Things)",
        ));
    }
    let star = d_int(&d, "StarBonus");
    if star > 0 && d.contains_key(&"StarAbility".into()) {
        s.shifts.push((
            ability(d_int(&d, "StarAbility")),
            star,
            1,
            STAR_CEILING,
            "The Star (Deck of Many Things)",
        ));
    }
    s.persuasion_expertise = d_bool(&d, "Throne");
    let now = host
        .level("minecraft:overworld")
        .and_then(|l| l.game_time(host))
        .unwrap_or(0);
    s.check_advantage = d_long(&d, "VizierUntil") > now;
    s
}

/// The d20 sheet contributor (Java `DeckCurses.contribute`).
fn contribute(host: &mut dyn ServerHost, player: PlayerRef, c: &mut crate::d20::Contribution) {
    use crate::d20::scores::{Proficiency, RollFilter, Skill};
    let s = sheet(host, player);
    for (a, amount, floor, ceiling, source) in s.shifts {
        c.shift(a, amount, floor, ceiling, source);
    }
    if s.save_bonus != 0 {
        c.save_bonus(None, s.save_bonus, "Euryale (Deck of Many Things)");
    }
    if s.persuasion_expertise {
        c.proficiency(
            Skill::Persuasion,
            Proficiency::Expertise,
            "The Throne (Deck of Many Things)",
        );
    }
    if s.check_advantage {
        c.advantage(
            RollFilter::Kind(crate::d20::RollKind::Check),
            "all ability checks",
            "The Vizier (Deck of Many Things)",
        );
    }
}

/// Moon: a d20 reroll source that spends a wish on a failed roll (Java's `D20.registerReroll`).
fn moon_reroll(
    host: &mut dyn ServerHost,
    player: u128,
    _kind: crate::d20::RollKind,
    _outcome: crate::d20::Outcome,
) -> Option<String> {
    let p = host.player(player)?;
    if !spend_wish(host, p) {
        return None;
    }
    crate::d20::dice::wish_next(player);
    Some("spends a Moon wish".into())
}

/// The player's ability scores, from the d20 sheet.
fn scores(host: &mut dyn ServerHost, player: PlayerRef) -> [i32; 6] {
    Ability::ALL.map(|a| crate::d20::sheet::score(host, player, a))
}

/// One level's worth of class XP (Java `DeckCards.levelXp`).
pub fn level_xp(host: &mut dyn ServerHost, player: PlayerRef) -> i32 {
    use crate::systems::progression::progress::{LEVEL_XP, MAX_LEVEL};
    let level = crate::systems::progression::current(host, player.uuid())
        .level()
        .clamp(0, MAX_LEVEL);
    let l = level as usize;
    if level < MAX_LEVEL {
        LEVEL_XP[l + 1] - LEVEL_XP[l]
    } else {
        LEVEL_XP[l] - LEVEL_XP[l - 1]
    }
}

fn classed(host: &mut dyn ServerHost, player: PlayerRef) -> Option<crate::core::DndClass> {
    let class = crate::systems::progression::class_of(host, player.uuid());
    (class != crate::core::DndClass::None).then_some(class)
}

fn gain_level(host: &mut dyn ServerHost, player: PlayerRef) {
    if classed(host, player).is_none() {
        return;
    }
    let xp = level_xp(host, player);
    crate::systems::progression::add_xp(host, player, xp);
}

fn lose_level(host: &mut dyn ServerHost, player: PlayerRef) {
    use crate::systems::progression::progress::LEVEL_XP;
    let Some(class) = classed(host, player) else {
        return;
    };
    let progress = crate::systems::progression::current(host, player.uuid());
    let l = progress.level().clamp(0, LEVEL_XP.len() as i32 - 1) as usize;
    let loss = if l > 0 {
        LEVEL_XP[l] - LEVEL_XP[l - 1]
    } else {
        LEVEL_XP[1]
    };
    crate::systems::progression::set_xp(host, player.uuid(), class, (progress.xp - loss).max(0));
    crate::d20::sheet::invalidate(host, player);
}

/// The Knight: a sworn tank hireling of a random race (Java `DeckCards.knight`). False when the
/// player's or party's hirelings are full, which gives the Rare roll instead.
fn spawn_knight(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    use crate::hireling::{self, model};
    let uuid = player.uuid();
    if hireling::count(uuid) >= hireling::MAX_PER_PLAYER
        || hireling::party_count(host, uuid) >= hireling::MAX_PER_PARTY
    {
        return false;
    }
    let races = model::Race::ALL;
    let race = races[crate::quest::util::random_int(races.len() as i32) as usize];
    let Some(knight) = hireling::spawn_hired(host, player, model::Role::Tank, race, None) else {
        return false;
    };
    hireling::entity::edit(knight.id(), |s| s.sworn = true);
    hireling::entity::save_now(host, knight);
    if let Some(s) = hireling::entity::get(knight.id()) {
        tell(
            host,
            player,
            tr("deck.dndclasses.knight.done", vec![s.display_name()]),
            "gold",
        );
    }
    true
}

/// The Skull: the Avatar of Death rises (`DeckAvatarEntity.rise`).
fn rise_avatar(host: &mut dyn ServerHost, player: PlayerRef) {
    crate::entities::deck_avatar::rise(host, player, None);
}

fn tell(host: &mut dyn ServerHost, player: PlayerRef, text: Text, color: &str) {
    let _ = player.tell(host, colored(text, color));
}

fn tr(key: &str, args: Vec<Text>) -> Text {
    Text::translate(key, args)
}

fn lit(n: impl ToString) -> Text {
    Text::literal(n.to_string())
}

// ---- Drawing ----

fn show(host: &mut dyn ServerHost, player: PlayerRef, card: Card) {
    let color = if card.bad() { "dark_red" } else { "gold" };
    // TODO(horizon-api): no title packet; the Java shows the card as a title and subtitle too.
    let _ = player.action_bar(host, colored(card.title(), color));
    tell(
        host,
        player,
        tr(
            "deck.dndclasses.drawn",
            vec![colored(card.title(), color), card.line()],
        ),
        "gray",
    );
    let e = player.entity();
    if let (Some(level), Some(at)) = (e.level(host), e.position(host)) {
        level.play_sound(
            host,
            "minecraft:item.book.page_turn",
            at,
            SoundSource::Players,
            1.0,
            1.0,
        );
        if card.bad() {
            level.play_sound(
                host,
                "minecraft:block.beacon.deactivate",
                at,
                SoundSource::Players,
                1.0,
                0.5,
            );
        } else {
            level.play_sound(
                host,
                "minecraft:block.amethyst_block.chime",
                at,
                SoundSource::Players,
                1.0,
                1.2,
            );
        }
    }
}

/// Draws one card from the deck at `slot`; the deck vanishes when its draws are done.
pub fn draw(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    slot: u32,
    mut deck: ItemStack,
    flew_out: bool,
) {
    if int(&deck, "Declared") <= 0 {
        data::edit(&mut deck, |c| crate::core::nbt::put_int(c, "Declared", 1));
    }
    let left = cards(&deck).unwrap_or_default();
    if left.is_empty() {
        vanish(host, player, slot);
        return;
    }
    let rigged = crate::core::nbt::string(&get_c(&deck), "Next").and_then(|id| Card::by_id(&id));
    let card = rigged.unwrap_or_else(|| {
        let i = left[(die(left.len() as u32) - 1) as usize];
        Card::ALL
            .get(i.max(0) as usize)
            .copied()
            .unwrap_or(Card::Sun)
    });
    let now = player
        .entity()
        .level(host)
        .and_then(|l| l.game_time(host))
        .unwrap_or(0);
    let drawn = int(&deck, "Drawn") + 1;
    data::edit(&mut deck, |c| {
        c.remove(&"Next".into());
        if card.leaves_deck() {
            let rest: Vec<i32> = left
                .iter()
                .copied()
                .filter(|i| *i != card.index())
                .collect();
            c.insert("Cards".into(), Tag::IntArray(rest));
        }
        crate::core::nbt::put_int(c, "Drawn", drawn);
        if drawn == 1 {
            crate::items::stack::put_long(c, "FirstDrawAt", now);
        }
    });
    let name = player.name(host).unwrap_or_default();
    log::info!(
        "[Deck] {name} draws {} ({drawn}/{}){}",
        card.id(),
        int(&deck, "Declared"),
        if flew_out { " (flew out)" } else { "" }
    );
    // Written back before the card acts, as the card may change the inventory (Ruin, Talons).
    inv::write(host, player, slot, deck.clone());
    show(host, player, card);
    let outcome = apply(host, player, card);
    let Some(mut deck) = inv::slots(host, player)
        .into_iter()
        .find(|(s, _)| *s == slot)
        .map(|(_, st)| st)
    else {
        return;
    };
    if outcome == Outcome::ExtraDraw {
        let declared = int(&deck, "Declared") + 1;
        data::edit(&mut deck, |c| {
            crate::core::nbt::put_int(c, "Declared", declared)
        });
        inv::write(host, player, slot, deck.clone());
    }
    if outcome == Outcome::DeckEnds || drawn >= int(&deck, "Declared") {
        vanish(host, player, slot);
    }
}

fn vanish(host: &mut dyn ServerHost, player: PlayerRef, slot: u32) {
    if let Some((_, deck)) = inv::slots(host, player)
        .into_iter()
        .find(|(s, _)| *s == slot)
    {
        let rest = deck.shrink(1);
        let _ = player.set_inventory_slot(host, slot, rest);
    }
    let e = player.entity();
    if let (Some(level), Some(at), Some([end_rod, _])) =
        (e.level(host), e.position(host), PARTICLES.get().copied())
    {
        level.send_particles(
            host,
            &ParticleOptions::simple(end_rod),
            None,
            [at[0], at[1] + 1.1, at[2]],
            [0.5; 3],
            0.05,
            30,
        );
    }
    tell(
        host,
        player,
        tr("item.dndclasses.deck_of_many_things.vanish", vec![]),
        "light_purple",
    );
    log::info!(
        "[Deck] {}'s deck vanishes",
        player.name(host).unwrap_or_default()
    );
}

fn roll(host: &mut dyn ServerHost, player: PlayerRef, table: &str) -> Vec<ItemStack> {
    let e = player.entity();
    let (Some(level), Some(at)) = (e.level(host), e.position(host)) else {
        return Vec::new();
    };
    let mut loot = level
        .roll_loot(host, table, at, None, Some(e))
        .ok()
        .flatten()
        .unwrap_or_default();
    for stack in &mut loot {
        let id = crate::items::stack::item_id(host, stack);
        crate::magic::loot::apply(&id, stack, None, None, true);
        crate::magic::loot::roll_curse(&id, stack, -1.0, true, 1.0, 0.0);
    }
    loot
}

fn give(host: &mut dyn ServerHost, player: PlayerRef, stacks: Vec<ItemStack>) {
    for stack in stacks {
        let name = stack.display_name_plain(host).unwrap_or_default();
        tell(
            host,
            player,
            tr("deck.dndclasses.gift", vec![lit(name)]),
            "gold",
        );
        let _ = player.give_stack(host, stack);
    }
}

fn best_faction(
    host: &mut dyn ServerHost,
    player: PlayerRef,
) -> Option<std::sync::Arc<crate::faction::model::Faction>> {
    let mut best = None;
    let mut best_rep = i32::MIN;
    for f in crate::faction::all() {
        let rep = crate::faction::value(host, player.uuid(), &f);
        if rep > best_rep {
            best_rep = rep;
            best = Some(f);
        }
    }
    best
}

fn highest(s: &[i32; 6]) -> usize {
    (0..6).fold(0, |b, i| if s[i] > s[b] { i } else { b })
}

fn lowest(s: &[i32; 6]) -> usize {
    (0..6).fold(0, |b, i| if s[i] < s[b] { i } else { b })
}

/// What `card` does (Java `DeckCards.apply`).
pub fn apply(host: &mut dyn ServerHost, player: PlayerRef, card: Card) -> Outcome {
    let me = player.uuid();
    let mut d = load(host, me);
    let mut outcome = Outcome::Normal;
    let put = |d: &mut Compound, k: &str, v: i32| crate::core::nbt::put_int(d, k, v);
    match card {
        Card::Sun => {
            gain_level(host, player);
            let loot = roll(host, player, SUN_TABLE);
            give(host, player, loot);
        }
        Card::Moon => {
            let wishes = die(3);
            let v = d_int(&d, "Wishes") + wishes;
            put(&mut d, "Wishes", v);
            tell(
                host,
                player,
                tr("deck.dndclasses.moon.wishes", vec![lit(wishes)]),
                "aqua",
            );
        }
        Card::Star => {
            let s = scores(host, player);
            let mut best = highest(&s) as i32;
            if d.contains_key(&"StarAbility".into()) && d_int(&d, "StarAbility") != best {
                // A second Star adds to the first one's score.
                best = d_int(&d, "StarAbility");
            }
            put(&mut d, "StarAbility", best);
            let v = d_int(&d, "StarBonus") + STAR_BONUS;
            put(&mut d, "StarBonus", v);
            let a = ability(best);
            let score = s[best as usize] + d_int(&d, "StarBonus");
            tell(
                host,
                player,
                tr(
                    "deck.dndclasses.star.done",
                    vec![tr(&a.translation_key(), vec![]), lit(score)],
                ),
                "gold",
            );
        }
        Card::Throne => {
            if let Some(f) = best_faction(host, player) {
                crate::faction::add(
                    host,
                    me,
                    &f.id,
                    THRONE_GAIN,
                    crate::faction::reputation::Source::Command,
                );
            }
            put(&mut d, "Throne", 1);
        }
        Card::Key => {
            let loot = roll(host, player, KEY_TABLE);
            give(host, player, loot);
        }
        Card::Knight => {
            if !spawn_knight(host, player) {
                tell(
                    host,
                    player,
                    tr("deck.dndclasses.knight.full", vec![]),
                    "gold",
                );
                let loot = roll(host, player, RARE_TABLE);
                give(host, player, loot);
            }
        }
        Card::Void => {
            conditions::of(Creature::player(player), Condition::Paralyzed)
                .source_name_key("item.dndclasses.deck_of_many_things")
                .key(VOID_KEY)
                .ticks(VOID_TICKS)
                .apply(host);
        }
        Card::Flames => {
            if let Some(covenant) = crate::faction::get(BRIMSTONE_COVENANT)
                && crate::faction::value(host, me, &covenant) > FLAMES_FLOOR
            {
                crate::faction::set(host, me, &covenant, FLAMES_FLOOR);
            }
            put(&mut d, "FlamesNights", FLAMES_NIGHTS);
            d.remove(&"FlamesLastNight".into());
        }
        Card::Skull => rise_avatar(host, player),
        Card::Ruin => ruin(host, player),
        Card::Euryale => put(&mut d, "Euryale", 1),
        Card::Rogue => {
            if let Some(f) = best_faction(host, player) {
                crate::faction::add(
                    host,
                    me,
                    &f.id,
                    -ROGUE_LOSS,
                    crate::faction::reputation::Source::Command,
                );
                tell(
                    host,
                    player,
                    tr(
                        "deck.dndclasses.rogue.done",
                        vec![crate::faction::faction_name(&f.id)],
                    ),
                    "red",
                );
            }
        }
        Card::Jester => gain_level(host, player),
        Card::Vizier => {
            let now = player
                .entity()
                .level(host)
                .and_then(|l| l.game_time(host))
                .unwrap_or(0);
            crate::items::stack::put_long(&mut d, "VizierUntil", now + VIZIER_TICKS);
            store(host, me, d.clone());
            vizier(host, player);
        }
        Card::Comet => put(&mut d, "Comet", 1),
        Card::Fates => put(&mut d, "Fates", 1),
        Card::Gem => {
            for (id, n) in [
                ("minecraft:diamond", GEM_DIAMONDS),
                ("minecraft:emerald", GEM_EMERALDS),
            ] {
                if let Some(stack) = crate::quest::host::stack(host, id, n as i32) {
                    let _ = player.drop_stack(host, stack, false);
                }
            }
        }
        Card::Talons => talons(host, player),
        Card::Idiot => {
            let loss = die(4);
            let v = d_int(&d, "IntLoss") + loss;
            put(&mut d, "IntLoss", v);
            // The sheet still holds the earlier loss; take off this one.
            let int_score =
                (crate::d20::sheet::score(host, player, Ability::Int) - loss).max(IDIOT_FLOOR);
            tell(
                host,
                player,
                tr(
                    "deck.dndclasses.idiot.done",
                    vec![lit(loss), lit(int_score)],
                ),
                "red",
            );
        }
        Card::Donjon => {
            donjon(host, player);
            outcome = Outcome::DeckEnds;
        }
        Card::Balance => balance(host, player, &mut d),
        Card::Fool => {
            lose_level(host, player);
            outcome = Outcome::ExtraDraw;
        }
    }
    if card != Card::Vizier {
        store(host, me, d);
    }
    // A wish in hand lifts a fresh curse at once.
    wish_away_curses(host, player);
    outcome
}

fn balance(host: &mut dyn ServerHost, player: PlayerRef, d: &mut Compound) {
    if d.contains_key(&"BalanceHigh".into()) {
        // A second Balance swaps them back.
        for k in ["BalanceHigh", "BalanceLow", "BalanceGap"] {
            d.remove(&k.into());
        }
        tell(
            host,
            player,
            tr("deck.dndclasses.balance.back", vec![]),
            "light_purple",
        );
        return;
    }
    let s = scores(host, player);
    let (high, low) = (highest(&s), lowest(&s));
    let gap = s[high] - s[low];
    if gap <= 0 {
        return;
    }
    crate::core::nbt::put_int(d, "BalanceHigh", high as i32);
    crate::core::nbt::put_int(d, "BalanceLow", low as i32);
    crate::core::nbt::put_int(d, "BalanceGap", gap);
    let args = vec![
        tr(&ability(high as i32).translation_key(), vec![]),
        tr(&ability(low as i32).translation_key(), vec![]),
    ];
    tell(
        host,
        player,
        tr("deck.dndclasses.balance.done", args),
        "light_purple",
    );
}

/// Every piece of wealth in the inventory and the ender chest vanishes (never a magic item).
fn ruin(host: &mut dyn ServerHost, player: PlayerRef) {
    let wealth = |host: &dyn mod_api::Host, s: &ItemStack| {
        crate::magic::corrosion::in_tag(host, s, RUIN_WEALTH) && registry::info(host, s).is_none()
    };
    let mut lost = 0;
    for (slot, stack) in inv::slots(host, player) {
        if wealth(host, &stack) {
            lost += stack.count();
            let _ = player.set_inventory_slot(host, slot, None);
        }
    }
    for (slot, stack) in player.ender_chest(host).unwrap_or_default() {
        if wealth(host, &stack) {
            lost += stack.count();
            let _ = player.set_ender_chest_slot(host, slot, None);
        }
    }
    log::info!(
        "[Deck] Ruin takes {lost} items from {}",
        player.name(host).unwrap_or_default()
    );
    tell(
        host,
        player,
        tr("deck.dndclasses.ruin.done", vec![lit(lost)]),
        "red",
    );
}

/// Every magic item carried or worn crumbles, except Legendary ones; their bonds end.
fn talons(host: &mut dyn ServerHost, player: PlayerRef) {
    let mut lost = 0;
    for (slot, stack) in inv::slots(host, player) {
        let Some(info) = registry::info(host, &stack) else {
            continue;
        };
        if info.tier == MagicTier::Legendary {
            continue;
        }
        if let Some(uuid) = data::uuid(&stack) {
            attunement::release(host, player, uuid, true);
        }
        log::info!(
            "[Deck] Talons: {}'s {} crumbles",
            player.name(host).unwrap_or_default(),
            stack.display_name_plain(host).unwrap_or_default()
        );
        let _ = player.set_inventory_slot(host, slot, None);
        lost += 1;
    }
    tell(
        host,
        player,
        tr("deck.dndclasses.talons.done", vec![lit(lost)]),
        "red",
    );
}

/// The nearest boss lair within range. TODO(horizon-api): structure searches stop at 100 chunks
/// (1600 blocks), short of the Java's 2000.
fn vizier(host: &mut dyn ServerHost, player: PlayerRef) {
    let e = player.entity();
    let (Some(level), Some(at)) = (e.level(host), e.position(host)) else {
        return;
    };
    let origin = at.map(|c| c.floor() as i32);
    let radius = (VIZIER_RANGE / 16).min(mod_api::StructureSearch::MAX_RADIUS);
    let found =
        level.find_nearest_structure(host, BOSS_LAIRS, StructureSearch::new(origin, radius));
    let name = player.name(host).unwrap_or_default();
    let Some(found) = found else {
        tell(
            host,
            player,
            tr("deck.dndclasses.vizier.none", vec![lit(VIZIER_RANGE)]),
            "gray",
        );
        log::info!("[Deck] Vizier: no boss lair within {VIZIER_RANGE} of {name}");
        return;
    };
    let pos = found.position;
    let id = found
        .structure
        .rsplit(['/', ':'])
        .next()
        .unwrap_or("lair")
        .to_owned();
    let dx = f64::from(pos[0] - origin[0]);
    let dz = f64::from(pos[2] - origin[2]);
    let distance = (dx * dx + dz * dz).sqrt().floor() as i32;
    let lair = tr(&format!("deck.dndclasses.lair.{id}"), vec![]);
    tell(
        host,
        player,
        tr(
            "deck.dndclasses.vizier.done",
            vec![lair, lit(pos[0]), lit(pos[2]), lit(distance)],
        ),
        "aqua",
    );
    log::info!(
        "[Deck] Vizier: {name} is told of {id} at {} {}",
        pos[0],
        pos[2]
    );
}

/// The Donjon: a sealed 3x3x3 cell of polished blackstone, walls 2 thick, 24 blocks down (never
/// below the world's floor + 5), with a soul lantern, 3 bread and a stone pickaxe.
fn donjon(host: &mut dyn ServerHost, player: PlayerRef) {
    let e = player.entity();
    let (Some(level), Some(at)) = (e.level(host), e.position(host)) else {
        return;
    };
    let feet = at.map(|c| c.floor() as i32);
    let bottom = level.dimension_type(host).map_or(-64, |d| d.min_y);
    let floor_y = (feet[1] - DONJON_DEPTH).max(bottom + 5);
    let centre = [feet[0], floor_y, feet[2]];
    let (Some(wall), Some(air), Some(lantern)) = (
        host.block_state_id("minecraft:polished_blackstone"),
        host.block_state_id("minecraft:air"),
        host.block_state_id("minecraft:soul_lantern"),
    ) else {
        return;
    };
    let r = DONJON_INSIDE / 2 + DONJON_WALL;
    let half = DONJON_INSIDE / 2;
    for dx in -r..=r {
        for dz in -r..=r {
            for dy in -DONJON_WALL..DONJON_INSIDE + DONJON_WALL {
                let pos = [centre[0] + dx, centre[1] + dy, centre[2] + dz];
                let Some(current) = level.block_state(host, pos) else {
                    continue;
                };
                let states = host.block_states();
                // Never through bedrock or a block entity (a chest, a spawner).
                if states.destroy_speed(current).is_some_and(|s| s < 0.0)
                    || states.has_block_entity(current) == Some(true)
                {
                    continue;
                }
                let inside =
                    dx.abs() <= half && dz.abs() <= half && (0..DONJON_INSIDE).contains(&dy);
                let _ = level.set_block(
                    host,
                    pos,
                    if inside { air } else { wall },
                    crate::items::staffs::flags(),
                );
            }
        }
    }
    let _ = level.set_block(
        host,
        [centre[0] + 1, centre[1], centre[2] + 1],
        lantern,
        crate::items::staffs::flags(),
    );
    let _ = e.stop_riding(host);
    let _ = e.teleport_to(
        host,
        [
            f64::from(centre[0]) + 0.5,
            f64::from(floor_y),
            f64::from(centre[2]) + 0.5,
        ],
        None,
    );
    let _ = e.set_fall_distance(host, 0.0);
    for (id, n) in [("minecraft:bread", 3), ("minecraft:stone_pickaxe", 1)] {
        if let Some(stack) = crate::quest::host::stack(host, id, n) {
            let _ = player.give_stack(host, stack);
        }
    }
    level.play_sound(
        host,
        "minecraft:block.iron_door.close",
        centre.map(f64::from),
        SoundSource::Players,
        1.0,
        0.5,
    );
    tell(
        host,
        player,
        tr("deck.dndclasses.donjon.done", vec![]),
        "dark_gray",
    );
    log::info!(
        "[Deck] Donjon: {} sealed in a cell at {centre:?}",
        player.name(host).unwrap_or_default()
    );
}

// ---- What lasts ----

/// Spends wishes on deck curses, one wish each, while there are both (Java `wishAwayCurses`).
pub fn wish_away_curses(host: &mut dyn ServerHost, player: PlayerRef) {
    let mut d = load(host, player.uuid());
    let before = d.clone();
    while d_int(&d, "Wishes") > 0 {
        let curse = if has_void(player) {
            "void"
        } else if d_bool(&d, "Euryale") {
            "euryale"
        } else if d.contains_key(&"BalanceHigh".into()) {
            "balance"
        } else if d_int(&d, "IntLoss") > 0 {
            "idiot"
        } else if d_int(&d, "FlamesNights") > 0 {
            "flames"
        } else {
            break;
        };
        match curse {
            "void" => {
                conditions::remove_key(
                    host,
                    Creature::player(player),
                    Condition::Paralyzed,
                    VOID_KEY,
                );
            }
            "euryale" => {
                d.remove(&"Euryale".into());
            }
            "balance" => {
                for k in ["BalanceHigh", "BalanceLow", "BalanceGap"] {
                    d.remove(&k.into());
                }
            }
            "idiot" => {
                d.remove(&"IntLoss".into());
            }
            _ => {
                d.remove(&"FlamesNights".into());
            }
        }
        let wishes = d_int(&d, "Wishes") - 1;
        crate::core::nbt::put_int(&mut d, "Wishes", wishes);
        let what = tr(&format!("deck.dndclasses.curse.{curse}"), vec![]);
        tell(
            host,
            player,
            tr("deck.dndclasses.moon.lifts", vec![what]),
            "aqua",
        );
        log::info!(
            "[Deck] {} wishes away {curse} ({wishes} wishes left)",
            player.name(host).unwrap_or_default()
        );
    }
    if d != before {
        store(host, player.uuid(), d);
    }
}

/// Moon: each wish turns the next failed d20 roll into a natural 20. True when one was spent.
/// Called by [`moon_reroll`].
pub fn spend_wish(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let mut d = load(host, player.uuid());
    let wishes = d_int(&d, "Wishes");
    if wishes <= 0 {
        return false;
    }
    crate::core::nbt::put_int(&mut d, "Wishes", wishes - 1);
    store(host, player.uuid(), d);
    tell(
        host,
        player,
        tr("deck.dndclasses.moon.answers", vec![lit(wishes - 1)]),
        "aqua",
    );
    log::info!(
        "[Deck] {} spends a Moon wish ({} left)",
        player.name(host).unwrap_or_default(),
        wishes - 1
    );
    true
}

/// Remove Curse lifts Euryale (Java `RemoveCurse.registerLifter`). True when it lifted something.
pub fn remove_curse(host: &mut dyn ServerHost, caster: PlayerRef, target: PlayerRef) -> bool {
    let mut d = load(host, target.uuid());
    let mut lifted = false;
    if d_bool(&d, "Euryale") {
        d.remove(&"Euryale".into());
        store(host, target.uuid(), d);
        tell(
            host,
            target,
            tr("deck.dndclasses.euryale.lifted", vec![]),
            "aqua",
        );
        log::info!(
            "[Deck] Remove Curse ({}) lifts Euryale from {}",
            caster.name(host).unwrap_or_default(),
            target.name(host).unwrap_or_default()
        );
        lifted = true;
    }
    if caster.uuid() != target.uuid()
        && conditions::remove_key(
            host,
            Creature::player(target),
            Condition::Paralyzed,
            VOID_KEY,
        )
    {
        tell(
            host,
            target,
            tr("deck.dndclasses.void.lifted", vec![]),
            "aqua",
        );
        log::info!(
            "[Deck] Remove Curse ({}) frees {}'s soul",
            caster.name(host).unwrap_or_default(),
            target.name(host).unwrap_or_default()
        );
        lifted = true;
    }
    lifted
}

/// Whether the Void holds the player's soul (Java `hasVoid`).
fn has_void(player: PlayerRef) -> bool {
    conditions::all(Creature::player(player))
        .iter()
        .any(|i| i.condition == Condition::Paralyzed && i.key == VOID_KEY)
}

/// Lifts every deck curse (`/dndmagic deck <player> clear`).
pub fn clear(host: &mut dyn ServerHost, player: PlayerRef) {
    store(host, player.uuid(), Compound::new());
    conditions::remove_key(
        host,
        Creature::player(player),
        Condition::Paralyzed,
        VOID_KEY,
    );
}

/// `living_death`: Fates leaves the player on 1 HP once (before the Downed rules and the locket).
/// True when it saved them.
pub fn fates(host: &mut dyn ServerHost, player: PlayerRef, damage_type: &str) -> bool {
    let e = player.entity();
    if creative(host, player)
        || e.spectator(host) == Some(true)
        || damage_type == "minecraft:out_of_world"
    {
        return false;
    }
    let mut d = load(host, player.uuid());
    if !d_bool(&d, "Fates") {
        return false;
    }
    d.remove(&"Fates".into());
    store(host, player.uuid(), d);
    let Some(living) = host.living(e) else {
        return false;
    };
    let _ = living.set_health(host, 1.0);
    if let Some(key) = host.effect_key("minecraft:resistance") {
        living.add_effect(
            host,
            &ActiveEffect::new(key, FATES_RESISTANCE_TICKS, 4, false, true, true),
        );
    }
    if let (Some(level), Some(at), Some(enchant)) = (
        e.level(host),
        e.position(host),
        crate::magic::ENCHANT.get().copied(),
    ) {
        level.send_particles(
            host,
            &ParticleOptions::simple(enchant),
            None,
            [at[0], at[1] + 0.9, at[2]],
            [0.4, 0.8, 0.4],
            0.5,
            40,
        );
        level.play_sound(
            host,
            "minecraft:block.amethyst_cluster.break",
            at,
            SoundSource::Players,
            1.0,
            0.7,
        );
    }
    tell(
        host,
        player,
        tr("deck.dndclasses.fates.saved", vec![]),
        "light_purple",
    );
    log::info!(
        "[Deck] Fates spares {}",
        player.name(host).unwrap_or_default()
    );
    true
}

/// Comet: the next boss that dies in a fight you're in gives a level's worth of class XP.
fn comet(host: &mut dyn ServerHost, boss: mod_api::EntityRef, players: &[PlayerRef]) {
    for player in players {
        let mut d = load(host, player.uuid());
        if !d_bool(&d, "Comet") {
            continue;
        }
        d.remove(&"Comet".into());
        store(host, player.uuid(), d);
        let xp = level_xp(host, *player);
        crate::systems::progression::add_xp(host, *player, xp);
        tell(
            host,
            *player,
            tr("deck.dndclasses.comet.done", vec![lit(xp)]),
            "gold",
        );
        log::info!(
            "[Deck] Comet: {} gets {xp} class XP for {}",
            player.name(host).unwrap_or_default(),
            boss.name(host).unwrap_or_default()
        );
    }
}

/// Every 100 ticks at night: the Flames' blazes hunt their player, once a night for 3 nights.
pub fn server_tick_end(host: &mut dyn ServerHost) {
    let Some(overworld) = host.level("minecraft:overworld") else {
        return;
    };
    if overworld.game_time(host).unwrap_or(1) % 100 != 0 {
        return;
    }
    let day_time = overworld.day_time(host).unwrap_or(0);
    let tod = day_time.rem_euclid(24000);
    if !(13000..23000).contains(&tod) {
        return;
    }
    let night = day_time / 24000;
    for player in host.players().server_players() {
        let e = player.entity();
        if e.level(host) != Some(overworld)
            || e.spectator(host) == Some(true)
            || creative(host, player)
        {
            continue;
        }
        let mut d = load(host, player.uuid());
        let nights = d_int(&d, "FlamesNights");
        let tonight =
            d.contains_key(&"FlamesLastNight".into()) && d_long(&d, "FlamesLastNight") == night;
        if nights <= 0 || tonight {
            continue;
        }
        let spawned = spawn_blazes(host, player);
        if spawned == 0 {
            continue;
        }
        crate::items::stack::put_long(&mut d, "FlamesLastNight", night);
        crate::core::nbt::put_int(&mut d, "FlamesNights", nights - 1);
        store(host, player.uuid(), d);
        tell(
            host,
            player,
            tr("deck.dndclasses.flames.blazes", vec![]),
            "red",
        );
        log::info!(
            "[Deck] Flames: {spawned} blazes hunt {} ({} nights left)",
            player.name(host).unwrap_or_default(),
            nights - 1
        );
    }
}

fn spawn_blazes(host: &mut dyn ServerHost, player: PlayerRef) -> i32 {
    let e = player.entity();
    let (Some(level), Some(at)) = (e.level(host), e.position(host)) else {
        return 0;
    };
    let air = |host: &dyn mod_api::Host, p: [i32; 3]| {
        level
            .block_state(host, p)
            .and_then(|s| host.block_state_string(s))
            .is_some_and(|s| s.ends_with(":air"))
    };
    let mut spawned = 0;
    for _ in 0..40 {
        if spawned >= FLAMES_BLAZES {
            break;
        }
        let angle = f64::from(die(3600)) / 3600.0 * std::f64::consts::TAU;
        let dist = 8.0 + f64::from(die(800)) / 100.0;
        let x = (at[0] + angle.cos() * dist).floor() as i32;
        let z = (at[2] + angle.sin() * dist).floor() as i32;
        let base = at[1].floor() as i32;
        let spot = (-6..=4).rev().map(|dy| [x, base + dy, z]).find(|p| {
            let below = [p[0], p[1] - 1, p[2]];
            let solid = level
                .block_state(host, below)
                .is_some_and(|s| host.block_states().is_solid_render(s) == Some(true));
            solid && air(host, *p) && air(host, [p[0], p[1] + 1, p[2]])
        });
        let Some(spot) = spot else { continue };
        let pos = [
            f64::from(spot[0]) + 0.5,
            f64::from(spot[1]),
            f64::from(spot[2]) + 0.5,
        ];
        if let Some(blaze) =
            level.spawn_mob(host, "minecraft:blaze", pos, mod_api::SpawnReason::Event)
        {
            if let Some(mob) = host.mob(blaze) {
                let target = host.living(e);
                let _ = mob.set_target(host, target);
            }
            spawned += 1;
        }
    }
    spawned
}

pub struct Deck;

#[mod_api::horizon_part]
impl ItemPart for Deck {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.player)?;
        if !ready(host, player, event.stack) {
            return Some(InteractionResult::Fail);
        }
        let slot = if event.hand == mod_api::Hand::Main {
            player.selected_slot(host).unwrap_or(0) as u32
        } else {
            40
        };
        let mut deck = event.stack.clone();
        deal(&mut deck);
        if player.entity().is_crouching(host) == Some(true) {
            if int(&deck, "Drawn") > 0 {
                say(
                    host,
                    player,
                    "item.dndclasses.deck_of_many_things.declared_already",
                    vec![lit(int(&deck, "Declared"))],
                    "gray",
                );
                inv::write(host, player, slot, deck);
                return Some(InteractionResult::Fail);
            }
            let declared = int(&deck, "Declared") % MAX_DECLARED + 1;
            data::edit(&mut deck, |c| {
                crate::core::nbt::put_int(c, "Declared", declared)
            });
            inv::write(host, player, slot, deck);
            say(
                host,
                player,
                "item.dndclasses.deck_of_many_things.declare",
                vec![lit(declared)],
                "light_purple",
            );
            let e = player.entity();
            if let (Some(level), Some(at)) = (e.level(host), e.position(host)) {
                level.play_sound(
                    host,
                    "minecraft:item.book.page_turn",
                    at,
                    SoundSource::Players,
                    0.8,
                    1.4,
                );
            }
            return Some(InteractionResult::Success);
        }
        let group = host.item_cooldown_group(event.stack);
        player.set_item_cooldown(host, &group, DRAW_COOLDOWN);
        draw(host, player, slot, deck, false);
        Some(InteractionResult::Success)
    }

    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        if !data::is_identified(event.stack) {
            return;
        }
        let size = cards(event.stack).map_or(0, |c| c.len());
        if size > 0 {
            event.lines.push((
                colored(
                    tr("item.dndclasses.deck_of_many_things.size", vec![lit(size)]),
                    "gray",
                ),
                u32::MAX,
            ));
        }
        let (declared, drawn) = (int(event.stack, "Declared"), int(event.stack, "Drawn"));
        if declared > 0 {
            let line = tr(
                "item.dndclasses.deck_of_many_things.will_draw",
                vec![lit(declared), lit(drawn)],
            );
            event.lines.push((colored(line, "light_purple"), u32::MAX));
        }
        event.lines.push((
            colored(
                tr("item.dndclasses.deck_of_many_things.tooltip", vec![]),
                "gray",
            ),
            u32::MAX,
        ));
    }
}

/// Once a second for each deck carried: deal it once identified, and draw the cards left undrawn
/// too long (Java `inventoryTick`).
pub fn second_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    let now = player
        .entity()
        .level(host)
        .and_then(|l| l.game_time(host))
        .unwrap_or(0);
    for (slot, mut stack) in inv::slots(host, player) {
        if !crate::items::stack::is(host, &stack, DECK) {
            continue;
        }
        if cards(&stack).is_none() {
            if data::is_identified(&stack) && deal(&mut stack) {
                inv::write(host, player, slot, stack);
            }
            continue;
        }
        let drawn = int(&stack, "Drawn");
        let first = crate::items::stack::get_long(&get_c(&stack), "FirstDrawAt").unwrap_or(now);
        if drawn > 0 && drawn < int(&stack, "Declared") && now - first >= AUTO_DRAW_TICKS {
            say(
                host,
                player,
                "item.dndclasses.deck_of_many_things.fly",
                vec![],
                "light_purple",
            );
            draw(host, player, slot, stack, true);
        }
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let _ = PARTICLES.set([
        r.particle_key("minecraft:end_rod"),
        r.particle_key("minecraft:enchant"),
    ]);
    let key = r.item_key(DECK);
    r.item_part(key, Deck);
    crate::entities::boss::register_death_listener(comet);
    crate::d20::sheet::register("dndclasses:magic/deck_of_many_things", true, contribute);
    crate::d20::dice::register_reroll(moon_reroll);
    crate::magic::remove_curse::register_lifter(remove_curse);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_small_deck_is_the_first_thirteen() {
        assert_eq!(Card::ALL.len(), 22);
        assert_eq!(Card::ALL[Card::SMALL_DECK - 1], Card::Jester);
        assert_eq!(Card::by_id("donjon"), Some(Card::Donjon));
        assert!(Card::Fool.leaves_deck() && Card::Jester.leaves_deck() && !Card::Sun.leaves_deck());
        assert!(Card::Skull.bad() && !Card::Gem.bad());
    }

    #[test]
    fn highest_and_lowest_take_the_first_of_equals() {
        assert_eq!(highest(&[10, 14, 14, 8, 8, 12]), 1);
        assert_eq!(lowest(&[10, 14, 14, 8, 8, 12]), 3);
    }
}
