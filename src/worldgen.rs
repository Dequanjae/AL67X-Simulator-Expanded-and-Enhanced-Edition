//! Pure worldgen logic — NO Godot types, NO nodes, NO rendering.
//! Ported 1:1 from `level_generator.gd`. Same guarantees as the original:
//!  - every algorithm keeps `min_clearance` meters between prop footprints,
//!  - a clear spawn circle at the arena center,
//!  - a flood-fill connectivity pass rejects layouts with unreachable
//!    pockets (re-rolls with a bumped seed, up to MAX_ATTEMPTS).
//!
//! NOTE ON DETERMINISM: this uses a different PRNG (splitmix64) than
//! Godot's `RandomNumberGenerator`, so a given level's layout will NOT be
//! bit-identical to what the old GDScript produced for the same level
//! number — but it IS still deterministic per level (same level number +
//! same theme always produces the same layout), which is the property the
//! original spec actually cares about. If you have already shipped levels
//! that players rely on being identical across a version bump, regenerate
//! or re-verify them after switching to this implementation.

use std::{
    collections::HashMap,
    f64::consts::{PI, TAU},
};

const CELL_SIZE: f64 = 1.0;
const PROP_INFLATE: f64 = 0.55;
const WALL_MARGIN: f64 = 2.0;
const MIN_REACHABLE_RATIO: f64 = 0.93;
const MAX_ATTEMPTS: i32 = 6;
const ARENA_GROWTH_PER_LEVEL: f64 = 0.025;
const ARENA_GROWTH_CAP: f64 = 0.6;

// ---------------------------------------------------------------------
// Small helpers: Vec2 + deterministic RNG (no external crates needed)
// ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

impl Vec2 {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    pub fn length(self) -> f64 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
    pub fn distance_to(self, o: Vec2) -> f64 {
        Vec2::new(self.x - o.x, self.y - o.y).length()
    }
    pub fn from_angle(a: f64) -> Self {
        Vec2::new(a.cos(), a.sin())
    }
}
impl std::ops::Add for Vec2 {
    type Output = Vec2;
    fn add(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x + o.x, self.y + o.y)
    }
}
impl std::ops::Mul<f64> for Vec2 {
    type Output = Vec2;
    fn mul(self, s: f64) -> Vec2 {
        Vec2::new(self.x * s, self.y * s)
    }
}

fn angle_difference(from: f64, to: f64) -> f64 {
    let mut diff = (to - from) % TAU;
    if diff < -PI {
        diff += TAU;
    }
    if diff > PI {
        diff -= TAU;
    }
    diff
}

/// Deterministic seeded PRNG (splitmix64). Zero dependencies, good enough
/// distribution for placement logic — not cryptographic.
pub struct Rng {
    state: u64,
}
impl Rng {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    pub fn randf(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }
    pub fn randf_range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.randf()
    }
    pub fn randi_range(&mut self, a: i32, b: i32) -> i32 {
        if b <= a {
            return a;
        }
        a + (self.next_u64() % ((b - a + 1) as u64)) as i32
    }
}

// ---------------------------------------------------------------------
// Data types (theme input / prop output)
// ---------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct PropDef {
    pub shape: Option<String>,
    pub size: Option<[f64; 3]>,
    pub color: Option<String>,
    pub weight: f64,
    pub role: String,
    pub placement: String,
    pub mesh: Option<String>,
    pub mesh_scale: Option<f64>,
    pub mount_height: Option<f64>,
}
impl PropDef {
    fn empty_pool_fallback() -> Self {
        Self {
            shape: Some("box".into()),
            size: Some([1.0, 1.0, 1.0]),
            color: Some("#888888".into()),
            weight: 1.0,
            role: String::new(),
            placement: "floor".into(),
            mesh: None,
            mesh_scale: None,
            mount_height: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct GenParams {
    pub arena_size: [f64; 2],
    pub min_clearance: f64,
    pub spawn_clear_radius: f64,
    pub algorithm: String,
    pub prop_density: f64,
}
impl Default for GenParams {
    fn default() -> Self {
        Self {
            arena_size: [40.0, 40.0],
            min_clearance: 3.0,
            spawn_clear_radius: 4.5,
            algorithm: "scatter".into(),
            prop_density: 0.03,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Theme {
    pub id: String,
    pub generation: GenParams,
    pub props: Vec<PropDef>,
}

#[derive(Clone, Debug)]
pub struct Prop {
    pub shape: String,
    pub size: [f64; 3],
    pub color: String,
    pub role: String,
    pub placement: String,
    pub pos: (f64, f64),
    pub rot: f64,
    pub mesh: Option<String>,
    pub mesh_scale: Option<f64>,
    pub mount_height: Option<f64>,
}

pub struct ValidationResult {
    pub ok: bool,
    pub reachable_ratio: f64,
    pub walkable: Vec<(f64, f64, f64)>,
}

pub struct LayoutResult {
    pub ok: bool,
    pub level: i32,
    pub theme_id: String,
    pub arena_size: (f64, f64),
    pub props: Vec<Prop>,
    pub walkable_points: Vec<(f64, f64, f64)>,
    pub floor_tiles: Vec<(f64, f64)>,
    pub floor_roles: HashMap<(i32, i32), RoomType>,
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "retained for dungeon-generation diagnostics and tests")
)]
pub wall_tiles: Vec<(f64, f64)>,
    pub reachable_ratio: f64,
    pub player_spawn: (f64, f64, f64),
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "generated spawn hints retained for layout tests and tooling")
)]
pub enemy_spawns: Vec<(f64, f64)>,
    pub attempts: i32,
}

// ---------------------------------------------------------------------
// Prop helpers
// ---------------------------------------------------------------------

fn pick_prop(rng: &mut Rng, theme: &Theme, role: &str) -> PropDef {
    let mut pool: Vec<&PropDef> = theme
        .props
        .iter()
        .filter(|prop| role == "wall" || prop.placement == "floor")
        .collect();
    if !role.is_empty() {
        let filtered: Vec<&PropDef> = pool.iter().copied().filter(|p| p.role == role).collect();
        if !filtered.is_empty() {
            pool = filtered;
        }
    }
    if pool.is_empty() {
        return PropDef::empty_pool_fallback();
    }
    let total: f64 = pool.iter().map(|p| p.weight).sum();
    let mut roll = rng.randf() * total;
    for p in &pool {
        roll -= p.weight;
        if roll <= 0.0 {
            return (*p).clone();
        }
    }
    (*pool.last().unwrap()).clone()
}

fn make_prop(def: &PropDef, x: f64, z: f64, rot_deg: f64) -> Prop {
    Prop {
        shape: def.shape.clone().unwrap_or_else(|| "box".into()),
        size: def.size.unwrap_or([1.0, 1.0, 1.0]),
        color: def.color.clone().unwrap_or_else(|| "#888888".into()),
        role: def.role.clone(),
        placement: def.placement.clone(),
        pos: (x, z),
        rot: rot_deg,
        mesh: def.mesh.clone(),
        mesh_scale: def.mesh_scale,
        mount_height: def.mount_height,
    }
}

fn half_extents(prop: &Prop) -> Vec2 {
    let sx = prop.size[0] * 0.5;
    let sz = prop.size[2] * 0.5;
    let (sin, cos) = prop.rot.to_radians().sin_cos();
    Vec2::new(
        sx * cos.abs() + sz * sin.abs(),
        sx * sin.abs() + sz * cos.abs(),
    )
}

fn pick_weighted<'a>(rng: &mut Rng, pool: &[&'a PropDef]) -> Option<&'a PropDef> {
    let total: f64 = pool.iter().map(|prop| prop.weight.max(0.0)).sum();
    if total <= 0.0 {
        return pool.first().copied();
    }
    let mut roll = rng.randf() * total;
    for prop in pool {
        roll -= prop.weight.max(0.0);
        if roll <= 0.0 {
            return Some(*prop);
        }
    }
    pool.last().copied()
}

fn attach_to_wall(wall: Vec2, room: Vec2, wall_thickness: f64, prop_depth: f64) -> (Vec2, f64) {
    let delta = Vec2::new(room.x - wall.x, room.y - wall.y);
    let length = delta.length().max(0.001);
    let normal = Vec2::new(delta.x / length, delta.y / length);
    let position = wall + normal * (wall_thickness * 0.5 + prop_depth * 0.5 + 0.05);
    let rotation = normal.x.atan2(normal.y).to_degrees();
    (position, rotation)
}

fn attach_shelf_to_wall(wall: Vec2, room: Vec2, wall_thickness: f64, depth: f64) -> (Vec2, f64) {
    let (position, rotation) = attach_to_wall(wall, room, wall_thickness, depth);
    let delta = Vec2::new(room.x - wall.x, room.y - wall.y);
    let length = delta.length().max(0.001);
    let normal = Vec2::new(delta.x / length, delta.y / length);
    (position + normal * 0.2, rotation - 90.0)
}

fn room_prop_can_place(
    props: &[Prop],
    candidate: &Prop,
    door_guard: &[(f64, f64)],
    spawn_clear: f64,
    spawn_center: (f64, f64),
) -> bool {
    let half = half_extents(candidate);
    let spawn_delta = Vec2::new(
        candidate.pos.0 - spawn_center.0,
        candidate.pos.1 - spawn_center.1,
    );
    if (spawn_delta.x.abs() < half.x + spawn_clear && spawn_delta.y.abs() < half.y + spawn_clear)
        || door_guard.iter().any(|point| {
            (point.0 - candidate.pos.0).abs() < half.x + PROP_INFLATE + 0.05
                && (point.1 - candidate.pos.1).abs() < half.y + PROP_INFLATE + 0.05
        })
    {
        return false;
    }
    !props.iter().any(|other| {
        let compare = match candidate.placement.as_str() {
            "on_wall" => other.placement == "on_wall",
            "by_wall" => other.role != "wall" && other.placement != "on_wall",
            _ => other.placement != "on_wall",
        };
        if !compare {
            return false;
        }
        let other_half = half_extents(other);
        (other.pos.0 - candidate.pos.0).abs() < half.x + other_half.x + 0.32
            && (other.pos.1 - candidate.pos.1).abs() < half.y + other_half.y + 0.32
    })
}

// Test the whole padded rectangle, not just the anchor tile (including L-room notches).
fn footprint_inside(d: &Dungeon, room: Room, half_arena: Vec2, candidate: &Prop) -> bool {
    let extent = half_extents(candidate);
    let index = |p: f64, h: f64| ((p + h) * 0.5).floor() as i32;
    let pad = if candidate.placement == "by_wall" {
        0.02
    } else {
        0.38
    };
    let x = candidate.pos.0;
    let z = candidate.pos.1;
    (index(z - extent.y - pad, half_arena.y)..=index(z + extent.y + pad, half_arena.y)).all(|tz| {
        (index(x - extent.x - pad, half_arena.x)..=index(x + extent.x + pad, half_arena.x))
            .all(|tx| room_contains(room, tx, tz) && d.get(tx, tz) == 1)
    })
}

fn place_workshop_cluster(
    props: &mut Vec<Prop>,
    theme_props: &[PropDef],
    room: &Room,
    dungeon: &Dungeon,
    half: Vec2,
    rng: &mut Rng,
    door_guard: &[(f64, f64)],
    spawn_clear: f64,
    spawn_center: (f64, f64),
) -> bool {
    if room.room_type != RoomType::Workshop {
        return false;
    }
    let floor_prop = |needle: &str| {
        theme_props.iter().find(|prop| {
            prop.placement == "floor"
                && prop
                    .mesh
                    .as_deref()
                    .is_some_and(|path| path.to_ascii_lowercase().contains(needle))
        })
    };
    let Some(forklift) = floor_prop("forklift") else {
        return false;
    };
    let Some(pallet) = floor_prop("sra_pallet_01") else {
        return false;
    };
    let Some(box_pallet) = floor_prop("box_pallet") else {
        return false;
    };
    let min_x = room.x + 2;
    let max_x = room.x + room.width - 5;
    let min_y = room.y + 2;
    let max_y = room.y + room.height - 4;
    if max_x < min_x || max_y < min_y {
        return false;
    }
    for _ in 0..128 {
        let x = rng.randi_range(min_x, max_x);
        let y = rng.randi_range(min_y, max_y);
        let cells = [(x, y), (x + 3, y), (x + 3, y + 2)];
        if cells.iter().any(|&(tx, ty)| dungeon.get(tx, ty) != 1) {
            continue;
        }
        let to_world = |tx: i32, ty: i32| {
            (
                -half.x + (tx as f64 + 0.5) * 2.0,
                -half.y + (ty as f64 + 0.5) * 2.0,
            )
        };
        let rotation = rng.randi_range(0, 3) as f64 * 90.0;
        let bundle = [
            (forklift, cells[0], rotation),
            (pallet, cells[1], 0.0),
            (box_pallet, cells[2], rng.randi_range(0, 3) as f64 * 90.0),
        ];
        let start_len = props.len();
        let mut valid = true;
        for (definition, (tx, ty), angle) in bundle {
            let (px, pz) = to_world(tx, ty);
            let candidate = make_prop(definition, px, pz, angle);
            if !footprint_inside(dungeon, *room, half, &candidate)
                || !room_prop_can_place(props, &candidate, door_guard, spawn_clear, spawn_center)
            {
                valid = false;
                break;
            }
            props.push(candidate);
        }
        if valid {
            return true;
        }
        props.truncate(start_len);
    }
    false
}

fn footprint_radius(prop: &Prop) -> f64 {
    let he = half_extents(prop);
    he.x.max(he.y)
}

fn fits(props: &[Prop], candidate: &Prop, clearance: f64) -> bool {
    let cr = footprint_radius(candidate);
    for other in props {
        let dist = Vec2::new(candidate.pos.0 - other.pos.0, candidate.pos.1 - other.pos.1).length();
        if dist < clearance + cr + footprint_radius(other) {
            return false;
        }
    }
    true
}

fn in_spawn_clear(x: f64, z: f64, prop_radius: f64, spawn_clear: f64) -> bool {
    Vec2::new(x, z).length() < spawn_clear + prop_radius
}

// ---------------------------------------------------------------------
// Algorithms
// ---------------------------------------------------------------------

fn gen_scatter(
    rng: &mut Rng,
    arena: Vec2,
    theme: &Theme,
    clearance: f64,
    spawn_clear: f64,
) -> Vec<Prop> {
    let mut props = Vec::new();
    let target = (arena.x * arena.y * theme.generation.prop_density) as i32;
    let half = Vec2::new(arena.x * 0.5, arena.y * 0.5);
    let mut tries = target * 30;
    while (props.len() as i32) < target && tries > 0 {
        tries -= 1;
        let def = pick_prop(rng, theme, "");
        let r = footprint_radius(&make_prop(&def, 0.0, 0.0, 0.0));
        let x = rng.randf_range(-half.x + WALL_MARGIN + r, half.x - WALL_MARGIN - r);
        let z = rng.randf_range(-half.y + WALL_MARGIN + r, half.y - WALL_MARGIN - r);
        if in_spawn_clear(x, z, r, spawn_clear) {
            continue;
        }
        let rot = 90.0 * rng.randi_range(0, 1) as f64;
        let candidate = make_prop(&def, x, z, rot);
        if fits(&props, &candidate, clearance) {
            props.push(candidate);
        }
    }
    props
}

fn gen_scatter_into(
    rng: &mut Rng,
    arena: Vec2,
    theme: &Theme,
    clearance: f64,
    spawn_clear: f64,
    existing: &[Prop],
    target: i32,
) -> Vec<Prop> {
    let mut extras = Vec::new();
    let half = Vec2::new(arena.x * 0.5, arena.y * 0.5);
    let mut tries = target * 30;
    while (extras.len() as i32) < target && tries > 0 {
        tries -= 1;
        let def = pick_prop(rng, theme, "");
        let r = footprint_radius(&make_prop(&def, 0.0, 0.0, 0.0));
        let x = rng.randf_range(-half.x + WALL_MARGIN + r, half.x - WALL_MARGIN - r);
        let z = rng.randf_range(-half.y + WALL_MARGIN + r, half.y - WALL_MARGIN - r);
        if in_spawn_clear(x, z, r, spawn_clear) {
            continue;
        }
        let candidate = make_prop(&def, x, z, 0.0);
        if fits(existing, &candidate, clearance) && fits(&extras, &candidate, clearance) {
            extras.push(candidate);
        }
    }
    extras
}

/// A prop that reads as an aisle row: floor-standing, deep enough to
/// span a bay, and not a forklift or other vehicle.
fn aisle_row_def(theme: &Theme) -> Option<&PropDef> {
    let not_vehicle = |prop: &PropDef| {
        !prop
            .mesh
            .as_deref()
            .is_some_and(|path| path.to_ascii_lowercase().contains("forklift"))
    };
    let depth = |prop: &PropDef| prop.size.map(|size| size[2]).unwrap_or(0.0);
    let shelf_like = |prop: &PropDef| {
        prop.placement == "floor"
            && not_vehicle(prop)
            && depth(prop) >= 1.5
            && (1.0..=3.2).contains(&prop.size.map(|size| size[1]).unwrap_or(0.0))
    };
    // Prefer real assets, and among them the deepest bay-spanning row.
    theme
        .props
        .iter()
        .filter(|prop| shelf_like(prop) && prop.mesh.is_some())
        .max_by(|a, b| depth(a).total_cmp(&depth(b)))
        .or_else(|| theme.props.iter().find(|prop| shelf_like(prop)))
        .or_else(|| {
            theme
                .props
                .iter()
                .find(|prop| prop.placement == "floor" && not_vehicle(prop))
        })
}

fn gen_aisles(
    rng: &mut Rng,
    arena: Vec2,
    theme: &Theme,
    clearance: f64,
    spawn_clear: f64,
) -> Vec<Prop> {
    let mut props = Vec::new();
    let half = Vec2::new(arena.x * 0.5, arena.y * 0.5);
    let horizontal = rng.randi_range(0, 1) == 0;
    // No "shelf" role in this level: fall back to a real shelf-like floor
    // prop (deep, human-height, not a vehicle) so aisle rows are furniture,
    // not grey filler boxes.
    let shelf_def = theme
        .props
        .iter()
        .find(|prop| prop.role == "shelf" && prop.placement == "floor")
        .or_else(|| aisle_row_def(theme))
        .cloned()
        .unwrap_or_else(PropDef::empty_pool_fallback);
    let shelf_size = shelf_def.size.unwrap_or([0.9, 1.5, 3.0]);

    let shelf_w = shelf_size[0];
    let shelf_len = shelf_size[2];
    let row_gap = (clearance + shelf_w + 0.6_f64).max(4.5);
    let perp_half = if horizontal { half.y } else { half.x };
    let along_half = if horizontal { half.x } else { half.y };
    let mut row_pos = -perp_half + WALL_MARGIN + 1.0;
    while row_pos < perp_half - WALL_MARGIN - 1.0 {
        let mut t = -along_half + WALL_MARGIN;
        let mut segments_since_door = 0;
        let mut door_every = rng.randi_range(2, 4);
        while t + shelf_len < along_half - WALL_MARGIN {
            if segments_since_door >= door_every {
                t += rng.randf_range(2.8, 3.8);
                segments_since_door = 0;
                door_every = rng.randi_range(2, 4);
                continue;
            }
            let center_t = t + shelf_len * 0.5;
            let x = if horizontal { center_t } else { row_pos };
            let z = if horizontal { row_pos } else { center_t };
            let rot = if horizontal { 90.0 } else { 0.0 };
            let prop = make_prop(&shelf_def, x, z, rot);
            if !in_spawn_clear(x, z, footprint_radius(&prop), spawn_clear) {
                props.push(prop);
            }
            t += shelf_len + 0.2;
            segments_since_door += 1;
        }
        row_pos += row_gap;
    }
    let extras = gen_scatter_into(
        rng,
        arena,
        theme,
        clearance,
        spawn_clear,
        &props,
        (arena.x * arena.y * 0.004) as i32,
    );
    props.extend(extras);
    props
}

fn gen_rings(
    rng: &mut Rng,
    arena: Vec2,
    theme: &Theme,
    clearance: f64,
    spawn_clear: f64,
) -> Vec<Prop> {
    let mut props = Vec::new();
    let half = Vec2::new(arena.x * 0.5, arena.y * 0.5);
    let max_r = half.x.min(half.y) - WALL_MARGIN - 1.0;
    let mut radius = spawn_clear + 2.5;
    while radius < max_r {
        let door_count = rng.randi_range(2, 4);
        let mut doors = Vec::new();
        for _ in 0..door_count {
            doors.push(rng.randf_range(0.0, TAU));
        }
        let door_half_arc = 1.7 / radius;
        let mut angle = rng.randf_range(0.0, TAU);
        let mut walked = 0.0;
        while walked < TAU * radius {
            let def = pick_prop(rng, theme, "");
            let prop_dim = footprint_radius(&make_prop(&def, 0.0, 0.0, 0.0)) * 2.0;
            let step = prop_dim + 0.5;
            let mut in_door = false;
            for &door_angle in &doors {
                if angle_difference(angle, door_angle).abs()
                    < door_half_arc + (prop_dim * 0.5) / radius
                {
                    in_door = true;
                    break;
                }
            }
            if !in_door {
                let x = angle.cos() * radius;
                let z = angle.sin() * radius;
                props.push(make_prop(&def, x, z, angle.to_degrees() + 90.0));
            }
            let dtheta = step / radius;
            angle = (angle + dtheta).rem_euclid(TAU);
            walked += step;
        }
        radius += (clearance + 2.0_f64).max(5.0);
    }
    props
}

fn gen_clusters(
    rng: &mut Rng,
    arena: Vec2,
    theme: &Theme,
    clearance: f64,
    spawn_clear: f64,
) -> Vec<Prop> {
    let mut props = Vec::new();
    let half = Vec2::new(arena.x * 0.5, arena.y * 0.5);
    let density = theme.generation.prop_density;
    let cluster_count = ((arena.x * arena.y * density * 0.25) as i32).clamp(4, 14);
    let mut centers: Vec<Vec2> = Vec::new();
    let mut tries = cluster_count * 40;
    let center_spacing = clearance * 2.0 + 4.0;
    while (centers.len() as i32) < cluster_count && tries > 0 {
        tries -= 1;
        let c = Vec2::new(
            rng.randf_range(-half.x + WALL_MARGIN + 3.0, half.x - WALL_MARGIN - 3.0),
            rng.randf_range(-half.y + WALL_MARGIN + 3.0, half.y - WALL_MARGIN - 3.0),
        );
        if c.length() < spawn_clear + 4.0 {
            continue;
        }
        let mut ok = true;
        for existing in &centers {
            if c.distance_to(*existing) < center_spacing {
                ok = false;
                break;
            }
        }
        if ok {
            centers.push(c);
        }
    }
    for center in &centers {
        let cluster_size = rng.randi_range(3, 6);
        let mut cluster_props: Vec<Prop> = Vec::new();
        let mut placement_tries = cluster_size * 20;
        while (cluster_props.len() as i32) < cluster_size && placement_tries > 0 {
            placement_tries -= 1;
            let offset = Vec2::from_angle(rng.randf_range(0.0, TAU)) * rng.randf_range(0.0, 2.2);
            let pos = *center + offset;
            let def = pick_prop(rng, theme, "");
            let rot = 90.0 * rng.randi_range(0, 1) as f64;
            let candidate = make_prop(&def, pos.x, pos.y, rot);
            if fits(&cluster_props, &candidate, 0.4) && fits(&props, &candidate, clearance) {
                cluster_props.push(candidate);
            }
        }
        props.extend(cluster_props);
    }
    props
}

fn wall_line(
    rng: &mut Rng,
    def: &PropDef,
    line_pos: f64,
    from: f64,
    to: f64,
    vertical: bool,
    seg_len: f64,
    door_w: f64,
    door_count: usize,
    spawn_clear: f64,
) -> Vec<Prop> {
    let mut segments = Vec::new();
    let length = to - from;
    let mut doors = Vec::new();
    for i in 0..door_count {
        doors.push(
            from + length * (i as f64 + 0.5 + rng.randf_range(-0.18, 0.18)) / (door_count as f64),
        );
    }
    let mut t = from;
    while t + seg_len <= to {
        let center = t + seg_len * 0.5;
        let mut in_door = false;
        for &door in &doors {
            if (center - door).abs() < (door_w + seg_len) * 0.5 {
                in_door = true;
                break;
            }
        }
        if !in_door {
            let x = if vertical { line_pos } else { center };
            let z = if vertical { center } else { line_pos };
            let rot = if vertical { 0.0 } else { 90.0 };
            let prop = make_prop(def, x, z, rot);
            if !in_spawn_clear(x, z, footprint_radius(&prop), spawn_clear) {
                segments.push(prop);
            }
        }
        t += seg_len;
    }
    segments
}

fn gen_rooms(
    rng: &mut Rng,
    arena: Vec2,
    theme: &Theme,
    clearance: f64,
    spawn_clear: f64,
) -> Vec<Prop> {
    // DUNGEON-STYLE WAREHOUSE: a corridor grid framing a set of small
    // "stations" (rooms). Each room gets wall segments with door gaps and
    // is furnished from the theme's props so every room reads as its own
    // little shop section.
    let mut props = Vec::new();
    let wall_def = pick_prop(rng, theme, "wall");
    let wall_size = wall_def.size.unwrap_or([0.5, 2.0, 2.6]);
    let seg_len = wall_size[2];
    let door_w = (clearance + 1.2_f64).max(3.6);

    // Room grid: 3x2 on big arenas, 2x2 on small ones.
    let (cols, rows) = if arena.x > 46.0 || arena.y > 46.0 {
        (3, 2)
    } else {
        (2, 2)
    };
    let corridor_w = (clearance * 2.2).max(5.0);
    // Interior region for the room block (leave an outer walkway ring).
    let inner_w = arena.x - WALL_MARGIN * 2.0 - corridor_w * 0.5;
    let inner_h = arena.y - WALL_MARGIN * 2.0 - corridor_w * 0.5;
    let cell_w = inner_w / cols as f64;
    let cell_h = inner_h / rows as f64;
    if cell_w < door_w * 1.6 || cell_h < door_w * 1.6 {
        // Arena too small for rooms — fall back to scatter so we never
        // generate an unplayable maze.
        return gen_scatter(rng, arena, theme, clearance, spawn_clear);
    }

    // Roles available for furnishing (theme props carry roles; walls
    // excluded so furniture does not double as structure).
    let furnishing: Vec<&PropDef> = theme
        .props
        .iter()
        .filter(|p| p.role != "wall" && p.placement == "floor")
        .collect();

    let origin_x = -inner_w * 0.5;
    let origin_y = -inner_h * 0.5;

    for r in 0..rows {
        for c in 0..cols {
            // Room rect (walls on the room's cell edges, doors on 2 sides).
            let x0 = origin_x + c as f64 * cell_w;
            let y0 = origin_y + r as f64 * cell_h;
            let x1 = x0 + cell_w;
            let y1 = y0 + cell_h;
            // Shrink so a corridor runs between neighbouring rooms.
            let pad = corridor_w * 0.5;
            let rx0 = x0 + pad * 0.5;
            let ry0 = y0 + pad * 0.5;
            let rx1 = x1 - pad * 0.5;
            let ry1 = y1 - pad * 0.5;

            // Perimeter walls with doors: verticals on left (except col 0
            // outer handled below), horizontals on top; right/bottom walls
            // shared with next cell are drawn once.
            // Left wall (door in middle) unless it's the leftmost edge and
            // we want an opening to the outer ring anyway.
            props.extend(wall_line(
                rng,
                &wall_def,
                rx0,
                ry0,
                ry1,
                true,
                seg_len,
                door_w,
                3,
                spawn_clear,
            ));
            // Top wall.
            props.extend(wall_line(
                rng,
                &wall_def,
                ry0,
                rx0,
                rx1,
                false,
                seg_len,
                door_w,
                3,
                spawn_clear,
            ));
            // Right wall only on the last column.
            if c == cols - 1 {
                props.extend(wall_line(
                    rng,
                    &wall_def,
                    rx1,
                    ry0,
                    ry1,
                    true,
                    seg_len,
                    door_w,
                    3,
                    spawn_clear,
                ));
            }
            // Bottom wall only on the last row.
            if r == rows - 1 {
                props.extend(wall_line(
                    rng,
                    &wall_def,
                    ry1,
                    rx0,
                    rx1,
                    false,
                    seg_len,
                    door_w,
                    3,
                    spawn_clear,
                ));
            }

            // Furnish the room interior: 2-4 props placed with clearance
            // in the room's inner area, picked by role weight.
            if !furnishing.is_empty() {
                let cxm = (rx0 + rx1) * 0.5;
                let cym = (ry0 + ry1) * 0.5;
                let inner_rx = (rx1 - rx0) * 0.5 - clearance * 0.6;
                let inner_ry = (ry1 - ry0) * 0.5 - clearance * 0.6;
                if inner_rx > 0.5 && inner_ry > 0.5 {
                    let n = rng.randi_range(2, 5) as usize;
                    for _ in 0..n {
                        let total_w: f64 = furnishing.iter().map(|p| p.weight).sum();
                        let mut roll = rng.randf() * total_w.max(0.001);
                        let mut picked = furnishing[0];
                        for p in &furnishing {
                            roll -= p.weight;
                            if roll <= 0.0 {
                                picked = *p;
                                break;
                            }
                        }
                        let pd = picked;
                        let size = pd.size.unwrap_or([1.0, 1.0, 1.0]);
                        // Keep clear of the doors: place in the central area.
                        let px = cxm
                            + rng
                                .randf_range(-inner_rx, inner_rx)
                                .max(-inner_rx)
                                .min(inner_rx)
                            - (size[0] * 0.5).min(inner_rx * 0.5);
                        let py = cym
                            + rng
                                .randf_range(-inner_ry, inner_ry)
                                .max(-inner_ry)
                                .min(inner_ry)
                            - (size[2] * 0.5).min(inner_ry * 0.5);
                        // Overlap guard against this room's existing props.
                        let he = Vec2::new(
                            (size[0] * 0.5 + clearance * 0.5).max(0.4),
                            (size[2] * 0.5 + clearance * 0.5).max(0.4),
                        );
                        let too_close = props.iter().any(|q: &Prop| {
                            let qh = half_extents(q);
                            let dx = (q.pos.0 - px).abs();
                            let dy = (q.pos.1 - py).abs();
                            dx < he.x + qh.x && dy < he.y + qh.y
                        });
                        if too_close {
                            continue;
                        }
                        // Keep the central spawn clearing clear (player
                        // spawns at arena center) — the smoke test checks
                        // this and previously failed on L5/backrooms.
                        let dx = px - 0.0;
                        let dy = py - 0.0;
                        let dist_from_center = (dx * dx + dy * dy).sqrt();
                        if dist_from_center < spawn_clear + size[0].max(size[2]) * 0.5 {
                            continue;
                        }
                        props.push(Prop {
                            shape: pd.shape.clone().unwrap_or_else(|| "box".into()),
                            size,
                            color: pd.color.clone().unwrap_or_else(|| "#8B7355".into()),
                            role: pd.role.clone(),
                            placement: pd.placement.clone(),
                            pos: (px, py),
                            rot: rng.randi_range(0, 4) as f64 * 90.0,
                            mesh: pd.mesh.clone(),
                            mesh_scale: pd.mesh_scale,
                            mount_height: pd.mount_height,
                        });
                    }
                }
            }
        }
    }

    // A little furniture in the outer ring walkway too.
    let extras = ((arena.x + arena.y) * 0.35) as i32;
    props.extend(gen_scatter_into(
        rng,
        arena,
        theme,
        clearance,
        spawn_clear,
        &props,
        extras,
    ));
    props
}

// ---------------------------------------------------------------------
// DUNGEON (deterministic tile-grid rooms, per-room prop sets)
// ---------------------------------------------------------------------
// Uses generate_dungeon for the logical layout, converts
// tile walls + room rects into this project's prop list. Same level =>
// same map; prop RNG is a separate stream from the layout RNG.
fn gen_dungeon_layout(
    rng: &mut Rng,
    arena: Vec2,
    theme: &Theme,
    _clearance: f64,
    spawn_clear: f64,
    level: i32,
    seed: i64,
) -> (
    Vec<Prop>,
    (f64, f64),
    Vec<(f64, f64)>,
    Vec<(f64, f64)>,
    Vec<(f64, f64)>,
    HashMap<(i32, i32), RoomType>,
) {
    let half = Vec2::new(arena.x * 0.5, arena.y * 0.5);
    // 1 tile = 2 world meters (walls are thick, doors stay wide after
    // collision inflation). Grid covers the arena at half resolution.
    let gw = ((arena.x * 0.5) as i32).max(24).min(280);
    let gh = ((arena.y * 0.5) as i32).max(24).min(280);
    let level_seed: u64 =
        (seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD5_D5_D5_D5_0000_0000;
    let d = generate_dungeon(gw, gh, (level as u32).max(1), level_seed);

    let to_world = |tx: i32, tz: i32| -> (f64, f64) {
        (
            -half.x + (tx as f64 + 0.5) * 2.0,
            -half.y + (tz as f64 + 0.5) * 2.0,
        )
    };

    // SHELL FILTER: the tile grid fills unused space with wall tiles; those
    // are NOT physical walls in the arena — only tiles adjacent to
    // walkable (floor/door) cells are room walls. Emiting the whole mass
    // produced arena-spanning mega-walls that failed connectivity (bug).
    let is_walkable = |x: i32, y: i32| -> bool {
        match d.get(x, y) {
            1 | 2 => true,
            _ => false,
        }
    };
    // Door guard: wall tiles within 1 tile of a DOOR tile are dropped so
    // PROP_INFLATE (0.55m per side) cannot seal the 1-tile door gap shut.
    // (Root cause of the ok=false flood failures: inflated wall AABBs
    // blocked the door cells, rooms were unreachable.)
    let near_door = |x: i32, y: i32| -> bool {
        for dx in -1..=1 {
            for dy in -1..=1 {
                if d.get(x + dx, y + dy) == 2 {
                    return true;
                }
            }
        }
        false
    };
    let shell = |x: i32, y: i32| -> bool {
        if d.get(x, y) != 0 {
            return false;
        }
        if near_door(x, y) {
            return false;
        }
        is_walkable(x - 1, y)
            || is_walkable(x + 1, y)
            || is_walkable(x, y - 1)
            || is_walkable(x, y + 1)
            || is_walkable(x - 1, y - 1)
            || is_walkable(x + 1, y - 1)
            || is_walkable(x - 1, y + 1)
            || is_walkable(x + 1, y + 1)
    };

    let mut props: Vec<Prop> = Vec::new();
    let wall_def = pick_prop(rng, theme, "wall");
    let wall_size = wall_def.size.unwrap_or([0.5, 2.0, 2.6]);

    // Keep logical shell cells; renderer turns them into textured wall geometry.
    let mut wall_tiles = Vec::new();
    for tz in 0..gh {
        for tx in 0..gw {
            if shell(tx, tz) {
                wall_tiles.push(to_world(tx, tz));
            }
        }
    }

    // Door-approach guard: door tiles + adjacent floor tiles. Furniture
    // must never cover an entrance cell — one covered cell seals a room.
    let mut door_guard: Vec<(f64, f64)> = Vec::new();
    for tz in 0..gh {
        for tx in 0..gw {
            if d.get(tx, tz) == 2 {
                door_guard.push(to_world(tx, tz));
                for nz in tz.saturating_sub(1)..=(tz + 1).min(gh - 1) {
                    for nx in tx.saturating_sub(1)..=(tx + 1).min(gw - 1) {
                        if d.get(nx, nz) == 1 {
                            door_guard.push(to_world(nx, nz));
                        }
                    }
                }
            }
        }
    }

    // Furnish rooms (prop RNG: separate stream per the package spec).
    let mut prop_rng = Rng::new(level_seed ^ 0xA5A5_5A5A_0000_0000);
    let player_start_world = d
        .rooms
        .first()
        .map(|room| {
            let center = room_center(*room);
            to_world(center.x, center.y)
        })
        .unwrap_or((0.0, 0.0));
    let mut floor_roles = HashMap::new();
    for room in &d.rooms {
        let role = room.room_type.prop_role();
        let mut floor_props: Vec<&PropDef> = theme
            .props
            .iter()
            .filter(|prop| {
                prop.role == role && prop.placement != "by_wall" && prop.placement != "on_wall"
            })
            .collect();
        // Large equipment belongs at its loading bay, never in an aisle as random clutter.
        floor_props.retain(|p| {
            !p.mesh
                .as_deref()
                .is_some_and(|path| path.contains("forklift"))
        });
        let by_wall_props: Vec<&PropDef> = theme
            .props
            .iter()
            .filter(|prop| prop.role == role && prop.placement == "by_wall")
            .collect();
        let on_wall_props: Vec<&PropDef> = theme
            .props
            .iter()
            .filter(|prop| prop.role == role && prop.placement == "on_wall")
            .collect();
        let mut wall_candidates = Vec::new();
        for tz in room.y..room.y + room.height {
            for tx in room.x..room.x + room.width {
                if !room_contains(*room, tx, tz) || d.get(tx, tz) != 1 {
                    continue;
                }
                let floor = to_world(tx, tz);
                floor_roles.insert(
                    (floor.0.round() as i32, floor.1.round() as i32),
                    room.room_type,
                );
                let floor = Vec2::new(floor.0, floor.1);
                for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    let wx = tx + dx;
                    let wz = tz + dz;
                    if !shell(wx, wz) {
                        continue;
                    }
                    let wall = to_world(wx, wz);
                    wall_candidates.push((Vec2::new(wall.0, wall.1), floor));
                }
            }
        }

        let cluster_placed = place_workshop_cluster(
            &mut props,
            &theme.props,
            room,
            &d,
            half,
            &mut prop_rng,
            &door_guard,
            spawn_clear,
            player_start_world,
        );
        let center = room_center(*room);
        // Furnish coherent rows off the central cross-aisle, not random headings.
        let along_x = room.width >= room.height;
        let bands = if along_x {
            [center.y - 2, center.y + 2]
        } else {
            [center.x - 2, center.x + 2]
        };
        let (start, end) = if along_x {
            (room.x + 2, room.x + room.width - 1)
        } else {
            (room.y + 2, room.y + room.height - 1)
        };
        let budget = if cluster_placed { 6 } else { 10 };
        let mut placed = 0;
        for along in (start..end).step_by(2) {
            for band in bands {
                if placed >= budget {
                    break;
                }
                let Some(picked) = pick_weighted(&mut prop_rng, &floor_props) else {
                    break;
                };
                let (tx, tz) = if along_x {
                    (along, band)
                } else {
                    (band, along)
                };
                let (x, z) = to_world(tx, tz);
                let candidate = make_prop(picked, x, z, if along_x { 0. } else { 90. });
                if footprint_inside(&d, *room, half, &candidate)
                    && room_prop_can_place(
                        &props,
                        &candidate,
                        &door_guard,
                        spawn_clear,
                        player_start_world,
                    )
                {
                    props.push(candidate);
                    placed += 1;
                }
            }
        }

        if !wall_candidates.is_empty() {
            let shelf = by_wall_props.iter().find(|prop| {
                prop.mesh
                    .as_deref()
                    .is_some_and(|path| path.ends_with("motor-rack.glb"))
            });
            if let Some(shelf) = shelf {
                let (seed_wall, seed_floor) = wall_candidates
                    [prop_rng.randi_range(0, wall_candidates.len() as i32 - 1) as usize];
                let normal_x = (seed_floor.x - seed_wall.x).signum();
                let normal_z = (seed_floor.y - seed_wall.y).signum();
                let vertical_wall = normal_x != 0.0;
                let plane = if vertical_wall {
                    seed_wall.x
                } else {
                    seed_wall.y
                };
                let mut row: Vec<_> = wall_candidates
                    .iter()
                    .copied()
                    .filter(|(wall, floor)| {
                        (floor.x - wall.x).signum() == normal_x
                            && (floor.y - wall.y).signum() == normal_z
                            && ((if vertical_wall { wall.x } else { wall.y }) - plane).abs() < 0.1
                    })
                    .collect();
                row.sort_by(|a, b| {
                    let along_a = if vertical_wall { a.0.y } else { a.0.x };
                    let along_b = if vertical_wall { b.0.y } else { b.0.x };
                    along_a.total_cmp(&along_b)
                });
                row.dedup_by(|a, b| a.0 == b.0);
                let mut runs: Vec<Vec<(Vec2, Vec2)>> = Vec::new();
                for candidate in row {
                    let along = if vertical_wall {
                        candidate.0.y
                    } else {
                        candidate.0.x
                    };
                    if let Some(run) = runs.last_mut() {
                        let previous = run.last().unwrap().0;
                        let previous_along = if vertical_wall {
                            previous.y
                        } else {
                            previous.x
                        };
                        if (along - previous_along).abs() <= 2.1 {
                            run.push(candidate);
                            continue;
                        }
                    }
                    runs.push(vec![candidate]);
                }
                if let Some(run) = runs.into_iter().max_by_key(Vec::len) {
                    let start = if run.len() > 5 {
                        prop_rng.randi_range(0, (run.len() - 5) as i32) as usize
                    } else {
                        0
                    };
                    let size = shelf.size.unwrap_or([1.0, 1.0, 1.0]);
                    for index in (start..run.len()).step_by(2).take(3) {
                        let (wall, floor) = run[index];
                        let edge = (wall + floor) * 0.5;
                        let (position, rotation) = attach_shelf_to_wall(edge, floor, 0.22, size[0]);
                        let candidate = make_prop(shelf, position.x, position.y, rotation);
                        if footprint_inside(&d, *room, half, &candidate)
                            && room_prop_can_place(
                                &props,
                                &candidate,
                                &door_guard,
                                spawn_clear,
                                player_start_world,
                            )
                        {
                            props.push(candidate);
                        }
                    }
                }
            }

            let other_by_wall_props: Vec<_> = by_wall_props
                .iter()
                .copied()
                .filter(|prop| {
                    !prop
                        .mesh
                        .as_deref()
                        .is_some_and(|path| path.ends_with("motor-rack.glb"))
                })
                .collect();
            let counter = PropDef {
                shape: Some("counter".into()),
                size: Some([3.4, 1.05, 1.15]),
                color: Some("#385167".into()),
                weight: 1.0,
                role: role.into(),
                placement: "by_wall".into(),
                ..Default::default()
            };
            let fixture = if room.room_type == RoomType::Office {
                let (cx, cz) = to_world(center.x, center.y);
                // Put the checkout within sight of spawn, with room to circle it.
                let island = [
                    (0., -6.7, 0.),
                    (-6.7, 0., 90.),
                    (0., 6.7, 180.),
                    (6.7, 0., 270.),
                ]
                .into_iter()
                .map(|(dx, dz, yaw)| make_prop(&counter, cx + dx, cz + dz, yaw))
                .find(|candidate| {
                    footprint_inside(&d, *room, half, candidate)
                        && room_prop_can_place(
                            &props,
                            candidate,
                            &door_guard,
                            spawn_clear,
                            player_start_world,
                        )
                });
                if let Some(island) = island {
                    props.push(island);
                    None
                } else {
                    Some(&counter)
                }
            } else {
                pick_weighted(&mut prop_rng, &other_by_wall_props)
            };
            if let Some(picked) = fixture {
                let size = picked.size.unwrap_or([1.0, 1.0, 1.0]);
                let center = to_world(center.x, center.y);
                wall_candidates.sort_by(|(_, a), (_, b)| {
                    let score = |p: &Vec2| (p.x - center.0).hypot(p.y - center.1);
                    score(a).total_cmp(&score(b))
                });
                for (wall, floor) in wall_candidates.iter().copied() {
                    let (position, rotation) =
                        attach_to_wall((wall + floor) * 0.5, floor, 0.22, size[2]);
                    let candidate = make_prop(picked, position.x, position.y, rotation);
                    if footprint_inside(&d, *room, half, &candidate)
                        && room_prop_can_place(
                            &props,
                            &candidate,
                            &door_guard,
                            spawn_clear,
                            player_start_world,
                        )
                    {
                        props.push(candidate);
                        break;
                    }
                }
            }

            let windows: Vec<_> = on_wall_props
                .iter()
                .copied()
                .filter(|prop| {
                    prop.mesh
                        .as_deref()
                        .is_some_and(|path| path.to_ascii_lowercase().contains("window"))
                })
                .collect();
            if let Some(window) = windows.first() {
                // The renderer uses this exact boundary segment to build a real aperture.
                // Favor far-side walls, visible from the gameplay camera.
                wall_candidates.sort_by(|(wa, fa), (wb, fb)| {
                    ((fb.x - wb.x) + (fb.y - wb.y)).total_cmp(&((fa.x - wa.x) + (fa.y - wa.y)))
                });
                for (wall, floor) in wall_candidates.iter().copied() {
                    let edge = (wall + floor) * 0.5;
                    let (_, rotation) = attach_to_wall(edge, floor, 0.22, 0.0);
                    let mut candidate = make_prop(window, edge.x, edge.y, rotation);
                    candidate.shape = "daylight_window".into();
                    candidate.size = [1.38, 1.15, 0.3];
                    // Keep glazing out of shelves, and keep light paths open for at least one tile.
                    let inward = floor + Vec2::new(floor.x - edge.x, floor.y - edge.y);
                    let blocked = props.iter().filter(|p| p.placement != "on_wall").any(|p| {
                        let extent = half_extents(p);
                        (p.pos.0 - inward.x).abs() < extent.x + 1.2
                            && (p.pos.1 - inward.y).abs() < extent.y + 1.2
                    });
                    if !blocked
                        && room_prop_can_place(
                            &props,
                            &candidate,
                            &door_guard,
                            0.,
                            player_start_world,
                        )
                    {
                        props.push(candidate);
                        break;
                    }
                }
            } else {
                for _ in 0..12 {
                    let Some(picked) = pick_weighted(&mut prop_rng, &on_wall_props) else {
                        break;
                    };
                    let size = picked.size.unwrap_or([1.0, 1.0, 1.0]);
                    let (wall, floor) = wall_candidates
                        [prop_rng.randi_range(0, wall_candidates.len() as i32 - 1) as usize];
                    let (position, rotation) = attach_to_wall(wall, floor, wall_size[0], size[2]);
                    let candidate = make_prop(picked, position.x, position.y, rotation);
                    if room_prop_can_place(
                        &props,
                        &candidate,
                        &door_guard,
                        spawn_clear,
                        player_start_world,
                    ) {
                        props.push(candidate);
                        break;
                    }
                }
            }
        }
    }

    // Clear the player's spawn tile; this also protects against wall geometry near doors.
    if !d.rooms.is_empty() {
        let keep = spawn_clear.max(2.0);
        props.retain(|p| {
            let ph = half_extents(p);
            let dx = (p.pos.0 - player_start_world.0).abs();
            let dy = (p.pos.1 - player_start_world.1).abs();
            let overlaps = dx < ph.x + keep && dy < ph.y + keep;
            !overlaps || p.placement == "on_wall"
        });
    }

    // Enemy spawn points: dungeon tile coords -> world.
    let enemy_spawns: Vec<(f64, f64)> = d
        .enemy_spawn_points
        .iter()
        .map(|p| to_world(p.x, p.y))
        .collect();

    // Dungeon floor cells in world coords — the REAL walkable space
    // (rooms + corridors), not the whole arena. Pickups spawn here; the
    // dungeon's own connectivity is validated against these, not the open
    // arena (whose void outside the shell walls is unreachable by design).
    let mut floor_cells: Vec<(f64, f64)> = Vec::new();
    for tz in 0..gh {
        for tx in 0..gw {
            if is_walkable(tx, tz) {
                let (wx, wz) = to_world(tx, tz);
                floor_cells.push((wx, wz));
            }
        }
    }

    (
        props,
        player_start_world,
        enemy_spawns,
        floor_cells,
        wall_tiles,
        floor_roles,
    )
}

fn validate(arena: Vec2, props: &[Prop]) -> ValidationResult {
    validate_from(arena, props, None)
}

/// Dungeon connectivity: the walkable space is the dungeon's own floor
/// cells (rooms + corridors). Flood from the player start over THOSE cells
/// (prop-inflated AABBs can still block a corridor, so keep the blocked
/// check); require most floor cells reachable. walkable_points = the
/// dungeon floors so pickups spawn inside rooms (not in the void).
fn validate_dungeon(
    arena: Vec2,
    props: &[Prop],
    floors: &[(f64, f64)],
    start: (f64, f64),
) -> ValidationResult {
    let _arena = arena;
    let mut blocked: Vec<(f64, f64)> = Vec::new(); // floors killed by props
    for f in floors {
        for p in props {
            if p.placement == "on_wall" {
                continue;
            }
            let ph = half_extents(p);
            let dx = (p.pos.0 - f.0).abs();
            let dy = (p.pos.1 - f.1).abs();
            if dx < ph.x && dy < ph.y {
                blocked.push(*f);
                break;
            }
        }
    }
    // simple grid flood over floor cells: key = quantized cell
    // Floor cells sit on a 2m grid (tile scale); quantize to that grid so
    // the ±1 neighbor flood actually connects adjacent cells.
    let origin = floors.first().copied().unwrap_or_default();
    let cell_key = |x: f64, y: f64| -> (i32, i32) {
        (
            ((x - origin.0) / 2.).round() as i32,
            ((y - origin.1) / 2.).round() as i32,
        )
    };
    let mut open: std::collections::HashSet<(i32, i32)> = std::collections::HashSet::new();
    for f in floors {
        if !blocked.iter().any(|b| b.0 == f.0 && b.1 == f.1) {
            open.insert(cell_key(f.0, f.1));
        }
    }
    let mut reach: std::collections::HashSet<(i32, i32)> = std::collections::HashSet::new();
    let mut queue: Vec<(i32, i32)> = Vec::new();
    let sk = cell_key(start.0, start.1);
    if open.contains(&sk) {
        queue.push(sk);
        reach.insert(sk);
    }
    while let Some(c) = queue.pop() {
        for n in [
            (c.0 + 1, c.1),
            (c.0 - 1, c.1),
            (c.0, c.1 + 1),
            (c.0, c.1 - 1),
        ] {
            if open.contains(&n) && !reach.contains(&n) {
                reach.insert(n);
                queue.push(n);
            }
        }
    }
    let ratio = if open.is_empty() {
        0.0
    } else {
        reach.len() as f64 / open.len() as f64
    };
    let walkable: Vec<(f64, f64, f64)> = floors
        .iter()
        .filter(|f| reach.contains(&cell_key(f.0, f.1)))
        .map(|f| (f.0, 0.0, f.1))
        .collect();
    ValidationResult {
        ok: ratio >= 0.9 && walkable.len() >= 50,
        reachable_ratio: ratio,
        walkable,
    }
}

fn validate_from(arena: Vec2, props: &[Prop], start_world: Option<(f64, f64)>) -> ValidationResult {
    let nx = ((arena.x / CELL_SIZE) as i32).max(1);
    let nz = ((arena.y / CELL_SIZE) as i32).max(1);
    let half = Vec2::new(arena.x * 0.5, arena.y * 0.5);
    let mut blocked = vec![0u8; (nx * nz) as usize];

    for prop in props {
        if prop.placement == "on_wall" {
            continue;
        }
        let he_raw = half_extents(prop);
        let he = Vec2::new(he_raw.x + PROP_INFLATE, he_raw.y + PROP_INFLATE);
        let (px, pz) = prop.pos;
        let i_min = (((px - he.x + half.x) / CELL_SIZE) as i32).max(0);
        let i_max = (((px + he.x + half.x) / CELL_SIZE) as i32).min(nx - 1);
        let j_min = (((pz - he.y + half.y) / CELL_SIZE) as i32).max(0);
        let j_max = (((pz + he.y + half.y) / CELL_SIZE) as i32).min(nz - 1);
        for i in i_min..=i_max {
            for j in j_min..=j_max {
                let cx = -half.x + (i as f64 + 0.5) * CELL_SIZE;
                let cz = -half.y + (j as f64 + 0.5) * CELL_SIZE;
                if (cx - px).abs() <= he.x && (cz - pz).abs() <= he.y {
                    blocked[(j * nx + i) as usize] = 1;
                }
            }
        }
    }

    let open_count = blocked.iter().filter(|&&v| v == 0).count() as i64;
    let (start_i, start_j) = match start_world {
        Some((sx, sy)) => {
            let i = (((sx + half.x) / CELL_SIZE) as i32).clamp(0, nx - 1);
            let j = (((sy + half.y) / CELL_SIZE) as i32).clamp(0, nz - 1);
            (i, j)
        }
        None => (nx / 2, nz / 2),
    };
    let mut reachable = vec![0u8; (nx * nz) as usize];
    let mut queue: Vec<i32> = Vec::new();
    let start_idx = (start_j * nx + start_i) as usize;
    if blocked[start_idx] == 0 {
        queue.push(start_idx as i32);
        reachable[start_idx] = 1;
    }
    let mut reachable_count: i64 = 0;
    let mut walkable: Vec<(f64, f64, f64)> = Vec::new();
    while let Some(idx) = queue.pop() {
        reachable_count += 1;
        let i = idx % nx;
        let j = idx / nx;
        walkable.push((
            -half.x + (i as f64 + 0.5) * CELL_SIZE,
            0.0,
            -half.y + (j as f64 + 0.5) * CELL_SIZE,
        ));
        for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let ni = i + di;
            let nj = j + dj;
            if ni < 0 || ni >= nx || nj < 0 || nj >= nz {
                continue;
            }
            let nidx = (nj * nx + ni) as usize;
            if blocked[nidx] == 0 && reachable[nidx] == 0 {
                reachable[nidx] = 1;
                queue.push(nidx as i32);
            }
        }
    }

    let ratio = reachable_count as f64 / (open_count.max(1)) as f64;
    ValidationResult {
        ok: ratio >= MIN_REACHABLE_RATIO && walkable.len() >= 50,
        reachable_ratio: ratio,
        walkable,
    }
}

// ---------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------

#[cfg(test)]
pub fn generate(level: i32, theme: &Theme) -> LayoutResult {
    generate_seeded(level, theme, 0)
}

pub fn generate_seeded(level: i32, theme: &Theme, world_seed: u64) -> LayoutResult {
    let generation = &theme.generation;
    let growth = 1.0 + ARENA_GROWTH_CAP.min(ARENA_GROWTH_PER_LEVEL * (level - 1) as f64);
    let dungeon_scale = if generation.algorithm == "dungeon" {
        2.9
    } else {
        1.0
    };
    let arena = Vec2::new(
        generation.arena_size[0] * growth * dungeon_scale,
        generation.arena_size[1] * growth * dungeon_scale,
    );
    let clearance = generation.min_clearance.max(2.5);
    let spawn_clear = generation.spawn_clear_radius;

    for attempt in 0..MAX_ATTEMPTS {
        let seed = ((level as i64).wrapping_mul(1_000_003)
            + (attempt as i64) * 7919
            + world_seed as i64) as i64;
        let mut rng = Rng::new(seed as u64);
        let mut dungeon_spawns: Vec<(f64, f64)> = Vec::new();
        let mut dungeon_start: Option<(f64, f64)> = None;
        let mut dungeon_floor: Option<Vec<(f64, f64)>> = None;
        let mut dungeon_walls: Option<Vec<(f64, f64)>> = None;
        let mut floor_roles = HashMap::new();
        let props = if generation.algorithm.as_str() == "dungeon" {
            let (p, start, spawns, floors, walls, roles) =
                gen_dungeon_layout(&mut rng, arena, theme, clearance, spawn_clear, level, seed);
            dungeon_start = Some(start);
            dungeon_spawns = spawns;
            dungeon_floor = Some(floors);
            dungeon_walls = Some(walls);
            floor_roles = roles;
            p
        } else {
            match generation.algorithm.as_str() {
                "aisles" => gen_aisles(&mut rng, arena, theme, clearance, spawn_clear),
                "rings" => gen_rings(&mut rng, arena, theme, clearance, spawn_clear),
                "clusters" => gen_clusters(&mut rng, arena, theme, clearance, spawn_clear),
                "rooms" => gen_rooms(&mut rng, arena, theme, clearance, spawn_clear),
                _ => gen_scatter(&mut rng, arena, theme, clearance, spawn_clear),
            }
        };
        let validation = match (&dungeon_floor, dungeon_start) {
            (Some(floors), Some(start)) => validate_dungeon(arena, &props, floors, start),
            _ => validate_from(arena, &props, dungeon_start),
        };
        if validation.ok {
            return LayoutResult {
                ok: true,
                level,
                theme_id: theme.id.clone(),
                arena_size: (arena.x, arena.y),
                props,
                walkable_points: validation.walkable,
                floor_tiles: dungeon_floor.unwrap_or_default(),
                floor_roles,
                wall_tiles: dungeon_walls.unwrap_or_default(),
                reachable_ratio: validation.reachable_ratio,
                player_spawn: match dungeon_start {
                    Some((x, z)) => (x, 0.0, z),
                    None => (0.0, 0.0, 0.0),
                },
                enemy_spawns: dungeon_spawns,
                attempts: attempt + 1,
            };
        }
    }

    let open_validation = validate(arena, &[]);
    LayoutResult {
        ok: false,
        level,
        theme_id: theme.id.clone(),
        arena_size: (arena.x, arena.y),
        props: Vec::new(),
        walkable_points: open_validation.walkable,
        floor_tiles: Vec::new(),
        floor_roles: HashMap::new(),
        wall_tiles: Vec::new(),
        reachable_ratio: open_validation.reachable_ratio,
        player_spawn: (0.0, 0.0, 0.0),
        enemy_spawns: Vec::new(),
        attempts: MAX_ATTEMPTS,
    }
}

// ---------------------------------------------------------------------
// Unit tests — run with `cargo test` (no Godot needed for this module)
// ---------------------------------------------------------------------

// Tile-grid dungeon layout generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomShape {
    Box,
    Tall,
    Long,
    LShape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomType {
    Workshop,
    Storage,
    Office,
    Winding,
}

impl RoomType {
    pub fn prop_role(self) -> &'static str {
        match self {
            Self::Workshop => "workshop",
            Self::Storage => "storage",
            Self::Office => "office",
            Self::Winding => "winding",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub shape: RoomShape,
    #[allow(dead_code)]
    pub room_type: RoomType,
}

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug)]
pub struct Dungeon {
    pub width: i32,
    pub height: i32,
    pub tiles: Vec<u8>,
    pub rooms: Vec<Room>,
    pub player_start: Point,
    pub enemy_spawn_points: Vec<Point>,
}

impl Dungeon {
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            width,
            height,
            tiles: vec![0; (width * height) as usize],
            rooms: Vec::new(),
            player_start: Point { x: 0, y: 0 },
            enemy_spawn_points: Vec::new(),
        }
    }

    pub fn get(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return 0;
        }
        self.tiles[(y * self.width + x) as usize]
    }

    pub fn set(&mut self, x: i32, y: i32, tile: u8) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return;
        }
        self.tiles[(y * self.width + x) as usize] = tile;
    }
}

// Small deterministic RNG. No OS/system randomness is used.
struct SimpleRng {
    state: u64,
}

impl SimpleRng {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x1234_5678_9ABC_DEF0
            } else {
                seed
            },
        }
    }

    fn next_u32(&mut self) -> u32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        self.state as u32
    }

    fn range(&mut self, min: i32, max: i32) -> i32 {
        if max <= min {
            return min;
        }
        min + (self.next_u32() % (max - min) as u32) as i32
    }

    fn chance(&mut self, percent: u32) -> bool {
        self.next_u32() % 100 < percent
    }
}

fn mix_seed(seed: u64, level: u32) -> u64 {
    seed.wrapping_add((level as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407)
}

fn level_settings(level: u32) -> (i32, i32, i32, i32) {
    let level = level.max(1);
    let min_rooms = 3;
    let max_rooms = 8;
    let max_room_size = (32 + level as i32 / 3).clamp(32, 36) * 5 / 2;
    let extra_connections = ((level as i32 / 3) + 1).min(8);
    (min_rooms, max_rooms, max_room_size, extra_connections)
}

fn rooms_overlap(a: Room, b: Room, padding: i32) -> bool {
    a.x - padding < b.x + b.width
        && a.x + a.width + padding > b.x
        && a.y - padding < b.y + b.height
        && a.y + a.height + padding > b.y
}

pub fn room_center(room: Room) -> Point {
    let (x_offset, y_offset) = if room.shape == RoomShape::LShape {
        (room.width / 4, room.height / 4)
    } else {
        (room.width / 2, room.height / 2)
    };
    Point {
        x: room.x + x_offset,
        y: room.y + y_offset,
    }
}

fn carve_rectangle(dungeon: &mut Dungeon, x: i32, y: i32, width: i32, height: i32) {
    for yy in y..y + height {
        for xx in x..x + width {
            dungeon.set(xx, yy, 1);
        }
    }
}

fn carve_l_room(dungeon: &mut Dungeon, room: Room) {
    let half_width = room.width / 2;
    let half_height = room.height / 2;

    carve_rectangle(dungeon, room.x, room.y, room.width, half_height);
    carve_rectangle(dungeon, room.x, room.y, half_width, room.height);
}

fn carve_room(dungeon: &mut Dungeon, room: Room) {
    match room.shape {
        RoomShape::Box | RoomShape::Tall | RoomShape::Long => {
            carve_rectangle(dungeon, room.x, room.y, room.width, room.height);
        }
        RoomShape::LShape => carve_l_room(dungeon, room),
    }
}

fn carve_horizontal(dungeon: &mut Dungeon, x1: i32, x2: i32, y: i32) {
    let min_x = x1.min(x2);
    let max_x = x1.max(x2);

    for x in min_x..=max_x {
        for yy in (y - 1).max(0)..=(y + 1).min(dungeon.height - 1) {
            dungeon.set(x, yy, 1);
        }
    }
}

fn carve_vertical(dungeon: &mut Dungeon, y1: i32, y2: i32, x: i32) {
    let min_y = y1.min(y2);
    let max_y = y1.max(y2);

    for y in min_y..=max_y {
        for xx in (x - 1).max(0)..=(x + 1).min(dungeon.width - 1) {
            dungeon.set(xx, y, 1);
        }
    }
}

fn room_contains(room: Room, x: i32, y: i32) -> bool {
    if x < room.x || y < room.y || x >= room.x + room.width || y >= room.y + room.height {
        return false;
    }
    room.shape != RoomShape::LShape || y < room.y + room.height / 2 || x < room.x + room.width / 2
}

fn room_boundary(room: Room, x: i32, y: i32) -> bool {
    room_contains(room, x, y)
        && [(-1, 0), (1, 0), (0, -1), (0, 1)]
            .into_iter()
            .any(|(dx, dy)| !room_contains(room, x + dx, y + dy))
}

fn room_boundary_cells(dungeon: &Dungeon, room: Room) -> Vec<Point> {
    (room.y..room.y + room.height)
        .flat_map(|y| (room.x..room.x + room.width).map(move |x| (x, y)))
        .filter(|&(x, y)| room_boundary(room, x, y) && dungeon.get(x, y) != 0)
        .map(|(x, y)| Point { x, y })
        .collect()
}

fn corridor_points(a: Point, b: Point, horizontal_first: bool) -> Vec<Point> {
    let corner = if horizontal_first {
        Point { x: b.x, y: a.y }
    } else {
        Point { x: a.x, y: b.y }
    };
    let mut points = vec![a];
    let (mut x, mut y) = (a.x, a.y);
    while x != corner.x {
        x += (corner.x - x).signum();
        points.push(Point { x, y });
    }
    while y != corner.y {
        y += (corner.y - y).signum();
        points.push(Point { x, y });
    }
    while x != b.x {
        x += (b.x - x).signum();
        points.push(Point { x, y });
    }
    while y != b.y {
        y += (b.y - y).signum();
        points.push(Point { x, y });
    }
    points
}

fn corridor_room_overlap(
    a: Point,
    b: Point,
    rooms: &[Room],
    a_index: usize,
    b_index: usize,
    horizontal_first: bool,
) -> usize {
    corridor_points(a, b, horizontal_first)
        .into_iter()
        .flat_map(|point| {
            (-1..=1).flat_map(move |dy| (-1..=1).map(move |dx| (point.x + dx, point.y + dy)))
        })
        .filter(|&(x, y)| {
            rooms.iter().enumerate().any(|(index, room)| {
                index != a_index && index != b_index && room_contains(*room, x, y)
            })
        })
        .count()
}

fn connect_rooms(
    dungeon: &mut Dungeon,
    rooms: &[Room],
    a_index: usize,
    b_index: usize,
    rng: &mut SimpleRng,
) {
    let a_boundary = room_boundary_cells(dungeon, rooms[a_index]);
    let b_boundary = room_boundary_cells(dungeon, rooms[b_index]);
    let Some((_, a, b)) = a_boundary
        .iter()
        .flat_map(|a| {
            b_boundary
                .iter()
                .map(move |b| ((a.x - b.x).abs() + (a.y - b.y).abs(), *a, *b))
        })
        .min_by_key(|(distance, _, _)| *distance)
    else {
        return;
    };

    let horizontal_overlap = corridor_room_overlap(a, b, rooms, a_index, b_index, true);
    let vertical_overlap = corridor_room_overlap(a, b, rooms, a_index, b_index, false);
    let horizontal_first = match horizontal_overlap.cmp(&vertical_overlap) {
        std::cmp::Ordering::Less => true,
        std::cmp::Ordering::Greater => false,
        std::cmp::Ordering::Equal => rng.chance(50),
    };
    if horizontal_first {
        carve_horizontal(dungeon, a.x, b.x, a.y);
        carve_vertical(dungeon, a.y, b.y, b.x);
    } else {
        carve_vertical(dungeon, a.y, b.y, a.x);
        carve_horizontal(dungeon, a.x, b.x, b.y);
    }
    dungeon.set(a.x, a.y, 2);
    dungeon.set(b.x, b.y, 2);
}

fn choose_room_dimensions(
    rng: &mut SimpleRng,
    min_size: i32,
    max_size: i32,
) -> (RoomShape, i32, i32) {
    let min_size = min_size.clamp(6, 80);
    let max_size = max_size.clamp(min_size, 90);
    let narrow_max = (min_size + 5).min(max_size + 1);
    match rng.range(0, 100) {
        0..=24 => (
            RoomShape::Box,
            rng.range(min_size, max_size + 1),
            rng.range(min_size, max_size + 1),
        ),
        25..=49 => (
            RoomShape::Tall,
            rng.range(min_size, narrow_max),
            rng.range(min_size, max_size + 1),
        ),
        50..=74 => (
            RoomShape::Long,
            rng.range(min_size, max_size + 1),
            rng.range(min_size, narrow_max),
        ),
        _ => (
            RoomShape::LShape,
            rng.range(min_size, max_size + 1),
            rng.range(min_size, max_size + 1),
        ),
    }
}

fn choose_room_type(index: usize) -> RoomType {
    match index % 4 {
        0 => RoomType::Office,
        1 => RoomType::Storage,
        2 => RoomType::Workshop,
        _ => RoomType::Winding,
    }
}

fn add_enemy_spawn_points(dungeon: &mut Dungeon, rooms: &[Room], level: u32) {
    // Deterministic and simple for now.
    // Keep the player out of the first room and put several potential
    // horde entry points in later rooms/corridors.
    let max_points = (2 + level / 2).min(16) as usize;

    for room in rooms.iter().skip(1).take(max_points) {
        let c = room_center(*room);
        dungeon.enemy_spawn_points.push(c);
    }
}

pub fn generate_dungeon(width: i32, height: i32, level: u32, seed: u64) -> Dungeon {
    // Quality gate: retry sub-attempts until the dungeon has enough rooms
    // and floor space to be playable; fall back to the best seen.
    let mut best: Option<Dungeon> = None;
    let mut best_floor = -1i64;
    for k in 0..6u64 {
        let d = generate_dungeon_inner(width, height, level, seed.wrapping_add(k * 7919));
        let floors = d.tiles.iter().filter(|&&t| t == 1).count() as i64;
        if floors >= 200 && d.rooms.len() >= 3 {
            return d;
        }
        if floors > best_floor {
            best_floor = floors;
            best = Some(d);
        }
    }
    let best = best.unwrap();
    if best.rooms.len() >= 3 {
        best
    } else {
        three_room_fallback(width, height, level, seed)
    }
}

fn three_room_fallback(width: i32, height: i32, level: u32, seed: u64) -> Dungeon {
    let mut dungeon = Dungeon::new(width, height);
    let side = ((width.min(height) - 4) / 2).clamp(4, 80);
    let narrow = (side * 2 / 3).max(4);
    let mut rng = SimpleRng::new(mix_seed(seed, level));
    let corners = [
        (1, 1),
        (width - side - 1, 1),
        (1, height - side - 1),
        (width - side - 1, height - side - 1),
    ];
    let missing = rng.range(0, corners.len() as i32) as usize;
    let start = rng.range(0, corners.len() as i32) as usize;
    for index in 0..corners.len() {
        if index == missing {
            continue;
        }
        let (x, y) = corners[(index + start) % corners.len()];
        let (shape, mut room_width, mut room_height) =
            choose_room_dimensions(&mut rng, narrow, side);
        if shape == RoomShape::Tall {
            room_width = room_width.min(narrow);
        } else if shape == RoomShape::Long {
            room_height = room_height.min(narrow);
        }
        let room = Room {
            x,
            y,
            width: room_width,
            height: room_height,
            shape,
            room_type: choose_room_type(dungeon.rooms.len()),
        };
        carve_room(&mut dungeon, room);
        dungeon.rooms.push(room);
    }
    let rooms = dungeon.rooms.clone();
    dungeon.player_start = room_center(rooms[0]);
    connect_rooms(&mut dungeon, &rooms, 0, 1, &mut rng);
    connect_rooms(&mut dungeon, &rooms, 1, 2, &mut rng);
    add_enemy_spawn_points(&mut dungeon, &rooms, level);
    dungeon
}

/// The generator body (original package logic).
fn generate_dungeon_inner(width: i32, height: i32, level: u32, seed: u64) -> Dungeon {
    let mut dungeon = Dungeon::new(width, height);

    let (min_rooms, max_rooms, max_room_size, extra_connections) = level_settings(level);
    let max_room_size = max_room_size
        .min((width.min(height) / 3).max(16))
        .min(width.min(height) - 8)
        .max(8);
    let min_room_size = (max_room_size / 2).max(6);

    let mut rng = SimpleRng::new(mix_seed(seed, level));

    let target_rooms = rng.range(min_rooms, max_rooms + 1);
    let attempts = target_rooms * 90;

    let mut rooms: Vec<Room> = Vec::new();

    for _ in 0..attempts {
        if rooms.len() >= target_rooms as usize {
            break;
        }

        let (shape, room_width, room_height) =
            choose_room_dimensions(&mut rng, min_room_size, max_room_size);
        if room_width >= width - 4 || room_height >= height - 4 {
            continue;
        }

        let x = rng.range(2, width - room_width - 2);
        let y = rng.range(2, height - room_height - 2);

        let room_type = choose_room_type(rooms.len());

        let room = Room {
            x,
            y,
            width: room_width,
            height: room_height,
            shape,
            room_type,
        };

        if rooms.iter().any(|other| rooms_overlap(room, *other, 1)) {
            continue;
        }

        carve_room(&mut dungeon, room);
        rooms.push(room);
    }

    // Guarantee that a generated level with at least one room has a valid
    // player position.
    if let Some(first) = rooms.first() {
        dungeon.player_start = room_center(*first);
    }

    // Connect rooms at their boundaries; keep the player spawn on floor.
    for i in 1..rooms.len() {
        connect_rooms(&mut dungeon, &rooms, i - 1, i, &mut rng);
    }
    // Additional loops on higher levels.
    if rooms.len() > 2 {
        for _ in 0..extra_connections {
            let a = rng.range(0, rooms.len() as i32) as usize;
            let mut b = rng.range(0, rooms.len() as i32) as usize;

            if a == b {
                b = (b + 1) % rooms.len();
            }

            connect_rooms(&mut dungeon, &rooms, a, b, &mut rng);
        }
    }

    // Player spawns at the FIRST room's center: after ALL connections
    // (extra loops can re-door it), guarantee that tile is plain floor.
    if let Some(first) = rooms.first() {
        let c = room_center(*first);
        dungeon.set(c.x, c.y, 1);
    }
    add_enemy_spawn_points(&mut dungeon, &rooms, level);
    dungeon.rooms = rooms;

    dungeon
}

#[cfg(test)]
mod dungeon_tests {
    use super::*;
    use std::collections::{HashSet, VecDeque};

    #[test]
    fn three_tile_corridors_stay_open() {
        let mut dungeon = Dungeon::new(11, 11);
        carve_horizontal(&mut dungeon, 2, 8, 5);
        carve_vertical(&mut dungeon, 2, 8, 5);
        for n in 2..=8 {
            for offset in -1..=1 {
                assert_eq!(dungeon.get(n, 5 + offset), 1);
                assert_eq!(dungeon.get(5 + offset, n), 1);
            }
        }
        assert_eq!(dungeon.get(3, 3), 0);
    }

    #[test]
    fn l_room_center_is_walkable() {
        let mut dungeon = Dungeon::new(16, 16);
        let room = Room {
            x: 2,
            y: 2,
            width: 10,
            height: 10,
            shape: RoomShape::LShape,
            room_type: RoomType::Office,
        };
        carve_room(&mut dungeon, room);
        let center = room_center(room);
        assert_eq!(dungeon.get(center.x, center.y), 1);
    }

    #[test]
    fn seeded_dungeons_are_repeatable_and_connected() {
        let a = generate_dungeon(70, 70, 1, 13);
        let b = generate_dungeon(70, 70, 1, 13);
        assert_eq!(a.tiles, b.tiles);
        assert_eq!(a.rooms.len(), b.rooms.len());
        assert!(a.rooms.len() >= 3, "got {} rooms", a.rooms.len());
        assert!(a.rooms.len() <= 8, "got {} rooms", a.rooms.len());
        assert_ne!(a.tiles, generate_dungeon(70, 70, 1, 14).tiles);
        let mut reached = HashSet::new();
        let mut queue = VecDeque::from([a.player_start.x + a.player_start.y * a.width]);
        while let Some(index) = queue.pop_front() {
            if !reached.insert(index) {
                continue;
            }
            let x = index % a.width;
            let y = index / a.width;
            for (nx, ny) in [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)] {
                if a.get(nx, ny) != 0 {
                    queue.push_back(nx + ny * a.width);
                }
            }
        }
        assert_eq!(
            reached.len(),
            a.tiles.iter().filter(|&&tile| tile != 0).count()
        );
        assert!(a.tiles.contains(&2));
    }

    #[test]
    fn production_sized_dungeons_vary_and_keep_three_to_eight_rooms() {
        let first = generate_dungeon(24, 24, 1, 0);
        let mut varied_layout = false;
        let mut shapes = [false; 4];
        for seed in 0..24 {
            let dungeon = generate_dungeon(24, 24, 1, seed);
            assert!(
                (3..=8).contains(&dungeon.rooms.len()),
                "seed {seed}: {} rooms",
                dungeon.rooms.len()
            );
            varied_layout |= dungeon.tiles != first.tiles;
            for room in dungeon.rooms {
                shapes[match room.shape {
                    RoomShape::Box => 0,
                    RoomShape::Tall => 1,
                    RoomShape::Long => 2,
                    RoomShape::LShape => 3,
                }] = true;
            }
        }
        assert!(
            varied_layout,
            "different seeds must produce different layouts"
        );
        assert!(shapes.iter().filter(|&&present| present).count() >= 2);
    }

    #[test]
    fn door_markers_are_on_room_boundaries() {
        for seed in 0..24 {
            let dungeon = generate_dungeon(70, 70, 3, seed);
            for y in 0..dungeon.height {
                for x in 0..dungeon.width {
                    if dungeon.get(x, y) == 2 {
                        assert!(
                            dungeon.rooms.iter().any(|room| room_boundary(*room, x, y)),
                            "door at ({x},{y}) is not on a room boundary; seed {seed}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn every_generated_level_has_three_distinct_rooms_minimum() {
        for (width, height) in [(24, 24), (36, 36), (70, 55), (112, 112)] {
            for seed in 0..24 {
                let dungeon = generate_dungeon(width, height, 4, seed);
                assert!(dungeon.rooms.len() >= 3, "{width}x{height}, seed {seed}");
                assert!(dungeon.rooms.len() <= 8, "{width}x{height}, seed {seed}");
                let first_types = [
                    dungeon.rooms[0].room_type,
                    dungeon.rooms[1].room_type,
                    dungeon.rooms[2].room_type,
                ];
                assert_ne!(first_types[0], first_types[1]);
                assert_ne!(first_types[0], first_types[2]);
                assert_ne!(first_types[1], first_types[2]);
                let start = dungeon.player_start;
                assert_ne!(dungeon.get(start.x, start.y), 0);
            }
        }
    }

    #[test]
    fn seeded_rooms_cover_all_requested_shapes_and_themes() {
        let mut shapes = [false; 4];
        let mut types = [false; 4];
        for seed in 0..48 {
            let dungeon = generate_dungeon(70, 70, 4, seed);
            for room in dungeon.rooms {
                shapes[match room.shape {
                    RoomShape::Box => 0,
                    RoomShape::Tall => 1,
                    RoomShape::Long => 2,
                    RoomShape::LShape => 3,
                }] = true;
                types[match room.room_type {
                    RoomType::Workshop => 0,
                    RoomType::Storage => 1,
                    RoomType::Office => 2,
                    RoomType::Winding => 3,
                }] = true;
            }
        }
        assert!(shapes.into_iter().all(|present| present));
        assert!(types.into_iter().all(|present| present));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wall_mounting_offsets_mesh_and_faces_room_inward() {
        let (east_position, east_rotation) =
            attach_to_wall(Vec2::new(0.0, 0.0), Vec2::new(2.0, 0.0), 0.5, 0.8);
        assert!((east_position.x - 0.7).abs() < 1e-9);
        assert!(east_position.y.abs() < 1e-9);
        assert!((east_rotation - 90.0).abs() < 1e-9);
        let (south_position, south_rotation) =
            attach_to_wall(Vec2::new(0.0, 0.0), Vec2::new(0.0, -2.0), 0.5, 0.8);
        assert!((south_position.y + 0.7).abs() < 1e-9);
        assert!((south_rotation.abs() - 180.0).abs() < 1e-9);
    }

    #[test]
    fn shelf_mounting_turns_depth_toward_wall() {
        let (position, rotation) =
            attach_shelf_to_wall(Vec2::new(0.0, 0.0), Vec2::new(2.0, 0.0), 0.5, 0.8);
        assert!((position.x - 0.9).abs() < 1e-9);
        assert!(position.y.abs() < 1e-9);
        assert!(rotation.abs() < 1e-9);
    }

    #[test]
    fn prop_spawn_clear_uses_actual_player_position() {
        let theme = basic_theme("dungeon");
        let candidate = make_prop(&theme.props[0], 20.0, 30.0, 0.0);
        assert!(!room_prop_can_place(
            &[],
            &candidate,
            &[],
            4.5,
            (20.0, 30.0)
        ));
        assert!(room_prop_can_place(&[], &candidate, &[], 4.5, (0.0, 0.0)));
    }

    fn basic_theme(algorithm: &str) -> Theme {
        Theme {
            id: "test_theme".into(),
            generation: GenParams {
                arena_size: if algorithm == "dungeon" {
                    [72.0, 72.0]
                } else {
                    [40.0, 40.0]
                },
                min_clearance: 3.0,
                spawn_clear_radius: 4.5,
                algorithm: algorithm.into(),
                prop_density: 0.03,
            },
            props: vec![
                PropDef {
                    shape: Some("box".into()),
                    size: Some([1.0, 1.0, 1.0]),
                    color: Some("#888888".into()),
                    weight: 1.0,
                    role: String::new(),
                    placement: "floor".into(),
                    mesh: None,
                    mesh_scale: None,
                    mount_height: None,
                },
                PropDef {
                    shape: Some("box".into()),
                    size: Some([0.9, 1.5, 3.0]),
                    color: Some("#a0a0a0".into()),
                    weight: 1.0,
                    role: "shelf".into(),
                    placement: "floor".into(),
                    mesh: None,
                    mesh_scale: None,
                    mount_height: None,
                },
                PropDef {
                    shape: Some("box".into()),
                    size: Some([0.5, 2.0, 2.6]),
                    color: Some("#6b5a45".into()),
                    weight: 1.0,
                    role: "wall".into(),
                    placement: "floor".into(),
                    mesh: None,
                    mesh_scale: None,
                    mount_height: None,
                },
            ],
        }
    }

    #[test]
    fn dungeon_emits_wall_cells_separately_from_furniture_props() {
        let layout = generate(1, &basic_theme("dungeon"));
        assert!(layout.ok);
        assert!(!layout.wall_tiles.is_empty());
        assert!(layout.props.iter().all(|prop| prop.role != "wall"));
    }

    #[test]
    fn categorized_room_props_use_floor_and_wall_anchors() {
        let mut theme = basic_theme("dungeon");
        for placement in ["floor", "by_wall", "on_wall"] {
            theme.props.push(PropDef {
                shape: Some("box".into()),
                size: Some(if placement == "on_wall" {
                    [0.1, 1.8, 0.1]
                } else {
                    [0.8, 1.0, 0.8]
                }),
                color: Some("#888888".into()),
                weight: 1.0,
                role: "workshop".into(),
                placement: placement.into(),
                mesh: None,
                mesh_scale: None,
                mount_height: (placement == "on_wall").then_some(1.2),
            });
        }
        let layout = generate(1, &theme);
        assert!(layout.ok);
        for placement in ["floor", "by_wall", "on_wall"] {
            assert!(layout.props.iter().any(|prop| prop.placement == placement));
        }
    }

    #[test]
    fn workshop_layout_places_forklift_with_pallet_cargo() {
        let mut theme = basic_theme("dungeon");
        for (role, mesh, size) in [
            (
                "workshop",
                "res://assets/models/forklift_01.glb",
                [1.189, 2.189, 3.136],
            ),
            (
                "workshop",
                "res://assets/models/SRA_Pallet_01.glb",
                [1.14, 0.21, 1.15],
            ),
            (
                "storage",
                "res://assets/models/SRA_Box_Pallet_01.glb",
                [0.951, 0.457, 0.961],
            ),
        ] {
            theme.props.push(PropDef {
                shape: Some("mesh".into()),
                size: Some(size),
                color: Some("#ffffff".into()),
                weight: 1.0,
                role: role.into(),
                placement: "floor".into(),
                mesh: Some(mesh.into()),
                mesh_scale: Some(1.0),
                mount_height: None,
            });
        }
        for (placement, mesh, size) in [
            (
                "by_wall",
                "res://assets/models/metal_shelf_01.glb",
                [0.8, 3.0, 2.05],
            ),
            (
                "on_wall",
                "res://assets/models/door_metal_01.glb",
                [1.9, 2.0, 0.18],
            ),
            (
                "on_wall",
                "res://assets/models/window_01.glb",
                [1.45, 1.5, 0.18],
            ),
        ] {
            theme.props.push(PropDef {
                shape: Some("mesh".into()),
                size: Some(size),
                color: Some("#ffffff".into()),
                weight: 1.0,
                role: "workshop".into(),
                placement: placement.into(),
                mesh: Some(mesh.into()),
                mesh_scale: Some(1.0),
                mount_height: None,
            });
        }
        let layout = generate_seeded(1, &theme, 31);
        assert!(layout.ok);
        for model in ["forklift", "SRA_Pallet_01", "Box_Pallet"] {
            assert!(
                layout.props.iter().any(|prop| prop
                    .mesh
                    .as_deref()
                    .is_some_and(|path| path.contains(model))),
                "missing workshop cluster item {model}"
            );
        }
        for (model, minimum) in [("metal_shelf_01", 1), ("window_01", 1)] {
            let count = layout
                .props
                .iter()
                .filter(|prop| {
                    prop.mesh
                        .as_deref()
                        .is_some_and(|path| path.contains(model))
                })
                .count();
            assert!(count >= minimum, "expected {minimum} {model}, got {count}");
        }
        assert!(
            layout
                .props
                .iter()
                .any(|prop| prop.shape == "daylight_window")
        );
        assert!(!layout.props.iter().any(|prop| {
            prop.mesh
                .as_deref()
                .is_some_and(|path| path.contains("door_metal"))
        }));
    }

    #[test]
    fn all_algorithms_produce_valid_reachable_layout() {
        for algo in ["scatter", "aisles", "rings", "clusters", "rooms", "dungeon"] {
            let theme = basic_theme(algo);
            let result = generate(5, &theme);
            assert!(result.ok, "algorithm {algo} failed validation");
            assert!(result.reachable_ratio >= MIN_REACHABLE_RATIO);
            assert!(result.walkable_points.len() >= 50);
        }
    }

    #[test]
    fn seeded_worldgen_repeats_and_changes_with_seed() {
        let theme = basic_theme("scatter");
        let first = generate_seeded(12, &theme, 31);
        let replay = generate_seeded(12, &theme, 31);
        let alternate = generate_seeded(12, &theme, 32);
        assert_eq!(first.props.len(), replay.props.len());
        assert_eq!(first.player_spawn, replay.player_spawn);
        assert_eq!(
            first.props.iter().map(|p| p.pos).collect::<Vec<_>>(),
            replay.props.iter().map(|p| p.pos).collect::<Vec<_>>()
        );
        assert_ne!(
            first.props.iter().map(|p| p.pos).collect::<Vec<_>>(),
            alternate.props.iter().map(|p| p.pos).collect::<Vec<_>>()
        );
    }

    #[test]
    fn dungeon_level_layouts_are_unique_for_a_run_seed() {
        let theme = basic_theme("dungeon");
        let run_seed = 0x5EED_CAFE_1234;
        let mut previous = Vec::new();
        for level in 1..=12 {
            let world_seed = run_seed ^ (level as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let layout = generate_seeded(level, &theme, world_seed);
            assert!(layout.ok, "level {level} failed generation");
            assert!(
                !previous.contains(&layout.floor_tiles),
                "level {level} repeated an earlier floor layout"
            );
            previous.push(layout.floor_tiles);
        }
    }

    #[test]
    fn same_level_is_deterministic() {
        for algorithm in ["scatter", "dungeon"] {
            let theme = basic_theme(algorithm);
            let a = generate(12, &theme);
            let b = generate(12, &theme);
            assert_eq!(a.props.len(), b.props.len());
            assert_eq!(a.player_spawn, b.player_spawn);
            assert_eq!(a.enemy_spawns, b.enemy_spawns);
            for (p1, p2) in a.props.iter().zip(b.props.iter()) {
                assert_eq!(p1.pos, p2.pos);
            }
        }
    }

    #[test]
    fn dungeon_player_spawn_is_walkable() {
        let result = generate(5, &basic_theme("dungeon"));
        assert!(result.ok);
        assert!(!result.floor_tiles.is_empty());
        assert!(
            result.floor_tiles.len() < (result.arena_size.0 * result.arena_size.1 / 4.0) as usize
        );
        let (x, _, z) = result.player_spawn;
        assert!(
            result
                .walkable_points
                .iter()
                .any(|(wx, _, wz)| { (wx - x).abs() < 0.01 && (wz - z).abs() < 0.01 })
        );
        assert!(result.enemy_spawns.len() >= 2);
    }

    #[test]
    fn arena_grows_and_caps_with_level() {
        let theme = basic_theme("scatter");
        let low = generate(1, &theme);
        let high = generate(500, &theme);
        assert!(high.arena_size.0 > low.arena_size.0);
        // Growth is capped at ARENA_GROWTH_CAP (0.6), so 500 and 1000 should
        // land on the same capped size.
        let capped = generate(1000, &theme);
        assert!((high.arena_size.0 - capped.arena_size.0).abs() < 1e-9);
    }
}
