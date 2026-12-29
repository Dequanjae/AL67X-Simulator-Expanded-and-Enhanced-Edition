use super::World;
use super::*;
use bevy::{camera::primitives::MeshAabb, prelude::AlphaMode};

// Keep the existing yaw/parent-space billboard convention.
pub(crate) fn billboard_rotation(yaw: f32, strength: f32) -> Quat {
    Quat::IDENTITY.slerp(Quat::from_rotation_y(yaw), strength.clamp(0., 1.))
}

pub(crate) fn billboard(
    mut sprites: Query<
        (
            &mut Transform,
            &GlobalTransform,
            Option<&ChildOf>,
            Option<&Enemy>,
        ),
        (With<Sprite>, Without<Splat>),
    >,
    camera: Query<&Transform, (With<Camera3d>, Without<Sprite>)>,
    parents: Query<&GlobalTransform>,
) {
    let Ok(camera) = camera.single() else {
        return;
    };
    let camera_position = camera.translation;
    for (mut transform, global, child_of, enemy) in &mut sprites {
        let position = global.translation();
        let to_camera = Vec2::new(
            camera_position.x - position.x,
            camera_position.z - position.z,
        );
        if to_camera.length_squared() < 1e-6 {
            continue;
        }
        let strength = if enemy.is_some() { 0.55 } else { 1. };
        let world_rotation = billboard_rotation(to_camera.x.atan2(to_camera.y), strength);
        let parent_rotation = child_of
            .and_then(|child| parents.get(child.parent()).ok())
            .map(GlobalTransform::rotation)
            .unwrap_or(Quat::IDENTITY);
        transform.rotation = parent_rotation.inverse() * world_rotation;
    }
}

// Layer 1 belongs to Intro. The overlay camera only sees layer 0.
pub(crate) const WORLD_SPRITE_LAYER: usize = 2;

// Preserve the Intro's explicit layer while letting world lights cast actor silhouettes.
pub(crate) fn include_sprites_in_lighting(
    mut commands: Commands,
    lights: Query<
        Entity,
        (
            Without<RenderLayers>,
            Or<(With<DirectionalLight>, With<PointLight>, With<SpotLight>)>,
        ),
    >,
) {
    for entity in &lights {
        commands
            .entity(entity)
            .insert(RenderLayers::layer(0).with(WORLD_SPRITE_LAYER));
    }
}

#[derive(Component)]
pub(crate) struct WorldSpriteMesh {
    geometry: SpriteGeometry,
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
}

#[derive(Clone, PartialEq)]
struct SpriteGeometry {
    positions: [[f32; 3]; 4],
    uvs: [[f32; 2]; 4],
}

fn sprite_geometry(
    sprite: &Sprite,
    anchor: Vec2,
    image_size: Vec2,
    atlases: &Assets<TextureAtlasLayout>,
) -> Option<SpriteGeometry> {
    let atlas_rect = match &sprite.texture_atlas {
        Some(atlas) => Some(atlas.texture_rect(atlases)?.as_rect()),
        None => None,
    };
    let rect = match (atlas_rect, sprite.rect) {
        (Some(atlas), Some(rect)) => Rect::from_corners(rect.min + atlas.min, rect.max + atlas.min),
        (Some(rect), None) | (None, Some(rect)) => rect,
        (None, None) => Rect::from_corners(Vec2::ZERO, image_size),
    };
    let size = sprite.custom_size.unwrap_or(rect.size());
    let min = (-Vec2::splat(0.5) - anchor) * size;
    let max = min + size;
    let mut uv_min = rect.min / image_size;
    let mut uv_max = rect.max / image_size;
    if sprite.flip_x {
        std::mem::swap(&mut uv_min.x, &mut uv_max.x);
    }
    if sprite.flip_y {
        std::mem::swap(&mut uv_min.y, &mut uv_max.y);
    }
    Some(SpriteGeometry {
        positions: [
            [min.x, min.y, 0.],
            [max.x, min.y, 0.],
            [max.x, max.y, 0.],
            [min.x, max.y, 0.],
        ],
        uvs: [
            [uv_min.x, uv_max.y],
            [uv_max.x, uv_max.y],
            [uv_max.x, uv_min.y],
            [uv_min.x, uv_min.y],
        ],
    })
}

fn sprite_mesh(geometry: &SpriteGeometry) -> Mesh {
    use bevy::{
        asset::RenderAssetUsages, mesh::Indices, render::render_resource::PrimitiveTopology,
    };
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, geometry.positions.to_vec())
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0., 0., 1.]; 4])
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, geometry.uvs.to_vec())
    .with_inserted_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]))
}

// Run after gameplay animation, before visibility/transform propagation. Sprite stays
// authoritative for gameplay queries; the same entity owns its 3D draw and lifetime.
// ponytail: current world sprites use Auto sizing; add sliced/tiled mesh generation
// only if gameplay starts using SpriteImageMode beyond Auto.
pub(crate) fn sync_world_sprite_meshes(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut halo: Local<Option<(Handle<Mesh>, Handle<StandardMaterial>)>>,
    images: Res<Assets<Image>>,
    atlases: Res<Assets<TextureAtlasLayout>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut sprites: Query<
        (
            Entity,
            &Sprite,
            &bevy::sprite::Anchor,
            Option<&mut WorldSpriteMesh>,
            Has<Enemy>,
            Has<Allan>,
            Has<Follower>,
            Has<Blob>,
            Has<PowerupPickup>,
            Has<LootBoxPickup>,
            Has<movement::PickupCollection>,
        ),
        With<World>,
    >,
) {
    for (
        entity,
        sprite,
        anchor,
        rendered,
        enemy,
        allan,
        follower,
        food,
        powerup,
        loot,
        collecting,
    ) in &mut sprites
    {
        let casts_shadow = enemy || allan || follower;
        let pickup = food || powerup || loot || collecting;
        let lit = casts_shadow || pickup;
        let alpha = if lit && sprite.color.alpha() >= 0.995 {
            AlphaMode::Mask(0.32)
        } else {
            AlphaMode::Blend
        };
        if rendered.is_none() {
            // Suppress the 2D draw even while its image/atlas is still loading.
            commands
                .entity(entity)
                .insert(RenderLayers::layer(WORLD_SPRITE_LAYER));
        }
        let Some(image) = images.get(&sprite.image) else {
            continue;
        };
        let Some(geometry) = sprite_geometry(sprite, anchor.as_vec(), image.size_f32(), &atlases)
        else {
            continue;
        };
        if let Some(mut rendered) = rendered {
            if rendered.geometry != geometry {
                let mesh = sprite_mesh(&geometry);
                commands.entity(entity).insert(mesh.compute_aabb().unwrap());
                *meshes.get_mut(&rendered.mesh).unwrap() = mesh;
                rendered.geometry = geometry;
            }
            let material = materials.get(&rendered.material).unwrap();
            if material.base_color != sprite.color
                || material.base_color_texture.as_ref() != Some(&sprite.image)
                || material.alpha_mode != alpha
            {
                let material = materials.get_mut(&rendered.material).unwrap();
                material.base_color = sprite.color;
                material.base_color_texture = Some(sprite.image.clone());
                material.emissive_texture = lit.then(|| sprite.image.clone());
                material.alpha_mode = alpha;
            }
        } else {
            let mesh = sprite_mesh(&geometry);
            let bounds = mesh.compute_aabb().unwrap();
            let mesh = meshes.add(mesh);
            let material = materials.add(StandardMaterial {
                base_color: sprite.color,
                base_color_texture: Some(sprite.image.clone()),
                unlit: !lit,
                double_sided: lit,
                cull_mode: None,
                // Preserve the bright sprite art in shadows without flattening world lighting.
                emissive: if pickup {
                    LinearRgba::rgb(0.13, 0.12, 0.10)
                } else if casts_shadow {
                    LinearRgba::rgb(0.68, 0.68, 0.68)
                } else {
                    LinearRgba::BLACK
                },
                emissive_texture: lit.then(|| sprite.image.clone()),
                reflectance: if casts_shadow { 0.62 } else { 0.4 },
                perceptual_roughness: if casts_shadow { 0.57 } else { 0.73 },
                diffuse_transmission: if lit { 0.22 } else { 0. },
                alpha_mode: alpha,
                ..default()
            });
            commands.entity(entity).insert((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material.clone()),
                bounds,
                WorldSpriteMesh {
                    geometry: geometry.clone(),
                    mesh,
                    material,
                },
            ));
            if pickup {
                let (mesh, material) = halo.get_or_insert_with(|| {
                    (
                        meshes.add(Mesh::from(Rectangle::new(1., 1.))),
                        materials.add(StandardMaterial {
                            base_color_texture: Some(assets.load("UI/pickup-halo.webp")),
                            base_color: Color::srgba(1., 1., 1., 0.15),
                            unlit: true,
                            alpha_mode: AlphaMode::Blend,
                            cull_mode: None,
                            ..default()
                        }),
                    )
                });
                let min = Vec3::from_array(geometry.positions[0]);
                let max = Vec3::from_array(geometry.positions[2]);
                let center = (min + max) * 0.5;
                let diameter = (max - min).abs().max_element() * 1.20;
                commands.entity(entity).with_child((
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(material.clone()),
                    Transform::from_xyz(center.x, center.y, -0.035)
                        .with_scale(Vec3::new(diameter, diameter, 1.)),
                    RenderLayers::layer(WORLD_SPRITE_LAYER),
                    bevy::light::NotShadowCaster,
                ));
            }
            if !casts_shadow {
                commands.entity(entity).insert(bevy::light::NotShadowCaster);
            }
            if lit {
                commands
                    .entity(entity)
                    .insert(bevy::light::TransmittedShadowReceiver);
            } else {
                commands
                    .entity(entity)
                    .insert(bevy::light::NotShadowReceiver);
            }
        }
    }
}

#[cfg(test)]
mod world_sprite_tests {
    use super::*;

    #[test]
    fn atlas_crop_flips_size_and_anchor_match_sprite() {
        let mut atlases = Assets::<TextureAtlasLayout>::default();
        let layout = atlases.add(TextureAtlasLayout::from_grid(
            UVec2::new(20, 40),
            2,
            1,
            None,
            None,
        ));
        let sprite = Sprite {
            texture_atlas: Some(TextureAtlas { layout, index: 1 }),
            rect: Some(Rect::new(2., 4., 12., 24.)),
            custom_size: Some(Vec2::new(2., 4.)),
            flip_x: true,
            flip_y: true,
            ..default()
        };
        let g =
            sprite_geometry(&sprite, Vec2::new(0., -0.5), Vec2::new(40., 40.), &atlases).unwrap();
        assert_eq!(
            g.positions,
            [[-1., 0., 0.], [1., 0., 0.], [1., 4., 0.], [-1., 4., 0.]]
        );
        assert_eq!(g.uvs, [[0.8, 0.1], [0.55, 0.1], [0.55, 0.6], [0.8, 0.6]]);
        let raw = sprite_geometry(
            &Sprite::default(),
            Vec2::ZERO,
            Vec2::new(40., 40.),
            &atlases,
        )
        .unwrap();
        assert_eq!(raw.positions[0], [-20., -20., 0.]);
        assert_eq!(raw.uvs[0], [0., 1.]);
    }

    #[test]
    fn world_only_mesh_tracks_alpha_geometry_and_lifetime() {
        let mut app = App::new();
        app.init_resource::<Assets<Image>>()
            .init_resource::<Assets<TextureAtlasLayout>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Update, sync_world_sprite_meshes);
        let image = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .add(Image::default());
        let sprite = Sprite {
            image,
            custom_size: Some(Vec2::new(2., 3.)),
            ..default()
        };
        let parent = app
            .world_mut()
            .spawn((Transform::from_xyz(1., 2., 3.), World))
            .id();
        let actor = app
            .world_mut()
            .spawn((sprite.clone(), World, ChildOf(parent)))
            .id();
        let intro = app.world_mut().spawn((sprite, RenderLayers::layer(1))).id();
        app.update();
        assert!(app.world().get::<Mesh3d>(intro).is_none());
        assert_eq!(app.world().get::<ChildOf>(actor).unwrap().parent(), parent);
        let layers = app.world().get::<RenderLayers>(actor).unwrap();
        assert!(!layers.intersects(&RenderLayers::default()));
        assert!(layers.intersects(&RenderLayers::layer(0).with(WORLD_SPRITE_LAYER)));
        let material = app
            .world()
            .get::<WorldSpriteMesh>(actor)
            .unwrap()
            .material
            .clone();
        {
            let mut sprite = app.world_mut().get_mut::<Sprite>(actor).unwrap();
            sprite.color = Color::srgba(0.2, 0.4, 0.6, 0.25);
            sprite.flip_x = true;
            sprite.custom_size = Some(Vec2::new(4., 6.));
        }
        app.update();
        let m = app
            .world()
            .resource::<Assets<StandardMaterial>>()
            .get(&material)
            .unwrap();
        assert_eq!(m.base_color, Color::srgba(0.2, 0.4, 0.6, 0.25));
        assert_eq!(m.alpha_mode, AlphaMode::Blend);
        let rendered = app.world().get::<WorldSpriteMesh>(actor).unwrap();
        assert_eq!(rendered.geometry.positions[2], [2., 3., 0.]);
        assert_eq!(rendered.geometry.uvs[0], [1., 1.]);
        app.world_mut().entity_mut(actor).despawn();
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&WorldSpriteMesh>()
                .iter(app.world())
                .count(),
            0
        );
    }
}
