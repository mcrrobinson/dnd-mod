//! GeckoLib's `AnimationController`s, per entity: a layer plays one animation at a time, eases
//! from the last one over its transition length (in ticks) when the choice changes, and lets go of
//! the bones when a play-once animation ends. Layers apply in order; a later layer's channels
//! replace an earlier one's on the bones it moves (the attack controller over the walk cycle).

use super::GeoAsset;
use super::animation::BoneSample;

/// One bone's offsets from its rest pose for this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BonePose {
    pub rot: [f32; 3],
    pub pos: [f32; 3],
    pub scale: [f32; 3],
}

impl Default for BonePose {
    fn default() -> Self {
        BonePose {
            rot: [0.0; 3],
            pos: [0.0; 3],
            scale: [1.0; 3],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Playing {
    anim: usize,
    /// Entity age (ticks) when it started.
    start: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Fading {
    anim: usize,
    /// Seconds into it when it was replaced; it holds that frame while fading out.
    at: f32,
    since: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Layer {
    current: Option<Playing>,
    fading: Option<Fading>,
    /// Ticks to ease between animations.
    pub transition: f32,
}

impl Layer {
    pub fn new(transition: f32) -> Self {
        Layer {
            transition,
            ..Layer::default()
        }
    }

    pub fn current(&self) -> Option<usize> {
        self.current.map(|p| p.anim)
    }

    /// `setAndContinue`: keeps playing `anim` if it already plays, otherwise switches to it.
    pub fn set(&mut self, asset: &GeoAsset, anim: Option<usize>, age: f32) {
        if self.current.map(|p| p.anim) == anim {
            return;
        }
        self.switch(asset, anim, age);
    }

    /// `triggerAnim`: (re)starts `anim` from its first frame.
    pub fn trigger(&mut self, asset: &GeoAsset, anim: usize, age: f32) {
        self.switch(asset, Some(anim), age);
    }

    fn switch(&mut self, asset: &GeoAsset, anim: Option<usize>, age: f32) {
        self.fading = self.current.map(|p| Fading {
            anim: p.anim,
            at: asset.animations[p.anim]
                .local_time((age - p.start) / 20.0)
                .0,
            since: age,
        });
        if self.transition <= 0.0 {
            self.fading = None;
        }
        self.current = anim.map(|anim| Playing { anim, start: age });
    }

    /// Writes this layer's channels for `age` into `pose`.
    pub fn apply(&mut self, asset: &GeoAsset, age: f32, pose: &mut [BonePose]) {
        if let Some(p) = self.current {
            let anim = &asset.animations[p.anim];
            let (_, ended) = anim.local_time((age - p.start) / 20.0);
            if ended {
                self.switch(asset, None, age);
            }
        }
        let alpha = match self.fading {
            Some(f) if self.transition > 0.0 && age - f.since < self.transition => {
                ((age - f.since) / self.transition).clamp(0.0, 1.0)
            }
            _ => {
                self.fading = None;
                1.0
            }
        };
        let mut samples: Vec<Option<(Option<BoneSample>, Option<BoneSample>)>> =
            vec![None; pose.len()];
        if let Some(f) = self.fading {
            let anim = &asset.animations[f.anim];
            for (track, bone) in anim.bones.iter().zip(&asset.bindings[f.anim]) {
                if let Some(b) = *bone {
                    let s = anim.sample_bone(track, f.at);
                    samples[b].get_or_insert((None, None)).0 = Some(s);
                }
            }
        }
        if let Some(p) = self.current {
            let anim = &asset.animations[p.anim];
            let (t, _) = anim.local_time((age - p.start) / 20.0);
            for (track, bone) in anim.bones.iter().zip(&asset.bindings[p.anim]) {
                if let Some(b) = *bone {
                    let s = anim.sample_bone(track, t);
                    samples[b].get_or_insert((None, None)).1 = Some(s);
                }
            }
        }
        for (b, sample) in samples.into_iter().enumerate() {
            let Some((from, to)) = sample else {
                continue;
            };
            blend(
                &mut pose[b].rot,
                from.and_then(|s| s.rot),
                to.and_then(|s| s.rot),
                [0.0; 3],
                alpha,
            );
            blend(
                &mut pose[b].pos,
                from.and_then(|s| s.pos),
                to.and_then(|s| s.pos),
                [0.0; 3],
                alpha,
            );
            blend(
                &mut pose[b].scale,
                from.and_then(|s| s.scale),
                to.and_then(|s| s.scale),
                [1.0; 3],
                alpha,
            );
        }
    }
}

fn blend(
    out: &mut [f32; 3],
    from: Option<[f32; 3]>,
    to: Option<[f32; 3]>,
    rest: [f32; 3],
    alpha: f32,
) {
    if from.is_none() && to.is_none() {
        return;
    }
    // A channel only one side moves eases from (or back to) the rest pose.
    let a = from.unwrap_or(rest);
    let b = to.unwrap_or(rest);
    *out = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * alpha);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owlbear() -> std::sync::Arc<GeoAsset> {
        super::super::asset("owlbear").unwrap()
    }

    #[test]
    fn once_animations_let_go_when_done() {
        let asset = owlbear();
        let swipe = asset.animation("swipe").unwrap();
        let mut layer = Layer::new(0.0);
        layer.trigger(&asset, swipe, 100.0);
        let mut pose = vec![BonePose::default(); asset.model.bones.len()];
        layer.apply(&asset, 105.0, &mut pose);
        assert_eq!(layer.current(), Some(swipe));
        // 0.5 s = 10 ticks long.
        layer.apply(&asset, 111.0, &mut pose);
        assert_eq!(layer.current(), None);
    }

    #[test]
    fn transitions_ease_between_loops() {
        let asset = owlbear();
        let (idle, walk) = (
            asset.animation("idle").unwrap(),
            asset.animation("walk").unwrap(),
        );
        let mut layer = Layer::new(4.0);
        layer.set(&asset, Some(idle), 0.0);
        layer.set(&asset, Some(walk), 40.0);
        let arm = asset.model.bone("arm_left").unwrap();
        let mut full = vec![BonePose::default(); asset.model.bones.len()];
        layer.apply(&asset, 45.0, &mut full);
        let mut half_layer = Layer::new(4.0);
        half_layer.set(&asset, Some(idle), 0.0);
        half_layer.set(&asset, Some(walk), 40.0);
        let mut half = vec![BonePose::default(); asset.model.bones.len()];
        half_layer.apply(&asset, 42.0, &mut half);
        // Mid-transition the arm is partway to the walk's swing at that time.
        assert!(full[arm].rot[0].abs() > 0.0);
        assert!(half[arm].rot[0].abs() <= 25f32.to_radians());
    }
}
