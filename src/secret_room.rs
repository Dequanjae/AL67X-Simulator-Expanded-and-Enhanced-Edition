use super::*;
use rand::seq::IndexedRandom;
use std::collections::{HashSet, VecDeque};

const CARPET: &str = "UI/Backrooms/carpet.webp";
const WALLPAPER: &str = "UI/Backrooms/wallpaper.webp";
const ENTRY_RADIUS: f32 = 1.15;
const REVEAL_TIME: f32 = 8.;
pub(super) const VISIT_SECONDS: f32 = 20.;
const CENTER: Vec2 = Vec2::new(512., 0.);
const CAMERA_OFFSET: Vec3 = Vec3::new(10., 10., 10.);

// Only one dimension supplies collision and enemies at a time. Main arena entities stay put.
pub(super) fn pocket_position(point: Vec2) -> bool {
    point.x > CENTER.x * 0.5
}

pub(super) fn active_position(game: &Game, point: Vec2) -> bool {
    game.backroom.is_some() == pocket_position(point)
}

#[derive(Component)]
pub(super) struct Portal;
#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub(super) struct PortalMaterial {}
impl Material for PortalMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/warp_portal.wgsl".into()
    }
    fn alpha_mode(&self) -> bevy::render::alpha::AlphaMode {
        bevy::render::alpha::AlphaMode::Blend
    }
}

#[derive(Component)]
pub(super) struct Countdown;
#[derive(Component)]
pub(super) struct CountdownText;
#[derive(Component)]
pub(super) struct CountdownFill;

pub(super) fn not_warping(travel: Res<ux::wormhole::Travel>) -> bool {
    travel.pocket_age().is_none()
}

fn spawn_portal(c: &mut Commands, a: &AssetServer, point: Vec2) {
    let base = Vec3::new(point.x, 1.48, point.y);
    c.spawn((
        Portal,
        World,
        Mesh3d(a.add(Circle::new(1.82).mesh().resolution(48).build())),
        MeshMaterial3d(a.add(PortalMaterial {})),
        Transform::from_translation(base)
            .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_4)),
        bevy::light::NotShadowCaster,
    ));
    c.spawn((
        World,
        PortalLight,
        Transform::from_translation(base + Vec3::Y * 0.65),
        PointLight {
            color: Color::srgb(0.61, 0.38, 1.),
            intensity: 58000.,
            range: 11.,
            radius: 0.18,
            shadows_enabled: true,
            ..default()
        },
    ));
}

#[derive(Component)]
pub(super) struct PortalLight;

pub(super) fn update_portal_light(
    time: Res<Time>,
    mut lights: Query<&mut PointLight, With<PortalLight>>,
) {
    let wave = (time.elapsed_secs() * 3.6).sin();
    for mut light in &mut lights {
        light.intensity = 58000. + wave * 9000.;
        light.color = Color::srgb(0.56 + 0.12 * wave, 0.38, 1.);
    }
}

struct Geometry {
    floor: Vec<Vec2>,
    walkable: Vec<Vec2>,
    bounds: Option<(Vec2, Vec2)>,
    arena: Vec2,
    spawn: Vec2,
    spawn_timer: f32,
}

pub(super) struct Visit {
    pub remaining: f32,
    return_point: Vec2,
    main: Geometry,
}

pub(super) fn portal_position(game: &Game, props: &[worldgen::Prop]) -> Vec2 {
    let blockers: Vec<_> = props
        .iter()
        .filter(|p| p.placement == "floor")
        .map(prop_obstacle)
        .collect();
    let Some(origin) = game.floor_tiles.iter().copied().min_by(|a, b| {
        a.distance_squared(game.player_spawn)
            .total_cmp(&b.distance_squared(game.player_spawn))
    }) else {
        return game.player_spawn + Vec2::X * 4.;
    };
    let clear = |a, b| navigation::clear_segment(a, b, 0.5, &blockers);
    if !clear(game.player_spawn, origin) {
        return game.player_spawn;
    }
    let floors: HashSet<_> = game
        .floor_tiles
        .iter()
        .map(|p| ((*p - origin) * 0.5).round().as_ivec2())
        .collect();
    let mut seen = HashSet::from([IVec2::ZERO]);
    let mut queue = VecDeque::from([(IVec2::ZERO, 0)]);
    let mut spots = Vec::new();
    let mut open_spots = Vec::new();
    let mut fallback = origin;
    while let Some((cell, distance)) = queue.pop_front() {
        let point = origin + 2. * cell.as_vec2();
        fallback = point;
        if (5..=11).contains(&distance) && point.distance(game.player_spawn) >= 7. {
            spots.push(point);
            if [IVec2::X, IVec2::Y, IVec2::NEG_X, IVec2::NEG_Y]
                .iter()
                .all(|step| {
                    floors.contains(&(cell + *step)) && clear(point, point + step.as_vec2())
                })
            {
                open_spots.push(point);
            }
        }
        for step in [IVec2::X, IVec2::Y, IVec2::NEG_X, IVec2::NEG_Y] {
            let next = cell + step;
            if floors.contains(&next)
                && clear(point, point + 2. * step.as_vec2())
                && seen.insert(next)
            {
                queue.push_back((next, distance + 1));
            }
        }
    }
    let mut rng = StdRng::seed_from_u64(game.seed ^ 0xBACC_7005);
    if open_spots.is_empty() {
        &spots
    } else {
        &open_spots
    }
    .choose(&mut rng)
    .copied()
    .unwrap_or(fallback)
}

fn stage_tiles() -> Vec<Vec2> {
    // Three offset carpeted halls with wide, open connections.
    (-7_i32..=7)
        .flat_map(|x| {
            (-6_i32..=6).filter_map(move |z| {
                let west = x <= -3 && (-5..=3).contains(&z);
                let east = x >= 3 && (-3..=5).contains(&z);
                let middle = (-2..=2).contains(&x) && (-2..=2).contains(&z);
                (west || east || middle).then_some(CENTER + Vec2::new(2. * x as f32, 2. * z as f32))
            })
        })
        .collect()
}

fn enter(game: &mut Game, return_point: Vec2) {
    let tiles = stage_tiles();
    let bounds = movement::generated_floor_bounds(&tiles).unwrap();
    let main = Geometry {
        walkable: std::mem::replace(&mut game.walkable_points, tiles.clone()),
        floor: std::mem::replace(&mut game.floor_tiles, tiles),
        bounds: game.map_bounds.replace(bounds),
        arena: std::mem::replace(&mut game.arena, bounds.1 - bounds.0),
        spawn: std::mem::replace(&mut game.player_spawn, CENTER),
        spawn_timer: std::mem::replace(&mut game.spawn_timer, 0.35),
    };
    game.backroom_entered = true;
    game.backroom_target = None;
    game.backroom = Some(Visit {
        remaining: VISIT_SECONDS,
        return_point,
        main,
    });
}

fn leave(game: &mut Game) -> Option<Vec2> {
    let Visit {
        main, return_point, ..
    } = game.backroom.take()?;
    game.walkable_points = main.walkable;
    game.floor_tiles = main.floor;
    game.map_bounds = main.bounds;
    game.arena = main.arena;
    game.player_spawn = main.spawn;
    game.spawn_timer = main.spawn_timer;
    Some(return_point)
}

pub(super) fn preload(c: &mut Commands, a: &AssetServer) {
    for path in [CARPET, WALLPAPER] {
        c.spawn((
            TiledTexture {
                image: a.load(path),
                configured: false,
            },
            World,
        ));
    }
}

fn spawn_stage(c: &mut Commands, a: &AssetServer, game: &Game) {
    let floor = a.add(StandardMaterial {
        base_color_texture: Some(a.load(CARPET)),
        base_color: Color::srgb(0.88, 0.78, 0.60),
        uv_transform: Affine2::from_scale(Vec2::splat(2.)),
        perceptual_roughness: 0.95,
        ..default()
    });
    let wallpaper = StandardMaterial {
        base_color_texture: Some(a.load(WALLPAPER)),
        base_color: Color::srgb(0.99, 0.91, 0.66),
        uv_transform: Affine2::from_scale(Vec2::splat(2.)),
        perceptual_roughness: 0.95,
        alpha_mode: bevy::render::alpha::AlphaMode::Blend,
        ..default()
    };
    let wall = a.add(ShaderWallMaterial {
        base: wallpaper,
        extension: WallExtension {
            fade_origin_and_view: Vec4::ZERO,
        },
    });
    let floor_mesh = a.add(Mesh::from(Cuboid::new(2., 0.05, 2.)));
    for (i, tile) in game.floor_tiles.iter().enumerate() {
        c.spawn((
            Mesh3d(floor_mesh.clone()),
            MeshMaterial3d(floor.clone()),
            Transform::from_xyz(tile.x, -0.025, tile.y),
            World,
        ));
        // Fill each hall evenly instead of randomly stacking food on a few tiles.
        if i % 5 != 0 && tile.distance_squared(CENTER) > 2. {
            let offset = Vec2::from_angle(i as f32 * 2.3999632) * 0.47;
            spawn_blob_at(
                c,
                a,
                *tile + offset,
                "sprites/items/blobs/shawarma.webp",
                i as f32,
            );
        }
    }
    let tiles: Vec<_> = game
        .floor_tiles
        .iter()
        .map(|p| (f64::from(p.x), f64::from(p.y)))
        .collect();
    let meshes = [
        a.add(Mesh::from(Cuboid::new(0.2, 3.2, 2.))),
        a.add(Mesh::from(Cuboid::new(2., 3.2, 0.2))),
    ];
    for (x, z, along_x) in code_wall_segments(&tiles) {
        let half = if along_x {
            Vec2::new(1., 0.1)
        } else {
            Vec2::new(0.1, 1.)
        };
        c.spawn((
            Mesh3d(meshes[usize::from(along_x)].clone()),
            MeshMaterial3d(wall.clone()),
            Transform::from_xyz(x, 1.6, z),
            Obstacle {
                center: Vec2::new(x, z),
                half,
            },
            World,
        ));
    }
}

pub(super) fn update(
    mut c: Commands,
    a: Res<AssetServer>,
    time: Res<Time>,
    mut game: ResMut<Game>,
    save: Res<Save>,
    mut audio: ResMut<GameAudio>,
    tracks: Query<(Entity, &MusicTrack)>,
    voices: Query<Entity, With<EnemyAudio>>,
    mut player: Query<
        (&mut Transform, &mut Player, &mut Visibility),
        (Without<Follower>, Without<Camera3d>),
    >,
    mut journey: ux::wormhole::TravelUi,
    mut before_zoom: Local<Option<Transform>>,
    mut followers: Query<(&mut Transform, &mut Follower), (Without<Player>, Without<Camera3d>)>,
    mut camera: Query<
        (
            &mut Transform,
            &mut CameraFollowState,
            &Camera,
            &mut Projection,
        ),
        (With<Camera3d>, Without<Player>, Without<Follower>),
    >,
    mut overlay: Query<&mut Projection, (With<Camera2d>, Without<Camera3d>)>,
    portal_state: (
        Query<Entity, Or<(With<Portal>, With<PortalLight>)>>,
        Res<navigation::Navigation>,
    ),
    entities: Query<
        (Entity, &Transform),
        (
            With<World>,
            Without<ChildOf>,
            Without<Player>,
            Without<Follower>,
            Without<Camera3d>,
        ),
    >,
) {
    if game.ended || game.paused || game.pending_choices {
        return;
    }
    let Ok((mut transform, mut player, mut visibility)) = player.single_mut() else {
        return;
    };
    let (portals, nav) = portal_state;
    let position = transform.translation.xz();
    let focus = transform.translation + Vec3::Y * 0.65;
    let exiting = game.backroom.is_some();
    if let Some(age) = journey.travel.pocket_age() {
        if !journey.travel.pocket_arrival() {
            if let (Some(start), Ok((mut transform, follow, _, mut projection))) =
                (*before_zoom, camera.single_mut())
            {
                let zoom = (age / 0.44).clamp(0., 1.);
                let zoom = zoom * zoom * (3. - 2. * zoom);
                let close = focus + CAMERA_OFFSET;
                let target = Transform::from_translation(close).looking_at(focus, Vec3::Y);
                transform.translation = start.translation.lerp(target.translation, zoom);
                transform.rotation = start.rotation.slerp(target.rotation, zoom);
                let scale = follow.zoom * (1. - zoom * 0.58);
                movement::apply_camera_zoom(&mut projection, scale);
                for mut projection in &mut overlay {
                    movement::apply_camera_zoom(&mut projection, scale);
                }
            }
            return;
        }
        *before_zoom = None;
    } else {
        if journey.travel.active() {
            return;
        }
        if let Some(visit) = game.backroom.as_mut() {
            visit.remaining = (visit.remaining - time.delta_secs()).max(0.);
            if visit.remaining > 0. {
                return;
            }
            spawn_portal(&mut c, &a, position + Vec2::new(0.8, -0.5));
        } else {
            if game.backroom_entered || game.boss || game.time < REVEAL_TIME {
                return;
            }
            let Some(point) = game.backroom_target else {
                return;
            };
            if portals.is_empty() {
                let Some(point) =
                    nav.portal_landing(point, game.player_spawn, &game.walkable_points)
                else {
                    return;
                };
                game.backroom_target = Some(point);
                spawn_portal(&mut c, &a, point);
                return;
            }
            if position.distance_squared(point) > ENTRY_RADIUS * ENTRY_RADIUS {
                return;
            }
        }
        let origin = camera
            .single()
            .ok()
            .and_then(|(transform, _, camera, _)| {
                *before_zoom = Some(*transform);
                camera
                    .world_to_ndc(&GlobalTransform::from(*transform), focus)
                    .map(|p| Vec2::new(0.5 + p.x * 0.5, 0.5 - p.y * 0.5))
            })
            .unwrap_or(Vec2::splat(0.5));
        *visibility = Visibility::Hidden;
        journey.begin_pocket(&mut c, &a, &save, origin, exiting);
        play_sfx(
            &mut c,
            &mut audio,
            if exiting { "warp_exit" } else { "warp_enter" },
            time.elapsed_secs(),
        );
        return;
    }
    for entity in &portals {
        c.entity(entity).try_despawn();
    }
    let destination = if exiting {
        for (entity, tr) in &entities {
            if pocket_position(tr.translation.xz()) {
                c.entity(entity).try_despawn();
            }
        }
        set_music(&mut c, &tracks, &a, &save, "gameplay");
        leave(&mut game).unwrap()
    } else {
        let landing = game.backroom_target.unwrap_or(position);
        enter(&mut game, landing);
        spawn_stage(&mut c, &a, &game);
        set_music(&mut c, &tracks, &a, &save, "backrooms");
        CENTER
    };
    *visibility = Visibility::Inherited;
    for voice in &voices {
        c.entity(voice).try_despawn();
    }
    let target = Vec3::new(destination.x, transform.translation.y, destination.y);
    transform.translation = target;
    player.vel = Vec3::ZERO;
    player.mouse_pending = Vec2::ZERO;
    player.mouse_direction = Vec2::ZERO;
    game.hit_cooldown = game.hit_cooldown.max(1.2);
    for (index, (mut transform, mut follower)) in followers.iter_mut().enumerate() {
        let offset = Vec2::from_angle(index as f32 * 2.3999632) * 0.55;
        transform.translation.x = target.x + offset.x;
        transform.translation.z = target.z + offset.y;
        follower.velocity = Vec2::ZERO;
    }
    if let Ok((mut transform, mut follow, _, mut projection)) = camera.single_mut() {
        follow.base_translation = target + CAMERA_OFFSET;
        *transform =
            Transform::from_translation(follow.base_translation).looking_at(target, Vec3::Y);
        movement::apply_camera_zoom(&mut projection, follow.zoom);
        for mut projection in &mut overlay {
            movement::apply_camera_zoom(&mut projection, follow.zoom);
        }
    }
}

pub(super) fn update_timer(
    mut c: Commands,
    game: Res<Game>,
    roots: Query<Entity, With<Countdown>>,
    mut text: Query<(&mut Text, &mut TextColor), With<CountdownText>>,
    mut bar: Query<(&mut Node, &mut BackgroundColor), With<CountdownFill>>,
) {
    let Some(visit) = &game.backroom else {
        for entity in &roots {
            c.entity(entity).try_despawn();
        }
        return;
    };
    let value = format!("{:02}s", visit.remaining.ceil() as u32);
    let fraction = visit.remaining / VISIT_SECONDS;
    let accent = if visit.remaining <= 5. {
        Color::srgb(1., 0.42, 0.30)
    } else {
        Color::srgb(1., 0.84, 0.39)
    };
    if !roots.is_empty() {
        for (mut text, mut color) in &mut text {
            if text.0 != value {
                text.0.clone_from(&value);
            }
            color.0 = accent;
        }
        for (mut node, mut color) in &mut bar {
            node.width = Val::Percent(fraction * 100.);
            color.0 = accent;
        }
        return;
    }
    c.spawn((
        Countdown,
        Ui,
        DespawnOnExit(Screen::Run),
        GlobalZIndex(30),
        bevy::ui::FocusPolicy::Pass,
        UiTransform::from_translation(bevy::ui::Val2::percent(-50., 0.)),
        BackgroundColor(Color::srgb(0.105, 0.058, 0.16)),
        BorderColor::all(Color::srgb(0.52, 0.34, 0.73)),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(10.),
            left: Val::Percent(50.),
            width: Val::VMin(46.),
            border: UiRect::all(Val::Px(1.)),
            border_radius: BorderRadius::all(Val::Px(10.)),
            align_items: AlignItems::Center,
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(1.),
            padding: UiRect::axes(Val::Px(7.), Val::Px(4.)),
            ..default()
        },
    ))
    .with_children(|root| {
        root.spawn((
            Text::new("BACKROOMS"),
            TextFont::from_font_size(12.),
            TextColor(Color::WHITE),
        ));
        root.spawn((
            CountdownText,
            Text::new(value),
            TextFont::from_font_size(34.),
            TextColor(accent),
        ));
        root.spawn((
            BackgroundColor(Color::srgb(0.23, 0.16, 0.30)),
            Node {
                width: Val::Percent(100.),
                height: Val::Px(6.),
                ..default()
            },
        ))
        .with_child((
            CountdownFill,
            BackgroundColor(accent),
            Node {
                width: Val::Percent(fraction * 100.),
                height: Val::Percent(100.),
                ..default()
            },
        ));
    });
}

pub(super) fn self_check() {
    let mut game = Game::default();
    game.floor_tiles = (0..16).map(|i| Vec2::X * (2. * i as f32)).collect();
    game.walkable_points = game.floor_tiles.clone();
    game.spawn_timer = 4.2;
    let point = portal_position(&game, &[]);
    assert!(point.x >= 10. && point.x <= 22.);
    let main = game.floor_tiles.clone();
    enter(&mut game, point);
    assert!(game.backroom_entered && game.backroom_target.is_none());
    assert_eq!(game.backroom.as_ref().unwrap().remaining, 20.);
    assert!(game.floor_tiles.len() >= 100 && game.floor_tiles.contains(&CENTER));
    assert!(game.floor_tiles.iter().all(|p| active_position(&game, *p)));
    assert!(!active_position(&game, point));
    game.blobs += 5;
    assert_eq!(leave(&mut game), Some(point));
    assert_eq!(game.floor_tiles, main);
    assert_eq!(game.walkable_points, main);
    assert_eq!(game.spawn_timer, 4.2);
    assert_eq!(game.blobs, 5);
    assert!(active_position(&game, point));
    assert_eq!(leave(&mut game), None);
    println!(
        "Backrooms check passed: reachable portal, isolated pocket, timed visit state, single return, loot retained"
    );
}
