//! Bedrock (`format_version` 1.12) geometry, as GeckoLib loads `geo/*.geo.json`, baked into a
//! Horizon [`ModelPart`] tree in vanilla's model frame.
//!
//! Frames. GeckoLib turns a Bedrock file into Blockbench's own space by negating x (positions,
//! pivots) and the x and y rotations, then draws it y-up after `rotate(180 - yaw)`. Vanilla's
//! `LivingEntityRenderer` draws its `ModelPart`s after the same turn and `scale(-1, -1, 1)`, with
//! the root 24 texels above the feet. Composing the two, a Bedrock point `(x, y, z)` is the
//! vanilla model point `(x, 24 - y, z)`, and a Bedrock rotation `(rx, ry, rz)` in degrees is the
//! vanilla part rotation `(rx, ry, rz)` in radians, turned z, then y, then x as `ModelPart` turns.
//! An animated position `(px, py, pz)` moves the part by `(px, -py, pz)`.
//!
//! Faces. The face names in the file are Blockbench's (east is the model's +x there, -x in the
//! file's own coordinates), which land on vanilla's directions as: up → Down, down → Up,
//! east → West, west → East, north → North, south → South. Box UV is laid out as Blockbench lays
//! it, which is vanilla's `texOffs` net, so both kinds go through vanilla's `ModelPart.Cube` corner
//! and UV order and keep its winding.

use mod_api::{ModelPart, ModelPolygon, ModelVertex, PartPose};

use super::json::{self, Json};

/// One bone of a model, in the depth-first order the baked tree is walked in.
#[derive(Clone, Debug)]
pub struct BoneInfo {
    pub name: String,
    pub parent: Option<usize>,
    /// The bone's pose at rest: its place in its parent and its file rotation.
    pub rest: PartPose,
    /// Its pivot in vanilla model texels from the root.
    pub pivot: [f32; 3],
}

/// A named point of the model (`locators`), in vanilla model texels from the root at rest.
#[derive(Clone, Debug)]
pub struct Locator {
    pub name: String,
    pub bone: usize,
    pub pos: [f32; 3],
}

#[derive(Clone, Debug)]
pub struct GeoModel {
    pub identifier: String,
    pub texture_size: [f32; 2],
    pub bones: Vec<BoneInfo>,
    pub locators: Vec<Locator>,
    /// The tree to pose and draw: an unnamed root whose children are the top-level bones.
    pub root: ModelPart,
}

impl GeoModel {
    pub fn bone(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == name)
    }
}

/// A Bedrock point as a vanilla model point.
pub fn to_vanilla(p: [f32; 3]) -> [f32; 3] {
    [p[0], 24.0 - p[1], p[2]]
}

struct RawCube {
    origin: [f32; 3],
    size: [f32; 3],
    inflate: f32,
    mirror: bool,
    rotation: [f32; 3],
    pivot: [f32; 3],
    /// Faces in vanilla's order: Down, Up, West, North, East, South; each `(u, v, du, dv)`.
    faces: [Option<[f32; 4]>; 6],
}

struct RawBone {
    name: String,
    parent: Option<String>,
    pivot: [f32; 3],
    rotation: [f32; 3],
    cubes: Vec<RawCube>,
    locators: Vec<(String, [f32; 3])>,
}

pub fn parse_geo(text: &str) -> Result<GeoModel, String> {
    let root = json::parse(text)?;
    let geo = root
        .get("minecraft:geometry")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .ok_or("no minecraft:geometry")?;
    let desc = geo.get("description").ok_or("no description")?;
    let identifier = desc
        .get("identifier")
        .and_then(Json::as_str)
        .unwrap_or("geometry.unknown")
        .to_owned();
    let tw = desc
        .get("texture_width")
        .and_then(Json::as_f32)
        .unwrap_or(64.0);
    let th = desc
        .get("texture_height")
        .and_then(Json::as_f32)
        .unwrap_or(64.0);
    let mut raw = Vec::new();
    for b in geo.get("bones").and_then(Json::as_array).unwrap_or(&[]) {
        raw.push(parse_bone(b)?);
    }
    Ok(bake(identifier, [tw, th], raw))
}

fn parse_bone(b: &Json) -> Result<RawBone, String> {
    let name = b
        .get("name")
        .and_then(Json::as_str)
        .ok_or("bone without name")?
        .to_owned();
    let bone_mirror = b.get("mirror").and_then(Json::as_bool).unwrap_or(false);
    let bone_inflate = b.get("inflate").and_then(Json::as_f32).unwrap_or(0.0);
    let mut cubes = Vec::new();
    for c in b.get("cubes").and_then(Json::as_array).unwrap_or(&[]) {
        let origin = c
            .get("origin")
            .and_then(Json::vec3)
            .ok_or("cube without origin")?;
        let size = c
            .get("size")
            .and_then(Json::vec3)
            .ok_or("cube without size")?;
        let mirror = c
            .get("mirror")
            .and_then(Json::as_bool)
            .unwrap_or(bone_mirror);
        let faces = match c.get("uv") {
            Some(Json::Obj(_)) => per_face_uv(c.get("uv").unwrap_or(&Json::Null), size),
            Some(uv) => box_uv(uv.vec2().unwrap_or([0.0, 0.0]), size),
            None => box_uv([0.0, 0.0], size),
        };
        cubes.push(RawCube {
            origin,
            size,
            inflate: c
                .get("inflate")
                .and_then(Json::as_f32)
                .unwrap_or(bone_inflate),
            mirror,
            rotation: c.get("rotation").and_then(Json::vec3).unwrap_or([0.0; 3]),
            pivot: c.get("pivot").and_then(Json::vec3).unwrap_or([0.0; 3]),
            faces,
        });
    }
    let mut locators = Vec::new();
    for (k, v) in b.get("locators").and_then(Json::as_object).unwrap_or(&[]) {
        // A locator is `[x, y, z]` or `{ "offset": [x, y, z], ... }`.
        let pos = v.vec3().or_else(|| v.get("offset").and_then(Json::vec3));
        if let Some(pos) = pos {
            locators.push((k.clone(), pos));
        }
    }
    Ok(RawBone {
        name,
        parent: b.get("parent").and_then(Json::as_str).map(str::to_owned),
        pivot: b.get("pivot").and_then(Json::vec3).unwrap_or([0.0; 3]),
        rotation: b.get("rotation").and_then(Json::vec3).unwrap_or([0.0; 3]),
        cubes,
        locators,
    })
}

/// Box UV rectangles, Blockbench's net (sizes floored, as Blockbench and GeckoLib floor them).
fn box_uv(uv: [f32; 2], size: [f32; 3]) -> [Option<[f32; 4]>; 6] {
    let [u, v] = uv;
    let (w, h, d) = (size[0].floor(), size[1].floor(), size[2].floor());
    [
        // Down (the file's "up"): u+d, v, w x d.
        Some([u + d, v, w, d]),
        // Up (the file's "down"): u+d+w, v+d, w x -d.
        Some([u + d + w, v + d, w, -d]),
        // West (the file's "east"): u, v+d, d x h.
        Some([u, v + d, d, h]),
        // North: u+d, v+d, w x h.
        Some([u + d, v + d, w, h]),
        // East (the file's "west"): u+d+w, v+d, d x h.
        Some([u + d + w, v + d, d, h]),
        // South: u+2d+w, v+d, w x h.
        Some([u + d + w + d, v + d, w, h]),
    ]
}

fn per_face_uv(uv: &Json, size: [f32; 3]) -> [Option<[f32; 4]>; 6] {
    let [w, h, d] = size;
    // (file face, the face's own width and height when uv_size is left out)
    let names = [
        ("up", [w, d]),
        ("down", [w, d]),
        ("east", [d, h]),
        ("north", [w, h]),
        ("west", [d, h]),
        ("south", [w, h]),
    ];
    names.map(|(name, own)| {
        let face = uv.get(name)?;
        let at = face.get("uv").and_then(Json::vec2)?;
        let sz = face.get("uv_size").and_then(Json::vec2).unwrap_or(own);
        Some([at[0], at[1], sz[0], sz[1]])
    })
}

fn bake(identifier: String, texture_size: [f32; 2], raw: Vec<RawBone>) -> GeoModel {
    let index_of = |name: &str| raw.iter().position(|b| b.name == name);
    let parents: Vec<Option<usize>> = raw
        .iter()
        .map(|b| b.parent.as_deref().and_then(index_of))
        .collect();
    let mut model = GeoModel {
        identifier,
        texture_size,
        bones: Vec::new(),
        locators: Vec::new(),
        root: ModelPart::new(Vec::new(), Vec::new(), PartPose::ZERO),
    };
    let mut children = Vec::new();
    for (i, _) in raw
        .iter()
        .enumerate()
        .filter(|(i, _)| parents[*i].is_none())
    {
        children.push(bake_bone(
            &raw,
            &parents,
            i,
            None,
            [0.0; 3],
            texture_size,
            &mut model,
        ));
    }
    model.root = ModelPart::new(Vec::new(), children, PartPose::ZERO);
    model
}

fn bake_bone(
    raw: &[RawBone],
    parents: &[Option<usize>],
    at: usize,
    parent_index: Option<usize>,
    parent_pivot: [f32; 3],
    tex: [f32; 2],
    model: &mut GeoModel,
) -> (String, ModelPart) {
    let bone = &raw[at];
    let pivot = to_vanilla(bone.pivot);
    let rest = PartPose::offset_and_rotation(
        pivot[0] - parent_pivot[0],
        pivot[1] - parent_pivot[1],
        pivot[2] - parent_pivot[2],
        bone.rotation[0].to_radians(),
        bone.rotation[1].to_radians(),
        bone.rotation[2].to_radians(),
    );
    let index = model.bones.len();
    model.bones.push(BoneInfo {
        name: bone.name.clone(),
        parent: parent_index,
        rest,
        pivot,
    });
    for (name, pos) in &bone.locators {
        model.locators.push(Locator {
            name: name.clone(),
            bone: index,
            pos: to_vanilla(*pos),
        });
    }
    let mut polygons = Vec::new();
    for cube in &bone.cubes {
        bake_cube(cube, pivot, tex, &mut polygons);
    }
    let mut kids = Vec::new();
    for (child, _) in parents.iter().enumerate().filter(|(_, p)| **p == Some(at)) {
        kids.push(bake_bone(
            raw,
            parents,
            child,
            Some(index),
            pivot,
            tex,
            model,
        ));
    }
    (bone.name.clone(), ModelPart::new(polygons, kids, rest))
}

/// `ModelPart.Cube` in vanilla's frame, then the cube's own turn about its pivot, then moved to
/// be relative to the bone's pivot.
fn bake_cube(cube: &RawCube, bone_pivot: [f32; 3], tex: [f32; 2], out: &mut Vec<ModelPolygon>) {
    let [w, h, d] = cube.size;
    let o = cube.origin;
    let g = cube.inflate;
    let (mut x0, mut y0, mut z0) = (o[0], 24.0 - (o[1] + h), o[2]);
    let (mut x1, mut y1, mut z1) = (x0 + w, y0 + h, z0 + d);
    x0 -= g;
    y0 -= g;
    z0 -= g;
    x1 += g;
    y1 += g;
    z1 += g;
    if cube.mirror {
        std::mem::swap(&mut x0, &mut x1);
    }
    let corner = [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    const FACES: [([usize; 4], [f32; 3]); 6] = [
        ([5, 4, 0, 1], [0.0, -1.0, 0.0]),
        ([2, 3, 7, 6], [0.0, 1.0, 0.0]),
        ([0, 4, 7, 3], [-1.0, 0.0, 0.0]),
        ([1, 0, 3, 2], [0.0, 0.0, -1.0]),
        ([5, 1, 2, 6], [1.0, 0.0, 0.0]),
        ([4, 5, 6, 7], [0.0, 0.0, 1.0]),
    ];
    let pivot = to_vanilla(cube.pivot);
    let turn = Rot::zyx(cube.rotation.map(f32::to_radians));
    for (face, (corners, normal)) in FACES.iter().enumerate() {
        let Some([u, v, du, dv]) = cube.faces[face] else {
            continue;
        };
        let (ua, va, ub, vb) = (u, v, u + du, v + dv);
        let uv = [(ub, va), (ua, va), (ua, vb), (ub, vb)];
        let mut vertices: [ModelVertex; 4] = std::array::from_fn(|k| {
            let p = turn.about(corner[corners[k]], pivot);
            ModelVertex::new(
                [
                    p[0] - bone_pivot[0],
                    p[1] - bone_pivot[1],
                    p[2] - bone_pivot[2],
                ],
                uv[k].0 / tex[0],
                uv[k].1 / tex[1],
            )
        });
        let mut n = turn.apply(*normal);
        if cube.mirror {
            vertices.reverse();
            let flipped = turn.apply([-normal[0], normal[1], normal[2]]);
            n = flipped;
        }
        out.push(ModelPolygon::new(vertices, n));
    }
}

/// A rotation matrix `Rz * Ry * Rx`, as `ModelPart` turns.
#[derive(Clone, Copy, Debug)]
pub struct Rot([[f32; 3]; 3]);

impl Rot {
    pub fn zyx(r: [f32; 3]) -> Self {
        let (sx, cx) = r[0].sin_cos();
        let (sy, cy) = r[1].sin_cos();
        let (sz, cz) = r[2].sin_cos();
        // Rz * Ry * Rx
        Rot([
            [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
            [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
            [-sy, cy * sx, cy * cx],
        ])
    }

    pub fn apply(&self, p: [f32; 3]) -> [f32; 3] {
        let m = &self.0;
        [
            m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2],
            m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2],
            m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2],
        ]
    }

    pub fn about(&self, p: [f32; 3], pivot: [f32; 3]) -> [f32; 3] {
        let r = self.apply([p[0] - pivot[0], p[1] - pivot[1], p[2] - pivot[2]]);
        [r[0] + pivot[0], r[1] + pivot[1], r[2] + pivot[2]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GEO: &str = r#"{"format_version":"1.12.0","minecraft:geometry":[{
        "description":{"identifier":"geometry.t","texture_width":64,"texture_height":32},
        "bones":[
          {"name":"root","pivot":[0,0,0]},
          {"name":"body","parent":"root","pivot":[0,12,0],"rotation":[10,0,0],
           "cubes":[{"origin":[-4,12,-2],"size":[8,12,4],"uv":[16,16]}]},
          {"name":"head","parent":"body","pivot":[0,24,0],
           "cubes":[{"origin":[-4,24,-4],"size":[8,8,8],"uv":{"north":{"uv":[8,8],"uv_size":[8,8]}}}],
           "locators":{"mouth":[0,26,-4]}}
        ]}]}"#;

    fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }

    #[test]
    fn bones_nest_with_vanilla_offsets() {
        let m = parse_geo(GEO).unwrap();
        assert_eq!(
            m.bones.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
            ["root", "body", "head"]
        );
        let body = &m.bones[1];
        assert_eq!(body.pivot, [0.0, 12.0, 0.0]);
        // The root bone sits at the feet (24 texels below the model root); the body 12 above it.
        assert_eq!(m.bones[0].rest.y, 24.0);
        assert_eq!((body.rest.x, body.rest.y, body.rest.z), (0.0, -12.0, 0.0));
        assert!((body.rest.x_rot - 10f32.to_radians()).abs() < 1e-6);
        // The head pivot is 12 texels above the body's: -12 in vanilla's y-down frame.
        assert_eq!(m.bones[2].rest.y, -12.0);
        assert_eq!(m.locators[0].pos, [0.0, -2.0, -4.0]);
    }

    #[test]
    fn faces_wind_outwards_and_box_uv_matches_vanilla() {
        let m = parse_geo(GEO).unwrap();
        let body = m.root.get_child("root").unwrap().get_child("body").unwrap();
        assert_eq!(body.polygons.len(), 6);
        for poly in &body.polygons {
            let v = poly.vertices.map(|v| v.pos);
            let e1 = [v[1][0] - v[0][0], v[1][1] - v[0][1], v[1][2] - v[0][2]];
            let e2 = [v[2][0] - v[1][0], v[2][1] - v[1][1], v[2][2] - v[1][2]];
            let c = cross(e1, e2);
            let dot = c[0] * poly.normal[0] + c[1] * poly.normal[1] + c[2] * poly.normal[2];
            assert!(dot > 0.0, "face wound inwards: {poly:?}");
        }
        // North face (vanilla's 4th) starts at u+d = 20, v+d = 20 on a 64x32 sheet.
        let north = &body.polygons[3];
        let us: Vec<f32> = north.vertices.iter().map(|v| v.u * 64.0).collect();
        let vs: Vec<f32> = north.vertices.iter().map(|v| v.v * 32.0).collect();
        assert_eq!(us.iter().cloned().fold(f32::MAX, f32::min), 20.0);
        assert_eq!(vs.iter().cloned().fold(f32::MAX, f32::min), 20.0);
        // Only the listed face is baked for per-face UV.
        let head = body.get_child("head").unwrap();
        assert_eq!(head.polygons.len(), 1);
        assert_eq!(head.polygons[0].normal, [0.0, 0.0, -1.0]);
    }

    #[test]
    fn rotation_matches_zyx_order() {
        let r = Rot::zyx([0.0, std::f32::consts::FRAC_PI_2, 0.0]);
        let p = r.apply([0.0, 0.0, 1.0]);
        assert!((p[0] - 1.0).abs() < 1e-6 && p[2].abs() < 1e-6);
    }
}
