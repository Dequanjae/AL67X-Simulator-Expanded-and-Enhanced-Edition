use super::*;
use rand::rngs::StdRng;
use rand::{SeedableRng, seq::SliceRandom};

pub(super) const MAX_PROJECTILE_SPEED: f32 = 6.5;
const MAX_DAY_SPEED_SCALE: f32 = 1.2;
const HP_DAY_CAP: u32 = 13;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ShotPattern {
    RapidAim,
    RingBurst,
    Shotgun,
    GapWave,
    Spiral,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum MovementPattern {
    Teleport,
    DashAndRest,
    Circle,
    ZigZag,
    RetreatAndFire,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BossLoadout {
    pub(super) shots: Vec<ShotPattern>,
    pub(super) movements: Vec<MovementPattern>,
}

pub(super) fn ability_counts(day: u32) -> (usize, usize) {
    match day {
        0..=4 => (1, 0),
        5..=9 => (1, 1),
        10..=19 => (2, 1),
        _ => (2, 2),
    }
}

pub(super) fn choose_loadout(day: u32, seed: u64) -> BossLoadout {
    let (shot_count, movement_count) = ability_counts(day);
    let mut rng = StdRng::seed_from_u64(seed ^ (day as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut shots = [
        ShotPattern::RapidAim,
        ShotPattern::RingBurst,
        ShotPattern::Shotgun,
        ShotPattern::GapWave,
        ShotPattern::Spiral,
    ];
    let mut movements = [
        MovementPattern::Teleport,
        MovementPattern::DashAndRest,
        MovementPattern::Circle,
        MovementPattern::ZigZag,
        MovementPattern::RetreatAndFire,
    ];
    shots.shuffle(&mut rng);
    movements.shuffle(&mut rng);
    BossLoadout {
        shots: shots.into_iter().take(shot_count).collect(),
        movements: movements.into_iter().take(movement_count).collect(),
    }
}

pub(super) fn projectile_speed(base_speed: f32, day: u32) -> f32 {
    let day_scale = (0.38 + day.saturating_sub(1).min(19) as f32 * 0.045).min(MAX_DAY_SPEED_SCALE);
    (base_speed.max(0.) * day_scale).min(MAX_PROJECTILE_SPEED)
}

pub(super) fn boss_health(day: u32) -> f32 {
    (60. + day.saturating_sub(1).min(HP_DAY_CAP - 1) as f32 * 20.).min(300.)
}

#[derive(Component)]
pub(super) struct Boss {
    pub(super) hp: f32,
    pub(super) max_hp: f32,
    pub(super) damage: i32,
    attacks: Vec<AttackState>,
    movements: Vec<MovementState>,
    movement_cursor: usize,
    retreat_fire_timer: f32,
}

struct AttackState {
    pattern: ShotPattern,
    timer: f32,
    phase: f32,
    burst_remaining: u8,
}

struct MovementState {
    pattern: MovementPattern,
    cooldown: f32,
    phase: u8,
    timer: f32,
    target: Vec2,
    angle: f32,
    bursts_left: u8,
    telegraph: Option<Entity>,
}

impl Boss {
    pub(super) fn new(hp: f32, damage: i32, day: u32, seed: u64) -> Self {
        let loadout = choose_loadout(day, seed);
        let mut rng = StdRng::seed_from_u64(seed ^ 0xB055_1A0D);
        let attacks = loadout
            .shots
            .iter()
            .copied()
            .map(|pattern| AttackState {
                pattern,
                timer: rng.random_range(0.7..1.8),
                phase: rng.random_range(0.0..std::f32::consts::TAU),
                burst_remaining: 0,
            })
            .collect();
        let movements = loadout
            .movements
            .iter()
            .copied()
            .map(|pattern| MovementState {
                pattern,
                cooldown: rng.random_range(2.0..4.0),
                phase: 0,
                timer: 0.,
                target: Vec2::ZERO,
                angle: rng.random_range(0.0..std::f32::consts::TAU),
                bursts_left: 0,
                telegraph: None,
            })
            .collect();
        Self {
            hp,
            max_hp: hp,
            damage,
            attacks,
            movements,
            movement_cursor: 0,
            retreat_fire_timer: 0.5,
        }
    }

    pub(super) fn is_teleporting(&self) -> bool {
        self.movements
            .iter()
            .any(|movement| movement.pattern == MovementPattern::Teleport && movement.phase != 0)
    }
}

pub(super) fn movement_step(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    boss: &mut Boss,
    transform: &mut Transform,
    player_pos: Vec2,
    normal_velocity: Vec2,
    speed: f32,
    dt: f32,
) -> Option<Vec2> {
    for state in &mut boss.movements {
        if state.phase == 0 {
            state.cooldown = (state.cooldown - dt).max(0.);
        }
    }
    let active = boss.movements.iter().position(|state| state.phase != 0);
    let index = active.or_else(|| {
        (0..boss.movements.len())
            .map(|offset| (boss.movement_cursor + offset) % boss.movements.len().max(1))
            .find(|index| boss.movements[*index].cooldown <= 0.)
    })?;
    let pos = Vec2::new(transform.translation.x, transform.translation.z);
    let mut completed = false;
    let mut result = pos;
    {
        let state = &mut boss.movements[index];
        if state.phase == 0 {
            match state.pattern {
                MovementPattern::Teleport => {
                    state.target = player_pos;
                    state.telegraph = Some(spawn_ground_telegraph(
                        commands,
                        meshes,
                        materials,
                        state.target,
                        1.35,
                        Color::srgba(1.0, 0.18, 0.08, 0.45),
                    ));
                    state.phase = 1;
                    state.timer = 0.9;
                }
                MovementPattern::DashAndRest => {
                    state.phase = 1;
                    state.timer = 0.45;
                    state.bursts_left = 3;
                }
                MovementPattern::Circle => {
                    state.phase = 1;
                    state.timer = 4.8;
                }
                MovementPattern::ZigZag => {
                    state.phase = 1;
                    state.timer = 4.0;
                }
                MovementPattern::RetreatAndFire => {
                    state.phase = 1;
                    state.timer = 3.2;
                }
            }
        }
        match state.pattern {
            MovementPattern::Teleport => match state.phase {
                1 => {
                    state.timer -= dt;
                    if state.timer <= 0. {
                        state.phase = 2;
                        state.timer = 0.28;
                    }
                }
                2 => {
                    state.timer -= dt;
                    transform.scale = Vec3::splat((state.timer / 0.28).clamp(0., 1.));
                    if state.timer <= 0. {
                        result = state.target;
                        transform.translation.x = result.x;
                        transform.translation.z = result.y;
                        transform.scale = Vec3::ZERO;
                        if let Some(marker) = state.telegraph.take() {
                            commands.entity(marker).despawn();
                        }
                        state.phase = 3;
                        state.timer = 0.36;
                    }
                }
                3 => {
                    state.timer -= dt;
                    transform.scale = Vec3::splat((1. - state.timer / 0.36).clamp(0., 1.));
                    result = state.target;
                    if state.timer <= 0. {
                        transform.scale = Vec3::ONE;
                        state.phase = 0;
                        state.cooldown = 8.0;
                        completed = true;
                    }
                }
                _ => {}
            },
            MovementPattern::DashAndRest => {
                state.timer -= dt;
                if state.phase == 1 {
                    let dash_target = player_pos + Vec2::from_angle(state.angle) * 4.2;
                    let direction = (dash_target - pos).normalize_or_zero();
                    result = pos + direction * speed * 2.8 * dt;
                    if pos.distance(dash_target) < 0.45 || state.timer <= 0. {
                        state.phase = 2;
                        state.timer = 0.62;
                    }
                } else if state.phase == 2 && state.timer <= 0. {
                    state.bursts_left = state.bursts_left.saturating_sub(1);
                    if state.bursts_left == 0 {
                        state.phase = 0;
                        state.cooldown = 3.2;
                        completed = true;
                    } else {
                        state.angle += std::f32::consts::TAU / 3.;
                        state.phase = 1;
                        state.timer = 0.45;
                    }
                }
            }
            MovementPattern::Circle => {
                state.timer -= dt;
                let radial = (pos - player_pos).normalize_or_zero();
                let radial = if radial == Vec2::ZERO {
                    Vec2::X
                } else {
                    radial
                };
                let sign = if state.angle < std::f32::consts::PI {
                    1.
                } else {
                    -1.
                };
                let tangent = Vec2::new(-radial.y, radial.x) * sign;
                let distance = pos.distance(player_pos);
                let velocity = (tangent * speed + radial * ((4.5 - distance) * speed * 0.45))
                    .normalize_or_zero()
                    * speed
                    * 1.25;
                result = pos + velocity * dt;
                if state.timer <= 0. {
                    state.phase = 0;
                    state.cooldown = 3.8;
                    completed = true;
                }
            }
            MovementPattern::ZigZag => {
                state.timer -= dt;
                state.angle += dt * 7.0;
                let toward = (player_pos - pos).normalize_or_zero();
                let side = Vec2::new(-toward.y, toward.x);
                let velocity = (normal_velocity + side * state.angle.sin() * speed * 1.1)
                    .normalize_or_zero()
                    * speed
                    * 1.25;
                result = pos + velocity * dt;
                if state.timer <= 0. {
                    state.phase = 0;
                    state.cooldown = 2.7;
                    completed = true;
                }
            }
            MovementPattern::RetreatAndFire => {
                state.timer -= dt;
                state.angle += dt * 4.5;
                let away = (pos - player_pos).normalize_or_zero();
                let side = Vec2::new(-away.y, away.x);
                let velocity = if pos.distance(player_pos) > 12. {
                    normal_velocity
                } else {
                    away * speed * 1.35 + side * state.angle.sin() * speed * 0.25
                };
                result = pos + velocity * dt;
                if state.timer <= 0. {
                    state.phase = 0;
                    state.cooldown = 3.4;
                    completed = true;
                }
            }
        }
    }
    if completed {
        boss.movement_cursor = (index + 1) % boss.movements.len().max(1);
    }
    Some(result)
}

pub(super) fn spawn_boss(
    commands: &mut Commands,
    assets: &AssetServer,
    game: &mut Game,
    catalogs: &SpawnCatalogs,
    obstacles: &[Obstacle],
) {
    let mut bosses: Vec<&serde_json::Value> = catalogs.bosses.iter().collect();
    bosses.sort_by_key(|boss| boss["order"].as_u64().unwrap_or(999));
    let Some(def) = bosses.get((game.level as usize - 1) % bosses.len().max(1)) else {
        return;
    };
    let enemy_id = def["enemy_base"].as_str().unwrap_or("yes_king");
    let Some(data) = catalogs.enemies.iter().find(|data| data["id"] == enemy_id) else {
        return;
    };
    let Some(sprite_path) = project_asset_path(data["sprite"].as_str().unwrap_or("")) else {
        return;
    };
    let image = assets.load(sprite_path);
    let hp = boss_health(game.level);
    let damage = configured_damage_hearts(data["damage"].as_f64().unwrap_or(10.) as f32);
    let size_m = data["size_m"].as_f64().unwrap_or(2.) as f32;
    let boss_scale = json("data/balance/run_curves.json")["boss"]["scale"]
        .as_f64()
        .unwrap_or(2.4) as f32;
    let sprite_size = boss_sprite_size(size_m, boss_scale);
    let size = sprite_size.y;
    let boss_spawn = farthest_floor_point(
        &game.walkable_points,
        game.player_spawn,
        game.arena,
        size * 0.5 + 1.,
        obstacles,
        (size * 0.5).min(0.55),
    )
    .unwrap_or(game.player_spawn);
    let seed = game.seed.wrapping_add(game.level as u64);
    commands.spawn((
        Enemy {
            id: enemy_id.to_owned(),
            hp,
            speed: data["speed"].as_f64().unwrap_or(2.) as f32 * 0.85,
            damage,
            velocity: Vec2::ZERO,
            radius: size * 0.5,
            xp: 0.,
            phases: false,
            damage_taken_mult: 1.,
            charge: None,
            ranged: None,
            split_on_death: false,
            sprite: image.clone(),
            hit_flash_timer: 0.,
            pathing: EnemyPathing {
                kind: EnemyPathKind::Chaser,
                phase: 0.,
                side: 1.,
                seed,
            },
        },
        Boss::new(hp, damage, game.level, seed),
        BossDeathAnimation {
            active: false,
            elapsed: 0.,
            particle_timer: 0.,
            base_y: size * 0.5,
            base_scale: Vec3::ONE,
            seed,
        },
        Sprite {
            image,
            custom_size: Some(sprite_size),
            ..default()
        },
        Transform::from_xyz(boss_spawn.x, size * 0.5, boss_spawn.y),
        World,
    ));
    commands.insert_resource(BossCameraIntro {
        position: Vec3::new(boss_spawn.x, 0., boss_spawn.y),
        origin: Vec3::ZERO,
        elapsed: 0.,
        origin_set: false,
        active: true,
    });
    game.boss_spawned = true;
}

pub(super) fn update_attacks(
    mut commands: Commands,
    time: Res<Time>,
    game: Res<Game>,
    effects: Res<CombatEffects>,
    player: Query<&Transform, (With<Player>, Without<Boss>)>,
    mut bosses: Query<(&Transform, &mut Boss)>,
) {
    if game.paused || game.ended {
        return;
    }
    let Ok(player) = player.single() else {
        return;
    };
    let player_pos = Vec2::new(player.translation.x, player.translation.z);
    let dt = time.delta_secs();
    for (transform, mut boss) in &mut bosses {
        let origin = Vec2::new(transform.translation.x, transform.translation.z);
        let damage = boss.damage;
        for attack in &mut boss.attacks {
            attack.timer -= dt;
            let mut shots = Vec::new();
            match attack.pattern {
                ShotPattern::RapidAim if attack.timer <= 0. => {
                    shots.push(((player_pos - origin).normalize_or_zero(), 3.2));
                    attack.timer = 0.42;
                }
                ShotPattern::RingBurst if attack.timer <= 0. => {
                    for i in 0..12 {
                        let angle = attack.phase + std::f32::consts::TAU * i as f32 / 12.;
                        shots.push((Vec2::from_angle(angle), 4.0));
                    }
                    attack.phase += 0.27;
                    attack.timer = 3.2;
                }
                ShotPattern::Shotgun if attack.timer <= 0. => {
                    let aim = (player_pos - origin).to_angle();
                    for offset in [-0.22, 0., 0.22] {
                        shots.push((Vec2::from_angle(aim + offset), 4.0));
                    }
                    attack.timer = 2.4;
                }
                ShotPattern::GapWave if attack.timer <= 0. => {
                    let aim = (player_pos - origin).to_angle();
                    for i in 0..16 {
                        let angle =
                            aim - std::f32::consts::PI + std::f32::consts::TAU * i as f32 / 16.;
                        if angle_delta(angle, aim).abs() > 0.48 {
                            shots.push((Vec2::from_angle(angle), 3.8));
                        }
                    }
                    attack.timer = 3.4;
                }
                ShotPattern::Spiral => {
                    if attack.burst_remaining > 0 && attack.timer <= 0. {
                        shots.push((Vec2::from_angle(attack.phase), 3.6));
                        attack.phase += 0.52;
                        attack.burst_remaining -= 1;
                        attack.timer = if attack.burst_remaining == 0 {
                            2.8
                        } else {
                            0.12
                        };
                    } else if attack.burst_remaining == 0 && attack.timer <= 0. {
                        attack.burst_remaining = 10;
                        attack.timer = 0.;
                    }
                }
                _ => {}
            }
            for (direction, base_speed) in shots {
                spawn_shot(
                    &mut commands,
                    &effects,
                    origin,
                    direction,
                    base_speed,
                    damage,
                    game.level,
                );
            }
        }
        let retreating = boss.movements.iter().any(|movement| {
            movement.pattern == MovementPattern::RetreatAndFire && movement.phase != 0
        });
        if retreating {
            boss.retreat_fire_timer -= dt;
            if boss.retreat_fire_timer <= 0. {
                boss.retreat_fire_timer = 0.72;
                spawn_shot(
                    &mut commands,
                    &effects,
                    origin,
                    player_pos - origin,
                    3.4,
                    damage,
                    game.level,
                );
            }
        }
    }
}

fn angle_delta(a: f32, b: f32) -> f32 {
    (a - b + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

fn spawn_shot(
    commands: &mut Commands,
    effects: &CombatEffects,
    origin: Vec2,
    direction: Vec2,
    base_speed: f32,
    damage: i32,
    day: u32,
) {
    let velocity = direction.normalize_or_zero() * projectile_speed(base_speed, day);
    if velocity == Vec2::ZERO {
        return;
    }
    commands.spawn((
        HostileShot {
            velocity,
            damage,
            boss_source: true,
            ttl: 5.,
        },
        projectile_light(Color::srgb(0.45, 0.85, 1.0), 500.0),
        Mesh3d(effects.projectile_ball.clone()),
        MeshMaterial3d(effects.projectile_material.clone()),
        Transform::from_xyz(origin.x, 0.5, origin.y),
        World,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boss_ability_budget_grows_at_requested_day_milestones() {
        assert_eq!(ability_counts(1), (1, 0));
        assert_eq!(ability_counts(5), (1, 1));
        assert_eq!(ability_counts(10), (2, 1));
        assert_eq!(ability_counts(20), (2, 2));
        assert_eq!(ability_counts(500), (2, 2));
    }

    #[test]
    fn random_loadout_has_unique_abilities_and_stable_seed() {
        let first = choose_loadout(10, 42);
        assert_eq!(first, choose_loadout(10, 42));
        assert_eq!(first.shots.len(), 2);
        assert_eq!(first.movements.len(), 1);
        assert_eq!(
            first
                .shots
                .iter()
                .copied()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            2
        );
        assert_eq!(
            first
                .movements
                .iter()
                .copied()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            1
        );
    }

    #[test]
    fn boss_projectile_speed_starts_slow_and_caps() {
        let day_one = projectile_speed(6.0, 1);
        assert!(day_one < 3.0);
        assert!(projectile_speed(6.0, 999) <= MAX_PROJECTILE_SPEED);
        assert_eq!(projectile_speed(6.0, 999), projectile_speed(6.0, 1000));
    }

    #[test]
    fn boss_health_starts_easy_then_caps() {
        assert_eq!(boss_health(1), 60.0);
        assert!(boss_health(5) > boss_health(1));
        assert_eq!(boss_health(999), 300.0);
        assert_eq!(boss_health(999), boss_health(1000));
    }
}
