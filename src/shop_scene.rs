use super::*;

#[derive(Component)]
pub(super) struct ShopDaylight;

/// A single world-space contact mask. Runs once per layout, including on phones without SSAO.
pub(super) fn floor_occlusion(c: &mut Commands, a: &AssetServer, layout: &worldgen::LayoutResult) {
    let tiles = &layout.floor_tiles;
    let (min, max) = tiles.iter().fold(
        (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)),
        |(min, max), &(x, z)| {
            let p = Vec2::new(x as f32, z as f32);
            (min.min(p - 1.), max.max(p + 1.))
        },
    );
    let span = max - min;
    let size = (span * 8.)
        .ceil()
        .as_uvec2()
        .clamp(UVec2::ONE, UVec2::splat(1024));
    let scale = size.as_vec2() / span;
    let floor: std::collections::HashSet<_> = tiles
        .iter()
        .map(|&(x, z)| {
            ((Vec2::new(x as f32, z as f32) - min) * 0.5)
                .floor()
                .as_ivec2()
        })
        .collect();
    let mut pixels = vec![0_u8; size.x as usize * size.y as usize * 4];
    let mut shade = |center: Vec2, extent: Vec2, radius: f32, opacity: f32| {
        let bound = extent + radius;
        let to_texel = |p: Vec2| {
            ((p - min) * scale)
                .clamp(Vec2::ZERO, size.as_vec2())
                .as_uvec2()
        };
        let low = to_texel(center - bound);
        let high = to_texel(center + bound + scale.recip());
        for y in low.y..high.y {
            for x in low.x..high.x {
                let p = min + (Vec2::new(x as f32, y as f32) + 0.5) / scale;
                if !floor.contains(&(((p - min) * 0.5).floor().as_ivec2())) {
                    continue;
                }
                let distance = ((p - center).abs() - extent).max(Vec2::ZERO).length();
                let weight = (1. - distance / radius).clamp(0., 1.);
                let i = ((y * size.x + x) * 4 + 3) as usize;
                pixels[i] = pixels[i].max((opacity * weight * weight * 255.) as u8);
            }
        }
    };
    for (x, z, along_x) in code_wall_segments(tiles) {
        shade(
            Vec2::new(x, z),
            if along_x {
                Vec2::new(1., 0.05)
            } else {
                Vec2::new(0.05, 1.)
            },
            1.4,
            0.44,
        );
    }
    for p in layout.props.iter().filter(|p| p.placement != "on_wall") {
        let obstacle = prop_obstacle(p);
        let extent = (obstacle.half - 0.35).max(Vec2::ZERO);
        shade(
            obstacle.center,
            extent,
            0.75 + (p.size[1] as f32 * 0.25).min(0.65),
            0.49,
        );
    }
    let image = a.add(Image::new(
        Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    ));
    let material = a.add(StandardMaterial {
        base_color_texture: Some(image),
        unlit: true,
        alpha_mode: bevy::render::alpha::AlphaMode::Blend,
        ..default()
    });
    let center = (min + max) * 0.5;
    c.spawn((
        Name::new("Shop contact occlusion"),
        Mesh3d(a.add(Mesh::from(Rectangle::new(span.x, span.y)))),
        MeshMaterial3d(material),
        Transform::from_xyz(center.x, 0.002, center.y)
            .with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
        bevy::light::NotShadowCaster,
        World,
    ));
}

pub(super) fn floor_materials(a: &AssetServer) -> [Handle<StandardMaterial>; 4] {
    [
        ("diamond_plate.webp", Color::srgb(0.63, 0.67, 0.71)), // workshop
        ("concrete_cast.webp", Color::srgb(0.70, 0.66, 0.56)), // stockroom
        ("tile_checker.webp", Color::srgb(0.79, 0.80, 0.74)),  // service counter
        ("concrete_cast.webp", Color::srgb(0.55, 0.64, 0.66)), // parts room
    ]
    .map(|(name, tint)| {
        a.add(StandardMaterial {
            base_color_texture: Some(a.load(format!("textures/Theme/Default Shop/floor/{name}"))),
            base_color: tint,
            perceptual_roughness: 0.94,
            ..default()
        })
    })
}

pub(super) fn room_index(role: worldgen::RoomType) -> usize {
    match role {
        worldgen::RoomType::Workshop => 0,
        worldgen::RoomType::Storage => 1,
        worldgen::RoomType::Office => 2,
        worldgen::RoomType::Winding => 3,
    }
}

fn block(
    c: &mut Commands,
    a: &AssetServer,
    pose: Transform,
    offset: Vec3,
    size: Vec3,
    material: &Handle<StandardMaterial>,
) {
    c.spawn((
        Mesh3d(a.add(Mesh::from(Cuboid::from_size(size)))),
        MeshMaterial3d(material.clone()),
        Transform::from_translation(pose.transform_point(offset)).with_rotation(pose.rotation),
        World,
    ));
}

pub(super) fn window(
    c: &mut Commands,
    a: &AssetServer,
    prop: &worldgen::Prop,
    wall: Handle<ShaderWallMaterial>,
) {
    let y = 1.72;
    let x = prop.pos.0 as f32;
    let z = prop.pos.1 as f32;
    let rotation = Quat::from_rotation_y((prop.rot as f32).to_radians());
    let pose = Transform::from_xyz(x, y, z).with_rotation(rotation);
    let normal = rotation * Vec3::Z;
    let frame = a.add(StandardMaterial {
        base_color: Color::srgb(0.20, 0.24, 0.29),
        metallic: 0.42,
        ..default()
    });
    // Each piece leaves the same aperture clear on both sides of the wall.
    for (dx, dy, w, h) in [
        (0., -1.16, 2., 1.12),
        (0., 1.06, 2., 0.84),
        (-0.845, 0.02, 0.31, 1.24),
        (0.845, 0.02, 0.31, 1.24),
    ] {
        c.spawn((
            Mesh3d(a.add(Mesh::from(Cuboid::new(w, h, 0.2)))),
            MeshMaterial3d(wall.clone()),
            Transform::from_translation(pose.transform_point(Vec3::new(dx, dy, 0.)))
                .with_rotation(rotation),
            World,
        ));
    }
    for (dx, dy, w, h) in [
        (0., -0.60, 1.60, 0.10),
        (0., 0.64, 1.48, 0.09),
        (-0.69, 0.02, 0.09, 1.24),
        (0.69, 0.02, 0.09, 1.24),
        (0., 0.02, 0.06, 1.18),
    ] {
        block(
            c,
            a,
            pose,
            Vec3::new(dx, dy, 0.03),
            Vec3::new(w, h, if dy < -0.5 { 0.35 } else { 0.24 }),
            &frame,
        );
    }
    let half = if normal.x.abs() > 0.5 {
        Vec2::new(0.1, 1.)
    } else {
        Vec2::new(1., 0.1)
    };
    c.spawn((
        Obstacle {
            center: Vec2::new(x, z),
            half,
        },
        Transform::from_xyz(x, 0., z),
        World,
    ));
    let sky = a.add(StandardMaterial {
        base_color: Color::srgb(0.61, 0.80, 1.),
        unlit: true,
        ..default()
    });
    c.spawn((
        Mesh3d(a.add(Mesh::from(Rectangle::new(1.38, 1.19)))),
        MeshMaterial3d(sky),
        Transform::from_translation(pose.transform_point(Vec3::new(0., 0.02, -0.20)))
            .with_rotation(rotation),
        World,
        bevy::light::NotShadowCaster,
    ));
    let origin = pose.translation - normal * 0.25 + Vec3::Y * 0.31;
    let color = Color::srgb(0.72, 0.85, 1.);
    c.spawn((
        SpotLight {
            color,
            intensity: 760000.,
            range: 13.,
            radius: 0.25,
            inner_angle: 0.26,
            outer_angle: 0.60,
            shadows_enabled: false,
            ..default()
        },
        Transform::from_translation(origin).looking_to(normal - Vec3::Y * 0.46, Vec3::Y),
        World,
        ShopDaylight,
    ));
    // Approximate diffuse reflection where the beam hits the floor, not a second sun.
    let bounce = Vec3::new(x, 0.38, z) + normal * 3.5;
    c.spawn((
        PointLight {
            color: Color::srgb(0.59, 0.64, 0.79),
            intensity: 2800.,
            range: 4.5,
            ..default()
        },
        Transform::from_translation(bounce),
        World,
    ));
    let (label, size) = match prop.role.as_str() {
        "workshop" => ("service", Vec2::new(1.62, 0.35)),
        "storage" => ("stockroom", Vec2::new(1.76, 0.35)),
        "office" => ("motor-intake", Vec2::new(1.70, 0.36)),
        _ => ("parts", Vec2::new(1.55, 0.35)),
    };
    let sign = a.add(StandardMaterial {
        base_color_texture: Some(a.load(format!("UI/ShopSigns/{label}.webp"))),
        unlit: true,
        ..default()
    });
    c.spawn((
        Mesh3d(a.add(Mesh::from(Rectangle::new(size.x, size.y)))),
        MeshMaterial3d(sign),
        Transform::from_translation(pose.transform_point(Vec3::new(0., 0.93, 0.17)))
            .with_rotation(rotation),
        World,
        bevy::light::NotShadowCaster,
    ));
}

// At most two extra shadow views, even in a large shop.
pub(super) fn budget_daylight_shadows(
    player: Query<&Transform, With<Player>>,
    mut lamps: Query<(Entity, &Transform, &mut SpotLight), With<ShopDaylight>>,
) {
    let Ok(player) = player.single() else { return };
    let mut nearby: Vec<_> = lamps
        .iter()
        .filter_map(|(e, t, _)| {
            let distance = t.translation.distance_squared(player.translation);
            (distance < 225.).then_some((distance, e))
        })
        .collect();
    nearby.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    for (e, _, mut light) in &mut lamps {
        let shadows = nearby.iter().take(2).any(|(_, candidate)| *candidate == e);
        if light.shadows_enabled != shadows {
            light.shadows_enabled = shadows;
        }
    }
}

pub(super) fn counter(c: &mut Commands, a: &AssetServer, pose: Transform) {
    let body = a.add(StandardMaterial {
        base_color: Color::srgb(0.19, 0.31, 0.38),
        ..default()
    });
    let oak = a.add(StandardMaterial {
        base_color: Color::srgb(0.72, 0.47, 0.24),
        ..default()
    });

    block(
        c,
        a,
        pose,
        Vec3::new(0., -0.10, 0.),
        Vec3::new(3.32, 0.85, 1.05),
        &body,
    );
    block(
        c,
        a,
        pose,
        Vec3::new(0., 0.47, 0.),
        Vec3::new(3.40, 0.11, 1.15),
        &oak,
    );
    let face = a.add(StandardMaterial {
        base_color: Color::srgb(0.10, 0.17, 0.16),
        ..default()
    });
    let meter = a.add(StandardMaterial {
        base_color: Color::srgb(0.35, 0.76, 0.61),
        ..default()
    });
    // Bench motor tester: meter display, terminal strip and isolation switch.
    block(
        c,
        a,
        pose,
        Vec3::new(0.99, 0.68, -0.19),
        Vec3::new(0.76, 0.33, 0.46),
        &face,
    );
    block(
        c,
        a,
        pose,
        Vec3::new(0.93, 0.73, 0.046),
        Vec3::new(0.35, 0.11, 0.014),
        &meter,
    );
    block(
        c,
        a,
        pose,
        Vec3::new(1.22, 0.69, 0.055),
        Vec3::new(0.09, 0.09, 0.035),
        &oak,
    );
    for index in 0..4 {
        block(
            c,
            a,
            pose,
            Vec3::new(0.73 + index as f32 * 0.12, 0.57, 0.16),
            Vec3::new(0.06, 0.09, 0.06),
            &meter,
        );
    }
    block(
        c,
        a,
        pose,
        Vec3::new(0., -0.518, 1.33),
        Vec3::new(3.4, 0.014, 1.16),
        &body,
    );
    c.spawn((
        PointLight {
            color: Color::srgb(1., 0.77, 0.52),
            intensity: 24500.,
            range: 6.5,
            ..default()
        },
        Transform::from_translation(pose.transform_point(Vec3::new(0., 2.23, 0.65))),
        World,
    ));
}
