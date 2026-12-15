//! The mod config (Java `FAConfig` / `ConfigValues`, `config/dndclasses/dndclasses.json`) as Horizon mod settings
//! on the mod's page in Options > Mods: `apply_armor_effects`, `show_descriptions`, `descriptions_length` and
//! `save_rolls` (Java `SaveRollsMode`). `applyModifiers` has no setting: the armour's attribute modifiers are
//! declared in the item data with its default (GAPS.md).

use mod_api::{ClientHost, Host, Registrar, SettingSpec, Text};

use crate::core::MOD_ID;

pub const APPLY_ARMOR_EFFECTS: &str = "apply_armor_effects";
pub const SHOW_DESCRIPTIONS: &str = "show_descriptions";
pub const DESCRIPTIONS_LENGTH: &str = "descriptions_length";
pub const SAVE_ROLLS: &str = "save_rolls";

/// Java `ConfigValues` defaults (`FAConfig.loadDefaults`).
const DEFAULT_DESCRIPTIONS_LENGTH: f64 = 250.0;

/// How the client shows saving throws (Java `SaveRollsMode`), in the setting's option order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveRolls {
    /// Compact rows to the right of the crosshair (default).
    Compact,
    /// On the big roll panel under the crosshair, when it isn't showing a check.
    Full,
    /// Not shown; natural 20s and 1s still play their sound.
    Off,
}

impl SaveRolls {
    const ALL: [SaveRolls; 3] = [SaveRolls::Compact, SaveRolls::Full, SaveRolls::Off];

    fn id(self) -> &'static str {
        match self {
            SaveRolls::Compact => "compact",
            SaveRolls::Full => "full",
            SaveRolls::Off => "off",
        }
    }
}

fn key(setting: &str) -> String {
    format!("config.dndclasses.{setting}")
}

fn spec(spec: SettingSpec) -> SettingSpec {
    let tooltip = format!("{}.tooltip", spec.label);
    spec.tooltip(tooltip)
}

/// Registers the settings (from `Hooks::register`).
pub fn register(r: &mut dyn Registrar) {
    let specs = [
        spec(SettingSpec::toggle(
            APPLY_ARMOR_EFFECTS,
            key(APPLY_ARMOR_EFFECTS),
            true,
        )),
        spec(SettingSpec::toggle(
            SHOW_DESCRIPTIONS,
            key(SHOW_DESCRIPTIONS),
            true,
        )),
        // Java falls back to 250 outside 20..=1000.
        spec(SettingSpec::range(
            DESCRIPTIONS_LENGTH,
            key(DESCRIPTIONS_LENGTH),
            20.0,
            1000.0,
            10.0,
            DEFAULT_DESCRIPTIONS_LENGTH,
        )),
        spec(SettingSpec::choice(
            SAVE_ROLLS,
            key(SAVE_ROLLS),
            SaveRolls::ALL.map(|m| format!("{}.{}", key(SAVE_ROLLS), m.id())),
            0,
        )),
    ];
    for s in specs {
        let k = s.key.clone();
        if let Err(e) = r.register_setting(s) {
            log::warn!("[Config] setting {k} refused: {e}");
        }
    }
}

/// Java `FAConfig.applyArmorEffects` (server: the full-set effects). Read raw so the server side sees it too; a
/// dedicated server has no settings page and keeps the default.
pub fn apply_armor_effects(host: &dyn Host) -> bool {
    host.setting(MOD_ID, APPLY_ARMOR_EFFECTS).as_deref() != Some("false")
}

/// Java `FAConfig.showDescriptions` (client tooltips).
pub fn show_descriptions(host: &dyn ClientHost) -> bool {
    host.setting_bool(SHOW_DESCRIPTIONS).unwrap_or(true)
}

/// Java `FAConfig.descrtiptionsLength`: the description wrap width in GUI pixels.
pub fn descriptions_length(host: &dyn ClientHost) -> i32 {
    host.setting_f64(DESCRIPTIONS_LENGTH)
        .filter(|w| (20.0..=1000.0).contains(w))
        .unwrap_or(DEFAULT_DESCRIPTIONS_LENGTH) as i32
}

/// Java `SaveRollsMode.current()`.
pub fn save_rolls(host: &dyn ClientHost) -> SaveRolls {
    host.setting_choice(SAVE_ROLLS)
        .and_then(|i| SaveRolls::ALL.get(i as usize).copied())
        .unwrap_or(SaveRolls::Compact)
}

/// Java `ArmorTooltips.appendDescription`: `<item key>.tooltip`, word-wrapped at `descriptions_length`, in grey;
/// only with `show_descriptions` (Java `DndArmorItem` / racial gear `appendTooltip`).
pub fn append_description(host: &dyn ClientHost, item_key: &str, lines: &mut Vec<(Text, u32)>) {
    if !show_descriptions(host) {
        return;
    }
    let max = descriptions_length(host);
    let key = format!("{item_key}.tooltip");
    let text = host
        .text_string(&Text::translate(key.clone(), vec![]))
        .unwrap_or(key);
    let width = |s: &str| {
        host.text_width(&Text::literal(s.to_owned()))
            .unwrap_or(s.chars().count() as i32 * 6)
    };
    for line in wrap(&text, max, width) {
        lines.push((crate::items::colored(Text::literal(line), "gray"), u32::MAX));
    }
}

/// Splits on newlines, then fills each line word by word up to `max` pixels (a word wider than `max` gets its own
/// line, as in Java).
fn wrap(text: &str, max: i32, width: impl Fn(&str) -> i32) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.split('\n') {
        let mut current = String::new();
        for word in line.split(' ') {
            if !current.is_empty() && width(&format!("{current} {word}")) > max {
                out.push(std::mem::take(&mut current));
            }
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
        }
        if !current.is_empty() {
            out.push(current);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_by_width() {
        let w = |s: &str| s.len() as i32;
        assert_eq!(
            wrap("aa bb cc\ndd", 5, w),
            vec!["aa bb".to_owned(), "cc".to_owned(), "dd".to_owned()]
        );
        assert_eq!(
            wrap("longword x", 3, w),
            vec!["longword".to_owned(), "x".to_owned()]
        );
    }
}
