//! The racial banner patterns (Java `Registry/ModBannerPatterns`, docs/items/banner-patterns.md).
//! The patterns, their items and the `pattern_item/<name>` tags are data (`banner_pattern/`,
//! `horizon/item/*_banner_pattern.json`, `tags/banner_pattern/`); the loom and the banner tooltip
//! are vanilla's. What's left is [`decorate`], which structures call to hang patterned banners.

use mod_api::{BlockEntityRef, Compound, ServerHost, Tag};

/// The patterns, one per racial home or faction (`dndclasses:<name>`, item
/// `dndclasses:<name>_banner_pattern`).
pub const PATTERNS: [&str; 8] = [
    "bloodtusk",
    "clan_anvil",
    "sylvan_leaf",
    "three_breaths",
    "infernal_pact",
    "gnome_cog",
    "green_dragon",
    "goblin_skull",
];

/// The pattern's registry id, `dndclasses:bloodtusk`.
pub fn pattern_id(name: &str) -> String {
    format!("dndclasses:{name}")
}

/// The item that unlocks `name` in the loom.
pub fn pattern_item(name: &str) -> String {
    format!("dndclasses:{name}_banner_pattern")
}

/// One banner layer: a pattern id (a racial one, or vanilla's such as `minecraft:border`) in a
/// dye colour (`red`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layer<'a> {
    pub pattern: &'a str,
    pub color: &'a str,
}

/// 1.19.4 saved the short code (`dnd_bloodtusk`, `bo`); 26.3 saves the pattern id. Maps the
/// codes the Java structures used.
pub fn pattern_from_code(code: &str) -> Option<String> {
    if let Some(name) = code.strip_prefix("dnd_") {
        return PATTERNS.contains(&name).then(|| pattern_id(name));
    }
    let vanilla = match code {
        "bo" => "border",
        "cbo" => "curly_border",
        "bri" => "bricks",
        "gra" => "gradient",
        "gru" => "gradient_up",
        "tt" => "triangle_top",
        "bt" => "triangle_bottom",
        "ts" => "stripe_top",
        "bs" => "stripe_bottom",
        "cs" => "stripe_center",
        "ms" => "stripe_middle",
        "mc" => "circle",
        "mr" => "rhombus",
        "sc" => "square_cross",
        "cr" => "cross",
        _ => return None,
    };
    Some(format!("minecraft:{vanilla}"))
}

/// The banner block entity data for `layers`, bottom layer first (26.3 `patterns: [{pattern,
/// color}]`). Structure pieces can hand this to `PieceContext::block_entity`.
pub fn banner_nbt(layers: &[Layer<'_>]) -> Compound {
    let list = layers
        .iter()
        .map(|l| {
            let mut entry = Compound::new();
            entry.insert("pattern".into(), Tag::String(l.pattern.into()));
            entry.insert("color".into(), Tag::String(l.color.into()));
            Tag::Compound(entry)
        })
        .collect();
    let mut nbt = Compound::new();
    nbt.insert("patterns".into(), Tag::List(list));
    nbt
}

/// Sets the patterns of a placed banner (Java `ModBannerPatterns.decorate`). Does nothing if the
/// block entity isn't there.
pub fn decorate(
    host: &mut dyn ServerHost,
    banner: Option<BlockEntityRef>,
    layers: &[Layer<'_>],
) -> bool {
    let Some(banner) = banner else { return false };
    banner.merge_data(host, banner_nbt(layers)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(pattern_id("bloodtusk"), "dndclasses:bloodtusk");
        assert_eq!(
            pattern_item("gnome_cog"),
            "dndclasses:gnome_cog_banner_pattern"
        );
    }

    #[test]
    fn codes() {
        assert_eq!(
            pattern_from_code("dnd_goblin_skull").as_deref(),
            Some("dndclasses:goblin_skull")
        );
        assert_eq!(pattern_from_code("bo").as_deref(), Some("minecraft:border"));
        assert_eq!(pattern_from_code("dnd_nope"), None);
    }

    #[test]
    fn nbt_layers_in_order() {
        let nbt = banner_nbt(&[
            Layer {
                pattern: "dndclasses:bloodtusk",
                color: "black",
            },
            Layer {
                pattern: "minecraft:border",
                color: "black",
            },
        ]);
        let Some(Tag::List(list)) = nbt.get(&"patterns".into()) else {
            panic!("no patterns")
        };
        assert_eq!(list.len(), 2);
        let Tag::Compound(first) = &list[0] else {
            panic!()
        };
        assert_eq!(
            crate::items::stack::get_string(first, "pattern").as_deref(),
            Some("dndclasses:bloodtusk")
        );
    }
}
