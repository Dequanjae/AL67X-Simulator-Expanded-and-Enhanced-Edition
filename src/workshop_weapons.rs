use super::*;

#[derive(Component)]
pub(super) struct WorkshopMine(f32);

#[derive(Component)]
pub(super) struct ArcFlash(f32);

fn nearest_visible(
    origin: Vec2,
    radius: f32,
    targets: &[(Entity, Vec3)],
    hit: &[Entity],
    walls: &[Obstacle],
) -> Option<(Entity, Vec3)> {
    targets
        .iter()
        .copied()
        .filter(|(id, point)| {
            !hit.contains(id) && point.xz().distance_squared(origin) <= radius * radius
        })
        .filter(|(_, point)| navigation::clear_segment(origin, point.xz(), 0., walls))
        .min_by(|(id_a, a), (id_b, b)| {
            a.xz()
                .distance_squared(origin)
                .total_cmp(&b.xz().distance_squared(origin))
                .then(id_a.cmp(id_b))
        })
}

pub(super) fn fire(
    mut commands: Commands,
    time: Res<Time>,
    assets: Res<AssetServer>,
    mut game: ResMut<Game>,
    mut audio: ResMut<GameAudio>,
    mut save: ResMut<Save>,
    effects: Res<CombatEffects>,
    mut boss_intro: ResMut<BossCameraIntro>,
    player: Query<&Transform, With<Player>>,
    obstacles: Query<&Obstacle>,
    mut enemies: Query<(
        Entity,
        &mut Enemy,
        &Transform,
        &ViewVisibility,
        Option<&mut Boss>,
        Option<&mut BossDeathAnimation>,
        Option<&Staggered>,
    )>,
    mut mines: Query<(Entity, &Transform, &mut WorkshopMine)>,
    art: (ResMut<Assets<Mesh>>, ResMut<Assets<StandardMaterial>>),
    mut handles: Local<
        Option<(
            Handle<Mesh>,
            Handle<StandardMaterial>,
            Handle<Mesh>,
            Handle<StandardMaterial>,
        )>,
    >,
    mut cooldown: Local<(u64, f32, f32, Option<Vec2>)>,
) {
    if game.paused || game.ended || game.hearts <= 0 || !(game.arc_coil || game.flywheel_mine) {
        return;
    }
    let Ok(player) = player.single() else { return };
    let origin = player.translation.xz();
    if cooldown.0 != game.seed {
        *cooldown = (game.seed, 0., 0., Some(origin));
    }
    let dt = time.delta_secs();
    cooldown.1 = (cooldown.1 - dt).max(0.);
    cooldown.2 = (cooldown.2 - dt).max(0.);
    let scale = game.projectile_scale.clamp(0.3, 3.);
    let (mut meshes, mut materials) = art;
    let (beam, cyan, disc, amber) = handles.get_or_insert_with(|| {
        (
            meshes.add(Cuboid::new(1., 1., 1.)),
            materials.add(StandardMaterial {
                base_color: Color::srgb(0.35, 0.96, 1.),
                emissive: LinearRgba::rgb(1.1, 1.8, 2.2),
                unlit: true,
                ..default()
            }),
            meshes.add(Cylinder::new(1., 0.08).mesh().resolution(20)),
            materials.add(StandardMaterial {
                base_color: Color::srgba(1., 0.60, 0.16, 0.30),
                emissive: LinearRgba::rgb(0.7, 0.25, 0.01),
                unlit: true,
                alpha_mode: bevy::render::alpha::AlphaMode::Blend,
                ..default()
            }),
        )
    });
    if game.flywheel_mine
        && cooldown.2 == 0.
        && cooldown
            .3
            .is_some_and(|p| p.distance_squared(origin) > 1.25_f32.powi(2))
    {
        cooldown.2 = 3.5;
        cooldown.3 = Some(origin);
        commands.spawn((
            WorkshopMine(0.),
            Mesh3d(disc.clone()),
            MeshMaterial3d(amber.clone()),
            Transform::from_translation(origin.extend(0.).xzy() + Vec3::Y * 0.055)
                .with_scale(Vec3::new(1.65 * scale, 1., 1.65 * scale)),
            bevy::light::NotShadowCaster,
            World,
        ));
    }
    let arc_ready = game.arc_coil && cooldown.1 == 0.;
    let mut blasts = Vec::new();
    for (id, tr, mut age) in &mut mines {
        let center = tr.translation.xz();
        if !secret_room::active_position(&game, center) {
            continue;
        }
        age.0 += dt;
        if age.0 >= 7. {
            commands.entity(id).despawn();
        } else if age.0 >= 0.65 {
            blasts.push((id, tr.translation, tr.scale.x));
        }
    }
    if !arc_ready && blasts.is_empty() {
        return;
    }
    let targets: Vec<_> = enemies
        .iter()
        .filter(|(_, e, tr, ..)| {
            e.hp > 0. && secret_room::active_position(&game, tr.translation.xz())
        })
        .map(|(id, _, tr, ..)| (id, tr.translation))
        .collect();
    if targets.is_empty() {
        return;
    }
    let walls: Vec<_> = obstacles.iter().copied().collect();
    let damage = game.damage
        * game.damage_mult
        * game.damage_boost_mult
        * game.motion_damage
        * game.projectile_damage_mult;
    let mut hits = Vec::new();
    if arc_ready {
        let mut from = player.translation + Vec3::Y * 0.72;
        let mut chained = Vec::new();
        for jump in 0..(3 + game.projectile_pierce.min(3)) {
            let range = if jump == 0 {
                game.attack_range
            } else {
                3.25 * scale
            };
            let Some((id, point)) = nearest_visible(from.xz(), range, &targets, &chained, &walls)
            else {
                break;
            };
            let to = point + Vec3::Y * 0.22;
            let dir = to - from;
            if dir.length_squared() > 0.001 {
                commands.spawn((
                    ArcFlash(0.17),
                    Mesh3d(beam.clone()),
                    MeshMaterial3d(cyan.clone()),
                    Transform::from_translation((from + to) * 0.5)
                        .with_rotation(Quat::from_rotation_arc(Vec3::Z, dir.normalize()))
                        .with_scale(Vec3::new(0.095 * scale, 0.095 * scale, dir.length())),
                    bevy::light::NotShadowCaster,
                    World,
                ));
            }
            chained.push(id);
            hits.push((id, damage * 0.72_f32.powi(jump as i32) * 0.95));
            from = to;
        }
        if !chained.is_empty() {
            cooldown.1 = 2.6;
        }
    }
    for (mine, center, radius) in blasts {
        if nearest_visible(center.xz(), radius, &targets, &[], &walls).is_none() {
            continue;
        }
        commands.entity(mine).despawn();
        commands.spawn((
            ArcFlash(0.22),
            Mesh3d(disc.clone()),
            MeshMaterial3d(amber.clone()),
            Transform::from_translation(center + Vec3::Y * 0.06)
                .with_scale(Vec3::new(radius, 1.4, radius)),
            bevy::light::NotShadowCaster,
            World,
        ));
        effect::spawn_impact_particles(
            &mut commands,
            effects.impact.clone(),
            center + Vec3::Y * 0.2,
        );
        hits.extend(
            targets
                .iter()
                .filter(|(_, point)| {
                    point.xz().distance_squared(center.xz()) <= radius * radius
                        && navigation::clear_segment(center.xz(), point.xz(), 0., &walls)
                })
                .map(|(id, _)| (*id, damage * 1.65)),
        );
    }
    for (id, amount) in hits {
        let Ok((_, mut enemy, tr, visible, boss, death, stun)) = enemies.get_mut(id) else {
            continue;
        };
        movement::damage_enemy(
            &mut commands,
            &assets,
            &mut game,
            &mut audio,
            &mut save,
            &effects,
            &mut boss_intro,
            time.elapsed_secs(),
            id,
            &mut enemy,
            tr,
            visible.get(),
            boss,
            death,
            stun.is_some(),
            stun.map_or(0., |s| s.timer),
            amount,
        );
    }
}

pub(super) fn fade(
    mut commands: Commands,
    time: Res<Time>,
    mut flashes: Query<(Entity, &mut ArcFlash, &mut Transform)>,
) {
    for (id, mut flash, mut tr) in &mut flashes {
        flash.0 -= time.delta_secs();
        if flash.0 <= 0. {
            commands.entity(id).despawn();
        } else {
            tr.scale.x *= 0.035_f32.powf(time.delta_secs());
            tr.scale.y *= 0.035_f32.powf(time.delta_secs());
        }
    }
}

#[cfg(test)]
#[test]
fn arc_selects_nearest_unhit_target_without_shooting_through_walls() {
    let a = Entity::from_raw_u32(1).unwrap();
    let b = Entity::from_raw_u32(2).unwrap();
    let targets = [(a, Vec3::X), (b, Vec3::Z * 2.)];
    let wall = Obstacle {
        center: Vec2::new(0.5, 0.),
        half: Vec2::splat(0.2),
    };
    assert_eq!(
        nearest_visible(Vec2::ZERO, 3., &targets, &[], &[wall]).map(|(id, _)| id),
        Some(b)
    );
    assert!(nearest_visible(Vec2::ZERO, 3., &targets, &[b], &[wall]).is_none());
}
