//! Helpers the campaign systems share: text building (Minecraft `Formatting` colours, translation
//! keys with fallbacks, JSON text components) and the field readers data files use (Java
//! `QuestJson`). Every parse failure is an `Err(String)` naming the field, which the loader logs
//! next to the file name, as the Java's `IllegalArgumentException` messages are.

use mod_api::Text;
use mod_api::serde_json::{Map, Value};
use mod_api::text::{TextClick, TextContent, TextHover};

/// A player UUID as hooks hand it over (same as `core::mana::PlayerId`).
pub type PlayerId = u128;

pub type ParseResult<T> = Result<T, String>;

// ------------------------------------------------------------------ text

/// Minecraft's named colours, as `Formatting` names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Black,
    DarkBlue,
    DarkGreen,
    DarkAqua,
    DarkRed,
    DarkPurple,
    Gold,
    Gray,
    DarkGray,
    Blue,
    Green,
    Aqua,
    Red,
    LightPurple,
    Yellow,
    White,
}

impl Color {
    pub fn name(self) -> &'static str {
        match self {
            Color::Black => "black",
            Color::DarkBlue => "dark_blue",
            Color::DarkGreen => "dark_green",
            Color::DarkAqua => "dark_aqua",
            Color::DarkRed => "dark_red",
            Color::DarkPurple => "dark_purple",
            Color::Gold => "gold",
            Color::Gray => "gray",
            Color::DarkGray => "dark_gray",
            Color::Blue => "blue",
            Color::Green => "green",
            Color::Aqua => "aqua",
            Color::Red => "red",
            Color::LightPurple => "light_purple",
            Color::Yellow => "yellow",
            Color::White => "white",
        }
    }

    /// The colour's RGB, for HUD drawing (Formatting's `getColorValue`).
    pub fn rgb(self) -> u32 {
        match self {
            Color::Black => 0x000000,
            Color::DarkBlue => 0x0000AA,
            Color::DarkGreen => 0x00AA00,
            Color::DarkAqua => 0x00AAAA,
            Color::DarkRed => 0xAA0000,
            Color::DarkPurple => 0xAA00AA,
            Color::Gold => 0xFFAA00,
            Color::Gray => 0xAAAAAA,
            Color::DarkGray => 0x555555,
            Color::Blue => 0x5555FF,
            Color::Green => 0x55FF55,
            Color::Aqua => 0x55FFFF,
            Color::Red => 0xFF5555,
            Color::LightPurple => 0xFF55FF,
            Color::Yellow => 0xFFFF55,
            Color::White => 0xFFFFFF,
        }
    }
}

/// `Text.literal`.
pub fn lit(value: impl Into<String>) -> Text {
    Text::literal(value)
}

/// `Text.translatable(key, args)`.
pub fn tr(key: impl Into<String>, args: Vec<Text>) -> Text {
    Text::translate(key, args)
}

/// `Text.translatableWithFallback(key, fallback, args)`.
pub fn tr_or(key: impl Into<String>, fallback: impl Into<String>, args: Vec<Text>) -> Text {
    Text::new(TextContent::Translatable {
        key: key.into(),
        fallback: Some(fallback.into()),
        arguments: args,
    })
}

/// An empty component to append to (`Text.empty()`).
pub fn empty() -> Text {
    Text::literal("")
}

/// Styling in the Java's fluent shape: `text.color(Color::Gold).italic()`.
pub trait TextExt: Sized {
    fn color(self, color: Color) -> Self;
    fn rgb(self, rgb: u32) -> Self;
    fn bold(self) -> Self;
    fn italic(self) -> Self;
    fn not_italic(self) -> Self;
    fn on_click_run(self, command: impl Into<String>) -> Self;
    fn on_click_suggest(self, command: impl Into<String>) -> Self;
    fn hover(self, text: Text) -> Self;
}

impl TextExt for Text {
    fn color(mut self, color: Color) -> Self {
        self.style.color = Some(color.name().to_owned());
        self
    }
    fn rgb(mut self, rgb: u32) -> Self {
        self.style.color = Some(format!("#{:06X}", rgb & 0xFF_FFFF));
        self
    }
    fn bold(mut self) -> Self {
        self.style.bold = Some(true);
        self
    }
    fn italic(mut self) -> Self {
        self.style.italic = Some(true);
        self
    }
    fn not_italic(mut self) -> Self {
        self.style.italic = Some(false);
        self
    }
    fn on_click_run(mut self, command: impl Into<String>) -> Self {
        self.style.click = Some(TextClick::RunCommand(command.into()));
        self
    }
    fn on_click_suggest(mut self, command: impl Into<String>) -> Self {
        self.style.click = Some(TextClick::SuggestCommand(command.into()));
        self
    }
    fn hover(mut self, text: Text) -> Self {
        self.style.hover = Some(TextHover::Text(Box::new(text)));
        self
    }
}

/// "+5" / "-3".
pub fn signed(delta: i32) -> String {
    if delta > 0 {
        format!("+{delta}")
    } else {
        delta.to_string()
    }
}

/// A name for a tag or id path: `dndclasses:bounty/undead` becomes "undead" (Java `shortName`).
pub fn short_name(id: &str) -> String {
    let path = id.split_once(':').map_or(id, |(_, p)| p);
    path.rsplit('/').next().unwrap_or(path).replace('_', " ")
}

/// Splits `ns:path`, defaulting the namespace to `minecraft` as `Identifier` does.
pub fn split_id(id: &str) -> (&str, &str) {
    id.split_once(':').unwrap_or(("minecraft", id))
}

/// The canonical `ns:path` form of an id, or an error naming `what`.
pub fn parse_id(value: &str, what: &str) -> ParseResult<String> {
    let (ns, path) = split_id(value);
    let ok_ns = !ns.is_empty()
        && ns
            .chars()
            .all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_' | '-' | '.'));
    let ok_path = !path.is_empty()
        && path
            .chars()
            .all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_' | '-' | '.' | '/'));
    if ok_ns && ok_path && value.matches(':').count() <= 1 {
        Ok(format!("{ns}:{path}"))
    } else {
        Err(format!("{what}: bad id \"{value}\""))
    }
}

/// The lang key for a registry entry's name: `item.dndclasses.cursed_bone`.
pub fn registry_name_key(kind: &str, id: &str) -> String {
    let (ns, path) = split_id(id);
    format!("{kind}.{ns}.{}", path.replace('/', "."))
}

/// An item's display name (Java `Item.getName()`), falling back to the id's words.
pub fn item_name(id: &str) -> Text {
    tr_or(registry_name_key("item", id), short_name(id), vec![])
}

/// An entity type's display name (Java `EntityType.getName()`).
pub fn entity_name(id: &str) -> Text {
    tr_or(registry_name_key("entity", id), short_name(id), vec![])
}

/// Text in a data file: a plain string is a translation key that falls back to itself (so DM data
/// packs can write literal text); an object or list is a JSON text component.
pub fn json_text(value: Option<&Value>, what: &str) -> ParseResult<Text> {
    let Some(value) = value else {
        return Err(format!("missing text \"{what}\""));
    };
    match value {
        Value::String(s) => Ok(tr_or(s.clone(), s.clone(), vec![])),
        Value::Number(_) | Value::Bool(_) => {
            let s = value.to_string();
            Ok(tr_or(s.clone(), s, vec![]))
        }
        Value::Object(_) | Value::Array(_) => {
            component(value, 0).ok_or_else(|| format!("bad text \"{what}\""))
        }
        Value::Null => Err(format!("bad text \"{what}\"")),
    }
}

pub fn opt_json_text(json: &Map<String, Value>, key: &str) -> ParseResult<Option<Text>> {
    match json.get(key) {
        None => Ok(None),
        Some(v) => json_text(Some(v), key).map(Some),
    }
}

/// Vanilla's JSON text component format (the parts data files use): `text`, `translate` + `with` +
/// `fallback`, `keybind`, `color`, the decorations and `extra`; a list is its first element with the
/// rest appended.
fn component(value: &Value, depth: usize) -> Option<Text> {
    if depth > 32 {
        return None;
    }
    match value {
        Value::String(s) => Some(lit(s.clone())),
        Value::Number(n) => Some(lit(n.to_string())),
        Value::Bool(b) => Some(lit(b.to_string())),
        Value::Array(items) => {
            let mut iter = items.iter();
            let mut first = component(iter.next()?, depth + 1)?;
            for item in iter {
                first = first.append(component(item, depth + 1)?);
            }
            Some(first)
        }
        Value::Object(obj) => {
            let mut text = if let Some(s) = obj.get("text") {
                lit(s
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| s.to_string()))
            } else if let Some(key) = obj.get("translate").and_then(Value::as_str) {
                let args = match obj.get("with") {
                    Some(Value::Array(args)) => args
                        .iter()
                        .map(|a| component(a, depth + 1))
                        .collect::<Option<Vec<_>>>()?,
                    _ => vec![],
                };
                match obj.get("fallback").and_then(Value::as_str) {
                    Some(fb) => tr_or(key, fb, args),
                    None => tr(key, args),
                }
            } else {
                let key = obj.get("keybind").and_then(Value::as_str)?;
                Text::new(TextContent::Keybind(key.to_owned()))
            };
            if let Some(color) = obj.get("color").and_then(Value::as_str) {
                text.style.color = Some(color.to_owned());
            }
            for (key, field) in [
                ("bold", 0),
                ("italic", 1),
                ("underlined", 2),
                ("strikethrough", 3),
                ("obfuscated", 4),
            ] {
                if let Some(b) = obj.get(key).and_then(Value::as_bool) {
                    match field {
                        0 => text.style.bold = Some(b),
                        1 => text.style.italic = Some(b),
                        2 => text.style.underlined = Some(b),
                        3 => text.style.strikethrough = Some(b),
                        _ => text.style.obfuscated = Some(b),
                    }
                }
            }
            if let Some(Value::Array(extra)) = obj.get("extra") {
                for e in extra {
                    text = text.append(component(e, depth + 1)?);
                }
            }
            Some(text)
        }
        Value::Null => None,
    }
}

// ------------------------------------------------------------------ JSON fields

pub fn object<'a>(value: Option<&'a Value>, what: &str) -> ParseResult<&'a Map<String, Value>> {
    value
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{what} must be an object"))
}

pub fn string(json: &Map<String, Value>, key: &str) -> ParseResult<String> {
    json.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("missing or non-string field \"{key}\""))
}

pub fn opt_string(json: &Map<String, Value>, key: &str) -> ParseResult<Option<String>> {
    if json.contains_key(key) {
        string(json, key).map(Some)
    } else {
        Ok(None)
    }
}

pub fn string_or(json: &Map<String, Value>, key: &str, fallback: &str) -> ParseResult<String> {
    Ok(opt_string(json, key)?.unwrap_or_else(|| fallback.to_owned()))
}

/// A whole number from `min` to `max`, or `fallback` when missing.
pub fn integer(
    json: &Map<String, Value>,
    key: &str,
    fallback: i32,
    min: i32,
    max: i32,
) -> ParseResult<i32> {
    let Some(value) = json.get(key) else {
        return Ok(fallback);
    };
    let v = value
        .as_f64()
        .ok_or_else(|| format!("field \"{key}\" must be a number"))?;
    if v != v.round() || v < f64::from(min) || v > f64::from(max) {
        return Err(format!(
            "field \"{key}\" must be a whole number from {min} to {max}"
        ));
    }
    Ok(v as i32)
}

pub fn number(
    json: &Map<String, Value>,
    key: &str,
    fallback: f64,
    min: f64,
    max: f64,
) -> ParseResult<f64> {
    let Some(value) = json.get(key) else {
        return Ok(fallback);
    };
    let v = value
        .as_f64()
        .ok_or_else(|| format!("field \"{key}\" must be a number"))?;
    if v < min || v > max {
        return Err(format!("field \"{key}\" must be from {min} to {max}"));
    }
    Ok(v)
}

pub fn boolean(json: &Map<String, Value>, key: &str, fallback: bool) -> ParseResult<bool> {
    match json.get(key) {
        None => Ok(fallback),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| format!("field \"{key}\" must be true or false")),
    }
}

pub fn id_field(json: &Map<String, Value>, key: &str) -> ParseResult<String> {
    parse_id(&string(json, key)?, &format!("field \"{key}\""))
}

/// A list field; missing means empty. Each element is parsed with `parser`; an error names the index.
pub fn list<T>(
    json: &Map<String, Value>,
    key: &str,
    mut parser: impl FnMut(&Value) -> ParseResult<T>,
) -> ParseResult<Vec<T>> {
    let Some(value) = json.get(key) else {
        return Ok(Vec::new());
    };
    let array = value
        .as_array()
        .ok_or_else(|| format!("field \"{key}\" must be a list"))?;
    array
        .iter()
        .enumerate()
        .map(|(i, v)| parser(v).map_err(|e| format!("{key}[{i}]: {e}")))
        .collect()
}

/// Parses a data file's bytes as a JSON object.
pub fn parse_object(bytes: &[u8]) -> ParseResult<Map<String, Value>> {
    match mod_api::serde_json::from_slice::<Value>(bytes) {
        Ok(Value::Object(obj)) => Ok(obj),
        Ok(_) => Err("not a JSON object".to_owned()),
        Err(e) => Err(e.to_string()),
    }
}

/// The `[quests]`-style log line, written through the standard logger.
pub fn log_info(prefix: &str, line: impl AsRef<str>) {
    // TODO(horizon-api): no host-free logger (the SDK keeps `log` private); lines go to stderr.
    eprintln!("[dndclasses] [{prefix}] {}", line.as_ref());
}

pub fn log_warn(prefix: &str, line: impl AsRef<str>) {
    eprintln!("[dndclasses] WARN [{prefix}] {}", line.as_ref());
}

/// Formats a UUID the way Java prints one (8-4-4-4-12).
pub fn uuid_string(uuid: PlayerId) -> String {
    let s = format!("{uuid:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &s[0..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..32]
    )
}

pub fn parse_uuid(s: &str) -> Option<PlayerId> {
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    u128::from_str_radix(&hex, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::serde_json::json;

    #[test]
    fn short_names() {
        assert_eq!(short_name("dndclasses:bounty/undead"), "undead");
        assert_eq!(short_name("dndclasses:goblin_camp"), "goblin camp");
    }

    #[test]
    fn ids() {
        assert_eq!(parse_id("stone", "x").unwrap(), "minecraft:stone");
        assert!(parse_id("Bad:Id", "x").is_err());
        assert_eq!(
            registry_name_key("item", "dndclasses:cursed_bone"),
            "item.dndclasses.cursed_bone"
        );
    }

    #[test]
    fn integers_are_checked() {
        let obj = json!({"a": 3, "b": 2.5, "c": 99})
            .as_object()
            .unwrap()
            .clone();
        assert_eq!(integer(&obj, "a", 0, 0, 10), Ok(3));
        assert!(integer(&obj, "b", 0, 0, 10).is_err());
        assert!(integer(&obj, "c", 0, 0, 10).is_err());
        assert_eq!(integer(&obj, "missing", 7, 0, 10), Ok(7));
    }

    #[test]
    fn text_components() {
        let t = json_text(Some(&json!("quest.x")), "t").unwrap();
        assert_eq!(t.plain(), "quest.x");
        let t = json_text(
            Some(&json!({"text": "Hi ", "color": "gold", "extra": [{"text": "there"}]})),
            "t",
        )
        .unwrap();
        assert_eq!(t.plain(), "Hi there");
        assert_eq!(t.style.color.as_deref(), Some("gold"));
    }

    #[test]
    fn uuids_round_trip() {
        let u = 0x0123_4567_89ab_cdef_0123_4567_89ab_cdefu128;
        assert_eq!(parse_uuid(&uuid_string(u)), Some(u));
    }
}

// ------------------------------------------------------------------ randomness

thread_local! {
    static RNG: std::cell::Cell<u64> = std::cell::Cell::new({
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        t | 1
    });
}

/// The next value of a per-thread xorshift generator (the Java used the entity's or world's
/// `Random`; draws here are game logic only, never worldgen).
pub fn random_u64() -> u64 {
    RNG.with(|c| {
        let mut x = c.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        c.set(x);
        x
    })
}

/// Uniform in [0, 1).
pub fn random_f64() -> f64 {
    (random_u64() >> 11) as f64 / (1u64 << 53) as f64
}

/// Uniform in [0, bound) (`Random.nextInt(bound)`); 0 for a bound of 0 or less.
pub fn random_int(bound: i32) -> i32 {
    if bound <= 0 {
        0
    } else {
        (random_u64() % bound as u64) as i32
    }
}
