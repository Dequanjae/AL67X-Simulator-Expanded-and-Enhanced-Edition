use bevy::prelude::*;
use bevy_hanabi::prelude::*;
use rand::{Rng, SeedableRng, rngs::StdRng, seq::SliceRandom};

use super::*;

const SPLAT_LIFETIME: f32 = 45.;

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone, Default)]
pub(crate) struct SplatExtension {}

pub(crate) type SplatMaterial = ExtendedMaterial<StandardMaterial, SplatExtension>;

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone, Default)]
pub(crate) struct ProjectileExtension {}

pub(crate) type ProjectileMaterial = ExtendedMaterial<StandardMaterial, ProjectileExtension>;

impl MaterialExtension for ProjectileExtension {
    fn fragment_shader() -> ShaderRef {
        "shaders/projectile.wgsl".into()
    }
}

impl MaterialExtension for SplatExtension {
    fn fragment_shader() -> ShaderRef {
        "shaders/splat.wgsl".into()
    }
}

pub(crate) fn update_wall_fade(
    player: Query<&GlobalTransform, With<Player>>,
    camera: Query<&GlobalTransform, With<Camera3d>>,
    mut materials: ResMut<Assets<ShaderWallMaterial>>,
) {
    let Some(player) = player.iter().next() else {
        return;
    };
    let Some(camera) = camera.iter().next() else {
        return;
    };

    let player_position = player.translation();
    let view_direction = (camera.translation().xz() - player_position.xz()).normalize_or_zero();
    let fade = Vec4::new(
        player_position.x,
        player_position.z,
        view_direction.x,
        view_direction.y,
    );
    for (_, material) in materials.iter_mut() {
        material.extension.fade_origin_and_view = fade;
    }
}

#[derive(Resource)]
pub(crate) struct CombatEffects {
    pub(crate) impact: Handle<EffectAsset>,
    pub(crate) projectile_ball: Handle<Mesh>,
    pub(crate) projectile_material: Handle<ProjectileMaterial>,
    pub(crate) player_projectile_material: Handle<ProjectileMaterial>,
    pub(crate) splat_mesh: Handle<Mesh>,
    pub(crate) splat_material: Handle<SplatMaterial>,
}

#[derive(Component)]
pub(crate) struct Splat {
    ttl: f32,
}

#[derive(Component)]
pub(crate) struct ParticleBurst {
    ttl: f32,
}

pub(crate) fn spawn_map_decals(
    commands: &mut Commands,
    assets: &AssetServer,
    floor_tiles: &[Vec2],
    player_spawn: Vec2,
    seed: u64,
) {
    let mut tiles = floor_tiles.to_vec();
    tiles.shuffle(&mut StdRng::seed_from_u64(seed ^ 0x0DEC_41A5));
    let count = ((tiles.len() as f32 * 0.04).round() as usize).clamp(3, 32);
    let crack = assets.load("textures/decal/concrete-crack.webp");
    let rust = assets.load("textures/decal/leak-stain.webp");
    let mut rng = StdRng::seed_from_u64(seed ^ 0x00A5_7A1C);
    let mut placed = 0;
    for tile in tiles {
        if placed >= count {
            break;
        }
        if tile.distance(player_spawn) < 2.5 {
            continue;
        }
        let is_crack = rng.random_bool(0.58);
        let image = if is_crack {
            crack.clone()
        } else {
            rust.clone()
        };
        let size = if is_crack {
            rng.random_range(0.75..1.25)
        } else {
            rng.random_range(0.55..1.0)
        };
        let position = tile + Vec2::new(rng.random_range(-0.2..0.2), rng.random_range(-0.2..0.2));
        commands.spawn((
            Sprite {
                image,
                color: Color::srgba(1., 1., 1., if is_crack { 0.82 } else { 0.72 }),
                custom_size: Some(Vec2::splat(size)),
                ..default()
            },
            Transform::from_xyz(position.x, 0.003, position.y).with_rotation(
                Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2).mul_quat(
                    Quat::from_rotation_z(rng.random_range(0.0..std::f32::consts::TAU)),
                ),
            ),
            World,
        ));
        placed += 1;
    }
}

pub(crate) fn spawn_splat(
    commands: &mut Commands,
    mesh: &Handle<Mesh>,
    material: &Handle<SplatMaterial>,
    position: Vec3,
    size: f32,
    angle: f32,
    visible: bool,
) {
    commands.spawn((
        Mesh3d(mesh.clone()),
        MeshMaterial3d(material.clone()),
        Transform::from_xyz(position.x, 0.003, position.z)
            .with_scale(Vec3::new(size, size, 1.))
            .with_rotation(
                Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)
                    .mul_quat(Quat::from_rotation_z(angle)),
            ),
        Splat {
            ttl: SPLAT_LIFETIME,
        },
        if visible {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        },
        World,
    ));
}

pub(crate) fn animate_splats(
    time: Res<Time>,
    mut commands: Commands,
    mut splats: Query<(Entity, &mut Splat)>,
) {
    for (entity, mut splat) in &mut splats {
        splat.ttl -= time.delta_secs();
        if splat.ttl <= 0. {
            commands.entity(entity).despawn();
        }
    }
}

pub(crate) fn expire_particle_bursts(
    time: Res<Time>,
    mut commands: Commands,
    mut bursts: Query<(Entity, &mut ParticleBurst)>,
) {
    for (entity, mut burst) in &mut bursts {
        burst.ttl -= time.delta_secs();
        if burst.ttl <= 0. {
            commands.entity(entity).despawn();
        }
    }
}

pub(crate) fn spawn_impact_particles(
    commands: &mut Commands,
    effect: Handle<EffectAsset>,
    position: Vec3,
) {
    commands.spawn((
        ParticleEffect::new(effect),
        Transform::from_translation(position + Vec3::Y * 0.35),
        ParticleBurst { ttl: 0.8 },
        World,
    ));
}

pub(crate) fn spawn_damage_number(
    commands: &mut Commands,
    position: Vec3,
    damage: f32,
    killed: bool,
) {
    let (color, size) = if killed {
        (Vec3::new(1., 0.78, 0.37), 46.)
    } else {
        (Vec3::new(1., 0.92, 0.64), 36.)
    };
    ux::spawn_shader_popup(
        commands,
        format_quantity(damage),
        position + Vec3::Y * 0.55,
        color,
        size,
        1.,
    );
}

pub(crate) fn spawn_player_damage_popup(
    commands: &mut Commands,
    position: Vec3,
    damage: i32,
    shielded: bool,
) {
    let damage = damage.max(1);
    let (label, color) = if shielded {
        ("-1 SHIELD".to_owned(), Vec3::new(0.52, 0.87, 1.))
    } else {
        let unit = if damage == 1 { "HEART" } else { "HEARTS" };
        (format!("-{damage} {unit}"), Vec3::new(1., 0.43, 0.39))
    };
    ux::spawn_shader_popup(commands, label, position + Vec3::Y * 0.55, color, 28., 1.);
}

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub(crate) struct PlayerHitFlashMaterial {
    #[uniform(0)]
    pub(crate) params: Vec4,
}

impl UiMaterial for PlayerHitFlashMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/ui/player_hit_flash.wgsl".into()
    }
}

#[derive(Component)]
pub(crate) struct PlayerHitFlash {
    pub(crate) remaining: f32,
    pub(crate) peak: f32,
    pub(crate) color: Vec3,
}

pub(crate) fn hit_flash_alpha(remaining: f32, peak: f32) -> f32 {
    peak * (remaining / 0.28).clamp(0., 1.).powi(2)
}

pub(crate) fn init_player_hit_flash(
    mut commands: Commands,
    mut materials: ResMut<Assets<PlayerHitFlashMaterial>>,
    flashes: Query<(Entity, &PlayerHitFlash), Added<PlayerHitFlash>>,
) {
    for (entity, flash) in &flashes {
        commands
            .entity(entity)
            .insert(MaterialNode(materials.add(PlayerHitFlashMaterial {
                params: Vec4::new(flash.color.x, flash.color.y, flash.color.z, flash.peak),
            })));
    }
}

pub(crate) fn animate_player_hit_flash(
    time: Res<Time>,
    mut commands: Commands,
    mut materials: ResMut<Assets<PlayerHitFlashMaterial>>,
    mut flashes: Query<(
        Entity,
        &mut PlayerHitFlash,
        &MaterialNode<PlayerHitFlashMaterial>,
    )>,
) {
    for (entity, mut flash, node) in &mut flashes {
        flash.remaining -= time.delta_secs();
        if flash.remaining <= 0. {
            commands.entity(entity).despawn();
            continue;
        }
        if let Some(material) = materials.get_mut(&node.0) {
            material.params.w = hit_flash_alpha(flash.remaining, flash.peak);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combat_popups_keep_amount_and_hit_hierarchy() {
        let mut world = bevy::prelude::World::new();
        let mut commands = world.commands();
        spawn_damage_number(&mut commands, Vec3::ZERO, 0.6, false);
        spawn_damage_number(&mut commands, Vec3::ZERO, 12., true);
        spawn_player_damage_popup(&mut commands, Vec3::ZERO, 2, false);
        spawn_player_damage_popup(&mut commands, Vec3::ZERO, 2, true);
        world.flush();

        let mut query = world.query::<(&Text, &TextFont, &bevy::ui::widget::TextShadow)>();
        let popups: std::collections::HashMap<_, _> = query
            .iter(&world)
            .map(|(text, font, _)| (text.0.as_str(), font.font_size))
            .collect();
        assert!(popups["12"] > popups["0.6"]);
        assert!(popups["0.6"] > popups["-2 HEARTS"]);
        assert_eq!(popups["-2 HEARTS"], popups["-1 SHIELD"]);
    }
}
