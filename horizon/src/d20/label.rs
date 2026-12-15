//! A small, sendable stand-in for a translatable `Text`: a translation key (or literal) with arguments.
//! Rolls carry their HUD labels as these so they can cross the wire (`Text` has no `PayloadCodec`).

use mod_api::Text;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Label {
    /// True: `text` is a translation key; false: literal text.
    pub translate: bool,
    pub text: String,
    pub args: Vec<Label>,
}

impl Label {
    pub fn tr(key: impl Into<String>) -> Label {
        Label {
            translate: true,
            text: key.into(),
            args: Vec::new(),
        }
    }

    pub fn tr_args(key: impl Into<String>, args: Vec<Label>) -> Label {
        Label {
            translate: true,
            text: key.into(),
            args,
        }
    }

    pub fn literal(text: impl Into<String>) -> Label {
        Label {
            translate: false,
            text: text.into(),
            args: Vec::new(),
        }
    }

    pub fn empty() -> Label {
        Label::literal("")
    }

    pub fn is_empty(&self) -> bool {
        !self.translate && self.text.is_empty()
    }

    /// The key (or literal), for logs: a dedicated server has no language loaded anyway.
    pub fn key_or_text(&self) -> &str {
        &self.text
    }

    pub fn to_text(&self) -> Text {
        if self.translate {
            Text::translate(
                self.text.clone(),
                self.args.iter().map(Label::to_text).collect(),
            )
        } else {
            Text::literal(self.text.clone())
        }
    }

    /// Flat wire form: `[translate as "1"/"0", text, argc, args...]`, depth-first.
    pub fn encode(&self, out: &mut Vec<String>) {
        out.push(if self.translate {
            "1".into()
        } else {
            "0".into()
        });
        out.push(self.text.clone());
        out.push(self.args.len().to_string());
        for a in &self.args {
            a.encode(out);
        }
    }

    pub fn decode(parts: &mut std::slice::Iter<'_, String>) -> Option<Label> {
        let translate = parts.next()? == "1";
        let text = parts.next()?.clone();
        let n: usize = parts.next()?.parse().ok()?;
        let mut args = Vec::with_capacity(n.min(8));
        for _ in 0..n.min(8) {
            args.push(Label::decode(parts)?);
        }
        Some(Label {
            translate,
            text,
            args,
        })
    }

    pub fn to_wire(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.encode(&mut out);
        out
    }

    pub fn from_wire(parts: &[String]) -> Label {
        Label::decode(&mut parts.iter()).unwrap_or_else(Label::empty)
    }
}

impl From<&str> for Label {
    /// A `&str` is a translation key, as the Java `label(String translationKey)` overloads take it.
    fn from(key: &str) -> Label {
        Label::tr(key)
    }
}

impl From<String> for Label {
    fn from(key: String) -> Label {
        Label::tr(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_round_trip() {
        let l = Label::tr_args(
            "save.dndclasses.effect.no_damage_note",
            vec![Label::tr("feature.dndclasses.evasion")],
        );
        assert_eq!(Label::from_wire(&l.to_wire()), l);
        assert_eq!(Label::from_wire(&[]), Label::empty());
    }
}
