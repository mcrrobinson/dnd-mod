//! HUD layers: features add a layer with [`add_layer`] from `Hooks::register`; `lib.rs` hands
//! `register_gui_layers` and `gui_layer_draw` to this module.

use std::sync::RwLock;

use mod_api::{ClientHost, DrawContext, GuiLayer, GuiLayerPlacement};

pub type DrawLayer = fn(&dyn ClientHost, &mut dyn DrawContext);

struct Layer {
    id: String,
    placement: GuiLayerPlacement,
    draw: DrawLayer,
}

static LAYERS: RwLock<Vec<Layer>> = RwLock::new(Vec::new());

/// Adds a layer `dndclasses:<name>` drawn by `draw`, placed relative to a vanilla layer
/// (`minecraft:player_health`, `minecraft:hotbar`...) or another of ours.
pub fn add_layer(name: &str, placement: GuiLayerPlacement, draw: DrawLayer) {
    LAYERS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(Layer {
            id: format!("{}:{name}", crate::core::MOD_ID),
            placement,
            draw,
        });
}

pub fn register_gui_layers(layers: &mut Vec<GuiLayer>) {
    for layer in LAYERS.read().unwrap_or_else(|e| e.into_inner()).iter() {
        layers.push(GuiLayer {
            id: layer.id.clone(),
            placement: layer.placement.clone(),
        });
    }
}

pub fn draw(host: &dyn ClientHost, layer: &str, draw: &mut dyn DrawContext) {
    let found = LAYERS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|l| l.id == layer)
        .map(|l| l.draw);
    if let Some(f) = found {
        f(host, draw);
    }
}

/// A translated string for drawing (the client's language).
pub fn tr(host: &dyn ClientHost, key: &str) -> String {
    host.text_string(&mod_api::Text::translate(key, vec![]))
        .unwrap_or_else(|_| key.to_owned())
}
