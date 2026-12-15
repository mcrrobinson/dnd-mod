//! `GeoEntityRenderer`: draws a living mob type from its geo model, posed by its animation
//! layers each frame, in place of the template's own model.
//!
//! The draw follows GeckoLib's `GeoEntityRenderer` (turn by `180 - bodyYaw`, the death tip-over,
//! `withScale`) in vanilla's model frame (`scale(-1, -1, 1)`, `translate(0, -1.501, 0)`), which is
//! the frame `model.rs` bakes the tree in.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use mod_api::{
    BlockEntityDrawContext, EntityRenderState, EntityRenderer, LivingRenderState, ModelPart,
    PartPose,
};

use super::controller::{BonePose, Layer};
use super::{GeoAsset, sync};

/// What a mob's animation choice reads this frame.
pub struct AnimView<'a> {
    pub entity: &'a EntityRenderState,
    pub living: Option<&'a LivingRenderState>,
    /// The mob's synced state bits ([`sync::AnimSync::flags`]).
    pub flags: u32,
    /// GeckoLib's `isMoving`: the limb swing amount outside ±0.15.
    pub moving: bool,
}

impl AnimView<'_> {
    pub fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }
}

/// One mob type's look: its model, texture and animation choice (a Java `GeoModel` plus the
/// `registerControllers` predicate).
pub trait GeoVisual: Send + Sync + 'static {
    /// The geo asset key (`owlbear`).
    fn asset(&self) -> &'static str;
    /// The texture sprite (`dndclasses:entity/owlbear`).
    fn texture(&self, view: &AnimView<'_>) -> &'static str;
    /// `GeoRenderer.withScale`.
    fn scale(&self) -> f32 {
        1.0
    }
    /// `DefaultedEntityGeoModel(id, true)`: the `head` bone follows where the mob looks.
    fn turns_head(&self) -> bool {
        false
    }
    /// The base controller's transition, in ticks.
    fn base_transition(&self) -> f32 {
        4.0
    }
    /// The base controller's predicate: the looping animation to play now.
    fn base_animation(&self, view: &AnimView<'_>) -> Option<&'static str>;
    /// A glow mask drawn full bright over the model (`AutoGlowingGeoLayer`).
    fn glowmask(&self) -> Option<&'static str> {
        None
    }
    /// Last word on the bone offsets (`setCustomAnimations`).
    fn adjust(&self, _asset: &GeoAsset, _view: &AnimView<'_>, _pose: &mut [BonePose]) {}
    /// A second texture drawn over the model at its own light (the mimic's mouth over the chest).
    fn overlay(&self, _view: &AnimView<'_>) -> Option<&'static str> {
        None
    }
    /// `getDeathMaxRotation`: how far it tips over dying, in degrees.
    fn death_rotation(&self) -> f32 {
        90.0
    }
    /// Draws extras before the model, from the mob's feet, unturned (the cube's absorbed items).
    fn draw_extra(&self, _view: &AnimView<'_>, _draw: &mut dyn BlockEntityDrawContext) {}
}

struct EntityAnim {
    base: Layer,
    action: Layer,
    seq: i32,
    seen: u64,
}

struct State {
    tree: Option<ModelPart>,
    entities: HashMap<u32, EntityAnim>,
    frame: u64,
    pose: Vec<BonePose>,
}

pub struct GeoRenderer {
    visual: Arc<dyn GeoVisual>,
    state: Mutex<State>,
}

impl GeoRenderer {
    pub fn new(visual: Arc<dyn GeoVisual>) -> Self {
        GeoRenderer {
            visual,
            state: Mutex::new(State {
                tree: None,
                entities: HashMap::new(),
                frame: 0,
                pose: Vec::new(),
            }),
        }
    }
}

/// `full bright` light for glow masks: sky 15 (bits 0..8) and block 15 (bits 8..16), times 16.
const FULL_BRIGHT: u32 = 0x0000_F0F0;

impl EntityRenderer for GeoRenderer {
    fn submit(
        &self,
        entity: &EntityRenderState,
        draw: &mut dyn BlockEntityDrawContext,
    ) -> Result<(), String> {
        let Some(asset) = super::asset(self.visual.asset()) else {
            return Err(format!("geo model {} is missing", self.visual.asset()));
        };
        let mut guard = self
            .state
            .lock()
            .map_err(|_| "geo renderer state poisoned".to_owned())?;
        let state = &mut *guard;
        state.frame += 1;
        let frame = state.frame;
        if state.frame % 600 == 0 {
            state.entities.retain(|_, e| frame - e.seen < 600);
        }
        let tree = state.tree.get_or_insert_with(|| asset.model.root.clone());

        let synced = sync::client_state(entity.id);
        let living = entity.living.as_ref();
        let view = AnimView {
            entity,
            living,
            flags: synced.flags,
            moving: living.is_some_and(|l| l.walk_animation_speed.abs() >= 0.15),
        };
        let age = entity.age;
        let visual = &self.visual;
        let anim = state
            .entities
            .entry(entity.id)
            .or_insert_with(|| EntityAnim {
                base: Layer::new(visual.base_transition()),
                action: Layer::new(0.0),
                seq: synced.seq,
                seen: frame,
            });
        anim.seen = frame;
        if synced.seq != anim.seq {
            anim.seq = synced.seq;
            if let Some(i) = asset.animation(&synced.trigger) {
                anim.action.trigger(&asset, i, age);
            }
        }
        let base = visual
            .base_animation(&view)
            .and_then(|n| asset.animation(n));
        anim.base.set(&asset, base, age);

        state.pose.clear();
        state
            .pose
            .resize(asset.model.bones.len(), BonePose::default());
        anim.base.apply(&asset, age, &mut state.pose);
        anim.action.apply(&asset, age, &mut state.pose);
        if visual.turns_head()
            && let (Some(head), Some(l)) = (asset.model.bone("head"), living)
        {
            // `setCustomAnimations`: the head bone takes the look, over the animation.
            state.pose[head].rot[0] = l.x_rot.to_radians() - asset.model.bones[head].rest.x_rot;
            state.pose[head].rot[1] = l.y_rot.to_radians() - asset.model.bones[head].rest.y_rot;
        }
        visual.adjust(&asset, &view, &mut state.pose);
        let mut index = 0;
        pose_tree(tree, &asset, &state.pose, &mut index);

        visual.draw_extra(&view, draw);
        draw.push();
        if let Some(l) = living {
            draw.rotate_about([0.0, 1.0, 0.0], 180.0 - l.body_rot, [0.0; 3]);
            if l.death_time > 0.0 {
                // `LivingEntityRenderer.setupRotations`' tip-over, 90 degrees.
                let f = ((l.death_time - 1.0) / 20.0 * 1.6).max(0.0).sqrt().min(1.0);
                draw.rotate_about([0.0, 0.0, 1.0], f * visual.death_rotation(), [0.0; 3]);
            }
            let s = l.scale * l.age_scale;
            draw.scale([s, s, s]);
        } else {
            draw.rotate_about([0.0, 1.0, 0.0], 180.0 - entity.yaw, [0.0; 3]);
        }
        let s = visual.scale();
        draw.scale([s, s, s]);
        draw.scale([-1.0, -1.0, 1.0]);
        draw.translate([0.0, -1.501, 0.0]);
        let tint = if living.is_some_and(|l| l.has_red_overlay) {
            0xFF9999
        } else {
            0xFFFFFF
        };
        let texture = visual.texture(&view);
        let drawn = draw.model_part(tree, texture, tint);
        if let Some(overlay) = visual.overlay(&view) {
            draw.model_part(tree, overlay, tint);
        }
        if let Some(glow) = visual.glowmask() {
            let light = draw.light();
            draw.set_light(FULL_BRIGHT);
            draw.model_part(tree, glow, 0xFFFFFF);
            draw.set_light(light);
        }
        draw.pop();
        if !drawn {
            return Err(format!("unknown sprite {texture}"));
        }
        Ok(())
    }
}

/// Loads each bone's rest pose plus this frame's offsets, in the bake's depth-first order.
fn pose_tree(part: &mut ModelPart, asset: &GeoAsset, pose: &[BonePose], index: &mut usize) {
    for (_, child) in part.children_mut() {
        let i = *index;
        *index += 1;
        let (Some(info), Some(p)) = (asset.model.bones.get(i), pose.get(i)) else {
            return;
        };
        let r = info.rest;
        let mut posed = PartPose::offset_and_rotation(
            r.x + p.pos[0],
            r.y + p.pos[1],
            r.z + p.pos[2],
            r.x_rot + p.rot[0],
            r.y_rot + p.rot[1],
            r.z_rot + p.rot[2],
        );
        posed.x_scale = p.scale[0];
        posed.y_scale = p.scale[1];
        posed.z_scale = p.scale[2];
        child.load_pose(posed);
        pose_tree(child, asset, pose, index);
    }
}

/// Registers `visual` as the renderer of entity type `kind`.
pub fn register(
    event: &mut mod_api::RegisterEntityRenderersEvent<'_>,
    kind: &str,
    visual: Arc<dyn GeoVisual>,
) {
    event
        .renderers
        .register(kind.to_owned(), Arc::new(GeoRenderer::new(visual)));
}
