//! Which items are magic and how (Java `MagicItems`, `MagicItemDef`, `MagicItems.registerDefaults`
//! and the `MagicItems.register` calls of the wondrous-item classes).
//!
//! An item with a def is always magic; anything else is magic only when its stack stores a tier
//! (the +N vanilla gear), is a potion with an effect, or carries a Forge blessing.

use mod_api::{ItemStack, Tag};

use super::data;
use super::tier::{MagicKind, MagicTier};
use crate::core::DndClass;
use crate::items::{armor, stack};

/// A registered magic item. `type_name` is the unidentified type, shown as "Unidentified <type>"
/// through `magic.dndclasses.type.<type_name>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MagicItemDef {
    pub item: &'static str,
    pub tier: MagicTier,
    pub kind: MagicKind,
    pub attunement: bool,
    pub classes: &'static [DndClass],
    pub fixed_curse: Option<&'static str>,
    pub type_name: &'static str,
}

const fn def(
    item: &'static str,
    tier: MagicTier,
    kind: MagicKind,
    type_name: &'static str,
) -> MagicItemDef {
    MagicItemDef {
        item,
        tier,
        kind,
        attunement: false,
        classes: &[],
        fixed_curse: None,
        type_name,
    }
}

impl MagicItemDef {
    const fn attuned(mut self) -> Self {
        self.attunement = true;
        self
    }
    const fn only_for(mut self, classes: &'static [DndClass]) -> Self {
        self.classes = classes;
        self
    }
    const fn cursed(mut self, curse: &'static str) -> Self {
        self.fixed_curse = Some(curse);
        self
    }
}

use DndClass as C;
use MagicKind as K;
use MagicTier as T;

/// Every def the Java registers, in its order. Mod armor without a row here is Uncommon armor
/// (see [`def_for`]).
pub static DEFS: &[MagicItemDef] = &[
    def("dndclasses:staff_of_ice", T::Rare, K::Weapon, "staff").only_for(&[C::Wizard]),
    def("dndclasses:staff_of_fire", T::Rare, K::Weapon, "staff").only_for(&[C::Wizard]),
    def("dndclasses:staff_of_lightning", T::Rare, K::Weapon, "staff").only_for(&[C::Wizard]),
    def("dndclasses:monk_staff", T::Common, K::Weapon, "staff"),
    def("dndclasses:lute", T::Common, K::Wondrous, "instrument"),
    def("dndclasses:drum", T::Common, K::Wondrous, "instrument"),
    def("dndclasses:flute", T::Common, K::Wondrous, "instrument"),
    def(
        "dndclasses:cloak_of_protection",
        T::Uncommon,
        K::Wondrous,
        "cloak",
    )
    .attuned(),
    def(
        "dndclasses:scroll_of_identify",
        T::Common,
        K::Scroll,
        "scroll",
    ),
    def(
        "dndclasses:scroll_of_remove_curse",
        T::Rare,
        K::Scroll,
        "scroll",
    ),
    def("dndclasses:ale", T::Common, K::Consumable, "drink"),
    def("dndclasses:elven_longbow", T::Uncommon, K::Weapon, "bow"),
    def("dndclasses:dwarven_waraxe", T::Uncommon, K::Weapon, "axe"),
    def("dndclasses:orcish_greataxe", T::Uncommon, K::Weapon, "axe"),
    def("dndclasses:halfling_sling", T::Common, K::Weapon, "sling"),
    def("dndclasses:kobold_sling", T::Common, K::Weapon, "sling"),
    def(
        "dndclasses:gnomish_repeater",
        T::Uncommon,
        K::Weapon,
        "crossbow",
    ),
    def(
        "dndclasses:draconic_scale_helmet",
        T::Rare,
        K::Armor,
        "helmet",
    ),
    def(
        "dndclasses:draconic_scale_chestplate",
        T::Rare,
        K::Armor,
        "chestplate",
    ),
    def(
        "dndclasses:draconic_scale_leggings",
        T::Rare,
        K::Armor,
        "leggings",
    ),
    def(
        "dndclasses:draconic_scale_boots",
        T::Rare,
        K::Armor,
        "boots",
    ),
    def(
        "dndclasses:infernal_regalia_helmet",
        T::Rare,
        K::Armor,
        "helmet",
    ),
    def(
        "dndclasses:infernal_regalia_chestplate",
        T::Rare,
        K::Armor,
        "chestplate",
    ),
    def(
        "dndclasses:infernal_regalia_leggings",
        T::Rare,
        K::Armor,
        "leggings",
    ),
    def(
        "dndclasses:infernal_regalia_boots",
        T::Rare,
        K::Armor,
        "boots",
    ),
    // PlanarItems, DrowItems, SendingStones, RedDragonScaleMailItem, VorpalSwordItem
    def("dndclasses:portable_hole", T::Rare, K::Wondrous, "cloth"),
    def(
        "dndclasses:deck_of_many_things",
        T::Legendary,
        K::Wondrous,
        "deck",
    ),
    def("dndclasses:matrons_scourge", T::VeryRare, K::Weapon, "whip").attuned(),
    def("dndclasses:piwafwi", T::Rare, K::Armor, "cloak").attuned(),
    def(
        "dndclasses:sending_stone",
        T::Uncommon,
        K::Wondrous,
        "stone",
    ),
    def(
        "dndclasses:red_dragon_scale_mail",
        T::VeryRare,
        K::Armor,
        "chestplate",
    )
    .attuned(),
    def("dndclasses:vorpal_sword", T::Legendary, K::Weapon, "sword").attuned(),
    // WondrousItems
    def(
        "dndclasses:wand_of_magic_missiles",
        T::Uncommon,
        K::Wand,
        "wand",
    ),
    def("dndclasses:bag_of_holding", T::Uncommon, K::Wondrous, "bag"),
    def(
        "dndclasses:decanter_of_endless_water",
        T::Uncommon,
        K::Wondrous,
        "wondrous_item",
    ),
    def("dndclasses:immovable_rod", T::Uncommon, K::Wondrous, "rod"),
    def(
        "dndclasses:periapt_of_wound_closure",
        T::Uncommon,
        K::Wondrous,
        "amulet",
    )
    .attuned(),
    def("dndclasses:ring_of_protection", T::Rare, K::Ring, "ring").attuned(),
    def(
        "dndclasses:amulet_of_health",
        T::Rare,
        K::Wondrous,
        "amulet",
    )
    .attuned(),
    def("dndclasses:doss_lute", T::Rare, K::Wondrous, "instrument")
        .attuned()
        .only_for(&[C::Bard]),
    def(
        "dndclasses:tome_of_clear_thought",
        T::VeryRare,
        K::Consumable,
        "book",
    ),
    // BossItems
    def("dndclasses:warlords_warhorn", T::Rare, K::Wondrous, "horn"),
    def(
        "dndclasses:heart_of_the_furnace",
        T::Rare,
        K::Wondrous,
        "amulet",
    )
    .attuned(),
    def("dndclasses:storm_chaser_boots", T::Rare, K::Armor, "boots").attuned(),
    def(
        "dndclasses:wyvern_scale_cloak",
        T::Rare,
        K::Wondrous,
        "cloak",
    )
    .attuned(),
    def(
        "dndclasses:belt_of_owlbear_might",
        T::Rare,
        K::Wondrous,
        "belt",
    )
    .attuned(),
    def("dndclasses:mace_of_disruption", T::Rare, K::Weapon, "mace")
        .attuned()
        .only_for(&[C::Cleric, C::Paladin]),
    def("dndclasses:frostbrand", T::VeryRare, K::Weapon, "sword").attuned(),
    def(
        "dndclasses:phylactery_locket",
        T::VeryRare,
        K::Wondrous,
        "amulet",
    )
    .attuned()
    .only_for(&[C::Wizard, C::Necromancer, C::Warlock]),
    def("dndclasses:burglars_ring", T::VeryRare, K::Ring, "ring")
        .attuned()
        .cursed("rings_call"),
    def(
        "dndclasses:eye_of_the_tyrant",
        T::Legendary,
        K::Wondrous,
        "wondrous_item",
    )
    .attuned(),
    def(
        "dndclasses:gorgons_gaze",
        T::Rare,
        K::Wondrous,
        "wondrous_item",
    )
    .attuned(),
];

/// The def of `item_id`: a row of [`DEFS`], or Uncommon armor for any other piece of the mod's
/// armor sets (Java's loop over every mod `ArmorItem`).
pub fn def_for(item_id: &str) -> Option<MagicItemDef> {
    if let Some(d) = DEFS.iter().find(|d| d.item == item_id) {
        return Some(*d);
    }
    armor::set_of(item_id)?;
    // A generated row has no 'static id of its own; nothing reads `item` past the lookup.
    Some(def("", T::Uncommon, K::Armor, type_of(item_id)))
}

/// What a generic +N applies to (Java `MagicGear.Gear`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gear {
    None,
    Melee,
    Ranged,
    Armor,
}

/// Java `MagicGear.gearOf`, by item id: swords, axes and the trident are melee, bows and
/// crossbows ranged, helmets to boots (and the mod's armor) armor.
pub fn gear_of(item_id: &str) -> Gear {
    match type_of(item_id) {
        "helmet" | "chestplate" | "leggings" | "boots" => Gear::Armor,
        "sword" | "axe" | "trident" => Gear::Melee,
        "bow" | "crossbow" => Gear::Ranged,
        _ => Gear::None,
    }
}

/// Java `MagicItems.typeOf`: the unidentified type of an item without a def, by id.
pub fn type_of(item_id: &str) -> &'static str {
    let path = item_id.rsplit(':').next().unwrap_or(item_id);
    if armor::set_of(item_id).is_some() || path == "turtle_helmet" {
        for (suffix, kind) in [
            ("helmet", "helmet"),
            ("chestplate", "chestplate"),
            ("leggings", "leggings"),
            ("boots", "boots"),
        ] {
            if path.ends_with(suffix) {
                return kind;
            }
        }
    }
    let vanilla = item_id.starts_with("minecraft:");
    if vanilla {
        for suffix in ["helmet", "chestplate", "leggings", "boots", "sword", "axe"] {
            if path.ends_with(&format!("_{suffix}")) {
                return suffix;
            }
        }
        match path {
            "trident" => return "trident",
            "bow" => return "bow",
            "crossbow" => return "crossbow",
            "potion" | "splash_potion" | "lingering_potion" => return "potion",
            _ => {}
        }
    }
    "wondrous_item"
}

/// Java `MagicItems.kindOf`.
pub fn kind_of(item_id: &str) -> MagicKind {
    match type_of(item_id) {
        "helmet" | "chestplate" | "leggings" | "boots" => K::Armor,
        "potion" => K::Potion,
        _ if gear_of(item_id) != Gear::None => K::Weapon,
        _ => K::Wondrous,
    }
}

/// The potion id in a stack's `minecraft:potion_contents`, if any.
pub fn potion_id(stack: &ItemStack) -> Option<String> {
    match stack::component(stack, "minecraft:potion_contents")? {
        Tag::String(s) => Some(s.to_string_lossy()),
        Tag::Compound(c) => stack::get_string(c, "potion"),
        _ => None,
    }
}

/// Java `MagicItems.potionTier`: Common for base potions, Uncommon for strong/long ones, the mod's
/// Invulnerability Rare and Freeze/Arrow Storm Uncommon; none for potions without an effect.
pub fn potion_tier(potion: &str) -> Option<MagicTier> {
    let path = potion.rsplit(':').next().unwrap_or(potion);
    match potion {
        "dndclasses:invulnerability" => return Some(T::Rare),
        "dndclasses:freeze" | "dndclasses:arrow_storm" => return Some(T::Uncommon),
        _ => {}
    }
    if matches!(path, "water" | "awkward" | "mundane" | "thick") {
        return None;
    }
    Some(
        if path.starts_with("strong_") || path.starts_with("long_") {
            T::Uncommon
        } else {
            T::Common
        },
    )
}

/// Everything known about a stack's magic (Java `MagicItems.Info`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub tier: MagicTier,
    pub kind: MagicKind,
    pub attunement: bool,
    pub classes: &'static [DndClass],
    pub type_name: &'static str,
    pub def: Option<MagicItemDef>,
}

/// Java `MagicItems.info`, from the item id and the stack's magic data; None for a mundane stack.
pub fn info_of(item_id: &str, stack: &ItemStack) -> Option<Info> {
    let stored = data::stored_tier(stack);
    if let Some(d) = def_for(item_id) {
        return Some(Info {
            tier: stored.unwrap_or(d.tier),
            kind: d.kind,
            attunement: d.attunement,
            classes: d.classes,
            type_name: d.type_name,
            def: Some(d),
        });
    }
    let potion = matches!(type_of(item_id), "potion")
        .then(|| potion_id(stack))
        .flatten();
    let tier = stored
        .or_else(|| potion.as_deref().and_then(potion_tier))
        .or_else(|| data::is_forge_blessed(stack).then_some(T::Uncommon))?;
    Some(Info {
        tier,
        kind: kind_of(item_id),
        attunement: false,
        classes: &[],
        type_name: type_of(item_id),
        def: None,
    })
}

/// [`info_of`] reading the item id through the host.
pub fn info(host: &dyn mod_api::Host, stack: &ItemStack) -> Option<Info> {
    info_of(&stack::item_id(host, stack), stack)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_and_gear_follow_the_java() {
        assert_eq!(type_of("minecraft:diamond_sword"), "sword");
        assert_eq!(type_of("minecraft:netherite_axe"), "axe");
        assert_eq!(type_of("minecraft:pickaxe"), "wondrous_item");
        assert_eq!(type_of("minecraft:iron_pickaxe"), "wondrous_item");
        assert_eq!(type_of("minecraft:turtle_helmet"), "helmet");
        assert_eq!(gear_of("minecraft:trident"), Gear::Melee);
        assert_eq!(gear_of("minecraft:crossbow"), Gear::Ranged);
        assert_eq!(gear_of("minecraft:golden_boots"), Gear::Armor);
        assert_eq!(kind_of("minecraft:splash_potion"), MagicKind::Potion);
        assert_eq!(kind_of("minecraft:bow"), MagicKind::Weapon);
    }

    #[test]
    fn potion_tiers() {
        assert_eq!(potion_tier("minecraft:water"), None);
        assert_eq!(potion_tier("minecraft:healing"), Some(T::Common));
        assert_eq!(potion_tier("minecraft:strong_healing"), Some(T::Uncommon));
        assert_eq!(potion_tier("minecraft:long_swiftness"), Some(T::Uncommon));
        assert_eq!(potion_tier("dndclasses:invulnerability"), Some(T::Rare));
    }

    #[test]
    fn defs_are_unique_and_mod_armor_is_uncommon() {
        for (i, d) in DEFS.iter().enumerate() {
            assert!(
                DEFS[i + 1..].iter().all(|o| o.item != d.item),
                "{} twice",
                d.item
            );
        }
        let rogue = def_for("dndclasses:rogue_helmet").expect("rogue armor is magic");
        assert_eq!(
            (rogue.tier, rogue.kind, rogue.type_name),
            (T::Uncommon, K::Armor, "helmet")
        );
        assert_eq!(
            def_for("dndclasses:draconic_scale_boots").unwrap().tier,
            T::Rare
        );
        assert!(
            def_for("dndclasses:burglars_ring")
                .unwrap()
                .fixed_curse
                .is_some()
        );
    }
}
