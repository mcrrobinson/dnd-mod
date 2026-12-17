//! The settlement merchants' trades (Java `NpcMerchant`, `NpcTrades`, `KinStock`, `KinStockOffers`, `KinPrices`,
//! `RacialBannerOffers` and the trade tables `ElfTrades`, `TinkerTrades`, `TieflingTrades`, `DragonbornTrades`,
//! `DuergarTrades`, `UnderdarkBuildingStock`): the elf Fletcher and Speaker, the Tiefling Pactbroker, the Gnome
//! Tinker, the Dragonborn Elder, the Duergar Factor, the Orc Quartermaster and the innkeeper (Java
//! `InnkeeperEntity`, `InnkeeperTrades`, `OrcTrades`).
//!
//! Every merchant is a `wandering_trader` template, so its offers are the trader's own (saved with it). The first
//! time anyone is served, the template's random offers are swapped for the merchant's base table (and its racial
//! banner pattern). Each click that opens the trade screen then rebuilds what follows the base offers for that
//! customer: the kin stock for the home race, the tier- and class-gated stocks, and the Pactbroker's once-ever
//! bargains. It also sets every offer's special price to the customer's reputation delta plus the 25% kin discount.
//! The stocks' uses are kept in the NPC's saved data between customers. Offers restock each morning, when the
//! Speaker also swaps her book.

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, EntityRef, Hand, Holder, InteractionResult,
    ItemCost, ItemStack, MerchantOffer, MerchantRef, PlayerRef, ServerHost, StructureSearch, Tag,
    Text,
};

use super::folk::{self, BRAINS, SAVED};
use super::{dragonborn, duergar, elves, orcs, tieflings};
use crate::core::DndClass;
use crate::entities::common as c;
use crate::faction::ReputationTier;
use crate::faction::effects as tiers;
use crate::quest::util::{Color, TextExt};
use crate::tavern::{self, innkeeper as inn, rooms};

/// `NpcTrades.MAX_USES`, `MERCHANT_XP` and `PRICE_MULTIPLIER`.
pub const MAX_USES: i32 = 12;
pub const MERCHANT_XP: i32 = 2;
pub const PRICE_MULTIPLIER: f32 = 0.05;
/// `KinPrices.DISCOUNT`.
pub const KIN_DISCOUNT: f32 = 0.25;
/// `RacialBannerOffers.PRICE`.
pub const BANNER_PRICE: i32 = 3;
/// `NpcMerchant.RESTOCK_CHECK_TICKS`.
const RESTOCK_CHECK_TICKS: i64 = 100;
/// The Speaker's daily enchanted book is offer number 1 (`ElfTrades.BOOK_OFFER`).
const BOOK_OFFER: u32 = 1;
/// `locateStructure` radius for the explorer maps.
const MAP_RADIUS: i32 = 100;
/// The structure tags the explorer maps lead to (`ElfTrades.MAP_TARGETS`, `DragonbornTrades.DRAGON_LAIR_MAPS` and
/// `FROST_LAIR_MAPS`).
const SPEAKER_MAP_STRUCTURES: &str = "#dndclasses:elf_speaker_maps";
const DRAGON_LAIR_STRUCTURES: &str = "#dndclasses:dragon_temple_maps/dragon_lair";
const FROST_LAIR_STRUCTURES: &str = "#dndclasses:dragon_temple_maps/frost_lair";

// The saved keys (in the folk's `settlement_npc` compound).
const BASE: &str = "MerchantBase";
const LAST_RESTOCK: &str = "LastRestockDay";
const SHOWN: &str = "MerchantShown";
const STOCK_USES: &str = "StockUses";
const WARLOCK_PIECE: &str = "WarlockPiece";

/// The merchants.
pub const MERCHANTS: [&str; 8] = [
    elves::FLETCHER,
    elves::SPEAKER,
    tieflings::PACTBROKER,
    folk::GNOME_TINKER,
    dragonborn::ELDER,
    duergar::FACTOR,
    orcs::QUARTERMASTER,
    tavern::INNKEEPER,
];

pub fn is_merchant(kind: &str) -> bool {
    MERCHANTS.contains(&kind)
}

/// The refusal message (`entity.dndclasses.<id>.refuses`, given the NPC's name).
fn refusal_key(kind: &str) -> &'static str {
    match kind {
        tieflings::PACTBROKER => "entity.dndclasses.tiefling_pactbroker.refuses",
        folk::GNOME_TINKER => "entity.dndclasses.gnome_tinker.refuses",
        dragonborn::ELDER => "entity.dndclasses.dragonborn_elder.refuses",
        duergar::FACTOR => "entity.dndclasses.duergar_factor.refuses",
        orcs::QUARTERMASTER => "entity.dndclasses.orc_quartermaster.refuses",
        tavern::INNKEEPER => "entity.dndclasses.innkeeper.refuses",
        _ => "entity.dndclasses.elf_merchant.refuses",
    }
}

/// `RacialBannerOffers.SOLD_BY`: the banner pattern item each sells (the Factor has none).
fn banner(kind: &str) -> Option<&'static str> {
    match kind {
        elves::SPEAKER => Some("dndclasses:sylvan_leaf_banner_pattern"),
        dragonborn::ELDER => Some("dndclasses:three_breaths_banner_pattern"),
        tieflings::PACTBROKER => Some("dndclasses:infernal_pact_banner_pattern"),
        folk::GNOME_TINKER => Some("dndclasses:gnome_cog_banner_pattern"),
        orcs::QUARTERMASTER => Some("dndclasses:bloodtusk_banner_pattern"),
        tavern::INNKEEPER => Some("dndclasses:green_dragon_banner_pattern"),
        _ => None,
    }
}

/// `NpcMerchant.sounds`: the busy and refusal sounds (the Factor's busy one is a vindicator's hurt, the
/// Quartermaster's both a piglin brute's anger).
fn busy_sound(kind: &str) -> &'static str {
    match kind {
        duergar::FACTOR => "minecraft:entity.vindicator.hurt",
        orcs::QUARTERMASTER => "minecraft:entity.piglin_brute.angry",
        _ => "minecraft:entity.villager.no",
    }
}

fn refuse_sound(kind: &str) -> &'static str {
    match kind {
        orcs::QUARTERMASTER => "minecraft:entity.piglin_brute.angry",
        _ => "minecraft:entity.villager.no",
    }
}

/// `getSoundPitch`: the race's voice for the settlement folk, an orc's low one, else a villager's.
fn pitch(kind: &str) -> f32 {
    let base = 1.0 + (c::rand_f32() - c::rand_f32()) * 0.2;
    match folk::kind_of(kind) {
        Some(k) => base * k.race.pitch(),
        None if kind == orcs::QUARTERMASTER => base * 0.8,
        None => base,
    }
}

// ---- Who sees what ----

/// A `KinStock`'s audience.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Audience {
    /// `KinStock.isKin`: the home race of the merchant's settlement.
    Kin,
    /// At least this standing with the merchant's faction.
    Tier(ReputationTier),
    /// `TieflingTrades.isWarlock` / `isAlchemist`.
    Class(DndClass),
}

/// One `KinStock`: its saved key and audience.
struct Stock {
    key: &'static str,
    audience: Audience,
}

const KIN: Stock = Stock {
    key: "KinOffers",
    audience: Audience::Kin,
};
const FRIENDLY: Stock = Stock {
    key: "FriendlyOffers",
    audience: Audience::Tier(ReputationTier::Friendly),
};
const HONORED: Stock = Stock {
    key: "HonoredOffers",
    audience: Audience::Tier(ReputationTier::Honored),
};
const WARLOCK: Stock = Stock {
    key: "WarlockOffers",
    audience: Audience::Class(DndClass::Warlock),
};
const ALCHEMIST: Stock = Stock {
    key: "AlchemistOffers",
    audience: Audience::Class(DndClass::Alchemist),
};

/// Each merchant's stocks, in the order they're shown.
fn stocks(kind: &str) -> &'static [Stock] {
    match kind {
        elves::SPEAKER | dragonborn::ELDER => &[KIN],
        folk::GNOME_TINKER => &[KIN, FRIENDLY],
        tieflings::PACTBROKER => &[KIN, WARLOCK, ALCHEMIST],
        duergar::FACTOR => &[FRIENDLY, HONORED],
        orcs::QUARTERMASTER => &[KIN],
        // `TierEffects.innkeeperFavours`: the Honored round.
        tavern::INNKEEPER => &[KIN, HONORED],
        _ => &[],
    }
}

/// The settlement home of the merchant's race (Java `RacialHomes.homeOfMember`).
fn home(kind: &str) -> Option<&'static crate::world::homes::Home> {
    use crate::faction::model::ids;
    let faction = match kind {
        orcs::QUARTERMASTER => ids::BLOODTUSK_HORDE,
        tavern::INNKEEPER => ids::HOBBITS,
        _ => folk::kind_of(kind)?.race.faction(),
    };
    crate::world::homes::home_of_faction(faction)
}

/// `NpcMerchant.serves`: the Quartermaster serves only Half-Orcs (`OrcQuartermasterEntity.servesPlayer`).
fn serves(host: &mut dyn ServerHost, me: EntityRef, player: PlayerRef, kind: &str) -> bool {
    kind != orcs::QUARTERMASTER || orcs::serves(host, me, player)
}

/// `KinStock.isKin`: the customer is of the home race (kin prices are the same set, `KinPrices.isKin`).
fn is_kin(host: &mut dyn ServerHost, player: PlayerRef, kind: &str) -> bool {
    let race = crate::systems::lifecycle::active_race_of(host, player);
    home(kind).is_some_and(|h| h.gives_kin_prices(race.id()))
}

fn shown_to(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    kind: &str,
    tier: ReputationTier,
    a: Audience,
) -> bool {
    match a {
        Audience::Kin => is_kin(host, player, kind),
        Audience::Tier(t) => tier.at_least(t),
        Audience::Class(class) => crate::classes::common::class_of(host, player.uuid()) == class,
    }
}

// ---- Offers ----

fn stack(host: &dyn mod_api::Host, id: &str, count: u32) -> Option<ItemStack> {
    let mut s = folk::item(host, id)?;
    s.set_count(count).ok()?;
    Some(s)
}

/// A stack from SNBT, with `components` (an SNBT compound body).
fn with_components(host: &mut dyn ServerHost, id: &str, components: &str) -> Option<ItemStack> {
    host.item_from_snbt(&format!(
        "{{id:\"{id}\",count:1,components:{{{components}}}}}"
    ))
}

fn named(host: &mut dyn ServerHost, mut s: ItemStack, name: Text) -> ItemStack {
    let _ = s.set_display(host, Some(&name), &[]);
    s
}

/// `NpcTrades.offer`: `price` emeralds for `sold`.
fn offer(
    host: &dyn mod_api::Host,
    price: i32,
    sold: Option<ItemStack>,
    max_uses: i32,
    xp: i32,
) -> Option<MerchantOffer> {
    let cost = stack(host, "minecraft:emerald", price as u32)?;
    Some(MerchantOffer::new(
        ItemCost::new(cost),
        None,
        sold?,
        max_uses,
        xp,
        PRICE_MULTIPLIER,
    ))
}

/// `NpcTrades.sell`: 12 uses, 2 xp.
fn sell(host: &dyn mod_api::Host, price: i32, sold: Option<ItemStack>) -> Option<MerchantOffer> {
    offer(host, price, sold, MAX_USES, MERCHANT_XP)
}

/// `count` of `id` for `price` emeralds.
fn sell_id(host: &dyn mod_api::Host, price: i32, id: &str, count: u32) -> Option<MerchantOffer> {
    sell(host, price, stack(host, id, count))
}

/// `NpcTrades.buy`: `emeralds` for `count` of `id`.
fn buy(host: &dyn mod_api::Host, id: &str, count: u32, emeralds: u32) -> Option<MerchantOffer> {
    let goods = stack(host, id, count)?;
    let pay = stack(host, "minecraft:emerald", emeralds)?;
    Some(MerchantOffer::new(
        ItemCost::new(goods),
        None,
        pay,
        MAX_USES,
        MERCHANT_XP,
        PRICE_MULTIPLIER,
    ))
}

fn book(host: &mut dyn ServerHost, enchantment: &str, level: i32) -> Option<ItemStack> {
    with_components(
        host,
        "minecraft:enchanted_book",
        &format!("\"minecraft:stored_enchantments\":{{\"{enchantment}\":{level}}}"),
    )
}

fn potion(host: &mut dyn ServerHost, id: &str, potion: &str, count: u32) -> Option<ItemStack> {
    let mut s = with_components(
        host,
        id,
        &format!("\"minecraft:potion_contents\":{{potion:\"{potion}\"}}"),
    )?;
    s.set_count(count).ok()?;
    Some(s)
}

/// `Moonwell.moonwater`: Regeneration II for 20 s and Night Vision for 2 min, moon-pale.
pub(crate) fn moonwater(host: &mut dyn ServerHost) -> Option<ItemStack> {
    let s = with_components(
        host,
        "minecraft:potion",
        "\"minecraft:potion_contents\":{custom_color:13033983,custom_effects:[\
         {id:\"minecraft:regeneration\",duration:400,amplifier:1b},\
         {id:\"minecraft:night_vision\",duration:2400,amplifier:0b}]}",
    )?;
    Some(named(
        host,
        s,
        Text::translate("item.dndclasses.moonwater", vec![]).not_italic(),
    ))
}

/// `GnomishRepeaterItem.create`: Quick Charge III and Multishot.
fn gnomish_repeater(host: &mut dyn ServerHost) -> Option<ItemStack> {
    with_components(
        host,
        "dndclasses:gnomish_repeater",
        "\"minecraft:enchantments\":{\"minecraft:quick_charge\":3,\"minecraft:multishot\":1}",
    )
}

/// `DuergarTrades.warPick`: an iron pickaxe with Efficiency II and Sharpness I, named.
fn war_pick(host: &mut dyn ServerHost) -> Option<ItemStack> {
    let s = with_components(
        host,
        "minecraft:iron_pickaxe",
        "\"minecraft:enchantments\":{\"minecraft:efficiency\":2,\"minecraft:sharpness\":1}",
    )?;
    let name = Text::translate("item.dndclasses.duergar_war_pick", vec![])
        .not_italic()
        .color(Color::Gray);
    Some(named(host, s, name))
}

/// The enchantments a random book may carry (no treasure, all random-selectable), with their top levels.
const BOOK_POOL: [(&str, i32); 35] = [
    ("minecraft:protection", 4),
    ("minecraft:fire_protection", 4),
    ("minecraft:feather_falling", 4),
    ("minecraft:blast_protection", 4),
    ("minecraft:projectile_protection", 4),
    ("minecraft:respiration", 3),
    ("minecraft:aqua_affinity", 1),
    ("minecraft:thorns", 3),
    ("minecraft:depth_strider", 3),
    ("minecraft:sharpness", 5),
    ("minecraft:smite", 5),
    ("minecraft:bane_of_arthropods", 5),
    ("minecraft:knockback", 2),
    ("minecraft:fire_aspect", 2),
    ("minecraft:looting", 3),
    ("minecraft:sweeping_edge", 3),
    ("minecraft:efficiency", 5),
    ("minecraft:silk_touch", 1),
    ("minecraft:unbreaking", 3),
    ("minecraft:fortune", 3),
    ("minecraft:power", 5),
    ("minecraft:punch", 2),
    ("minecraft:flame", 1),
    ("minecraft:infinity", 1),
    ("minecraft:luck_of_the_sea", 3),
    ("minecraft:lure", 3),
    ("minecraft:loyalty", 3),
    ("minecraft:impaling", 5),
    ("minecraft:riptide", 3),
    ("minecraft:channeling", 1),
    ("minecraft:multishot", 1),
    ("minecraft:quick_charge", 3),
    ("minecraft:piercing", 4),
    ("minecraft:density", 5),
    ("minecraft:breach", 4),
];

/// The book's price: 12-16 emeralds plus 2 a level, at most 20.
pub fn book_price(roll: i32, level: i32) -> i32 {
    20.min(12 + roll + level * 2)
}

/// `ElfTrades.dailyBook`: one random enchanted book for 12-20 emeralds.
// TODO(horizon-api): no server-side enchantment registry read (`enchantments()` is client-only), so the pool is
// the vanilla non-treasure list rather than every registered, random-selectable enchantment.
fn daily_book(host: &mut dyn ServerHost) -> Option<MerchantOffer> {
    let (id, max) = BOOK_POOL[c::rand_int(BOOK_POOL.len() as i32) as usize];
    let level = 1 + c::rand_int(max);
    let b = book(host, id, level);
    sell(host, book_price(c::rand_int(5), level), b)
}

/// An explorer map to the nearest structure of `tag` from the merchant, or None if there's none in range.
// TODO(horizon-api): no map decorations or exploration fill (see GAPS.md "Explorer maps"): a plain filled map
// centred on the target, named.
fn explorer_map(
    host: &mut dyn ServerHost,
    me: EntityRef,
    tag: &str,
    name: &str,
) -> Option<ItemStack> {
    let level = me.level(host)?;
    let from = me.block_position(host)?;
    let found = level.find_nearest_structure(host, tag, StructureSearch::new(from, MAP_RADIUS))?;
    let [x, _, z] = found.position;
    let id = level.new_map(host, [x, z], 2, &[])?;
    let s = host.item_from_snbt(&format!(
        "{{id:\"minecraft:filled_map\",count:1,components:{{\"minecraft:map_id\":{id}}}}}"
    ))?;
    Some(named(host, s, Text::translate(name, vec![]).not_italic()))
}

/// A `tavern::innkeeper` offer.
fn inn_offer(host: &dyn mod_api::Host, offer: inn::Offer) -> Option<MerchantOffer> {
    match offer {
        inn::Offer::Sell {
            emeralds,
            item,
            count,
        } => sell_id(host, emeralds, item, count as u32),
        inn::Offer::Buy { item, count } => buy(host, item, count as u32, 1),
    }
}

/// `EnchantmentHelper.enchant(random, iron axe, 15, false)`.
fn enchanted_axe(host: &mut dyn ServerHost, me: EntityRef) -> Option<ItemStack> {
    let axe = stack(host, "minecraft:iron_axe", 1)?;
    let level = me.level(host)?;
    let pool = mod_api::Identifier::parse("minecraft:in_enchanting_table").ok()?;
    let rolled = mod_api::ItemResource::of(&axe).enchant_randomly(host, level, 15, &pool);
    match rolled {
        Ok(Some(enchanted)) => enchanted.to_stack(1).or(Some(axe)),
        _ => Some(axe),
    }
}

/// The base table of `kind` (Java `ElfTrades.fletcher`/`speaker`, `TinkerTrades.tinker`,
/// `TieflingTrades.pactbroker`, `DragonbornTrades.elder`, `DuergarTrades.factor`), then the banner pattern.
fn base_offers(host: &mut dyn ServerHost, me: EntityRef, kind: &str) -> Vec<MerchantOffer> {
    let mut o: Vec<Option<MerchantOffer>> = Vec::new();
    match kind {
        elves::FLETCHER => {
            o.push(sell_id(host, 1, "minecraft:arrow", 16));
            let slow = potion(host, "minecraft:tipped_arrow", "minecraft:slowness", 4);
            o.push(sell(host, 2, slow));
            let poison = potion(host, "minecraft:tipped_arrow", "minecraft:poison", 4);
            o.push(sell(host, 2, poison));
            let power = 1 + c::rand_int(2);
            let bow = with_components(
                host,
                "minecraft:bow",
                &format!("\"minecraft:enchantments\":{{\"minecraft:power\":{power}}}"),
            );
            o.push(sell(host, 6, bow));
            let b = book(host, "minecraft:power", 3);
            o.push(sell(host, 14, b));
            o.push(sell_id(host, 16, "dndclasses:elven_longbow", 1));
            o.push(sell_id(host, 4, "dndclasses:heartwood_log", 8));
            o.push(buy(host, "minecraft:stick", 32, 1));
            o.push(buy(host, "minecraft:feather", 12, 1));
            o.push(buy(host, "minecraft:string", 14, 1));
        }
        elves::SPEAKER => {
            let water = moonwater(host);
            o.push(sell(host, 3, water));
            o.push(daily_book(host));
            o.push(sell_id(host, 1, "minecraft:glow_berries", 1));
            if let Some(map) = explorer_map(
                host,
                me,
                SPEAKER_MAP_STRUCTURES,
                "item.dndclasses.elf_lair_map",
            ) {
                o.push(sell(host, 14, Some(map)));
            }
            o.push(sell_id(host, 3, "dndclasses:moonstone_bricks", 8));
        }
        folk::GNOME_TINKER => {
            for (price, id, count) in [
                (4, "minecraft:spyglass", 1),
                (4, "minecraft:clock", 1),
                (3, "minecraft:compass", 1),
                (1, "minecraft:redstone", 8),
                (2, "minecraft:repeater", 2),
                (3, "minecraft:comparator", 1),
                (3, "minecraft:observer", 1),
                (2, "minecraft:piston", 1),
                (3, "minecraft:sticky_piston", 1),
                (2, "minecraft:redstone_lamp", 2),
                (3, "minecraft:hopper", 1),
                (2, "dndclasses:riveted_brass", 8),
                (2, "dndclasses:gnomish_bricks", 16),
                (3, "dndclasses:cogwork_panel", 4),
            ] {
                o.push(sell_id(host, price, id, count));
            }
            for (id, count) in [
                ("minecraft:copper_ingot", 10),
                ("minecraft:amethyst_shard", 6),
                ("minecraft:iron_ingot", 3),
                ("minecraft:redstone", 12),
                ("dndclasses:kobold_trinket", 1),
            ] {
                o.push(buy(host, id, count, 1));
            }
        }
        tieflings::PACTBROKER => {
            o.push(sell_id(host, 1, "minecraft:blaze_rod", 2));
            o.push(sell_id(host, 3, "minecraft:ghast_tear", 1));
            o.push(sell_id(host, 2, "minecraft:magma_cream", 4));
            let fire = potion(host, "minecraft:potion", "minecraft:fire_resistance", 1);
            o.push(sell(host, 4, fire));
            let scrap = stack(host, "minecraft:netherite_scrap", 1);
            o.push(offer(host, 24, scrap, 1, MERCHANT_XP * 5));
            o.push(buy(host, "minecraft:quartz", 20, 1));
            o.push(buy(host, "minecraft:nether_wart", 22, 1));
            o.push(buy(host, "minecraft:gold_ingot", 3, 1));
            o.push(buy(host, "minecraft:crying_obsidian", 2, 1));
            o.push(sell_id(host, 1, "dndclasses:brimstone", 16));
            o.push(sell_id(host, 1, "dndclasses:brimstone_bricks", 8));
        }
        dragonborn::ELDER => {
            let smite = book(host, "dndclasses:smite_dragons", 3);
            o.push(sell(host, 18, smite));
            let fire = potion(
                host,
                "minecraft:potion",
                "minecraft:long_fire_resistance",
                1,
            );
            o.push(sell(host, 4, fire));
            for (tag, name) in [
                (
                    DRAGON_LAIR_STRUCTURES,
                    "item.dndclasses.temple_dragon_lair_map",
                ),
                (
                    FROST_LAIR_STRUCTURES,
                    "item.dndclasses.temple_frost_lair_map",
                ),
            ] {
                if let Some(map) = explorer_map(host, me, tag, name) {
                    o.push(sell(host, 12, Some(map)));
                }
            }
            for (id, count, emeralds) in [
                ("minecraft:phantom_membrane", 4, 3),
                ("minecraft:magma_cream", 6, 4),
                ("minecraft:blaze_powder", 8, 4),
                ("minecraft:blue_ice", 2, 5),
                ("minecraft:copper_block", 2, 3),
                ("minecraft:netherite_scrap", 1, 8),
                ("dndclasses:ancient_red_scale", 1, 8),
            ] {
                o.push(buy(host, id, count, emeralds));
            }
            for id in [
                "dndclasses:ember_dragonscale_tiles",
                "dndclasses:frost_dragonscale_tiles",
                "dndclasses:storm_dragonscale_tiles",
            ] {
                o.push(sell_id(host, 3, id, 16));
            }
        }
        duergar::FACTOR => {
            o.push(sell_id(host, 3, "dndclasses:zurkhwood_planks", 16));
            o.push(sell_id(host, 4, "dndclasses:faerzress_stone", 8));
            o.push(buy(host, "minecraft:gold_ingot", 4, 1));
            o.push(buy(host, "minecraft:raw_iron", 12, 1));
            // `UnderdarkBuildingStock.always` and `DuergarTrades.LATER_STOCK`.
            o.push(sell_id(host, 4, "dndclasses:basalt_forge_bricks", 16));
            o.push(sell_id(host, 8, "dndclasses:duergar_steel_ingot", 1));
            o.push(buy(host, "dndclasses:darklake_pearl", 1, 8));
            o.push(buy(host, "dndclasses:spidersilk", 8, 2));
        }
        orcs::QUARTERMASTER => {
            o.push(sell_id(host, 2, "dndclasses:grog", 1));
            o.push(sell_id(host, 14, "dndclasses:orcish_greataxe", 1));
            o.push(sell_id(host, 6, "minecraft:saddle", 1));
            let axe = enchanted_axe(host, me);
            o.push(sell(host, 8, axe));
            o.push(sell_id(host, 3, "dndclasses:tanned_hide", 8));
            for (id, count, emeralds) in [
                ("minecraft:rotten_flesh", 32, 1),
                ("minecraft:bone", 16, 1),
                ("minecraft:leather", 8, 1),
                ("minecraft:iron_ingot", 4, 1),
                ("dndclasses:goblin_war_token", 3, 2),
            ] {
                o.push(buy(host, id, count, emeralds));
            }
        }
        tavern::INNKEEPER => {
            // `InnkeeperTrades.create` and `addMissing`: the standing stock, a room, thatch.
            for offer in inn::TRADES
                .iter()
                .chain([&inn::ROOM_OFFER, &inn::THATCH_OFFER])
            {
                o.push(inn_offer(host, *offer));
            }
        }
        _ => {}
    }
    if let Some(id) = banner(kind) {
        o.push(sell_id(host, BANNER_PRICE, id, 1));
    }
    o.into_iter().flatten().collect()
}

/// `KinStock`'s offers for `key` (Java `KinStockOffers`, `TinkerTrades.friendly`, `TieflingTrades.warlock` and
/// `alchemist`, `DuergarTrades.friendly` and `honored`).
fn stock_offers(
    host: &mut dyn ServerHost,
    kind: &str,
    key: &str,
    saved: &mut Compound,
) -> Vec<MerchantOffer> {
    let mut o: Vec<Option<MerchantOffer>> = Vec::new();
    let armour = |host: &dyn mod_api::Host, set: &str, o: &mut Vec<Option<MerchantOffer>>| {
        for (piece, price) in [
            ("helmet", 12),
            ("chestplate", 20),
            ("leggings", 18),
            ("boots", 10),
        ] {
            o.push(sell_id(
                host,
                price,
                &format!("dndclasses:{set}_{piece}"),
                1,
            ));
        }
    };
    match (kind, key) {
        (elves::SPEAKER, "KinOffers") => {
            for (piece, price) in [
                ("helmet", 10),
                ("chestplate", 16),
                ("leggings", 14),
                ("boots", 8),
            ] {
                o.push(sell_id(
                    host,
                    price,
                    &format!("dndclasses:elven_chain_{piece}"),
                    1,
                ));
            }
        }
        (dragonborn::ELDER, "KinOffers") => armour(host, "draconic_scale", &mut o),
        (tieflings::PACTBROKER, "KinOffers") => armour(host, "infernal_regalia", &mut o),
        (folk::GNOME_TINKER, "KinOffers") => {
            let repeater = gnomish_repeater(host);
            o.push(sell(host, 14, repeater));
            o.push(sell_id(host, 10, "dndclasses:tinkers_goggles", 1));
        }
        (folk::GNOME_TINKER, "FriendlyOffers") => {
            let stones = stack(host, "dndclasses:sending_stone", 2);
            o.push(offer(host, 12, stones, 1, MERCHANT_XP));
        }
        (tieflings::PACTBROKER, "WarlockOffers") => {
            // One piece of the Wither set, rolled when first shown.
            let piece = match saved.get(&WARLOCK_PIECE.into()) {
                Some(Tag::Int(p)) => (*p).clamp(0, 3),
                _ => {
                    let p = c::rand_int(4);
                    saved.insert(WARLOCK_PIECE.into(), Tag::Int(p));
                    p
                }
            };
            let id = ["helmet", "chestplate", "leggings", "boots"][piece as usize];
            o.push(sell_id(host, 20, &format!("dndclasses:wither_{id}"), 1));
        }
        (tieflings::PACTBROKER, "AlchemistOffers") => {
            o.push(sell_id(host, 12, "dndclasses:fast_brewing_stand", 1));
        }
        (duergar::FACTOR, "FriendlyOffers") => {
            let invisibility = potion(host, "minecraft:potion", "minecraft:invisibility", 1);
            o.push(sell(host, 18, invisibility));
            o.push(sell_id(host, 12, "dndclasses:greysteel_plate", 2));
        }
        (orcs::QUARTERMASTER, "KinOffers") => {
            for (piece, price) in [
                ("helmet", 10),
                ("chestplate", 16),
                ("leggings", 14),
                ("boots", 8),
            ] {
                o.push(sell_id(
                    host,
                    price,
                    &format!("dndclasses:orcish_warplate_{piece}"),
                    1,
                ));
            }
        }
        (tavern::INNKEEPER, "KinOffers") => {
            o.push(sell_id(host, 6, "dndclasses:halfling_sling", 1))
        }
        (tavern::INNKEEPER, "HonoredOffers") => o.push(inn_offer(host, inn::HONORED_ROUND)),
        (duergar::FACTOR, "HonoredOffers") => {
            let pick = war_pick(host);
            o.push(sell(host, 20, pick));
        }
        _ => {}
    }
    o.into_iter().flatten().collect()
}

// ---- The Pactbroker's bargains ----

/// `TieflingTrades.BARGAINS_KEY`: the once-ever bargains a player has struck (`Hole`, `Deck`).
pub static BARGAINS: AttachmentType<Compound> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "pact_bargains",
    default: Compound::new,
    codec: Some(AttachmentCodec {
        encode: |c| Ok(c.clone()),
        decode: |c| Ok(c.clone()),
    }),
    copy_on_death: true,
    sync: false,
};

const PORTABLE_HOLE: &str = "dndclasses:portable_hole";
const DECK: &str = "dndclasses:deck_of_many_things";

/// `MagicItemLootFunction.apply(stack, null, null, true)`: an identified magic item.
fn identified(host: &dyn mod_api::Host, id: &str) -> Option<ItemStack> {
    let mut s = stack(host, id, 1)?;
    crate::magic::loot::apply(id, &mut s, None, None, true);
    Some(s)
}

/// `TieflingTrades.bargains`: a Portable Hole at Honored or better (32 emeralds), the Deck of Many Things at
/// Exalted (48 emeralds and a netherite ingot), each until the player has bought it.
fn bargains(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    tier: ReputationTier,
) -> Vec<MerchantOffer> {
    let struck = BARGAINS
        .get(host, Holder::Player(player.uuid()))
        .unwrap_or_default();
    let mut o = Vec::new();
    if tier.at_least(ReputationTier::Honored) && !folk::flag(&struck, "Hole") {
        o.extend(offer(
            host,
            32,
            identified(host, PORTABLE_HOLE),
            1,
            MERCHANT_XP * 5,
        ));
    }
    if tier == ReputationTier::Exalted
        && !folk::flag(&struck, "Deck")
        && let (Some(deck), Some(cost), Some(ingot)) = (
            identified(host, DECK),
            stack(host, "minecraft:emerald", 48),
            stack(host, "minecraft:netherite_ingot", 1),
        )
    {
        o.push(MerchantOffer::new(
            ItemCost::new(cost),
            Some(ItemCost::new(ingot)),
            deck,
            1,
            MERCHANT_XP * 10,
            PRICE_MULTIPLIER,
        ));
    }
    o
}

/// `TieflingTrades.traded`: a bargain struck is never offered to the player again.
fn bargain_struck(host: &mut dyn ServerHost, player: PlayerRef, sold: &str) {
    let key = match sold {
        PORTABLE_HOLE => "Hole",
        DECK => "Deck",
        _ => return,
    };
    let mut struck = BARGAINS
        .get(host, Holder::Player(player.uuid()))
        .unwrap_or_default();
    struck.insert(key.into(), Tag::Byte(1));
    let _ = BARGAINS.set(host, Holder::Player(player.uuid()), struck);
    if key == "Deck" {
        let line = Text::translate(
            "entity.dndclasses.tiefling_pactbroker.devils_bargain",
            vec![],
        )
        .color(Color::DarkRed)
        .italic();
        crate::quest::host::tell(host, player.uuid(), line);
    }
    log::info!(
        "[Magic] {} struck a Pactbroker bargain: {sold}",
        crate::quest::host::name(host, player.uuid())
    );
}

// ---- Prices ----

/// `KinPrices.discount`: a quarter off (at least 1 left), as a special-price delta.
pub fn kin_discount(base: i32) -> i32 {
    let price = 1.max((base as f32 * (1.0 - KIN_DISCOUNT)).floor() as i32);
    0.min(price - base)
}

// ---- Saved state ----

fn day(host: &dyn mod_api::Host, me: EntityRef) -> i64 {
    me.level(host).and_then(|l| l.day_time(host)).unwrap_or(0) / 24000
}

fn uses_key(stock: &str, i: usize) -> String {
    format!("{stock}/{i}")
}

fn shown_keys(saved: &Compound) -> Vec<String> {
    match saved.get(&SHOWN.into()) {
        Some(Tag::String(s)) => {
            let s = s.to_string_lossy();
            s.split(',')
                .filter(|k| !k.is_empty())
                .map(str::to_owned)
                .collect()
        }
        _ => Vec::new(),
    }
}

fn stock_uses(saved: &Compound) -> Compound {
    match saved.get(&STOCK_USES.into()) {
        Some(Tag::Compound(c)) => c.clone(),
        _ => Compound::new(),
    }
}

/// The base offers' count, once the template's offers have been swapped for the merchant's table.
fn base_count(saved: &Compound) -> Option<u32> {
    match saved.get(&BASE.into()) {
        Some(Tag::Int(n)) => Some((*n).max(0) as u32),
        _ => None,
    }
}

/// Swaps the template's random offers for the base table (the first time anyone is served).
fn set_up(
    host: &mut dyn ServerHost,
    me: EntityRef,
    m: MerchantRef,
    kind: &str,
    saved: &mut Compound,
) -> u32 {
    if let Some(n) = base_count(saved) {
        return n;
    }
    let ours = base_offers(host, me, kind);
    let mut added = 0u32;
    for o in ours {
        // The first add rolls the template's own offers, ahead of ours.
        if m.add_offer(host, o) == Ok(true) {
            added += 1;
        }
    }
    let len = m.offers(host).map_or(0, |o| o.len() as u32);
    for _ in added..len {
        m.remove_offer(host, 0);
    }
    saved.insert(BASE.into(), Tag::Int(added as i32));
    log::info!("[Merchant] {kind} {} set up with {added} offers", me.id());
    added
}

/// `DuergarTrades.addMissingMaps`: a Map to a Drow Outpost (12) and a Map to the Rift (6), each to the nearest
/// one, looked for once per load; a kind with none in range is looked for again next load.
fn add_missing_maps(host: &mut dyn ServerHost, me: EntityRef, m: MerchantRef, base: &mut u32) {
    use crate::world::underdark::maps::{self, Kind as MapKind};
    if BRAINS.with(me.id(), |n| std::mem::replace(&mut n.maps_checked, true)) {
        return;
    }
    let (Some(level), Some(from)) = (me.level(host), me.block_position(host)) else {
        return;
    };
    let offers = m.offers(host).unwrap_or_default();
    for (kind, price) in [(MapKind::DrowOutpost, 12), (MapKind::Rift, 6)] {
        if offers
            .iter()
            .any(|o| maps::kind_of(&o.result) == Some(kind))
        {
            continue;
        }
        let map = maps::create(host, level, from, kind);
        if let Some(o) = sell(host, price, map)
            && m.add_offer(host, o) == Ok(true)
        {
            *base += 1;
        }
    }
}

// ---- Serving ----

/// Whether `held` is a name tag or a spawn egg, which do what they always do.
fn passes_through(host: &dyn mod_api::Host, held: Option<&ItemStack>) -> bool {
    held.filter(|s| s.count() > 0).is_some_and(|h| {
        let id = crate::quest::host::item_id(host, h);
        id == "minecraft:name_tag" || id.ends_with("_spawn_egg")
    })
}

/// `NpcMerchant.interact` on the server: None lets the template open its trade screen on the offers set here.
pub fn interact(
    host: &mut dyn ServerHost,
    me: EntityRef,
    player: PlayerRef,
    kind: &'static str,
    hand: Hand,
    held: Option<&ItemStack>,
) -> Option<InteractionResult> {
    if passes_through(host, held) {
        return None;
    }
    let m = host.merchant(me)?;
    let alive = host.living(me).and_then(|l| l.alive(host)) == Some(true);
    if hand != Hand::Main || !alive || m.trading_player(host).is_some() {
        return Some(InteractionResult::Consume);
    }
    if folk::target_of(host, me).is_some() {
        c::sound(host, me, busy_sound(kind), 1.0, pitch(kind));
        return Some(InteractionResult::Consume);
    }
    let Some(tier) = served(host, me, player, kind) else {
        return Some(InteractionResult::Consume);
    };
    open(host, me, m, player, kind, tier);
    None
}

/// `NpcMerchant.refuses`: Hostile customers, and those the merchant won't serve, get the red refusal and the
/// refusal sound. Otherwise the customer's tier.
pub fn served(
    host: &mut dyn ServerHost,
    me: EntityRef,
    player: PlayerRef,
    kind: &'static str,
) -> Option<ReputationTier> {
    let tier = tiers::tier_with_entity(host, player.uuid(), me);
    if !tiers::refuses_service(tier) && serves(host, me, player, kind) {
        return Some(tier);
    }
    let name = Text::literal(me.name(host).unwrap_or_default());
    let line = Text::translate(refusal_key(kind), vec![name]).color(Color::Red);
    let _ = player.action_bar(host, line);
    c::sound(host, me, refuse_sound(kind), 1.0, pitch(kind));
    None
}

/// `NpcMerchant.open`: the customer's offers (base, the stocks they see, the bargains) at their prices.
fn open(
    host: &mut dyn ServerHost,
    me: EntityRef,
    m: MerchantRef,
    player: PlayerRef,
    kind: &'static str,
    tier: ReputationTier,
) {
    let mut saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    let mut base = set_up(host, me, m, kind, &mut saved);
    let offers = m.offers(host).unwrap_or_default();
    base = base.min(offers.len() as u32);
    if kind == tavern::INNKEEPER {
        release_room_key(host, m, &mut saved);
    }

    // Keep the uses of the stock the last customer saw, then drop everything after the base.
    let mut uses = stock_uses(&saved);
    for (key, o) in shown_keys(&saved)
        .iter()
        .zip(offers.iter().skip(base as usize))
    {
        if !key.starts_with("Bargain") {
            uses.insert(key.as_str().into(), Tag::Int(o.uses));
        }
    }
    for i in (base..offers.len() as u32).rev() {
        m.remove_offer(host, i);
    }
    if kind == duergar::FACTOR {
        add_missing_maps(host, me, m, &mut base);
        saved.insert(BASE.into(), Tag::Int(base as i32));
    }

    // This customer's stocks and bargains.
    let mut shown = Vec::new();
    for stock in stocks(kind) {
        if !shown_to(host, player, kind, tier, stock.audience) {
            continue;
        }
        for (i, mut o) in stock_offers(host, kind, stock.key, &mut saved)
            .into_iter()
            .enumerate()
        {
            let key = uses_key(stock.key, i);
            if let Some(Tag::Int(u)) = uses.get(&key.as_str().into()) {
                o.uses = *u;
            }
            if m.add_offer(host, o) == Ok(true) {
                shown.push(key);
            }
        }
    }
    if kind == tieflings::PACTBROKER {
        for (i, o) in bargains(host, player, tier).into_iter().enumerate() {
            if m.add_offer(host, o) == Ok(true) {
                shown.push(format!("Bargain/{i}"));
            }
        }
    }
    saved.insert(SHOWN.into(), Tag::String(shown.join(",").as_str().into()));
    saved.insert(STOCK_USES.into(), Tag::Compound(uses));

    // `preparePrices`: the reputation delta, then the kin discount.
    let kin = is_kin(host, player, kind);
    for (i, mut o) in m.offers(host).unwrap_or_default().into_iter().enumerate() {
        let count = o.base_cost_a.stack.count() as i32;
        let mut special = tiers::reputation_price_delta(tier, count);
        if kin {
            special += kin_discount(count);
        }
        if o.special_price_diff != special {
            o.special_price_diff = special;
            let _ = m.set_offer(host, i as u32, o);
        }
    }
    if kind == tavern::INNKEEPER {
        prepare_room(host, me, m, player, tier, &mut saved);
    }
    let _ = SAVED.set(host, Holder::Entity(me.id()), saved);
}

// ---- The innkeeper's rooms ----

/// The Room Key's real uses while it's shown sold out to a customer who has a room today.
const ROOM_KEY_HELD: &str = "RoomKeyUsesHeld";

fn room_key_index(host: &dyn mod_api::Host, m: MerchantRef) -> Option<(u32, MerchantOffer)> {
    m.offers(host)?
        .into_iter()
        .enumerate()
        .find(|(_, o)| crate::quest::host::item_id(host, &o.result) == tavern::ROOM_KEY)
        .map(|(i, o)| (i as u32, o))
}

/// `holdRoomKeyOffer`: one room a day per player, so the Room Key shows sold out to this customer.
fn hold_room_key(host: &mut dyn ServerHost, m: MerchantRef, saved: &mut Compound) {
    if let Some((i, mut o)) = room_key_index(host, m)
        && !saved.contains_key(&ROOM_KEY_HELD.into())
    {
        saved.insert(ROOM_KEY_HELD.into(), Tag::Int(o.uses));
        o.uses = o.max_uses;
        let _ = m.set_offer(host, i, o);
    }
}

/// `releaseRoomKeyOffer`: the Room Key back as it was, for the next customer.
fn release_room_key(host: &mut dyn ServerHost, m: MerchantRef, saved: &mut Compound) {
    let Some(Tag::Int(uses)) = saved.remove(&ROOM_KEY_HELD.into()) else {
        return;
    };
    if let Some((i, mut o)) = room_key_index(host, m) {
        o.uses = uses;
        let _ = m.set_offer(host, i, o);
    }
}

fn stamped_key(host: &mut dyn ServerHost, me: EntityRef, mut key: ItemStack) -> ItemStack {
    let name = crate::hireling::roster::inn_name(host, me);
    if let Some(b) = crate::hireling::roster::inn_box(host, me) {
        let inn_box = rooms::InnBox {
            min: b.min,
            max: b.max,
        };
        let today = crate::quest::host::day(host);
        rooms::stamp(host, &mut key, &name, inn_box, today);
    }
    key
}

/// `prepareRoomFor` and `onSellingItem`: the Room Key on offer is stamped for this inn and today; Honored with
/// the hobbits, a free room; already rented today, the key is shown sold out.
fn prepare_room(
    host: &mut dyn ServerHost,
    me: EntityRef,
    m: MerchantRef,
    player: PlayerRef,
    tier: ReputationTier,
    saved: &mut Compound,
) {
    if let Some((i, mut o)) = room_key_index(host, m) {
        o.result = stamped_key(host, me, o.result);
        let _ = m.set_offer(host, i, o);
    }
    let uuid = player.uuid();
    if rooms::rented_today(host, uuid) {
        hold_room_key(host, m, saved);
        let line = Text::translate("tavern.dndclasses.room.paid", vec![]).color(Color::Yellow);
        crate::quest::host::tell(host, uuid, line);
    } else if tiers::innkeeper_favours(tier)
        && let Some(key) = stack(host, tavern::ROOM_KEY, 1)
    {
        // `giveFreeRoom`: a key stamped for today, on the house.
        let key = stamped_key(host, me, key);
        rooms::mark_rented(host, uuid);
        hold_room_key(host, m, saved);
        crate::quest::host::give_stack(host, uuid, key);
        let name = Text::literal(me.name(host).unwrap_or_default());
        let line = Text::translate("tavern.dndclasses.room.free", vec![name]).color(Color::Gold);
        crate::quest::host::tell(host, uuid, line);
        log::info!(
            "[Reputation] {} gave {} a free room (Honored with the hobbits)",
            me.name(host).unwrap_or_default(),
            crate::quest::host::name(host, uuid)
        );
    }
}

/// The innkeeper's click on the server (Java `InnkeeperEntity.interactMob`), for what the dialogue doesn't take:
/// a bounty notice is handed in, sneaking with emeralds pays for identification, and an empty hand (sneaking, or
/// after the dialogue's "trade") opens the trades. Anything else is consumed so the template's own trades never
/// open.
pub fn innkeeper_interact(
    host: &mut dyn ServerHost,
    me: EntityRef,
    player: PlayerRef,
    hand: Hand,
    held: Option<&ItemStack>,
) -> Option<InteractionResult> {
    if passes_through(host, held) {
        return None;
    }
    let held = held.filter(|s| s.count() > 0);
    if let Some(notice) = held
        && crate::tavern::notice::bounty_of(host, notice).is_some()
    {
        look_at(host, me, player);
        if served(host, me, player, tavern::INNKEEPER).is_some()
            && let (Some(slot), Some(level), Some(at)) = (
                tavern::hand_slot(host, player, hand),
                me.level(host),
                me.position(host),
            )
        {
            let paid =
                crate::tavern::notice::claim(host, player.uuid(), slot, notice.clone(), level, at);
            let sound = if paid {
                "minecraft:entity.villager.yes"
            } else {
                "minecraft:entity.villager.no"
            };
            c::sound(host, me, sound, 1.0, pitch(tavern::INNKEEPER));
        }
        return Some(InteractionResult::Consume);
    }
    let sneaking = player.entity().is_crouching(host).unwrap_or(false);
    let emeralds =
        held.is_some_and(|h| crate::quest::host::item_id(host, h) == "minecraft:emerald");
    if hand == Hand::Main && sneaking && emeralds {
        look_at(host, me, player);
        if served(host, me, player, tavern::INNKEEPER).is_some()
            && crate::magic::identify::innkeeper_service(host, player)
        {
            c::sound(
                host,
                me,
                "minecraft:entity.villager.yes",
                1.0,
                pitch(tavern::INNKEEPER),
            );
        }
        return Some(InteractionResult::Consume);
    }
    if held.is_none() {
        return interact(host, me, player, tavern::INNKEEPER, hand, None);
    }
    Some(InteractionResult::Consume)
}

fn look_at(host: &mut dyn ServerHost, me: EntityRef, player: PlayerRef) {
    if let (Some(at), Some(mob)) = (player.entity().eye_position(host), host.mob(me)) {
        mob.look_at(host, at);
    }
}

// ---- Ticking and trading ----

/// `NpcMerchant.tick`: the merchant stands and watches its customer, and restocks each morning.
pub fn tick(host: &mut dyn ServerHost, me: EntityRef, kind: &'static str, age: i64) {
    let Some(m) = host.merchant(me) else {
        return;
    };
    if let Some(customer) = m.trading_player(host)
        && let Some(mob) = host.mob(me)
    {
        mob.stop(host);
        if let Some(at) = customer.entity().eye_position(host) {
            mob.look_at(host, at);
        }
    }
    if age % RESTOCK_CHECK_TICKS == 0 {
        restock_if_new_day(host, me, m, kind);
    }
}

fn restock_if_new_day(
    host: &mut dyn ServerHost,
    me: EntityRef,
    m: MerchantRef,
    kind: &'static str,
) {
    let today = day(host, me);
    let mut saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    if matches!(saved.get(&LAST_RESTOCK.into()), Some(Tag::Long(d)) if *d == today) {
        return;
    }
    saved.insert(LAST_RESTOCK.into(), Tag::Long(today));
    if base_count(&saved).is_some() {
        for (i, mut o) in m.offers(host).unwrap_or_default().into_iter().enumerate() {
            if o.uses != 0 {
                o.uses = 0;
                let _ = m.set_offer(host, i as u32, o);
            }
        }
        saved.remove(&STOCK_USES.into());
        if saved.contains_key(&ROOM_KEY_HELD.into()) {
            saved.insert(ROOM_KEY_HELD.into(), Tag::Int(0));
        }
        // `ElfMerchantEntity.newDailyBook`.
        if kind == elves::SPEAKER
            && base_count(&saved).is_some_and(|n| n > BOOK_OFFER)
            && let Some(o) = daily_book(host)
        {
            let _ = m.set_offer(host, BOOK_OFFER, o);
        }
    }
    let _ = SAVED.set(host, Holder::Entity(me.id()), saved);
}

/// `Hooks::trade_with_villager` (`NpcMerchant.trade` and the merchants' `onTraded`): standing for the trade, the
/// Pactbroker's bargains, the innkeeper's Honored round and rooms, the Factor's and Quartermaster's voices. The
/// template plays its own yes sound and drops the experience orb.
pub fn traded(host: &mut dyn ServerHost, merchant: u32, kind: &str, offer: &mut MerchantOffer) {
    let Some(&kind) = MERCHANTS.iter().find(|k| **k == kind) else {
        return;
    };
    let (Some(me), Some(player)) = (host.entity(merchant), host.players().acting_player()) else {
        return;
    };
    crate::faction::traded(host, player.uuid(), me);
    let sold = crate::quest::host::item_id(host, &offer.result);
    match kind {
        tieflings::PACTBROKER => bargain_struck(host, player, &sold),
        duergar::FACTOR => {
            let p = pitch(kind) * 1.1;
            c::sound(host, me, "minecraft:entity.vindicator.ambient", 1.0, p);
        }
        orcs::QUARTERMASTER => {
            let p = pitch(kind) * 1.2;
            c::sound(host, me, "minecraft:entity.piglin_brute.ambient", 1.0, p);
        }
        tavern::INNKEEPER if sold == tavern::ROOM_KEY => {
            // One room a day: the key is sold out to this customer until they leave.
            rooms::mark_rented(host, player.uuid());
            let mut saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
            // Only the first hold counts (the local copy isn't saved otherwise).
            if saved
                .insert(ROOM_KEY_HELD.into(), Tag::Int(offer.uses))
                .is_none()
            {
                offer.uses = offer.max_uses;
                let _ = SAVED.set(host, Holder::Entity(me.id()), saved);
            }
        }
        tavern::INNKEEPER if sold == tavern::ALE && offer.result.count() == 3 => {
            // The Honored round comes with a cake, on the house.
            crate::quest::host::give(host, player.uuid(), "minecraft:cake", 1);
            let line = Text::translate("entity.dndclasses.innkeeper.honored_round", vec![])
                .color(Color::Gold);
            let _ = player.action_bar(host, line);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kin_discount_is_a_quarter_and_leaves_one() {
        assert_eq!(kin_discount(16), -4);
        assert_eq!(kin_discount(4), -1);
        assert_eq!(kin_discount(3), -1);
        assert_eq!(kin_discount(1), 0);
    }

    #[test]
    fn book_price_caps_at_twenty() {
        assert_eq!(book_price(0, 1), 14);
        assert_eq!(book_price(4, 5), 20);
    }

    #[test]
    fn every_merchant_has_a_refusal() {
        for kind in MERCHANTS {
            assert!(refusal_key(kind).ends_with(".refuses"));
            assert!(home(kind).is_some() || kind == duergar::FACTOR, "{kind}");
        }
        assert!(banner(duergar::FACTOR).is_none());
        assert_eq!(stocks(duergar::FACTOR).len(), 2);
    }
}
