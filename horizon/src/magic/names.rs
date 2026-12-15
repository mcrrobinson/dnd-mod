//! Item names and tooltip lines for magic items (Java `MagicNames`).
//!
//! Java decorates `ItemStack#getName` through a mixin, so the tier colour, "+N " and
//! "Unidentified <type>" show wherever the name does. Here registered items get their tier colour
//! baked into the default `minecraft:item_name` ([`modify_default_components`]), and the tooltip
//! rewrites its name line for unidentified and +N stacks ([`item_tooltip`]). Hotbar and chat names
//! of those stacks keep the plain name (see GAPS.md).

use mod_api::serde_json::{self, Map, Value};
use mod_api::{ItemStack, Text};

use super::curse::Curse;
use super::data;
use super::registry::{self, Info};
use crate::core::DndClass;
use crate::items::colored;

/// "Wizard", "Blood Hunter".
pub fn class_name(c: DndClass) -> String {
    if c == DndClass::BloodHunter {
        return "Blood Hunter".to_owned();
    }
    let id = c.id();
    let mut chars = id.chars();
    chars
        .next()
        .map(|f| f.to_ascii_uppercase().to_string() + chars.as_str())
        .unwrap_or_default()
}

/// "Wizard", "Cleric or Paladin", "Wizard, Necromancer or Warlock".
fn class_list(classes: &[DndClass]) -> String {
    let names: Vec<String> = classes.iter().map(|c| class_name(*c)).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

fn with_article(noun: &str) -> String {
    let vowel = noun.chars().next().is_some_and(|c| "AEIOU".contains(c));
    format!("{} {noun}", if vowel { "an" } else { "a" })
}

pub fn type_name(type_name: &str) -> Text {
    Text::translate(format!("magic.dndclasses.type.{type_name}"), vec![])
}

fn tinted(mut text: Text, info: &Info) -> Text {
    text.style.color = Some(info.tier.color_hex());
    text
}

/// The decorated name (Java `MagicNames.decorateName`), or None to keep the stack's own.
pub fn decorate_name(
    info: &Info,
    stack: &ItemStack,
    original: Text,
    custom: bool,
    potion_rename: Option<Text>,
) -> Text {
    let name = if !data::is_identified(stack) {
        Text::translate(
            "magic.dndclasses.unidentified",
            vec![type_name(info.type_name)],
        )
    } else if custom {
        Text::literal("").append(original)
    } else {
        let plus = data::display_plus(stack);
        let base = Text::literal(if plus > 0 {
            format!("+{plus} ")
        } else {
            String::new()
        });
        base.append(potion_rename.unwrap_or(original))
    };
    tinted(name, info)
}

/// Healing II reads "Potion of Greater Healing", as in D&D.
fn potion_rename(item_id: &str, stack: &ItemStack) -> Option<Text> {
    if registry::potion_id(stack).as_deref() != Some("minecraft:strong_healing") {
        return None;
    }
    let key = match item_id {
        "minecraft:potion" => "magic.dndclasses.potion.greater_healing",
        "minecraft:splash_potion" => "magic.dndclasses.splash_potion.greater_healing",
        "minecraft:lingering_potion" => "magic.dndclasses.lingering_potion.greater_healing",
        _ => return None,
    };
    Some(Text::translate(key, vec![]))
}

fn gray_italic(text: Text) -> Text {
    let mut t = colored(text, "gray");
    t.style.italic = Some(true);
    t
}

/// Tooltip line 2 (Java `MagicNames.tooltipLine`): "Rare weapon (Wizard only)", "Very Rare
/// wondrous item (requires attunement by a Cleric or Paladin)", or "Unidentified. Its magic sleeps."
pub fn tooltip_line(info: &Info, stack: &ItemStack) -> Text {
    if !data::is_identified(stack) {
        return gray_italic(Text::translate(
            "magic.dndclasses.tooltip.unidentified",
            vec![],
        ));
    }
    let mut line = Text::translate(
        "magic.dndclasses.tooltip.line",
        vec![info.tier.display_name(), info.kind.display_name()],
    );
    let suffix = if info.attunement && !info.classes.is_empty() {
        let by = with_article(&class_list(info.classes));
        Some(Text::translate(
            "magic.dndclasses.tooltip.attune_by",
            vec![Text::literal(by)],
        ))
    } else if info.attunement {
        Some(Text::translate("magic.dndclasses.tooltip.attune", vec![]))
    } else if !info.classes.is_empty() {
        Some(Text::translate(
            "magic.dndclasses.tooltip.only",
            vec![Text::literal(class_list(info.classes))],
        ))
    } else {
        None
    };
    if let Some(s) = suffix {
        line = line.append(Text::literal(" ")).append(s);
    }
    gray_italic(line)
}

/// The lines after line 2 (Java `MagicNames.tooltipExtras`): "Attuned" for the viewer's own bond,
/// "Attuned to <player>" for someone else's, a known curse, and a Forge blessing.
pub fn tooltip_extras(stack: &ItemStack, viewer: u128) -> Vec<Text> {
    let mut lines = Vec::new();
    if let Some(owner) = data::attuned_to(stack) {
        if owner == viewer {
            lines.push(colored(
                Text::translate("magic.dndclasses.tooltip.attuned", vec![]),
                "aqua",
            ));
        } else {
            let name = data::attuned_name(stack);
            let name = if name.is_empty() {
                "?".to_owned()
            } else {
                name
            };
            lines.push(colored(
                Text::translate(
                    "magic.dndclasses.tooltip.attuned_to",
                    vec![Text::literal(name)],
                ),
                "gray",
            ));
        }
    }
    if let Some(curse) = Curse::by_id(&data::curse(stack))
        && data::is_curse_known(stack)
        && data::is_identified(stack)
    {
        lines.push(colored(
            Text::translate(
                "magic.dndclasses.tooltip.cursed",
                vec![curse.display_name()],
            ),
            "dark_red",
        ));
        lines.push(gray_italic(Text::literal("  ").append(curse.description())));
    }
    if data::is_forge_blessed(stack) {
        lines.push(colored(
            Text::translate("magic.dndclasses.tooltip.forge_blessing", vec![]),
            "gold",
        ));
    }
    lines
}

/// `item_tooltip`: rewrites the name line and inserts the magic lines below it.
pub fn item_tooltip(
    host: &dyn mod_api::ClientHost,
    viewer: u128,
    stack: &ItemStack,
    lines: &mut Vec<(Text, u32)>,
) {
    let item_id = crate::items::stack::item_id(host, stack);
    let Some(info) = registry::info_of(&item_id, stack) else {
        return;
    };
    let custom = stack.display_name(host).is_some();
    let rename = potion_rename(&item_id, stack);
    let needs_name = !data::is_identified(stack)
        || data::display_plus(stack) > 0
        || rename.is_some()
        || info.def.is_none();
    if needs_name && let Some(first) = lines.first_mut() {
        let original = first.0.clone();
        first.0 = decorate_name(&info, stack, original, custom, rename);
        first.1 = u32::MAX;
    }
    let mut extra = vec![(tooltip_line(&info, stack), u32::MAX)];
    extra.extend(
        tooltip_extras(stack, viewer)
            .into_iter()
            .map(|l| (l, u32::MAX)),
    );
    let at = 1.min(lines.len());
    lines.splice(at..at, extra);
}

/// `modify_default_components`: tints a registered item's default name with its tier colour.
pub fn modify_default_components(item: &str, components: &mut Map<String, Value>) {
    let Some(def) = registry::def_for(item) else {
        return;
    };
    let color = Value::String(def.tier.color_hex());
    match components.get_mut("minecraft:item_name") {
        Some(Value::Object(name)) => {
            name.insert("color".into(), color);
        }
        Some(other @ Value::String(_)) => {
            let text = other.clone();
            *other = serde_json::json!({ "text": text, "color": color });
        }
        _ => {
            let (ns, path) = item.split_once(':').unwrap_or(("minecraft", item));
            components.insert(
                "minecraft:item_name".into(),
                serde_json::json!({ "translate": format!("item.{ns}.{path}"), "color": color }),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_names_and_articles() {
        assert_eq!(class_name(DndClass::BloodHunter), "Blood Hunter");
        assert_eq!(class_name(DndClass::Wizard), "Wizard");
        assert_eq!(with_article("Artificer"), "an Artificer");
        assert_eq!(
            class_list(&[DndClass::Cleric, DndClass::Paladin]),
            "Cleric or Paladin"
        );
    }

    #[test]
    fn default_names_take_the_tier_colour() {
        let mut components = Map::new();
        modify_default_components("dndclasses:vorpal_sword", &mut components);
        assert_eq!(components["minecraft:item_name"]["color"], "#FF8000");
        let mut untouched = Map::new();
        modify_default_components("minecraft:stone", &mut untouched);
        assert!(untouched.is_empty());
    }
}
