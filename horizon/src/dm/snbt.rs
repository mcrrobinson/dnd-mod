//! A small SNBT reader and JSON-to-NBT conversion for data files (Java `StringNbtReader.parse` and
//! `Dynamic.convert(JsonOps -> NbtOps)`).
//! TODO(horizon-api): the mod API has no public SNBT-to-Compound parser (only `item_from_snbt`), so the
//! campaign carries its own.

use mod_api::serde_json::Value;
use mod_api::{Compound, Tag};

const MAX_DEPTH: usize = 512;

/// Parses an SNBT compound (`{a:1b,b:"x",c:[1,2]}`).
pub fn parse_compound(text: &str) -> Result<Compound, String> {
    let mut reader = SnbtReader {
        chars: text.chars().collect(),
        pos: 0,
    };
    reader.skip_ws();
    let tag = reader.value(0)?;
    reader.skip_ws();
    if reader.pos != reader.chars.len() {
        return Err(format!("trailing data at {}", reader.pos));
    }
    match tag {
        Tag::Compound(c) => Ok(c),
        _ => Err("nbt must be a compound".to_owned()),
    }
}

/// Converts a JSON object to a compound: whole numbers become ints, other numbers doubles,
/// booleans bytes, arrays lists.
pub fn json_compound(value: &Value) -> Result<Compound, String> {
    match json_tag(value)? {
        Tag::Compound(c) => Ok(c),
        _ => Err("nbt must be an object".to_owned()),
    }
}

fn json_tag(value: &Value) -> Result<Tag, String> {
    Ok(match value {
        Value::Null => return Err("null in nbt".to_owned()),
        Value::Bool(b) => Tag::Byte(i8::from(*b)),
        Value::Number(n) => match n.as_i64() {
            Some(i) if i32::try_from(i).is_ok() => Tag::Int(i as i32),
            Some(i) => Tag::Long(i),
            None => Tag::Double(n.as_f64().unwrap_or(0.0).to_bits()),
        },
        Value::String(s) => Tag::String(s.as_str().into()),
        Value::Array(items) => Tag::List(items.iter().map(json_tag).collect::<Result<_, _>>()?),
        Value::Object(map) => {
            let mut c = Compound::new();
            for (k, v) in map {
                c.insert(k.as_str().into(), json_tag(v)?);
            }
            Tag::Compound(c)
        }
    })
}

struct SnbtReader {
    chars: Vec<char>,
    pos: usize,
}

impl SnbtReader {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, c: char) -> Result<(), String> {
        self.skip_ws();
        if self.peek() == Some(c) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("expected '{c}' at {}", self.pos))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Tag, String> {
        if depth > MAX_DEPTH {
            return Err("nbt nested too deeply".to_owned());
        }
        self.skip_ws();
        match self.peek() {
            Some('{') => self.compound(depth),
            Some('[') => self.list(depth),
            Some('"' | '\'') => Ok(Tag::String(self.quoted()?.as_str().into())),
            Some(_) => {
                let word = self.word();
                if word.is_empty() {
                    return Err(format!("expected a value at {}", self.pos));
                }
                Ok(typed_word(&word))
            }
            None => Err("unexpected end of nbt".to_owned()),
        }
    }

    fn compound(&mut self, depth: usize) -> Result<Tag, String> {
        self.expect('{')?;
        let mut c = Compound::new();
        self.skip_ws();
        if self.peek() == Some('}') {
            self.pos += 1;
            return Ok(Tag::Compound(c));
        }
        loop {
            self.skip_ws();
            let key = if matches!(self.peek(), Some('"' | '\'')) {
                self.quoted()?
            } else {
                self.word()
            };
            if key.is_empty() {
                return Err(format!("expected a key at {}", self.pos));
            }
            self.expect(':')?;
            let v = self.value(depth + 1)?;
            c.insert(key.as_str().into(), v);
            self.skip_ws();
            match self.peek() {
                Some(',') => {
                    self.pos += 1;
                    self.skip_ws();
                    if self.peek() == Some('}') {
                        self.pos += 1;
                        return Ok(Tag::Compound(c));
                    }
                }
                Some('}') => {
                    self.pos += 1;
                    return Ok(Tag::Compound(c));
                }
                _ => return Err(format!("expected ',' or '}}' at {}", self.pos)),
            }
        }
    }

    fn list(&mut self, depth: usize) -> Result<Tag, String> {
        self.expect('[')?;
        // Typed arrays: [B;1b,2b], [I;1,2], [L;1l].
        if matches!(self.peek(), Some('B' | 'I' | 'L'))
            && self.chars.get(self.pos + 1) == Some(&';')
        {
            let kind = self.peek().unwrap_or('I');
            self.pos += 2;
            let mut values = Vec::new();
            loop {
                self.skip_ws();
                if self.peek() == Some(']') {
                    self.pos += 1;
                    break;
                }
                let word = self.word();
                let digits = word.trim_end_matches(['b', 'B', 'l', 'L']);
                values.push(
                    digits
                        .parse::<i64>()
                        .map_err(|_| format!("bad array element {word}"))?,
                );
                self.skip_ws();
                if self.peek() == Some(',') {
                    self.pos += 1;
                }
            }
            return Ok(match kind {
                'B' => Tag::ByteArray(values.into_iter().map(|v| v as i8 as u8).collect()),
                'L' => Tag::LongArray(values),
                _ => Tag::IntArray(values.into_iter().map(|v| v as i32).collect()),
            });
        }
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(']') {
                self.pos += 1;
                return Ok(Tag::List(items));
            }
            items.push(self.value(depth + 1)?);
            self.skip_ws();
            match self.peek() {
                Some(',') => self.pos += 1,
                Some(']') => {}
                _ => return Err(format!("expected ',' or ']' at {}", self.pos)),
            }
        }
    }

    fn quoted(&mut self) -> Result<String, String> {
        let quote = self.peek().unwrap_or('"');
        self.pos += 1;
        let mut out = String::new();
        while let Some(c) = self.peek() {
            self.pos += 1;
            if c == '\\' {
                if let Some(next) = self.peek() {
                    out.push(next);
                    self.pos += 1;
                }
            } else if c == quote {
                return Ok(out);
            } else {
                out.push(c);
            }
        }
        Err("unterminated string in nbt".to_owned())
    }

    fn word(&mut self) -> String {
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+'))
        {
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }
}

/// An unquoted value: a number with an optional type suffix, `true`/`false`, or a bare string.
fn typed_word(word: &str) -> Tag {
    let lower = word.to_ascii_lowercase();
    if lower == "true" {
        return Tag::Byte(1);
    }
    if lower == "false" {
        return Tag::Byte(0);
    }
    let (body, suffix) = match lower.chars().last() {
        Some(c @ ('b' | 's' | 'l' | 'f' | 'd')) => (&lower[..lower.len() - 1], Some(c)),
        _ => (lower.as_str(), None),
    };
    let tag = match suffix {
        Some('b') => body.parse::<i8>().ok().map(Tag::Byte),
        Some('s') => body.parse::<i16>().ok().map(Tag::Short),
        Some('l') => body.parse::<i64>().ok().map(Tag::Long),
        Some('f') => body.parse::<f32>().ok().map(|v| Tag::Float(v.to_bits())),
        Some('d') => body.parse::<f64>().ok().map(|v| Tag::Double(v.to_bits())),
        _ => body.parse::<i32>().ok().map(Tag::Int).or_else(|| {
            if body.contains('.') {
                body.parse::<f64>().ok().map(|v| Tag::Double(v.to_bits()))
            } else {
                None
            }
        }),
    };
    tag.unwrap_or_else(|| Tag::String(word.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get<'a>(c: &'a Compound, key: &str) -> &'a Tag {
        c.iter()
            .find(|(k, _)| k.to_string_lossy() == key)
            .map(|(_, v)| v)
            .expect(key)
    }

    #[test]
    fn parses_typed_values() {
        let c = parse_compound(
            "{a:1b, b:2s, c:3, d:4l, e:0.5f, f:1.5, g:\"hi\", h:'x\\'y', i:true, j:word}",
        )
        .unwrap();
        assert!(matches!(get(&c, "a"), Tag::Byte(1)));
        assert!(matches!(get(&c, "b"), Tag::Short(2)));
        assert!(matches!(get(&c, "c"), Tag::Int(3)));
        assert!(matches!(get(&c, "d"), Tag::Long(4)));
        assert!(matches!(get(&c, "e"), Tag::Float(b) if f32::from_bits(*b) == 0.5));
        assert!(matches!(get(&c, "f"), Tag::Double(b) if f64::from_bits(*b) == 1.5));
        assert!(matches!(get(&c, "g"), Tag::String(s) if s.to_string_lossy() == "hi"));
        assert!(matches!(get(&c, "h"), Tag::String(s) if s.to_string_lossy() == "x'y"));
        assert!(matches!(get(&c, "i"), Tag::Byte(1)));
        assert!(matches!(get(&c, "j"), Tag::String(s) if s.to_string_lossy() == "word"));
    }

    #[test]
    fn parses_nested_lists_and_arrays() {
        let c =
            parse_compound("{L:[{id:\"minecraft:bow\",Count:1b},{}],A:[I;1,2,3],D:[0f,0.085f],}")
                .unwrap();
        assert!(matches!(get(&c, "L"), Tag::List(v) if v.len() == 2));
        assert!(matches!(get(&c, "A"), Tag::IntArray(v) if v == &[1, 2, 3]));
        assert!(matches!(get(&c, "D"), Tag::List(v) if v.len() == 2));
        assert!(parse_compound("{a:").is_err());
        assert!(parse_compound("[1]").is_err());
    }

    #[test]
    fn converts_json() {
        let v: Value =
            mod_api::serde_json::from_str(r#"{"a":1,"b":1.5,"c":true,"d":["x"]}"#).unwrap();
        let c = json_compound(&v).unwrap();
        assert!(matches!(get(&c, "a"), Tag::Int(1)));
        assert!(matches!(get(&c, "c"), Tag::Byte(1)));
        assert!(matches!(get(&c, "d"), Tag::List(_)));
    }
}
