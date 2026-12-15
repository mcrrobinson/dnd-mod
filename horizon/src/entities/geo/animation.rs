//! Bedrock animation files (`animations/*.animation.json`), sampled as GeckoLib 4 samples them:
//! keyframes in seconds, `pre`/`post` values, `linear`, `catmullrom` and `step` easing (the
//! easing of the keyframe a segment runs into), Molang values, and `loop` true, false or
//! `"hold_on_last_frame"`. Values come out in the vanilla model frame (see `model.rs`): rotations
//! in radians, positions in texels with y flipped, scales as factors.

use super::json::{self, Json};
use super::molang::{self, Ctx, Expr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopMode {
    /// Plays once, then the controller lets go of the bones.
    Once,
    Loop,
    /// Plays once and holds the last frame.
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lerp {
    Linear,
    CatmullRom,
    Step,
}

#[derive(Clone, Debug)]
pub struct Key {
    pub time: f32,
    pub pre: [Expr; 3],
    pub post: [Expr; 3],
    pub lerp: Lerp,
}

#[derive(Clone, Debug)]
pub enum Channel {
    Const([Expr; 3]),
    Keys(Vec<Key>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Rotation,
    Position,
    Scale,
}

#[derive(Clone, Debug)]
pub struct BoneAnim {
    pub bone: String,
    pub rotation: Option<Channel>,
    pub position: Option<Channel>,
    pub scale: Option<Channel>,
}

#[derive(Clone, Debug)]
pub struct Animation {
    pub name: String,
    /// Seconds.
    pub length: f32,
    pub loop_mode: LoopMode,
    pub bones: Vec<BoneAnim>,
}

/// One bone's sampled offsets, added to its rest pose (scale multiplies).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoneSample {
    pub rot: Option<[f32; 3]>,
    pub pos: Option<[f32; 3]>,
    pub scale: Option<[f32; 3]>,
}

impl Animation {
    /// Seconds into the animation for `elapsed` seconds since it started, and whether it ended.
    pub fn local_time(&self, elapsed: f32) -> (f32, bool) {
        let elapsed = elapsed.max(0.0);
        match self.loop_mode {
            LoopMode::Loop if self.length > 0.0 => (elapsed % self.length, false),
            LoopMode::Loop => (0.0, false),
            LoopMode::Hold => (elapsed.min(self.length), false),
            LoopMode::Once => (elapsed.min(self.length), elapsed > self.length),
        }
    }

    pub fn sample_bone(&self, bone: &BoneAnim, time: f32) -> BoneSample {
        let cx = Ctx {
            anim_time: time,
            ..Ctx::default()
        };
        BoneSample {
            rot: bone
                .rotation
                .as_ref()
                .map(|c| sample(c, time, &cx).map(f32::to_radians)),
            pos: bone.position.as_ref().map(|c| {
                let [x, y, z] = sample(c, time, &cx);
                [x, -y, z]
            }),
            scale: bone.scale.as_ref().map(|c| sample(c, time, &cx)),
        }
    }
}

fn eval3(e: &[Expr; 3], cx: &Ctx) -> [f32; 3] {
    [e[0].eval(cx), e[1].eval(cx), e[2].eval(cx)]
}

pub fn sample(channel: &Channel, time: f32, cx: &Ctx) -> [f32; 3] {
    let keys = match channel {
        Channel::Const(v) => return eval3(v, cx),
        Channel::Keys(keys) => keys,
    };
    let Some(first) = keys.first() else {
        return [0.0; 3];
    };
    if keys.len() == 1 || time <= first.time {
        // Before the first keyframe GeckoLib holds its value.
        return eval3(
            if time < first.time {
                &first.pre
            } else {
                &first.post
            },
            cx,
        );
    }
    let last = &keys[keys.len() - 1];
    if time >= last.time {
        return eval3(&last.post, cx);
    }
    let i = keys.iter().rposition(|k| k.time <= time).unwrap_or(0);
    let (a, b) = (&keys[i], &keys[i + 1]);
    let span = b.time - a.time;
    let t = if span > 0.0 {
        (time - a.time) / span
    } else {
        1.0
    };
    let p1 = eval3(&a.post, cx);
    let p2 = eval3(&b.pre, cx);
    match b.lerp {
        Lerp::Step => p1,
        Lerp::Linear if a.lerp != Lerp::CatmullRom => lerp3(p1, p2, t),
        _ => {
            let p0 = if i > 0 {
                eval3(&keys[i - 1].post, cx)
            } else {
                p1
            };
            let p3 = keys.get(i + 2).map_or(p2, |k| eval3(&k.pre, cx));
            std::array::from_fn(|k| catmull_rom(p0[k], p1[k], p2[k], p3[k], t))
        }
    }
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

fn catmull_rom(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

pub fn parse_animations(text: &str) -> Result<Vec<Animation>, String> {
    let root = json::parse(text)?;
    let mut out = Vec::new();
    for (name, anim) in root
        .get("animations")
        .and_then(Json::as_object)
        .unwrap_or(&[])
    {
        out.push(parse_animation(name, anim).map_err(|e| format!("{name}: {e}"))?);
    }
    Ok(out)
}

fn parse_animation(name: &str, a: &Json) -> Result<Animation, String> {
    let loop_mode = match a.get("loop") {
        Some(Json::Bool(true)) => LoopMode::Loop,
        Some(Json::Str(s)) if s == "hold_on_last_frame" => LoopMode::Hold,
        _ => LoopMode::Once,
    };
    let mut bones = Vec::new();
    let mut max_time = 0.0f32;
    for (bone, data) in a.get("bones").and_then(Json::as_object).unwrap_or(&[]) {
        let mut ch = |key: &str| -> Result<Option<Channel>, String> {
            let Some(v) = data.get(key) else {
                return Ok(None);
            };
            let c = parse_channel(v)?;
            if let Channel::Keys(keys) = &c {
                for k in keys {
                    max_time = max_time.max(k.time);
                }
            }
            Ok(Some(c))
        };
        bones.push(BoneAnim {
            bone: bone.clone(),
            rotation: ch("rotation")?,
            position: ch("position")?,
            scale: ch("scale")?,
        });
    }
    let length = a
        .get("animation_length")
        .and_then(Json::as_f32)
        .unwrap_or(max_time);
    Ok(Animation {
        name: name.to_owned(),
        length,
        loop_mode,
        bones,
    })
}

fn parse_channel(v: &Json) -> Result<Channel, String> {
    match v {
        Json::Obj(fields) => {
            // `{"0.0": ..., "0.5": ...}` keyframes, or a lone `{"vector": [...]}`.
            if let Some(vec) = v.get("vector") {
                return Ok(Channel::Const(parse_vec(vec)?));
            }
            let mut keys = Vec::new();
            for (time, value) in fields {
                let time: f32 = time
                    .trim()
                    .parse()
                    .map_err(|_| format!("bad keyframe time '{time}'"))?;
                keys.push(parse_key(time, value)?);
            }
            keys.sort_by(|a, b| a.time.total_cmp(&b.time));
            Ok(Channel::Keys(keys))
        }
        other => Ok(Channel::Const(parse_vec(other)?)),
    }
}

fn parse_key(time: f32, v: &Json) -> Result<Key, String> {
    if let Json::Obj(_) = v
        && v.get("vector").is_none()
    {
        let lerp = match v.get("lerp_mode").and_then(Json::as_str) {
            Some("catmullrom") => Lerp::CatmullRom,
            Some("step") => Lerp::Step,
            _ => Lerp::Linear,
        };
        let post = v
            .get("post")
            .or_else(|| v.get("pre"))
            .ok_or("keyframe without post")?;
        let pre = v.get("pre").unwrap_or(post);
        return Ok(Key {
            time,
            pre: parse_vec(pre)?,
            post: parse_vec(post)?,
            lerp,
        });
    }
    let value = parse_vec(v)?;
    Ok(Key {
        time,
        pre: value.clone(),
        post: value,
        lerp: Lerp::Linear,
    })
}

fn parse_scalar(v: &Json) -> Result<Expr, String> {
    match v {
        Json::Num(n) => Ok(Expr::Num(*n as f32)),
        Json::Str(s) if s.trim().is_empty() => Ok(Expr::Num(0.0)),
        Json::Str(s) => molang::parse(s),
        other => Err(format!("bad animation value {other:?}")),
    }
}

fn parse_vec(v: &Json) -> Result<[Expr; 3], String> {
    match v {
        Json::Arr(items) if items.len() == 3 => Ok([
            parse_scalar(&items[0])?,
            parse_scalar(&items[1])?,
            parse_scalar(&items[2])?,
        ]),
        Json::Arr(items) if items.len() == 1 => {
            let e = parse_scalar(&items[0])?;
            Ok([e.clone(), e.clone(), e])
        }
        Json::Obj(_) => parse_vec(v.get("vector").ok_or("object value without vector")?),
        other => {
            let e = parse_scalar(other)?;
            Ok([e.clone(), e.clone(), e])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANIM: &str = r#"{"format_version":"1.8.0","animations":{
      "walk":{"loop":true,"animation_length":1,"bones":{
        "arm":{"rotation":["math.sin(query.anim_time*360)*25",0,0]},
        "leg":{"position":{"0.0":[0,0,0],"0.5":{"post":[0,2,0],"lerp_mode":"linear"},"1.0":[0,0,0]}}}},
      "swipe":{"animation_length":0.5,"bones":{"arm":{"scale":2,
        "rotation":{"0.0":{"pre":[0,0,0],"post":[10,0,0]},"0.5":{"post":[90,0,0],"lerp_mode":"catmullrom"}}}}}
    }}"#;

    #[test]
    fn loops_and_samples_molang() {
        let anims = parse_animations(ANIM).unwrap();
        let walk = &anims[0];
        assert_eq!(walk.loop_mode, LoopMode::Loop);
        let (t, done) = walk.local_time(1.25);
        assert!((t - 0.25).abs() < 1e-6 && !done);
        let s = walk.sample_bone(&walk.bones[0], t);
        assert!((s.rot.unwrap()[0] - 25f32.to_radians()).abs() < 1e-5);
        // Positions flip y into vanilla's frame, halfway up the ramp.
        let s = walk.sample_bone(&walk.bones[1], 0.25);
        assert!((s.pos.unwrap()[1] + 1.0).abs() < 1e-6);
    }

    #[test]
    fn once_ends_and_pre_post_split() {
        let anims = parse_animations(ANIM).unwrap();
        let swipe = &anims[1];
        assert_eq!(swipe.loop_mode, LoopMode::Once);
        assert!(swipe.local_time(0.6).1);
        let s = swipe.sample_bone(&swipe.bones[0], 0.0);
        assert!((s.rot.unwrap()[0] - 10f32.to_radians()).abs() < 1e-5);
        assert_eq!(s.scale, Some([2.0, 2.0, 2.0]));
        let end = swipe.sample_bone(&swipe.bones[0], 0.5);
        assert!((end.rot.unwrap()[0] - 90f32.to_radians()).abs() < 1e-5);
    }
}
