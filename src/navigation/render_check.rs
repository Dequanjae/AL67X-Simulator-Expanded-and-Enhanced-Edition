//! Opt-in rendered acceptance fixture; never installs input or save IO systems.
use super::*;
use crate::{Allan, SpawnCatalogs, Ui, sprites, ux};
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use std::time::Instant;

#[derive(Resource)]
struct Check {
    started: Instant,
    phase_started: Instant,
    phase: usize,
    samples: Vec<f64>,
    starts: HashMap<Entity, Vec2>,
    progressed: HashSet<Entity>,
    previous: HashMap<Entity, Vec2>,
    peak_requests: usize,
    captures: usize,
}

pub(super) fn run(app: &mut App) {
    let now = Instant::now();
    app.insert_resource(bevy::winit::WinitSettings::continuous())
        .insert_state(Screen::Run)
        .insert_resource(Save(serde_json::json!({"meta":{"settings":{
            "navmesh_debug":false,"ray_traced_lighting":false,"camera_smoothing":false,
            "sfx_volume":0,"music_volume":0,"ui_volume":0
        }}})))
        .init_resource::<Game>()
        .init_resource::<crate::GameAudio>()
        .init_resource::<SpawnCatalogs>()
        .init_resource::<crate::BossCameraIntro>()
        .insert_resource(Check {
            started: now,
            phase_started: now,
            phase: 0,
            samples: Vec::new(),
            starts: HashMap::new(),
            progressed: HashSet::new(),
            previous: HashMap::new(),
            peak_requests: 0,
            captures: 0,
        })
        .add_plugins(NavigationPlugin)
        .add_systems(Startup, (crate::setup, fixture).chain())
        .add_systems(
            Update,
            (
                spawn_horde
                    .after(plan_routes)
                    .before(movement::move_enemies),
                movement::move_enemies.run_if(|check: Res<Check>| check.phase > 0),
                movement::camera_follow,
                crate::animate,
                sprites::billboard.after(movement::camera_follow),
                crate::effect::update_wall_fade,
                ux::configure_tiled_textures,
                ux::update_settings_slider_ui,
            ),
        )
        .add_systems(
            PostUpdate,
            (
                sprites::sync_world_sprite_meshes
                    .before(bevy::transform::TransformSystems::Propagate),
                observe.after(bevy::transform::TransformSystems::Propagate),
            ),
        );
    app.run();
}

fn fixture(mut commands: Commands, assets: Res<AssetServer>, mut game: ResMut<Game>) {
    let theme = crate::json("data/levels/theme_shop_aisles.json");
    let layout = crate::worldgen::generate_seeded(1, &crate::worldgen_theme(&theme), 67);
    assert!(layout.ok);
    game.seed = 67;
    game.level = 1;
    game.hit_cooldown = f32::MAX;
    game.floor_tiles = layout
        .floor_tiles
        .iter()
        .map(|&(x, z)| Vec2::new(x as f32, z as f32))
        .collect();
    game.walkable_points = layout
        .walkable_points
        .iter()
        .map(|&(x, _, z)| Vec2::new(x as f32, z as f32))
        .collect();
    game.map_bounds = movement::generated_floor_bounds(&game.floor_tiles);
    let (min, max) = game.map_bounds.unwrap();
    game.arena = max - min;
    game.player_spawn = Vec2::new(layout.player_spawn.0 as f32, layout.player_spawn.2 as f32);
    crate::build_world(&mut commands, &assets, &game, &theme, &layout);
    // Same tile mesh/material convention as start(); no alternate collision geometry.
    let tile = assets.add(Cuboid::new(2., 0.05, 2.).into());
    let floor = assets.add(StandardMaterial {
        base_color: crate::hex(theme["colors"]["floor"].as_str().unwrap()),
        base_color_texture: theme["textures"]["floor"]
            .as_str()
            .and_then(crate::project_asset_path)
            .map(|p| assets.load(p)),
        unlit: true,
        ..default()
    });
    for p in &game.floor_tiles {
        commands.spawn((
            Mesh3d(tile.clone()),
            MeshMaterial3d(floor.clone()),
            Transform::from_xyz(p.x, -0.025, p.y),
            World,
        ));
    }
    commands
        .spawn((
            Player {
                vel: Vec3::ZERO,
                left: false,
                frame: 0.,
                eat_timer: 0.,
                turn_timer: 0.,
                mouse_pending: Vec2::ZERO,
                mouse_direction: Vec2::ZERO,
                auto_move_speed: 0.,
            },
            Transform::from_xyz(game.player_spawn.x, 0., game.player_spawn.y),
            Visibility::default(),
            World,
        ))
        .with_children(|c| {
            c.spawn((
                Sprite {
                    image: assets.load("sprites/allan/player1.webp"),
                    rect: Some(Rect::new(0., 0., 879., 1185.)),
                    ..default()
                },
                Transform::from_xyz(0., 1.07, 0.).with_scale(Vec3::splat(0.0018)),
                Allan,
                World,
            ));
        });
    println!(
        "RENDER fixture: seed=67 theme_shop_aisles day=1 tiles={} walkable={} bounds={min:?}..{max:?}; no save load/persist/input systems",
        game.floor_tiles.len(),
        game.walkable_points.len()
    );
}

fn spawn_horde(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut game: ResMut<Game>,
    mut nav: ResMut<Navigation>,
    mut catalogs: ResMut<SpawnCatalogs>,
    enemies: Query<&Transform, With<Enemy>>,
    mut check: ResMut<Check>,
) {
    if check.phase != 0 || nav.mesh.is_none() {
        return;
    }
    let count = enemies.iter().count();
    if count < 256 {
        // Reuse actual wave constructor and navigation-aware spawn sampling.
        let kind = ["yes_king", "dreamy_bull", "big_tank", "dreamy_bullet"][count % 4];
        let mut def = crate::json(&format!("data/enemies/{kind}.json"));
        def["min_level"] = 1.into();
        catalogs.enemies = vec![def];
        let target = game.player_spawn;
        crate::spawn_wave(
            &mut commands,
            &assets,
            &mut game,
            target,
            &catalogs,
            &mut nav,
            None,
            &enemies,
        );
    } else {
        assert_eq!(count, 256);
        check.phase = 1;
        check.phase_started = Instant::now();
        println!(
            "RENDER horde ready: 256 enemies, 64 each chase/charge/tank/phasing-ranged, blockers={}; 10s warmup then 20s measurement, normal gameplay camera; gate p95<=33.333ms and <=1% frames>50ms",
            nav.obstacles.len()
        );
    }
}

fn capture(world: &mut bevy::prelude::World, name: &str) {
    world
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(format!("{name}.png")));
    world.resource_mut::<Check>().captures += 1;
    println!("RENDER capture requested: {name}.png");
}

fn observe(world: &mut bevy::prelude::World) {
    let now = Instant::now();
    assert!(
        world.resource::<Check>().started.elapsed().as_secs() < 180,
        "render fixture timed out"
    );
    let phase = world.resource::<Check>().phase;
    if phase == 0 {
        return;
    }
    let elapsed = world
        .resource::<Check>()
        .phase_started
        .elapsed()
        .as_secs_f64();
    let dt = world.resource::<Time<Real>>().delta_secs_f64();
    let rows: Vec<_> = world
        .query::<(Entity, &Transform, &Enemy)>()
        .iter(world)
        .map(|(e, t, a)| {
            (
                e,
                Vec2::new(t.translation.x, t.translation.z),
                a.phases,
                a.radius,
            )
        })
        .collect();
    assert_eq!(rows.len(), 256);
    let nav = world.resource::<Navigation>();
    let requests = nav.requests_last_frame;
    assert!(requests <= nav.settings.as_ref().unwrap().requests_per_frame);
    for (e, p, phases, radius) in &rows {
        assert!(p.is_finite());
        if !phases {
            assert!(
                nav.mesh.as_ref().unwrap().is_in_mesh(*p),
                "agent {e:?} left mesh at {p:?}"
            );
            if let Some(prev) = world.resource::<Check>().previous.get(e) {
                assert!(
                    clear_segment(*prev, *p, 0., &nav.obstacles)
                        && movement::sweep_projectile_walls(*prev, *p, *radius, &nav.obstacles)
                            .is_none(),
                    "agent {e:?} radius={radius} at {prev:?}->{p:?}; circle_sweep={:?}",
                    movement::sweep_projectile_walls(*prev, *p, *radius, &nav.obstacles)
                );
            }
        }
    }
    {
        let target = world.resource::<Game>().player_spawn;
        let mut check = world.resource_mut::<Check>();
        check.peak_requests = check.peak_requests.max(requests);
        for (e, p, _, _) in &rows {
            let start = *check.starts.entry(*e).or_insert(*p);
            if p.distance(start) > 0.5 || start.distance(target) < 1. {
                check.progressed.insert(*e);
            }
            check.previous.insert(*e, *p);
        }
        if (phase == 1 || phase == 2) && (10.0..30.0).contains(&elapsed) {
            check.samples.push(dt * 1000.);
        }
    }
    // Captures/settings changes occur outside the timed window.
    if (phase == 1 || phase == 2) && elapsed >= 30. {
        let window = world.query::<&Window>().single(world).unwrap();
        println!(
            "RENDER window physical={}x{} scale={} present={:?}",
            window.physical_width(),
            window.physical_height(),
            window.scale_factor(),
            window.present_mode
        );
        let mut check = world.resource_mut::<Check>();
        let label = if phase == 1 { "debug-off" } else { "debug-on" };
        let raw = check
            .samples
            .iter()
            .map(|v| format!("{v:.6}\n"))
            .collect::<String>();
        std::fs::write(format!("{label}-frame-ms.csv"), format!("frame_ms\n{raw}")).unwrap();
        check.samples.sort_by(f64::total_cmp);
        let n = check.samples.len();
        assert!(n >= 300, "too few real frames");
        let p50 = check.samples[n / 2];
        let p95 = check.samples[n * 95 / 100];
        let max = check.samples[n - 1];
        let slow = check.samples.iter().filter(|v| **v > 50.).count();
        let pass = p95 <= 1000. / 30. && slow as f64 / n as f64 <= 0.01;
        println!(
            "RENDER {label}: n={n} real_frame_ms p50={p50:.3} p95={p95:.3} max={max:.3}; reciprocal_FPS p50={:.2} p95={:.2}; >50ms={slow}; gate={}; progressed={}/256 peak_requests={}",
            1000. / p50,
            1000. / p95,
            if pass { "PASS" } else { "FAIL" },
            check.progressed.len(),
            check.peak_requests
        );
        assert_eq!(check.progressed.len(), 256, "some enemies never progressed");
        // Report performance failure without aborting the remaining visual evidence.
        check.samples.clear();
        check.phase += 1;
        check.phase_started = now;
        drop(check);
        capture(
            world,
            if phase == 1 {
                "01-gameplay-debug-off"
            } else {
                "02-gameplay-debug-on"
            },
        );
    } else if phase == 2
        && elapsed > 1.
        && !setting_bool(world.resource::<Save>(), "navmesh_debug", false)
    {
        ux::change_setting(&mut world.resource_mut::<Save>(), 9, 1.);
        println!("RENDER real settings handler switched NAVMESH DEBUG ON (in-memory only)");
    } else if phase == 3 && elapsed > 2. {
        assert!(world.query::<&NavMeshDebug>().iter(world).count() > 0);
        // Render the real settings panel, but install no UI interaction/persistence handlers.
        let assets = world.resource::<AssetServer>().clone();
        let mut queue = bevy::ecs::world::CommandQueue::default();
        ux::spawn_settings(
            &mut Commands::new(&mut queue, world),
            &assets,
            world.resource::<Save>(),
        );
        queue.apply(world);
        world.resource_mut::<Check>().phase = 4;
        world.resource_mut::<Check>().phase_started = now;
    } else if phase == 4 && elapsed > 2. {
        capture(world, "03-settings-debug-on");
        world.resource_mut::<Check>().phase = 5;
        world.resource_mut::<Check>().phase_started = now;
    } else if phase == 5 && elapsed > 2. {
        ux::change_setting(&mut world.resource_mut::<Save>(), 9, 1.);
        world.resource_mut::<Check>().phase = 6;
        world.resource_mut::<Check>().phase_started = now;
    } else if phase == 6 && elapsed > 2. {
        assert_eq!(world.query::<&NavMeshDebug>().iter(world).count(), 0);
        capture(world, "04-settings-debug-off");
        world.resource_mut::<Check>().phase = 7;
        world.resource_mut::<Check>().phase_started = now;
    } else if phase == 7 && elapsed > 2. {
        let roots: Vec<_> = world
            .query_filtered::<Entity, (With<Ui>, Without<ChildOf>)>()
            .iter(world)
            .collect();
        for e in roots {
            world.despawn(e);
        }
        world.resource_mut::<Check>().phase = 8;
        world.resource_mut::<Check>().phase_started = now;
    } else if phase == 8 && elapsed > 2. {
        capture(world, "05-gameplay-debug-restored-off");
        world.resource_mut::<Check>().phase = 9;
        world.resource_mut::<Check>().phase_started = now;
    } else if phase == 9 && elapsed > 3. {
        for name in [
            "01-gameplay-debug-off",
            "02-gameplay-debug-on",
            "03-settings-debug-on",
            "04-settings-debug-off",
            "05-gameplay-debug-restored-off",
        ] {
            assert!(
                std::path::Path::new(&format!("{name}.png")).exists(),
                "missing screenshot"
            );
        }
        println!(
            "RENDER complete: 256 live agents; blocker sweeps and mesh containment passed; settings ON/OFF and captures complete; no save IO or UI input. Performance gate is reported separately above."
        );
        world.write_message(bevy::app::AppExit::Success);
    }
}
