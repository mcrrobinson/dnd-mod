//! A GeckoLib-equivalent for Horizon: the mod's Bedrock-format models (`geo/*.geo.json`) and
//! animations (`animations/*.animation.json`) are parsed here, baked into a vanilla-frame
//! [`mod_api::ModelPart`] tree, posed each frame from the sampled animations and drawn with
//! `BlockEntityDrawContext::model_part` by [`renderer::GeoRenderer`].
//!
//! The files are the Java mod's own (not Mojang's), embedded from `res/` so the client needs no
//! resource read at render time. Server code that needs bone positions (multipart dragons) reads
//! the same [`GeoAsset`]s.

pub mod animation;
pub mod controller;
pub mod json;
pub mod model;
pub mod molang;
pub mod renderer;
pub mod sync;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use animation::Animation;
use model::GeoModel;

/// A model and its animations, with each animation's bone tracks bound to the model's bones.
pub struct GeoAsset {
    pub key: &'static str,
    pub model: GeoModel,
    pub animations: Vec<Animation>,
    /// For each animation, for each of its bone tracks, the model bone it moves.
    pub bindings: Vec<Vec<Option<usize>>>,
}

impl GeoAsset {
    pub fn animation(&self, name: &str) -> Option<usize> {
        self.animations.iter().position(|a| a.name == name)
    }

    fn new(key: &'static str, model: GeoModel, animations: Vec<Animation>) -> Self {
        let bindings = animations
            .iter()
            .map(|a| a.bones.iter().map(|b| model.bone(&b.bone)).collect())
            .collect();
        GeoAsset {
            key,
            model,
            animations,
            bindings,
        }
    }
}

macro_rules! res {
    ($($key:literal => $geo:literal, $anim:expr;)*) => {
        /// `(key, geo json, animation json)`: the key is the Java model id's path
        /// (`dndclasses:owlbear` loads `geo/entity/owlbear.geo.json`).
        const FILES: &[(&str, &str, Option<&str>)] = &[
            $(($key, include_str!(concat!("res/", $geo, ".geo.json")), $anim),)*
        ];
    };
}

res! {
    "ancient_dragon" => "ancient_dragon", Some(include_str!("res/ancient_dragon.animation.json"));
    "basilisk" => "basilisk", Some(include_str!("res/basilisk.animation.json"));
    "beholder" => "beholder", Some(include_str!("res/beholder.animation.json"));
    "gelatinous_cube" => "gelatinous_cube", Some(include_str!("res/gelatinous_cube.animation.json"));
    "goblin_warlord" => "goblin_warlord", Some(include_str!("res/goblin_warlord.animation.json"));
    "goblin_warrior" => "goblin_warrior", Some(include_str!("res/goblin_warrior.animation.json"));
    "kobold" => "kobold", Some(include_str!("res/kobold.animation.json"));
    "lich" => "lich", Some(include_str!("res/lich.animation.json"));
    "lightning_chaser" => "lightning_chaser", Some(include_str!("res/lightning_chaser.animation.json"));
    "magmamuncher" => "magmamuncher", Some(include_str!("res/magmamuncher.animation.json"));
    "medusa" => "medusa", Some(include_str!("res/medusa.animation.json"));
    "mimic" => "mimic", Some(include_str!("res/mimic.animation.json"));
    "mind_flayer" => "mind_flayer", Some(include_str!("res/mind_flayer.animation.json"));
    "owlbear" => "owlbear", Some(include_str!("res/owlbear.animation.json"));
    "phylactery" => "phylactery", Some(include_str!("res/phylactery.animation.json"));
    "river_pikehorn" => "river_pikehorn", Some(include_str!("res/river_pikehorn.animation.json"));
    "rust_monster" => "rust_monster", Some(include_str!("res/rust_monster.animation.json"));
    "troll" => "troll", Some(include_str!("res/troll.animation.json"));
    "wyvern" => "wyvern", Some(include_str!("res/wyvern.animation.json"));
}

fn load(key: &'static str) -> Result<GeoAsset, String> {
    let (_, geo, anim) = FILES
        .iter()
        .find(|(k, _, _)| *k == key)
        .ok_or_else(|| format!("no geo model {key}"))?;
    let model = model::parse_geo(geo).map_err(|e| format!("{key}.geo.json: {e}"))?;
    let animations = match anim {
        Some(text) => {
            animation::parse_animations(text).map_err(|e| format!("{key}.animation.json: {e}"))?
        }
        None => Vec::new(),
    };
    Ok(GeoAsset::new(key, model, animations))
}

/// The parsed asset for `key`, loaded once on first use (either side). A file that fails to
/// parse is logged once and answers `None` from then on.
type Cache = Mutex<HashMap<&'static str, Option<Arc<GeoAsset>>>>;

pub fn asset(key: &'static str) -> Option<Arc<GeoAsset>> {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock().ok()?;
    cache
        .entry(key)
        .or_insert_with(|| match load(key) {
            Ok(asset) => Some(Arc::new(asset)),
            Err(e) => {
                log::error!("[dndclasses] geo model failed to load: {e}");
                None
            }
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_embedded_file_parses_and_binds() {
        for (key, _, _) in FILES {
            let asset = load(key).unwrap_or_else(|e| panic!("{e}"));
            assert!(!asset.model.bones.is_empty(), "{key} has no bones");
            // Every animated bone exists in its model (a typo would silently not animate).
            for (a, binds) in asset.animations.iter().zip(&asset.bindings) {
                for (track, bone) in a.bones.iter().zip(binds) {
                    assert!(
                        bone.is_some(),
                        "{key}: animation {} moves missing bone {}",
                        a.name,
                        track.bone
                    );
                }
            }
        }
    }

    #[test]
    fn owlbear_has_the_java_animations() {
        let owlbear = asset("owlbear").unwrap();
        for name in ["idle", "walk", "run", "hug", "swipe", "swipe_left", "roar"] {
            assert!(owlbear.animation(name).is_some(), "missing {name}");
        }
        assert!(owlbear.model.bone("head").is_some());
    }
}
