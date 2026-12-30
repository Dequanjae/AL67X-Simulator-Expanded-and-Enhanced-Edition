use super::*;

const GAMEPAD_DEADZONE: f32 = 0.2;
const MOUSE_DEADZONE_PX: f32 = 20.0;
const FOLLOWER_CELL: f32 = 1.5;
#[cfg(test)]
const ENEMY_CELL: f32 = 2.;

type Grid = HashMap<(i32, i32), Vec<(u64, Vec2)>>;

fn xz(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

fn direction_beyond(v: Vec2, deadzone: f32) -> Option<Vec2> {
    (v.length_squared() > deadzone * deadzone).then(|| v.normalize())
}

fn strongest_stick(gamepads: &Query<&Gamepad>, stick: fn(&Gamepad) -> Vec2) -> Option<Vec2> {
    gamepads
        .iter()
        .map(stick)
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
}

fn grid_cell(pos: Vec2, cell: f32) -> (i32, i32) {
    ((pos.x / cell).floor() as i32, (pos.y / cell).floor() as i32)
}

fn build_grid(cell: f32, items: impl Iterator<Item = (Entity, Vec2)>) -> Grid {
    let mut grid = Grid::new();
    for (entity, pos) in items {
        grid.entry(grid_cell(pos, cell))
            .or_default()
            .push((entity.to_bits(), pos));
    }
    grid
}

fn separation_push(
    id: u64,
    pos: Vec2,
    grid: &Grid,
    cell: f32,
    radius: f32,
    max_checked: u32,
    tie_break: bool,
) -> Vec2 {
    let (cx, cy) = grid_cell(pos, cell);
    let mut push = Vec2::ZERO;
    let mut checked = 0;
    for x in cx - 1..=cx + 1 {
        for y in cy - 1..=cy + 1 {
            let Some(bucket) = grid.get(&(x, y)) else {
                continue;
            };
            for (other_id, other_pos) in bucket {
                if checked >= max_checked {
                    break;
                }
                if *other_id == id {
                    continue;
                }
                checked += 1;
                let away = pos - *other_pos;
                let distance = away.length();
                if distance >= radius {
                    continue;
                }
                let direction = if distance > 0.001 {
                    away / distance
                } else if !tie_break {
                    continue;
                } else if id < *other_id {
                    Vec2::X
                } else {
                    Vec2::NEG_X
                };
                push += direction * (radius - distance);
            }
        }
    }
    push
}

pub(super) fn camera_relative_move(input: Vec2, camera_right: Vec3, camera_up: Vec3) -> Vec3 {
    let mut right = camera_right;
    right.y = 0.;
    right = right.normalize_or_zero();
    let mut up = camera_up;
    up.y = 0.;
    up = up.normalize_or_zero();
    right * input.x + up * input.y
}

pub(super) fn gamepad_stick_direction(stick: Vec2) -> Option<Vec2> {
    direction_beyond(stick, GAMEPAD_DEADZONE)
}

fn gamepad_speed_scale(stick: Vec2) -> f32 {
    ((stick.length().min(1.0) - GAMEPAD_DEADZONE) / (1.0 - GAMEPAD_DEADZONE)).clamp(0.0, 1.0)
}

pub(super) fn mouse_swipe_direction(delta: Vec2) -> Option<Vec2> {
    direction_beyond(Vec2::new(delta.x, -delta.y), MOUSE_DEADZONE_PX)
}

fn touch_stick(delta: Vec2, radius: f32) -> Vec2 {
    let stick = Vec2::new(delta.x, -delta.y) / radius;
    stick.normalize_or_zero() * gamepad_speed_scale(stick)
}

pub(super) fn move_player(
    t: Res<Time>,
    k: Res<ButtonInput<KeyCode>>,
    mut mouse_motion: MessageReader<MouseMotion>,
    touches: Res<Touches>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut move_finger: Local<Option<u64>>,
    gamepads: Query<&Gamepad>,
    mut q: Query<(&mut Transform, &mut Player)>,
    cam: Query<&Transform, (With<Camera3d>, Without<Player>)>,
    obstacles: Query<&Obstacle>,
    (mut g, patches): (
        ResMut<Game>,
        Query<&Transform, (Without<Player>, Or<(With<SwagTrail>, With<effect::Splat>)>)>,
    ),
) {
    let mouse_delta = mouse_motion
        .read()
        .fold(Vec2::ZERO, |sum, event| sum + event.delta);
    if g.hearts <= 0 || g.paused || g.ended || g.pending_choices {
        *move_finger = None;
        return;
    }
    let Ok((mut tr, mut p)) = q.single_mut() else {
        *move_finger = None;
        return;
    };
    let touch = window.single().ok().and_then(|window| {
        if !window.focused {
            *move_finger = None;
            return None;
        }
        if move_finger.is_some_and(|id| touches.get_pressed(id).is_none()) {
            *move_finger = None;
        }
        if move_finger.is_none() {
            *move_finger = touches
                .iter_just_pressed()
                .filter(|touch| touch.start_position().x < window.width() * 0.5)
                .filter(|touch| touch.start_position().y >= window.height() * 0.28)
                .map(|touch| touch.id())
                .min();
        }
        let finger = touches.get_pressed((*move_finger)?)?;
        let radius = (window.height() * 0.12).clamp(36.0, 72.0);
        Some(touch_stick(
            finger.position() - finger.start_position(),
            radius,
        ))
    });
    let mut input = Vec2::ZERO;
    if k.pressed(KeyCode::KeyW) || k.pressed(KeyCode::ArrowUp) {
        input.y += 1.;
    }
    if k.pressed(KeyCode::KeyS) || k.pressed(KeyCode::ArrowDown) {
        input.y -= 1.;
    }
    if k.pressed(KeyCode::KeyD) || k.pressed(KeyCode::ArrowRight) {
        input.x += 1.;
    }
    if k.pressed(KeyCode::KeyA) || k.pressed(KeyCode::ArrowLeft) {
        input.x -= 1.;
    }
    if input.length_squared() > 1. {
        input = input.normalize();
    }
    p.mouse_pending += mouse_delta;
    if let Some(direction) = mouse_swipe_direction(p.mouse_pending) {
        p.mouse_direction = direction;
        p.mouse_pending = Vec2::ZERO;
        p.auto_move_speed = 1.0;
    }
    let controller_stick = strongest_stick(&gamepads, Gamepad::left_stick)
        .filter(|stick| gamepad_stick_direction(*stick).is_some());
    let analog_speed = if let Some(stick) = controller_stick {
        p.auto_move_speed = gamepad_speed_scale(stick);
        p.mouse_direction = gamepad_stick_direction(stick).unwrap_or(Vec2::ZERO);
        p.mouse_pending = Vec2::ZERO;
        p.auto_move_speed
    } else if input.length_squared() > 0.0 {
        1.0
    } else {
        p.auto_move_speed
    };
    let Ok(camera_transform) = cam.single() else {
        return;
    };
    let camera_right = camera_transform.right().as_vec3();
    let camera_up = camera_transform.up().as_vec3();
    let (combined, analog_speed) = if let Some(stick) = touch {
        p.mouse_direction = Vec2::ZERO;
        p.mouse_pending = Vec2::ZERO;
        p.auto_move_speed = 1.0;
        (stick, stick.length())
    } else {
        (input + p.mouse_direction, analog_speed)
    };
    let d = camera_relative_move(combined.normalize_or_zero(), camera_right, camera_up);
    let slick = if g.slick_speed > 0.
        && patches.iter().any(|patch| {
            tr.translation.xz().distance_squared(patch.translation.xz())
                <= patch.scale.x.max(0.35).powi(2)
        }) {
        1. + g.slick_speed
    } else {
        1.
    };
    let max_speed = g.move_speed * g.speed_mult * g.speed_boost_mult * analog_speed * slick;
    let before = tr.translation.xz();
    let wish_velocity = xz(d) * max_speed;
    let velocity = ground_velocity_step(
        xz(p.vel),
        wish_velocity,
        max_speed,
        g.move_acceleration,
        g.ground_friction,
        t.delta_secs(),
    );
    p.vel = Vec3::new(velocity.x, 0., velocity.y);
    let current = xz(tr.translation);
    let delta = xz(p.vel) * t.delta_secs();
    let next = slide_around_obstacles(
        current,
        delta,
        0.42,
        &obstacles.iter().copied().collect::<Vec<_>>(),
    );
    let next = slide_on_generated_floor(current, next, 0.42, &g.floor_tiles);
    let (min, max) = g
        .map_bounds
        .unwrap_or((Vec2::splat(-0.5) * g.arena, Vec2::splat(0.5) * g.arena));
    tr.translation.x = next.x.clamp(min.x + 0.6, max.x - 0.6);
    tr.translation.z = next.y.clamp(min.y + 0.6, max.y - 0.6);
    g.motion_damage =
        if t.delta_secs() > 0. && before.distance(tr.translation.xz()) > 0.65 * t.delta_secs() {
            1. + g.running_damage * g.speed_mult * g.speed_boost_mult * slick
        } else {
            1.
        };
    let facing = if touch.is_some() {
        combined.x
    } else if p.mouse_direction.x.abs() > 0.05 {
        p.mouse_direction.x
    } else {
        input.x
    };
    if facing.abs() > 0.05 {
        let facing_left = facing < 0.;
        if facing_left != p.left {
            p.turn_timer = 0.09;
        }
        p.left = facing_left;
    }
}

pub(super) fn ranged_shot_direction(origin: Vec2, target: Vec2) -> Vec2 {
    (target - origin).normalize_or_zero()
}

pub(super) fn obstacle_normal(pos: Vec2, center: Vec2, half: Vec2, radius: f32) -> Option<Vec2> {
    let closest = pos.clamp(center - half, center + half);
    let away = pos - closest;
    if away.length_squared() > 0.0001 {
        return (away.length() < radius).then(|| away.normalize());
    }
    let d = pos - center;
    let nx = if d.x >= 0. { 1. } else { -1. };
    let ny = if d.y >= 0. { 1. } else { -1. };
    Some(if (half.x - d.x.abs()) < (half.y - d.y.abs()) {
        Vec2::new(nx, 0.)
    } else {
        Vec2::new(0., ny)
    })
}

pub(super) fn reflect_velocity(velocity: Vec2, normal: Vec2) -> Vec2 {
    velocity - 2. * velocity.dot(normal) * normal
}

pub(super) fn sweep_projectile_walls(
    start: Vec2,
    end: Vec2,
    radius: f32,
    obstacles: &[Obstacle],
) -> Option<(Vec2, Vec2)> {
    let distance = start.distance(end);
    let steps = (distance / (radius.max(0.05) * 0.5)).ceil().max(1.) as usize;
    let mut safe = start;
    for index in 1..=steps {
        let point = start.lerp(end, index as f32 / steps as f32);
        if let Some(normal) = obstacles
            .iter()
            .find_map(|obstacle| obstacle_normal(point, obstacle.center, obstacle.half, radius))
        {
            return Some((safe, normal));
        }
        safe = point;
    }
    None
}

pub(super) fn freeze_time_scale(is_boss: bool, frozen: bool) -> f32 {
    if !frozen {
        1.
    } else if is_boss {
        0.25
    } else {
        0.
    }
}

pub(super) fn projectile_range_expired(ttl: f32, position: Vec2, arena: Vec2) -> bool {
    ttl <= 0. || position.x.abs() > arena.x * 0.5 || position.y.abs() > arena.y * 0.5
}

/// Shared enemy-hit handling for projectiles and orbitals.
/// `base_damage` is before the enemy's `damage_taken_mult`.
#[allow(clippy::too_many_arguments)]
pub(super) fn damage_enemy(
    commands: &mut Commands,
    assets: &AssetServer,
    game: &mut Game,
    audio: &mut GameAudio,
    save: &mut Save,
    effects: &CombatEffects,
    boss_intro: &mut BossCameraIntro,
    now: f32,
    enemy: Entity,
    target: &mut Enemy,
    enemy_tr: &Transform,
    visible: bool,
    boss: Option<Mut<Boss>>,
    death: Option<Mut<BossDeathAnimation>>,
    was_stunned: bool,
    remaining_stun: f32,
    base_damage: f32,
) {
    if target.hp <= 0. {
        return;
    }
    let status_mult = if was_stunned || game.freeze_timer > 0. {
        game.stunned_damage_mult
    } else {
        1.
    };
    let damage = base_damage * target.damage_taken_mult * status_mult;
    target.hp -= damage;
    target.hit_flash_timer = 0.12;
    let seed = game
        .seed
        .wrapping_add(enemy.to_bits().rotate_left(17))
        .wrapping_add((game.time.max(0.) * 60.) as u64);
    let is_boss = boss.is_some();
    let goo = setting_bool(save, "goo_splats", true);
    spawn_combat_feedback(
        commands,
        assets,
        &effects.impact,
        &effects.splat_mesh,
        &effects.splat_material,
        enemy_tr.translation,
        damage,
        seed,
        target.hp <= 0. && !is_boss,
        setting_bool(save, "damage_numbers", true),
        goo && !(is_boss && target.hp <= 0.),
        game.slick_speed > 0.,
    );
    play_sfx(commands, audio, "enemy_hit", now);
    if target.hp <= 0. {
        game.kills = game.kills.saturating_add(1);
        game.score = game.score.saturating_add(if is_boss { 100 } else { 10 });
        play_sfx(commands, audio, "enemy_die", now);
        if visible {
            play_enemy_taunt(commands, audio, &target.id, false, game.backroom.is_some());
        }
    }
    if target.hp <= 0. && game.stun_spread_enabled && was_stunned && remaining_stun > 0. {
        commands.spawn((
            Transform::from_xyz(enemy_tr.translation.x, 0.03, enemy_tr.translation.z),
            StunSpread {
                remaining: remaining_stun,
            },
            World,
        ));
    }
    if let Some(mut boss) = boss {
        boss.hp = target.hp;
        if boss.hp <= 0. {
            if let Some(mut death) = death {
                begin_boss_death(
                    commands, game, boss_intro, effects, &mut death, enemy_tr, seed, goo,
                );
            }
        }
    } else if target.hp <= 0. {
        if !game.objective_complete && game.objective["kind"] == "kill_enemies" {
            game.objective_progress = game.objective_progress.saturating_add(1);
            let target = game.objective["target"].as_u64().unwrap_or(1) as u32;
            if game.objective_progress >= target {
                game.objective_complete = true;
                let reward = game.objective["reward_blobs"].as_u64().unwrap_or(0) as u32;
                game.blobs = game.blobs.saturating_add(reward);
            }
        }
        shopkeeper::spawn_drop(commands, assets, game, save, enemy_tr.translation, seed);
        ux::spawn_xp_popup(commands, enemy_tr.translation, target.xp);
        award_xp(game, target.xp);
        spawn_splitters(commands, target, xz(enemy_tr.translation));
        commands.entity(enemy).despawn();
    }
}

#[derive(Component)]
pub(super) struct ReturningShot(pub bool);

pub(super) fn move_shots(
    mut commands: Commands,
    time: Res<Time>,
    assets: Res<AssetServer>,
    mut shots: Query<(
        Entity,
        &mut Transform,
        &mut Shot,
        Option<&mut ReturningShot>,
    )>,
    player: Query<&Transform, (With<Player>, Without<Shot>)>,
    mut enemies: Query<
        (
            Entity,
            &mut Enemy,
            &Transform,
            &ViewVisibility,
            Option<&mut Boss>,
            Option<&mut BossDeathAnimation>,
            Option<&Staggered>,
        ),
        Without<Shot>,
    >,
    obstacles: Query<&Obstacle>,
    mut game: ResMut<Game>,
    mut audio: ResMut<GameAudio>,
    mut save: ResMut<Save>,
    effects: Res<CombatEffects>,
    mut boss_intro: ResMut<BossCameraIntro>,
) {
    if game.paused || game.ended {
        return;
    }
    let obstacle_list = obstacles.iter().copied().collect::<Vec<_>>();
    for (entity, mut tr, mut shot, mut returning) in &mut shots {
        if !secret_room::active_position(&game, tr.translation.xz()) {
            continue;
        }
        let dt = time.delta_secs();
        shot.ttl -= dt;
        shot.distance_travelled += shot.velocity.length() * dt;
        let previous = xz(tr.translation);
        if let Some(state) = &mut returning
            && let Ok(player) = player.single()
        {
            let home = player.translation.xz();
            if !state.0 && shot.ttl <= 2.45 {
                state.0 = true;
                shot.hit_entities.clear();
                shot.pierces_left = shot.pierces_left.max(1);
            }
            if state.0 {
                if previous.distance(home) <= 0.5 + shot.velocity.length() * dt {
                    commands.entity(entity).despawn();
                    continue;
                }
                shot.velocity = (home - previous).normalize_or_zero() * shot.velocity.length();
            }
        }
        let candidate = previous + shot.velocity * dt;
        let half = game.arena * 0.5;
        let (min, max) = game.map_bounds.unwrap_or((-half, half));
        let boundary_normal = if candidate.x < min.x + shot.radius {
            Some(Vec2::X)
        } else if candidate.x > max.x - shot.radius {
            Some(Vec2::NEG_X)
        } else if candidate.y < min.y + shot.radius {
            Some(Vec2::Y)
        } else if candidate.y > max.y - shot.radius {
            Some(Vec2::NEG_Y)
        } else {
            None
        };
        let wall_hit = sweep_projectile_walls(previous, candidate, shot.radius, &obstacle_list);
        let collision = boundary_normal
            .map(|normal| (previous, normal))
            .or(wall_hit);
        let pos = if let Some((safe, normal)) = collision {
            if shot.bounces_left == 0 {
                if let Some(state) = &returning
                    && !state.0
                {
                    shot.ttl = 2.45;
                    continue;
                }
                commands.entity(entity).despawn();
                continue;
            }
            shot.velocity = reflect_velocity(shot.velocity, normal);
            shot.bounces_left -= 1;
            effect::spawn_impact_particles(&mut commands, effects.impact.clone(), tr.translation);
            let pos = safe + normal * 0.01;
            tr.translation.x = pos.x;
            tr.translation.z = pos.y;
            if shot.ttl <= 0. || shot.distance_travelled >= shot.max_distance {
                commands.entity(entity).despawn();
            }
            continue;
        } else {
            candidate
        };
        tr.translation.x = pos.x;
        tr.translation.z = pos.y;
        let mut consumed = false;
        for (enemy, mut target, enemy_tr, visibility, boss, death, staggered) in &mut enemies {
            if shot.hit_entities.contains(&enemy)
                || target.hp <= 0.
                || pos.distance(xz(enemy_tr.translation)) >= target.radius + shot.radius
            {
                continue;
            }
            shot.hit_entities.push(enemy);
            let was_stunned = staggered.is_some();
            let remaining_stun = staggered.map(|status| status.timer.max(0.)).unwrap_or(0.);
            let critical = shot.primary_projectile
                && game.projectile_crit_chance > 0.
                && rand::rng().random::<f32>() < game.projectile_crit_chance.clamp(0., 1.);
            let damage = shot.damage
                * if critical {
                    game.projectile_crit_damage_mult
                } else {
                    1.
                };
            damage_enemy(
                &mut commands,
                &assets,
                &mut game,
                &mut audio,
                &mut save,
                &effects,
                &mut boss_intro,
                time.elapsed_secs(),
                enemy,
                &mut target,
                enemy_tr,
                visibility.get(),
                boss,
                death,
                was_stunned,
                remaining_stun,
                damage,
            );
            let stun_chance = if critical {
                1.
            } else {
                game.projectile_stun_chance.clamp(0., 1.)
            };
            if shot.primary_projectile
                && target.hp > 0.
                && game.projectile_stun_duration > 0.
                && rand::rng().random::<f32>() < stun_chance
            {
                commands.entity(enemy).insert(Staggered {
                    timer: game.projectile_stun_duration,
                    origin: xz(enemy_tr.translation),
                    shake_phase: 0.,
                    daze_timer: 0.1,
                });
            }
            if shot.split_on_hit && game.projectile_split_count > 0 {
                let count = game.projectile_split_count;
                let forward = shot.velocity.y.atan2(shot.velocity.x);
                for index in 0..count {
                    let offset = (index as f32 - (count.saturating_sub(1) as f32 * 0.5)) * 0.9;
                    let child_velocity =
                        Vec2::from_angle(forward + offset) * shot.velocity.length() * 1.3;
                    let child_radius = shot.radius * 0.75;
                    commands.spawn((
                        Shot {
                            velocity: child_velocity,
                            damage: shot.damage * 0.5,
                            radius: child_radius,
                            ttl: shot.ttl.max(0.),
                            distance_travelled: 0.,
                            max_distance: (shot.max_distance - shot.distance_travelled).max(0.),
                            pierces_left: 0,
                            bounces_left: shot.bounces_left,
                            split_on_hit: false,
                            primary_projectile: false,
                            hit_entities: shot.hit_entities.clone(),
                        },
                        projectile_light(Color::srgb(0.45, 0.85, 1.0), 350.0),
                        Mesh3d(effects.projectile_ball.clone()),
                        MeshMaterial3d(effects.player_projectile_material.clone()),
                        Transform::from_xyz(enemy_tr.translation.x, 0.7, enemy_tr.translation.z)
                            .with_scale(Vec3::splat(child_radius / 0.3)),
                        World,
                    ));
                }
            }
            if shot.pierces_left > 0 {
                shot.pierces_left -= 1;
            } else if returning.as_ref().is_none_or(|r| r.0) {
                consumed = true;
            }
            break;
        }
        if projectile_range_expired(shot.ttl, pos, game.arena)
            || shot.distance_travelled >= shot.max_distance
        {
            effect::spawn_impact_particles(&mut commands, effects.impact.clone(), tr.translation);
            commands.entity(entity).despawn();
        } else if consumed {
            commands.entity(entity).despawn();
        }
    }
}

pub(super) fn spread_stun_on_death(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    spreads: Query<(Entity, &Transform, &StunSpread)>,
    enemies: Query<
        (Entity, &Enemy, &Transform, Option<&Staggered>),
        (With<Enemy>, Without<StunSpread>, Without<Player>),
    >,
) {
    const RADIUS: f32 = 6.0;
    for (event, transform, spread) in &spreads {
        let center = xz(transform.translation);
        let mut nearby = enemies
            .iter()
            .filter(|(_, enemy, _, _)| enemy.hp > 0.)
            .filter_map(|(entity, _, enemy_transform, staggered)| {
                let position = xz(enemy_transform.translation);
                let distance = position.distance(center);
                (distance <= RADIUS).then_some((
                    distance,
                    entity,
                    position,
                    staggered.map(|status| status.timer.max(0.)).unwrap_or(0.),
                ))
            })
            .collect::<Vec<_>>();
        nearby.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, entity, position, existing) in nearby.into_iter().take(3) {
            let duration = spread.remaining.max(existing);
            commands.entity(entity).insert(Staggered {
                timer: duration,
                origin: position,
                shake_phase: 0.,
                daze_timer: 0.1,
            });
        }
        let duration = 0.4;
        commands.spawn((
            Mesh3d(meshes.add(Annulus::new(0.86, 1.0))),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgba(0.35, 0.75, 1.0, 0.48),
                emissive: LinearRgba::new(0.2, 0.75, 1.2, 1.0),
                alpha_mode: bevy::prelude::AlphaMode::Blend,
                unlit: true,
                ..default()
            })),
            Transform::from_xyz(center.x, 0.035, center.y)
                .with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2))
                .with_scale(Vec3::splat(0.02)),
            GoonBlastVisual {
                timer: duration,
                duration,
                radius: RADIUS,
            },
            World,
        ));
        commands.entity(event).despawn();
    }
}

pub(super) fn move_hostile_shots(
    mut commands: Commands,
    time: Res<Time>,
    assets: Res<AssetServer>,
    mut shots: Query<(Entity, &mut Transform, &mut HostileShot)>,
    player: Query<&Transform, (With<Player>, Without<HostileShot>)>,
    obstacles: Query<&Obstacle>,
    mut game: ResMut<Game>,
    mut audio: ResMut<GameAudio>,
    effects: Res<CombatEffects>,
) {
    if game.ended || game.paused {
        return;
    }
    let Ok(player) = player.single() else {
        return;
    };
    let target = xz(player.translation);
    let obstacle_list = obstacles.iter().copied().collect::<Vec<_>>();
    for (entity, mut tr, mut shot) in &mut shots {
        if !secret_room::active_position(&game, tr.translation.xz()) {
            continue;
        }
        let dt = time.delta_secs();
        let simulation_scale = freeze_time_scale(shot.boss_source, game.freeze_timer > 0.);
        shot.ttl -= dt * simulation_scale;
        let previous = xz(tr.translation);
        let pos = previous + shot.velocity * dt * simulation_scale;
        if sweep_projectile_walls(previous, pos, 0.18, &obstacle_list).is_some() {
            commands.entity(entity).despawn();
            continue;
        }
        tr.translation.x = pos.x;
        tr.translation.z = pos.y;
        if pos.distance(target) < 0.6 && game.hit_cooldown <= 0. && game.invincible_timer <= 0. {
            let shield_broke = apply_player_hit(
                &mut commands,
                &assets,
                &mut game,
                shot.damage,
                player.translation,
                "PROJECTILE HIT",
            );
            play_sfx(&mut commands, &mut audio, "player_hit", time.elapsed_secs());
            if shield_broke {
                play_sfx(
                    &mut commands,
                    &mut audio,
                    "shield_break",
                    time.elapsed_secs(),
                );
            }
            commands.entity(entity).despawn();
        } else if projectile_range_expired(shot.ttl, pos, game.arena) {
            effect::spawn_impact_particles(&mut commands, effects.impact.clone(), tr.translation);
            commands.entity(entity).despawn();
        }
    }
}

pub(super) fn charge_step(
    charge: &mut ChargeState,
    to_player: Vec2,
    current_velocity: &mut Vec2,
    speed: f32,
    dt: f32,
    normal_velocity: Vec2,
) -> Vec2 {
    charge.timer -= dt;
    match charge.phase {
        1 => {
            *current_velocity = current_velocity.lerp(Vec2::ZERO, (12. * dt).min(1.));
            if charge.timer <= 0. {
                charge.phase = 2;
                charge.timer = charge.dash_duration;
                charge.direction = to_player.normalize_or_zero();
                *current_velocity = charge.direction * speed * charge.speed_mult;
            }
            *current_velocity * dt
        }
        2 => {
            *current_velocity = charge.direction * speed * charge.speed_mult;
            let movement = *current_velocity * dt;
            if charge.timer <= 0. {
                charge.phase = 0;
                charge.timer = charge.interval;
            }
            movement
        }
        _ => {
            *current_velocity = normal_velocity;
            if charge.timer <= 0. && to_player.length() < charge.trigger_range {
                charge.phase = 1;
                charge.timer = charge.windup;
            }
            *current_velocity * dt
        }
    }
}

pub(super) fn random_scatter_velocity(rng: &mut StdRng) -> Vec2 {
    Vec2::from_angle(rng.random_range(0.0..std::f32::consts::TAU)) * 5.
}

#[cfg(test)]
mod follower_collision_tests {
    use super::*;

    #[test]
    fn floaters_bounce_and_face_the_reflected_screen_direction() {
        let wall = Obstacle {
            center: Vec2::ZERO,
            half: Vec2::new(0.05, 3.),
        };
        let bounds = (Vec2::splat(-10.), Vec2::splat(10.));
        let (pos, velocity) =
            follower_bounce_step(Vec2::new(-2., 0.), Vec2::new(8., 0.), 0.5, bounds, &[wall]);
        assert!(pos.x < -0.35);
        assert_eq!(velocity, Vec2::new(-8., 0.));
        assert!(follower_flip(false, velocity, Vec2::X));
        assert!(!follower_flip(true, -velocity, Vec2::X));
        assert!(follower_flip(true, Vec2::ZERO, Vec2::X));
        assert!(follower_flip(false, Vec2::Y, Vec2::NEG_Y));
        let (pos, velocity) =
            follower_bounce_step(Vec2::splat(9.5), Vec2::splat(5.), 0.5, bounds, &[]);
        assert_eq!(pos, Vec2::splat(9.65));
        assert_eq!(velocity, Vec2::splat(-5.));
    }
}

pub(super) fn follower_step(
    id: u64,
    pos: Vec2,
    velocity: Vec2,
    player: Vec2,
    dt: f32,
    neighbors: &Grid,
) -> (Vec2, Vec2) {
    let to_player = player - pos;
    let dist = to_player.length();
    let desired = if dist > 1.3 {
        to_player / dist * 9. * ((dist - 1.3) / 2.).clamp(0.15, 1.)
    } else {
        Vec2::ZERO
    };
    let push = separation_push(id, pos, neighbors, FOLLOWER_CELL, 0.55, 5, false);
    let mut velocity = velocity.lerp(desired + push * 6., (8. * dt).min(1.));
    if dist > 10. {
        velocity = to_player / dist * 14.4;
    }
    (pos + velocity * dt, velocity)
}

fn follower_flip(previous: bool, velocity: Vec2, screen_right: Vec2) -> bool {
    let horizontal = velocity.dot(screen_right);
    if horizontal.abs() > 0.05 {
        horizontal < 0.
    } else {
        previous
    }
}

const FOLLOWER_RADIUS: f32 = 0.35;

fn follower_bounce_step(
    pos: Vec2,
    mut velocity: Vec2,
    dt: f32,
    bounds: (Vec2, Vec2),
    obstacles: &[Obstacle],
) -> (Vec2, Vec2) {
    let mut next = pos + velocity * dt;
    if let Some((safe, normal)) = sweep_projectile_walls(pos, next, FOLLOWER_RADIUS, obstacles) {
        next = safe;
        if velocity.dot(normal) < 0. {
            velocity = reflect_velocity(velocity, normal);
        }
    }
    let min = bounds.0 + Vec2::splat(FOLLOWER_RADIUS);
    let max = bounds.1 - Vec2::splat(FOLLOWER_RADIUS);
    for axis in 0..2 {
        if next[axis] < min[axis] {
            next[axis] = min[axis];
            velocity[axis] = velocity[axis].abs();
        } else if next[axis] > max[axis] {
            next[axis] = max[axis];
            velocity[axis] = -velocity[axis].abs();
        }
    }
    (next, velocity)
}

pub(super) fn blob_spit(
    mut commands: Commands,
    time: Res<Time>,
    mut followers: Query<(&Transform, &mut Follower)>,
    enemies: Query<(&Transform, &Enemy)>,
    game: Res<Game>,
) {
    if game.paused || game.ended || game.blob_spit_chance <= 0.0 {
        return;
    }
    let mut rng = rand::rng();
    for (transform, mut follower) in &mut followers {
        follower.spit_timer -= time.delta_secs();
        if follower.spit_timer > 0.0 {
            continue;
        }
        follower.spit_timer = rng.random_range(0.75..1.25);
        let origin = xz(transform.translation);
        let Some((target, _)) = enemies
            .iter()
            .filter(|(tr, _)| origin.distance(xz(tr.translation)) <= game.blob_spit_range)
            .min_by(|(a, _), (b, _)| {
                origin
                    .distance(xz(a.translation))
                    .total_cmp(&origin.distance(xz(b.translation)))
            })
        else {
            continue;
        };
        if rng.random::<f32>() >= game.blob_spit_chance {
            continue;
        }
        let direction = (xz(target.translation) - origin).normalize_or_zero();
        commands.spawn((
            Shot {
                velocity: direction * game.blob_spit_speed,
                damage: 3.0,
                radius: 0.12,
                ttl: 2.0,
                distance_travelled: 0.,
                max_distance: game.blob_spit_speed * 2.0,
                pierces_left: 0,
                bounces_left: 0,
                split_on_hit: false,
                primary_projectile: false,
                hit_entities: Vec::new(),
            },
            Transform::from_xyz(origin.x, transform.translation.y + 0.25, origin.y)
                .with_scale(Vec3::splat(0.22)),
            Sprite {
                color: Color::srgb(0.52, 0.82, 0.20),
                ..default()
            },
        ));
    }
}

pub(super) fn move_followers(
    mut commands: Commands,
    time: Res<Time>,
    game: Res<Game>,
    player: Query<&Transform, (With<Player>, Without<Follower>)>,
    mut followers: Query<(Entity, &mut Transform, &mut Follower, &mut Sprite), Without<Player>>,
    nav: Res<navigation::Navigation>,
    mut paths: Local<(
        u64,
        std::collections::HashMap<Entity, (Vec2, f32, Vec<Vec2>, usize)>,
    )>,
    cameras: Query<&Transform, (With<Camera3d>, Without<Follower>, Without<Player>)>,
) {
    if game.paused || game.ended {
        return;
    }
    let Ok(player) = player.single() else {
        return;
    };
    let target = xz(player.translation);
    let neighbors = build_grid(
        FOLLOWER_CELL,
        followers
            .iter()
            .map(|(entity, transform, ..)| (entity, xz(transform.translation))),
    );
    let screen_right = cameras
        .single()
        .map(|camera| xz(*camera.right()))
        .unwrap_or(Vec2::X);
    let obstacles = &nav.obstacles;
    if paths.0 != nav.revision {
        paths.0 = nav.revision;
        paths.1.clear();
    }
    paths.1.retain(|id, _| followers.contains(*id));
    let mut budget = 5;
    let now = time.elapsed_secs();
    let bounds =
        generated_floor_bounds(&game.floor_tiles).unwrap_or((-game.arena * 0.5, game.arena * 0.5));
    let dt = time.delta_secs();
    for (entity, mut transform, mut follower, mut sprite) in &mut followers {
        if follower.dying_timer > 0. {
            follower.dying_timer -= dt;
            let flash = Color::srgb(3., 3., 3.);
            if sprite.color != flash {
                sprite.color = flash;
            }
            if follower.dying_timer <= 0. {
                commands.entity(entity).despawn();
            }
            continue;
        }
        if sprite.color != Color::WHITE {
            sprite.color = Color::WHITE;
        }
        let pos = xz(transform.translation);
        if !secret_room::active_position(&game, pos) {
            continue;
        }
        if follower.panic_timer > 0. {
            paths.1.remove(&entity);
            follower.panic_timer = (follower.panic_timer - dt).max(0.);
            let panic_rect = Some(allan_frame_rect(8));
            if sprite.rect != panic_rect {
                sprite.rect = panic_rect;
            }
            if follower.panic_timer > 0. {
                let (next, velocity) =
                    follower_bounce_step(pos, follower.velocity, dt, bounds, obstacles);
                let safe = nav.constrain_follower_step(pos, next, FOLLOWER_RADIUS);
                let blocked = next - safe;
                let velocity = Vec2::new(
                    if blocked.x.abs() > 0.001 {
                        -velocity.x
                    } else {
                        velocity.x
                    },
                    if blocked.y.abs() > 0.001 {
                        -velocity.y
                    } else {
                        velocity.y
                    },
                );
                follower.velocity = velocity;
                sprite.flip_x = follower_flip(sprite.flip_x, velocity, screen_right);
                transform.translation.x = safe.x;
                transform.translation.z = safe.y;
                continue;
            }
            follower.velocity = Vec2::ZERO;
        }
        let idle_rect = Some(allan_frame_rect(0));
        if sprite.rect != idle_rect {
            sprite.rect = idle_rect;
        }
        let velocity = if nav.follower_direct(pos, target, FOLLOWER_RADIUS) {
            paths.1.remove(&entity);
            follower_step(
                entity.to_bits(),
                pos,
                follower.velocity,
                target,
                dt,
                &neighbors,
            )
            .1
        } else {
            let route = paths
                .1
                .entry(entity)
                .or_insert((target, -10., Vec::new(), 0));
            if budget > 0
                && now - route.1 >= 0.45
                && (route.0.distance_squared(target) > 1. || route.3 >= route.2.len())
            {
                budget -= 1;
                *route = (
                    target,
                    now,
                    nav.follower_path(pos, target).unwrap_or_default(),
                    0,
                );
            }
            while route
                .2
                .get(route.3)
                .is_some_and(|waypoint| pos.distance_squared(*waypoint) <= 0.04_f32.powi(2))
            {
                route.3 += 1;
            }
            route.2.get(route.3).map_or(Vec2::ZERO, |waypoint| {
                let delta = *waypoint - pos;
                delta.normalize_or_zero() * 7.5_f32.min(delta.length() / dt.max(0.0001))
            })
        };
        let (next, velocity) = follower_bounce_step(pos, velocity, dt, bounds, obstacles);
        let next = nav.constrain_follower_step(pos, next, FOLLOWER_RADIUS);
        let velocity = if next == pos { Vec2::ZERO } else { velocity };
        sprite.flip_x = follower_flip(sprite.flip_x, velocity, screen_right);
        follower.velocity = velocity;
        transform.translation.x = next.x;
        transform.translation.z = next.y;
    }
}

pub(super) fn generated_floor_bounds(floor_tiles: &[Vec2]) -> Option<(Vec2, Vec2)> {
    let first = *floor_tiles.first()?;
    let (min, max) = floor_tiles
        .iter()
        .skip(1)
        .fold((first, first), |(min, max), p| (min.min(*p), max.max(*p)));
    Some((min - Vec2::ONE, max + Vec2::ONE))
}

pub(super) fn slide_on_generated_floor(
    start: Vec2,
    end: Vec2,
    radius: f32,
    floor_tiles: &[Vec2],
) -> Vec2 {
    let supported = |position: Vec2| {
        let on_tile = |sample: Vec2| {
            floor_tiles
                .iter()
                .any(|tile| (sample.x - tile.x).abs() <= 1.0 && (sample.y - tile.y).abs() <= 1.0)
        };
        on_tile(position)
            && (0..8).all(|step| {
                let angle = step as f32 * std::f32::consts::TAU / 8.0;
                on_tile(position + Vec2::new(angle.cos(), angle.sin()) * radius)
            })
    };
    if floor_tiles.is_empty() || supported(end) {
        return end;
    }
    let x_only = Vec2::new(end.x, start.y);
    if supported(x_only) {
        return x_only;
    }
    let y_only = Vec2::new(start.x, end.y);
    if supported(y_only) {
        return y_only;
    }
    start
}

pub(super) fn slide_around_obstacles(
    start: Vec2,
    delta: Vec2,
    radius: f32,
    obstacles: &[Obstacle],
) -> Vec2 {
    let blocked = |point: Vec2| {
        obstacles.iter().any(|obstacle| {
            (point.x - obstacle.center.x).abs() < obstacle.half.x + radius
                && (point.y - obstacle.center.y).abs() < obstacle.half.y + radius
        })
    };
    let full = start + delta;
    if !blocked(full) {
        return full;
    }
    let x_only = start + Vec2::new(delta.x, 0.);
    let y_only = start + Vec2::new(0., delta.y);
    match (!blocked(x_only), !blocked(y_only)) {
        (true, true) if delta.x.abs() >= delta.y.abs() => x_only,
        (true, true) => y_only,
        (true, false) => x_only,
        (false, true) => y_only,
        (false, false) => start,
    }
}

#[cfg(test)]
pub(super) fn obstacle_probe(
    position: Vec2,
    direction: Vec2,
    length: f32,
    obstacles: &[Obstacle],
) -> bool {
    let point = position + direction * length;
    obstacles.iter().any(|obstacle| {
        (point.x - obstacle.center.x).abs() <= obstacle.half.x + 0.35
            && (point.y - obstacle.center.y).abs() <= obstacle.half.y + 0.35
    })
}

#[cfg(test)]
pub(super) fn obstacle_avoid(position: Vec2, desired: Vec2, obstacles: &[Obstacle]) -> Vec2 {
    if desired.length_squared() < 0.0001 {
        return Vec2::ZERO;
    }
    let direction = desired.normalize();
    if !obstacle_probe(position, direction, 1.6, obstacles) {
        return Vec2::ZERO;
    }
    let left = Vec2::new(-direction.y, direction.x);
    let right = -left;
    let left_clear = !obstacle_probe(
        position,
        (direction * 0.4 + left).normalize(),
        2.4,
        obstacles,
    );
    let right_clear = !obstacle_probe(
        position,
        (direction * 0.4 + right).normalize(),
        2.4,
        obstacles,
    );
    if left_clear && right_clear {
        if left.dot(desired) >= right.dot(desired) {
            left
        } else {
            right
        }
    } else if left_clear {
        left
    } else {
        right
    }
}

pub(super) fn enemy_path_direction(
    pathing: EnemyPathing,
    position: Vec2,
    player: Vec2,
    player_velocity: Vec2,
    route: Vec2,
    time: f32,
) -> Vec2 {
    let chase = route.normalize_or_zero();
    let to_player = player - position;
    let radial = to_player.normalize_or_zero();
    let tangent = Vec2::new(-radial.y, radial.x) * pathing.side;
    match pathing.kind {
        EnemyPathKind::Chaser => chase,
        EnemyPathKind::Flanker => (chase + tangent * 0.9).normalize_or_zero(),
        EnemyPathKind::Zigzag => {
            let sway = (time * 3.5 + pathing.phase).sin() * 0.85;
            (chase + Vec2::new(-chase.y, chase.x) * sway).normalize_or_zero()
        }
        EnemyPathKind::Interceptor => {
            let lead = (player + player_velocity * 0.75 - position).normalize_or_zero();
            (chase * 0.45 + lead * 0.55).normalize_or_zero()
        }
        EnemyPathKind::Orbit => {
            let radial_pressure = ((to_player.length() - 4.5) / 4.5).clamp(-1., 1.);
            (tangent + radial * radial_pressure).normalize_or_zero()
        }
    }
}

#[cfg(test)]
pub(super) fn steer_velocity(
    id: u64,
    position: Vec2,
    velocity: Vec2,
    target: Vec2,
    speed: f32,
    dt: f32,
    neighbors: &Grid,
    obstacles: &[Obstacle],
) -> Vec2 {
    let desired = (target - position).normalize_or_zero() * speed;
    let push = separation_push(id, position, neighbors, ENEMY_CELL, 0.9, 6, true);
    let avoid = obstacle_avoid(position, desired, obstacles);
    let mut next = desired + push * speed * 1.6 + avoid * speed * 1.2;
    let max_speed = speed * 1.3;
    if next.length() > max_speed {
        next = next.normalize() * max_speed;
    }
    velocity.lerp(next, (10. * dt).min(1.))
}

pub(super) fn move_enemies(
    mut commands: Commands,
    t: Res<Time>,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut q: Query<
        (
            Entity,
            &mut Transform,
            &mut Enemy,
            Option<&mut Staggered>,
            Option<&mut Boss>,
            &mut Sprite,
        ),
        (Without<Player>, Without<Follower>, Without<SwagTrail>),
    >,
    mut followers: Query<
        (Entity, &Transform, &mut Follower, &mut Sprite),
        (Without<Player>, Without<Enemy>),
    >,
    mut daze_particles: Query<
        (Entity, &mut Transform, &mut DazeParticle),
        (
            Without<Enemy>,
            Without<Follower>,
            Without<Player>,
            Without<GoonBlastVisual>,
            Without<SwagTrail>,
        ),
    >,
    mut goon_waves: Query<
        (Entity, &mut Transform, &mut GoonBlastVisual),
        (
            Without<Enemy>,
            Without<Follower>,
            Without<Player>,
            Without<DazeParticle>,
            Without<SwagTrail>,
        ),
    >,
    swag_trails: Query<(&Transform, &SwagTrail)>,
    p: Query<(&Transform, &Player), (With<Player>, Without<Enemy>)>,
    mut navigation: ResMut<navigation::Navigation>,
    mut g: ResMut<Game>,
    mut audio: ResMut<GameAudio>,
) {
    if g.paused || g.ended || g.freeze_timer > 0. {
        return;
    }
    let Ok((pt, _)) = p.single() else {
        return;
    };
    let target = xz(pt.translation);
    let Some(nav_settings) = navigation.settings.clone() else {
        return;
    };
    let neighbors = build_grid(
        nav_settings.separation_radius,
        q.iter()
            .map(|(entity, transform, ..)| (entity, xz(transform.translation))),
    );

    let dt = t.delta_secs();
    for (entity, mut transform, mut particle) in &mut daze_particles {
        particle.timer -= dt;
        if particle.timer <= 0. {
            commands.entity(entity).despawn();
        } else {
            transform.translation += particle.velocity * dt;
            particle.velocity.y -= 1.2 * dt;
        }
    }
    for (entity, mut transform, mut wave) in &mut goon_waves {
        wave.timer -= dt;
        if wave.timer <= 0. {
            commands.entity(entity).despawn();
        } else {
            let progress = (1.0 - wave.timer / wave.duration).clamp(0.0, 1.0);
            transform.scale = Vec3::splat(wave.radius * progress.max(0.02));
        }
    }

    for (entity, mut tr, mut e, staggered, boss, mut sprite) in &mut q {
        if !secret_room::active_position(&g, tr.translation.xz()) {
            continue;
        }
        if let Some(mut stagger) = staggered {
            stagger.timer -= dt;
            stagger.shake_phase += dt * 42.0;
            if stagger.timer > 0. {
                let shake = stagger.shake_phase.sin() * 0.07;
                tr.translation.x = stagger.origin.x + shake;
                tr.translation.z = stagger.origin.y + stagger.shake_phase.cos() * 0.035;
                sprite.color = Color::srgb(1.0, 0.85, 0.35);
                stagger.daze_timer -= dt;
                if stagger.daze_timer <= 0. {
                    stagger.daze_timer = 0.22;
                    for i in 0..3 {
                        let angle = stagger.shake_phase + i as f32 * std::f32::consts::TAU / 3.0;
                        commands.spawn((
                            Sprite::from_color(Color::srgb(1.0, 0.9, 0.35), Vec2::splat(0.09)),
                            Transform::from_xyz(
                                tr.translation.x + angle.cos() * 0.18,
                                tr.translation.y + 1.1,
                                tr.translation.z + angle.sin() * 0.18,
                            ),
                            DazeParticle {
                                timer: 0.45,
                                velocity: Vec3::new(angle.cos() * 0.25, 0.5, angle.sin() * 0.25),
                            },
                            World,
                        ));
                    }
                }
                e.velocity = Vec2::ZERO;
                continue;
            }
            tr.translation.x = stagger.origin.x;
            tr.translation.z = stagger.origin.y;
        }
        let hit_flash = hit_flash_active(&mut e.hit_flash_timer, dt);
        let charge_flash = e.charge.as_ref().is_some_and(|charge| charge.phase == 1);
        let boss_flash = boss.as_ref().is_some_and(|boss| boss.is_teleporting());
        let color = if hit_flash {
            Color::srgb(3., 3., 3.)
        } else if charge_flash || boss_flash {
            Color::srgb(1., 0.35, 0.3)
        } else {
            Color::WHITE
        };
        if sprite.color != color {
            sprite.color = color;
        }
        if let Some(recovery) = navigation.recovery(entity) {
            tr.translation.x = recovery.x;
            tr.translation.z = recovery.y;
        }
        let pos = xz(tr.translation);
        let d = target - pos;
        let nav_direction = if e.phases {
            // Dreamy Bullet deliberately ignores mesh and prop avoidance.
            if let Some(ranged) = &e.ranged {
                let error = d.length() - ranged.range * nav_settings.ranged_distance_ratio;
                if error.abs() <= ranged.range * nav_settings.ranged_tolerance {
                    Vec2::ZERO
                } else {
                    d.normalize_or_zero() * error.signum()
                }
            } else {
                enemy_path_direction(e.pathing, pos, target, Vec2::ZERO, d, g.time)
            }
        } else {
            navigation.direction(entity, pos)
        };
        let is_boss = boss.is_some();
        let slowed = swag_trails.iter().any(|(trail, state)| {
            let delta = Vec2::new(pos.x - trail.translation.x, pos.y - trail.translation.z);
            state.timer > 0.0 && delta.length_squared() <= state.radius * state.radius
        });
        let speed = e.speed * if slowed { 1.0 - g.swag_trail_slow } else { 1.0 };
        let mut enemy_velocity = e.velocity;
        let push = separation_push(
            entity.to_bits(),
            pos,
            &neighbors,
            nav_settings.separation_radius,
            nav_settings.separation_radius,
            nav_settings.separation_neighbors,
            true,
        );
        let normal_velocity =
            (nav_direction + push * nav_settings.separation_strength).clamp_length_max(1.) * speed;
        let mut boss_teleporting = false;
        let phases = e.phases;
        let mut n = if let Some(mut boss) = boss {
            boss_teleporting = boss.is_teleporting();
            let next = boss::movement_step(
                &mut commands,
                &mut meshes,
                &mut materials,
                &mut boss,
                &mut tr,
                target,
                normal_velocity,
                speed,
                dt,
            )
            .unwrap_or_else(|| pos + normal_velocity * dt);
            enemy_velocity = if dt > 0. {
                (next - pos) / dt
            } else {
                Vec2::ZERO
            };
            next
        } else if let Some(charge) = e.charge.as_mut() {
            // Keep charge timing and speed, but follow the route through each bend.
            if charge.phase == 2 && !phases {
                charge.direction = nav_direction;
            }
            let movement = charge_step(
                charge,
                nav_direction * d.length(),
                &mut enemy_velocity,
                speed,
                dt,
                normal_velocity,
            );
            pos + movement
        } else {
            enemy_velocity = normal_velocity;
            pos + enemy_velocity * dt
        };
        e.velocity = enemy_velocity;
        if !e.phases && !boss_teleporting {
            let collision_radius = if is_boss {
                e.radius.min(nav_settings.boss_radius)
            } else {
                e.radius
            };
            n = navigation.step(entity, pos, n - pos, collision_radius);
            if n == pos
                && nav_direction != Vec2::ZERO
                && !is_boss
                && e.charge.as_ref().is_none_or(|c| c.phase == 0)
            {
                n = navigation.step(entity, pos, nav_direction * speed * dt, collision_radius);
            }
        }
        if dt > 0. {
            e.velocity = (n - pos) / dt;
        }
        if g.follower_hit_cooldown <= 0. && g.blobs > 0 {
            let mut lost = None;
            for (follower_entity, transform, follower, _) in &mut followers {
                if follower.dying_timer > 0. {
                    continue;
                }
                if xz(transform.translation).distance(n) < e.radius + 0.35 {
                    lost = Some((follower_entity, transform.translation));
                    break;
                }
            }
            if let Some((killed, loss_position)) = lost {
                g.blobs -= 1;
                ux::spawn_blob_loss_popup(&mut commands, loss_position, 1);
                g.follower_hit_cooldown = 0.25;
                let seed = g.seed.wrapping_add(g.spawn_counter);
                g.spawn_counter = g.spawn_counter.wrapping_add(1);
                let mut rng = StdRng::seed_from_u64(seed);
                for (follower_entity, _, mut follower, mut sprite) in &mut followers {
                    if follower_entity == killed {
                        follower.dying_timer = 0.15;
                        sprite.color = Color::srgb(3., 3., 3.);
                        continue;
                    }
                    if follower.dying_timer > 0. {
                        continue;
                    }
                    follower.panic_timer = 3.;
                    follower.velocity = random_scatter_velocity(&mut rng);
                    sprite.rect = Some(allan_frame_rect(8));
                }
            }
        }
        tr.translation.x = n.x;
        tr.translation.z = n.y;
        if n.distance(target) < e.radius + 0.5 && g.hit_cooldown <= 0. && g.invincible_timer <= 0. {
            let shield_broke = apply_player_hit(
                &mut commands,
                &assets,
                &mut g,
                e.damage,
                pt.translation,
                "ENEMY CONTACT",
            );
            play_sfx(&mut commands, &mut audio, "player_hit", t.elapsed_secs());
            if shield_broke {
                play_sfx(&mut commands, &mut audio, "shield_break", t.elapsed_secs());
            }
        }
    }
}

pub(crate) fn camera_peek_offset(stick: Vec2, camera_right: Vec3, camera_up: Vec3) -> Vec3 {
    let magnitude = stick.length().min(1.);
    if magnitude <= GAMEPAD_DEADZONE {
        return Vec3::ZERO;
    }
    let input = stick.normalize_or_zero()
        * ((magnitude - GAMEPAD_DEADZONE) / (1. - GAMEPAD_DEADZONE)).clamp(0., 1.);
    camera_relative_move(input, camera_right, camera_up).normalize_or_zero() * input.length() * 0.55
}

pub(crate) fn camera_follow_position(
    base_translation: &mut Vec3,
    desired: Vec3,
    delta_secs: f32,
    smooth: bool,
    shake: Vec2,
) -> Vec3 {
    if smooth {
        let alpha = (1. - (-2.2 * delta_secs.max(0.)).exp()).clamp(0., 1.);
        *base_translation = (*base_translation).lerp(desired, alpha);
    } else {
        *base_translation = desired;
    }
    *base_translation + Vec3::new(shake.x, shake.y, 0.)
}

pub(crate) fn apply_camera_zoom(projection: &mut Projection, zoom: f32) {
    if let Projection::Orthographic(orthographic) = projection {
        orthographic.scale = zoom;
    }
}

pub(crate) fn camera_follow(
    time: Res<Time>,
    player: Query<(&Transform, &Player), (With<Player>, Without<Camera3d>)>,
    mut cameras: Query<
        (&mut Transform, &mut CameraFollowState, &mut Projection),
        (With<Camera3d>, Without<Player>),
    >,
    game: Res<Game>,
    save: Res<Save>,
    gamepads: Query<&Gamepad>,
    mut overlay_cameras: Query<&mut Projection, (With<Camera2d>, Without<Camera3d>)>,
    mut boss_intro: ResMut<BossCameraIntro>,
) {
    if game.paused || (game.ended && !boss_intro.active) {
        return;
    }
    let (Ok((player, player_state)), Ok((mut camera, mut follow, mut projection))) =
        (player.single(), cameras.single_mut())
    else {
        return;
    };
    let zoom_input = gamepads.iter().fold(0.0_f32, |value, pad| {
        value - pad.get(GamepadButton::LeftTrigger2).unwrap_or(0.0)
            + pad.get(GamepadButton::RightTrigger2).unwrap_or(0.0)
    });
    follow.zoom = (follow.zoom + zoom_input * time.delta_secs() * 0.8).clamp(0.65, 1.6);
    apply_camera_zoom(&mut projection, follow.zoom);
    for mut overlay_projection in &mut overlay_cameras {
        apply_camera_zoom(&mut overlay_projection, follow.zoom);
    }
    let look_ahead = Vec3::new(player_state.vel.x, 0., player_state.vel.z) * 0.08;
    let right_stick = strongest_stick(&gamepads, Gamepad::right_stick).unwrap_or(Vec2::ZERO);
    let peek = if boss_intro.active {
        Vec3::ZERO
    } else {
        camera_peek_offset(right_stick, camera.right().as_vec3(), camera.up().as_vec3())
    };
    let target = player.translation + look_ahead + peek;
    let focus = boss_intro_focus(&mut boss_intro, target, time.delta_secs());
    let desired = focus + Vec3::new(10., 10., 10.);
    let smooth = setting_bool(&save, "camera_smoothing", true) || boss_intro.active;
    let shake_strength = setting_float(&save, "screen_shake", 1.)
        * game.hit_shake_strength
        * (game.hit_shake_timer / 0.35).clamp(0., 1.)
        * 0.22;
    let shake = Vec2::new((game.time * 17.).sin(), (game.time * 23.).cos()) * shake_strength;
    camera.translation = camera_follow_position(
        &mut follow.base_translation,
        desired,
        time.delta_secs(),
        smooth,
        shake,
    );
    camera.look_at(focus, Vec3::Y);
}

/// World-scaled ground acceleration and friction for top-down movement.
pub(super) fn ground_velocity_step(
    velocity: Vec2,
    wish_velocity: Vec2,
    max_speed: f32,
    acceleration: f32,
    friction: f32,
    dt: f32,
) -> Vec2 {
    if !dt.is_finite() || dt <= 0.0 || !max_speed.is_finite() || max_speed <= 0.0 {
        return Vec2::ZERO;
    }
    let max_speed = max_speed.max(0.0);
    let acceleration = acceleration.max(0.0);
    let friction = friction.max(0.0);
    let mut velocity = if velocity.is_finite() {
        velocity
    } else {
        Vec2::ZERO
    };
    let wish_velocity = if wish_velocity.is_finite() {
        wish_velocity
    } else {
        Vec2::ZERO
    };
    let speed = velocity.length();
    if speed > 0.0 {
        let stop_speed = max_speed * 0.32;
        let drop = speed.max(stop_speed) * friction * dt;
        velocity *= ((speed - drop).max(0.0) / speed).clamp(0.0, 1.0);
    }

    let wish_speed = wish_velocity.length().min(max_speed);
    let wish_direction = wish_velocity.normalize_or_zero();
    if wish_speed > 0.0 {
        let add_speed = wish_speed - velocity.dot(wish_direction);
        if add_speed > 0.0 {
            velocity += wish_direction * (acceleration * dt).min(add_speed);
        }
    }
    let speed = velocity.length();
    if speed > max_speed {
        velocity *= max_speed / speed;
    }
    velocity
}

#[cfg(test)]
pub(super) fn step_toward_axiswise(position: Vec2, target: Vec2, speed: f32, dt: f32) -> Vec2 {
    let step = if speed.is_finite() && dt.is_finite() {
        (speed.max(0.0) * dt.max(0.0)).max(0.0)
    } else {
        0.0
    };
    let delta = target - position;
    position + Vec2::new(delta.x.clamp(-step, step), delta.y.clamp(-step, step))
}

pub(super) fn animate_pickups(
    time: Res<Time>,
    mut pickups: Query<(
        &mut Transform,
        &PickupFloat,
        Option<&mut Sprite>,
        Has<LootBoxPickup>,
    )>,
) {
    let now = time.elapsed_secs();
    for (mut transform, pickup, sprite, loot) in &mut pickups {
        if loot {
            transform.rotate_y(time.delta_secs() * 1.2);
        }
        let pulse = (now * 2.4 + pickup.phase).sin();
        transform.translation.y = pickup.base_y + pulse * 0.16;
        transform.scale = Vec3::splat(1.12 + pulse * 0.08);
        if let Some(mut sprite) = sprite {
            let brightness = 1.02 + pulse * 0.035;
            sprite.color = Color::linear_rgb(brightness, brightness, brightness);
        }
    }
}

#[derive(Component)]
pub(super) struct PickupCollection {
    start: Vec3,
    target: Vec3,
    scale: Vec3,
    elapsed: f32,
}

pub(super) fn begin_pickup_collection(
    commands: &mut Commands,
    entity: Entity,
    transform: &Transform,
    target: Vec3,
) {
    commands
        .entity(entity)
        .remove::<(Blob, PowerupPickup, LootBoxPickup, PickupFloat)>()
        .insert(PickupCollection {
            start: transform.translation,
            target: target + Vec3::Y * 0.5,
            scale: transform.scale,
            elapsed: 0.,
        });
}

fn pickup_collection_pose(start: Vec3, target: Vec3, age: f32) -> (Vec3, f32) {
    let t = age.clamp(0., 1.);
    (
        start.lerp(target, t * t) + Vec3::Y * (std::f32::consts::PI * t).sin() * 0.65,
        (1. + 0.35 * (std::f32::consts::PI * t).sin()) * (1. - t),
    )
}

pub(super) fn animate_pickup_collection(
    mut commands: Commands,
    time: Res<Time>,
    mut pickups: Query<(
        Entity,
        &mut Transform,
        &mut PickupCollection,
        Option<&mut Sprite>,
    )>,
) {
    for (entity, mut transform, mut pickup, sprite) in &mut pickups {
        pickup.elapsed += time.delta_secs();
        let age = pickup.elapsed / 0.32;
        let (position, scale) = pickup_collection_pose(pickup.start, pickup.target, age);
        transform.translation = position;
        transform.scale = pickup.scale * scale;
        if let Some(mut sprite) = sprite {
            sprite.color.set_alpha((1. - age).max(0.));
        }
        if age >= 1. {
            commands
                .entity(entity)
                .despawn_related::<Children>()
                .despawn();
        }
    }
}

#[cfg(test)]
mod pickup_candidate_tests {
    use super::*;
    #[test]
    fn collection_starts_at_event_and_finishes_at_target() {
        let start = Vec3::new(10., 0.4, 7.);
        let target = Vec3::new(11., 0.9, 8.);
        assert_eq!(pickup_collection_pose(start, target, 0.), (start, 1.));
        let (end, scale) = pickup_collection_pose(start, target, 1.);
        assert!(end.distance(target) < 0.00001);
        assert_eq!(scale, 0.);
        assert!(pickup_collection_pose(start, target, 0.5).0.y > start.y);
    }

    #[test]
    fn collected_entity_cannot_reward_again_and_expires() {
        let mut app = App::new();
        app.insert_resource(Time::<()>::default())
            .add_systems(Update, animate_pickup_collection);
        let transform = Transform::from_xyz(4., 0.4, 8.);
        let entity = app
            .world_mut()
            .spawn((
                Blob,
                PickupFloat {
                    base_y: 0.4,
                    phase: 0.,
                },
                transform,
                Sprite::default(),
            ))
            .id();
        begin_pickup_collection(
            &mut app.world_mut().commands(),
            entity,
            &transform,
            Vec3::ZERO,
        );
        app.world_mut().flush();
        assert!(app.world().get::<Blob>(entity).is_none());
        assert!(app.world().get::<PickupFloat>(entity).is_none());
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_secs_f32(0.16));
        app.update();
        assert!(app.world().get::<Sprite>(entity).unwrap().color.alpha() < 1.);
        app.update();
        assert!(app.world().get_entity(entity).is_err());
    }
}

pub(super) fn boss_death_pose(elapsed: f32, base_y: f32, base_scale: Vec3) -> (f32, Vec3, f32) {
    let progress = (elapsed / 4.2).clamp(0., 1.);
    let eased = progress * progress * (3. - 2. * progress);
    (
        base_y * (1. - eased) + 0.035,
        base_scale * Vec3::new(1. - 0.58 * eased, 1. - 0.94 * eased, 1. - 0.58 * eased),
        1. - eased,
    )
}

pub(super) fn animate_boss_death(
    time: Res<Time>,
    mut commands: Commands,
    effects: Res<CombatEffects>,
    game: Res<Game>,
    mut bosses: Query<(&mut BossDeathAnimation, &mut Transform, &mut Sprite), With<Boss>>,
) {
    if !game.victory {
        return;
    }
    let dt = time.delta_secs();
    for (mut death, mut transform, mut sprite) in &mut bosses {
        if !death.active {
            continue;
        }
        death.elapsed = (death.elapsed + dt).min(4.2);
        death.particle_timer -= dt;
        if death.particle_timer <= 0. && death.elapsed < 3.8 {
            let mut rng =
                StdRng::seed_from_u64(death.seed.wrapping_add((death.elapsed * 1000.) as u64));
            let offset = Vec3::new(
                rng.random_range(-0.45..0.45),
                rng.random_range(-0.1..0.65),
                rng.random_range(-0.45..0.45),
            );
            effect::spawn_impact_particles(
                &mut commands,
                effects.impact.clone(),
                transform.translation + offset,
            );
            death.particle_timer = 0.32;
        }
        let (y, scale, alpha) = boss_death_pose(death.elapsed, death.base_y, death.base_scale);
        transform.translation.y = y;
        transform.scale = scale;
        sprite.color = Color::srgba(1., 1., 1., alpha);
    }
}

pub(super) fn orbital_attack(
    mut commands: Commands,
    time: Res<Time>,
    assets: Res<AssetServer>,
    player: Query<&Transform, With<Player>>,
    mut orbitals: Query<(&mut Transform, &Orbital), (Without<Player>, Without<Enemy>)>,
    mut enemies: Query<
        (
            Entity,
            &mut Enemy,
            &Transform,
            &ViewVisibility,
            Option<&mut Boss>,
            Option<&mut BossDeathAnimation>,
            Option<&Staggered>,
        ),
        (With<Enemy>, Without<Player>, Without<Orbital>),
    >,
    mut game: ResMut<Game>,
    mut audio: ResMut<GameAudio>,
    mut save: ResMut<Save>,
    effects: Res<CombatEffects>,
    mut boss_intro: ResMut<BossCameraIntro>,
) {
    if game.paused || game.ended {
        return;
    }
    let Ok(player) = player.single() else {
        return;
    };
    game.orbital_angle =
        (game.orbital_angle + 2.4 * game.orbital_speed * time.delta_secs()) % std::f32::consts::TAU;
    game.orbital_hit_timer -= time.delta_secs();
    let can_hit = game.orbital_hit_timer <= 0. && game.orbital_count > 0;
    if can_hit {
        game.orbital_hit_timer = 0.28;
    }
    let origin = xz(player.translation);
    let visible = game.orbital_count.min(12);
    for (mut tr, orbital) in &mut orbitals {
        if orbital.0 as u32 >= visible {
            tr.translation.y = -10.;
            continue;
        }
        let angle = game.orbital_angle + std::f32::consts::TAU * orbital.0 as f32 / visible as f32;
        let pos = origin + Vec2::from_angle(angle) * 2.3;
        tr.translation = Vec3::new(pos.x, 0.85, pos.y);
        tr.scale = Vec3::splat(0.015 * game.orbital_scale);
        tr.rotate_y(6.0 * time.delta_secs());
        if !can_hit {
            continue;
        }
        for (entity, mut target, enemy_tr, visibility, boss, death, staggered) in &mut enemies {
            let difference = pos - xz(enemy_tr.translation);
            if target.hp <= 0. || difference.length() >= target.radius + 0.55 * game.orbital_scale {
                continue;
            }
            let base_damage = game.damage
                * game.damage_mult
                * game.damage_boost_mult
                * game.motion_damage
                * 0.8
                * game.orbital_damage;
            if game.orbital_knockback > 0. {
                target.velocity -= difference.normalize_or_zero() * game.orbital_knockback;
            }
            damage_enemy(
                &mut commands,
                &assets,
                &mut game,
                &mut audio,
                &mut save,
                &effects,
                &mut boss_intro,
                time.elapsed_secs(),
                entity,
                &mut target,
                enemy_tr,
                visibility.get(),
                boss,
                death,
                staggered.is_some(),
                staggered.map(|status| status.timer.max(0.)).unwrap_or(0.),
                base_damage,
            );
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        gamepad_speed_scale, ground_velocity_step, step_toward_axiswise, sweep_projectile_walls,
    };
    use crate::Obstacle;
    use bevy::prelude::Vec2;

    #[test]
    fn projectile_sweep_catches_thin_wall_between_frames() {
        let wall = Obstacle {
            center: Vec2::ZERO,
            half: Vec2::new(0.1, 1.0),
        };
        assert!(
            sweep_projectile_walls(Vec2::new(-2.0, 0.0), Vec2::new(2.0, 0.0), 0.18, &[wall],)
                .is_some()
        );
    }

    #[test]
    fn ground_acceleration_ramps_toward_wish_speed() {
        let velocity = ground_velocity_step(Vec2::ZERO, Vec2::X * 7.0, 7.0, 75.0, 5.2, 1.0 / 60.0);
        assert!(velocity.x > 0.0 && velocity.x < 7.0);
        assert!(velocity.y.abs() < 1e-6);
    }

    #[test]
    fn ground_friction_brakes_without_reversing() {
        let velocity = ground_velocity_step(Vec2::X * 7.0, Vec2::ZERO, 7.0, 75.0, 5.2, 1.0 / 60.0);
        assert!(velocity.x > 0.0 && velocity.x < 7.0);
        assert!(velocity.y.abs() < 1e-6);
    }

    #[test]
    fn controller_speed_scale_keeps_partial_stick_speed() {
        let partial = gamepad_speed_scale(Vec2::X * 0.5);
        assert!((partial - 0.375).abs() < 1e-6);
        assert!((gamepad_speed_scale(Vec2::X) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn vacuum_step_limits_each_axis_by_speed_and_delta() {
        let next = step_toward_axiswise(Vec2::ZERO, Vec2::new(1.0, 2.0), 13.0, 0.1);
        assert!((next.x - 1.0).abs() < 1e-6);
        assert!((next.y - 1.3).abs() < 1e-6);
    }
}

#[derive(Component)]
pub(super) struct SwagTrail {
    timer: f32,
    radius: f32,
}

pub(super) fn swag_trail(
    mut commands: Commands,
    time: Res<Time>,
    assets: Res<AssetServer>,
    effects: Res<CombatEffects>,
    (mut game, mut audio, mut save, mut intro): (
        ResMut<Game>,
        ResMut<GameAudio>,
        ResMut<Save>,
        ResMut<BossCameraIntro>,
    ),
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    player: Query<&Transform, With<Player>>,
    mut trails: Query<(Entity, &mut Transform, &mut SwagTrail), Without<Player>>,
    mut enemies: Query<
        (
            Entity,
            &Transform,
            &mut Enemy,
            &ViewVisibility,
            Option<&mut Boss>,
            Option<&mut BossDeathAnimation>,
            Option<&Staggered>,
        ),
        (Without<Player>, Without<SwagTrail>),
    >,
    mut placement: Local<(u64, f32, Option<Vec2>)>,
    mut art: Local<Option<(Handle<Mesh>, Handle<StandardMaterial>)>>,
    mut next_tick: Local<f32>,
) {
    let dt = time.delta_secs();
    let Ok(player) = player.single() else {
        return;
    };
    if game.paused || game.ended || game.swag_trail_count == 0 {
        return;
    }
    if placement.0 != game.seed {
        *placement = (game.seed, 0., None);
        *next_tick = 0.;
    }
    placement.1 -= dt;
    *next_tick -= dt;
    let deals_damage = *next_tick <= 0.;
    if deals_damage {
        *next_tick = 0.25;
    }
    let position = player.translation.xz();
    if placement.1 <= 0.
        && placement
            .2
            .is_none_or(|p| p.distance_squared(position) > 0.28_f32.powi(2))
    {
        placement.1 = game.swag_trail_interval;
        placement.2 = Some(position);
        let radius = game.swag_trail_width * game.projectile_scale.clamp(0.3, 3.);
        let (mesh, material) = art.get_or_insert_with(|| {
            (
                meshes.add(Circle::new(1.).mesh().resolution(24)),
                materials.add(StandardMaterial {
                    base_color: Color::srgba(0.15, 0.95, 0.35, 0.36),
                    alpha_mode: bevy::render::alpha::AlphaMode::Blend,
                    unlit: true,
                    double_sided: true,
                    ..default()
                }),
            )
        });
        commands.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.clone()),
            Transform::from_xyz(position.x, 0.035, position.y)
                .with_scale(Vec3::splat(radius))
                .with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
            SwagTrail {
                timer: game.swag_trail_duration,
                radius,
            },
            World,
        ));
    }
    let damage =
        game.swag_trail_dps * 0.25 * game.damage_mult * game.damage_boost_mult * game.motion_damage;
    let mut hit = std::collections::HashSet::new();
    for (entity, mut transform, mut trail) in &mut trails {
        if !secret_room::active_position(&game, transform.translation.xz()) {
            continue;
        }
        trail.timer -= dt;
        if trail.timer <= 0. {
            commands.entity(entity).despawn();
            continue;
        }
        transform.scale =
            Vec3::splat(trail.radius * (0.76 + 0.24 * trail.timer / game.swag_trail_duration));
        if !deals_damage {
            continue;
        }
        for (id, tr, mut enemy, visible, boss, death, stun) in &mut enemies {
            if enemy.hp > 0.
                && tr
                    .translation
                    .xz()
                    .distance_squared(transform.translation.xz())
                    <= transform.scale.x.powi(2)
                && hit.insert(id)
            {
                damage_enemy(
                    &mut commands,
                    &assets,
                    &mut game,
                    &mut audio,
                    &mut save,
                    &effects,
                    &mut intro,
                    time.elapsed_secs(),
                    id,
                    &mut enemy,
                    tr,
                    visible.get(),
                    boss,
                    death,
                    stun.is_some(),
                    stun.map_or(0., |s| s.timer),
                    damage,
                );
            }
        }
    }
}
