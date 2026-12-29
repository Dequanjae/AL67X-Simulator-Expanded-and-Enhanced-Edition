//! Runtime XZ navigation. Obstacle.center/half are authoritative world coordinates.
use super::{
    Enemy, Game, Obstacle, Player, Save, Screen, World, movement, secret_room, setting_bool,
};
use bevy::{
    asset::{AssetLoader, LoadContext, io::Reader},
    prelude::*,
};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use vleue_navigator::prelude::*;

#[derive(Asset, TypePath, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NavigationSettings {
    pub agent_radius: f32,
    pub boss_radius: f32,
    pub clearance_skin: f32,
    pub repath_seconds: f32,
    pub target_repath_distance: f32,
    pub requests_per_frame: usize,
    pub waypoint_radius: f32,
    pub separation_radius: f32,
    pub separation_strength: f32,
    pub separation_neighbors: u32,
    pub ranged_distance_ratio: f32,
    pub ranged_tolerance: f32,
    pub ranged_samples: usize,
    pub recovery_distance: f32,
    pub mesh_build_timeout: f32,
}
impl NavigationSettings {
    fn validate(&self) -> Result<(), std::io::Error> {
        let positive = [
            self.agent_radius,
            self.boss_radius,
            self.clearance_skin,
            self.repath_seconds,
            self.target_repath_distance,
            self.waypoint_radius,
            self.separation_radius,
            self.ranged_distance_ratio,
            self.ranged_tolerance,
            self.recovery_distance,
            self.mesh_build_timeout,
        ];
        if positive.iter().any(|v| !v.is_finite() || *v <= 0.)
            || !(0.0..=1.0).contains(&self.separation_strength)
            || self.boss_radius > self.agent_radius
            || self.ranged_distance_ratio + self.ranged_tolerance >= 1.
            || !(1..=128).contains(&self.requests_per_frame)
            || !(1..=128).contains(&self.separation_neighbors)
            || !(4..=64).contains(&self.ranged_samples)
            || self.waypoint_radius >= self.clearance_skin * 2.
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid navigation balance values",
            ));
        }
        Ok(())
    }
}
#[derive(Default, TypePath)]
struct SettingsLoader;
impl AssetLoader for SettingsLoader {
    type Asset = NavigationSettings;
    type Settings = ();
    type Error = std::io::Error;
    async fn load(
        &self,
        reader: &mut dyn Reader,
        _: &(),
        _: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let settings: NavigationSettings = serde_json::from_slice(&bytes)?;
        settings.validate()?;
        Ok(settings)
    }
    fn extensions(&self) -> &[&str] {
        &["json"]
    }
}

mod render_check;
pub fn render_check(app: &mut App) {
    render_check::run(app);
}

pub struct NavigationPlugin;

#[derive(Component)]
struct DynamicNavObstacle;

/// Runs the real plugin and movement system without a renderer, input or save IO.
/// Kept outside #[cfg(test)] because the legacy binary test target is already broken.
pub fn self_check() {
    use bevy::{asset::io::AssetSourceBuilder, state::app::StatesPlugin, time::TimeUpdateStrategy};
    use std::time::{Duration, Instant};
    let mut app = App::new();
    app.register_asset_source(
        "balance",
        AssetSourceBuilder::platform_default(
            &std::env::current_dir()
                .expect("working directory")
                .join("data/balance")
                .to_string_lossy(),
            None,
        ),
    );
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        TransformPlugin,
        StatesPlugin,
        bevy::gizmos::GizmoPlugin,
    ))
    .insert_state(Screen::Run)
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
        1. / 60.,
    )))
    .insert_resource(Save(serde_json::json!({})))
    .insert_resource(Game {
        arena: Vec2::splat(24.),
        hit_cooldown: f32::MAX,
        ..default()
    })
    .init_resource::<super::GameAudio>()
    .init_asset::<Mesh>()
    .init_asset::<StandardMaterial>()
    .add_plugins(NavigationPlugin)
    .add_systems(Update, (movement::move_enemies, movement::move_followers));
    let player = app
        .world_mut()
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
            Transform::from_xyz(6., 0., 0.),
        ))
        .id();
    let wall = app
        .world_mut()
        .spawn((
            Obstacle {
                center: Vec2::ZERO,
                half: Vec2::new(0.05, 3.),
            },
            Transform::default(),
        ))
        .id();
    fn actor(app: &mut App, pos: Vec2, kind: &str) -> Entity {
        let def = super::json(&format!("data/enemies/{kind}.json"));
        app.world_mut()
            .spawn((
                Enemy {
                    id: kind.into(),
                    hp: 100.,
                    speed: 3.,
                    damage: 1,
                    velocity: Vec2::ZERO,
                    radius: def["radius"].as_f64().unwrap() as f32,
                    xp: 0.,
                    phases: def["phases"].as_bool().unwrap_or(false),
                    damage_taken_mult: 1.,
                    charge: super::charge_state(&def),
                    ranged: super::ranged_state(&def),
                    split_on_death: false,
                    sprite: default(),
                    hit_flash_timer: 0.,
                    pathing: super::enemy_pathing_from_seed(1),
                },
                Transform::from_xyz(pos.x, 0., pos.y),
                Sprite::default(),
            ))
            .id()
    }
    fn wait_mesh(app: &mut App) {
        let start = Instant::now();
        loop {
            app.update();
            if app.world().resource::<Navigation>().mesh.is_some() {
                return;
            }
            assert!(
                start.elapsed().as_secs() < 20,
                "navmesh/asset did not build"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    fn position(app: &App, entity: Entity) -> Vec2 {
        let tr = app.world().get::<Transform>(entity).unwrap();
        Vec2::new(tr.translation.x, tr.translation.z)
    }
    wait_mesh(&mut app);
    let follower = app
        .world_mut()
        .spawn((
            super::Follower {
                velocity: Vec2::ZERO,
                panic_timer: 0.,
                dying_timer: 0.,
                spit_timer: 0.,
            },
            Transform::from_xyz(-6., 0., 0.),
            Sprite::default(),
        ))
        .id();
    for _ in 0..420 {
        app.update();
        let p = position(&app, follower);
        assert!(
            movement::obstacle_normal(p, Vec2::ZERO, Vec2::new(0.05, 3.), 0.15).is_none(),
            "follower crossed blocker at {p:?}"
        );
        if p.distance(Vec2::new(6., 0.)) < 1.7 {
            break;
        }
    }
    assert!(
        position(&app, follower).distance(Vec2::new(6., 0.)) < 1.7,
        "follower stuck at {:?}",
        position(&app, follower)
    );
    app.world_mut().despawn(follower);
    println!("PASS runtime blob follower takes a wall detour");
    for kind in ["yes_king", "dreamy_bull", "big_tank"] {
        let enemy = actor(&mut app, Vec2::new(-6., 0.), kind);
        let radius = app.world().get::<Enemy>(enemy).unwrap().radius;
        for _ in 0..900 {
            app.update();
            let p = position(&app, enemy);
            assert!(
                movement::obstacle_normal(p, Vec2::ZERO, Vec2::new(0.05, 3.), radius).is_none(),
                "{kind} crossed wall at {p:?}"
            );
            if p.distance(Vec2::new(6., 0.)) < 0.2 {
                break;
            }
        }
        let p = position(&app, enemy);
        assert!(p.distance(Vec2::new(6., 0.)) < 0.2, "{kind} stuck at {p:?}");
        app.world_mut().despawn(enemy);
        println!("PASS runtime {kind} wall detour");
    }
    app.world_mut()
        .get_mut::<Transform>(player)
        .unwrap()
        .translation
        .x = -0.55;
    let chaser = actor(&mut app, Vec2::new(4., 0.), "yes_king");
    for _ in 0..420 {
        app.update();
    }
    assert!(
        position(&app, chaser).x < -0.7,
        "chaser stranded by player hugging far side of wall"
    );
    app.world_mut().despawn(chaser);
    println!("PASS runtime enemy detours to player outside clearance on far side of wall");
    app.world_mut()
        .get_mut::<Transform>(player)
        .unwrap()
        .translation
        .x = 11.5;
    let edge_chaser = actor(&mut app, Vec2::new(5., 0.), "yes_king");
    for _ in 0..300 {
        app.update();
    }
    assert!(
        position(&app, edge_chaser).x > 10.,
        "player outside agent clearance stranded chaser"
    );
    app.world_mut().despawn(edge_chaser);
    app.world_mut()
        .get_mut::<Transform>(player)
        .unwrap()
        .translation
        .x = 6.;
    println!("PASS player near boundary remains approachable");
    let enemy = actor(&mut app, Vec2::new(-6., 0.), "yes_king");
    let revision = app.world().resource::<Navigation>().revision;
    app.world_mut().get_mut::<Obstacle>(wall).unwrap().half.y = 12.;
    app.update();
    assert!(app.world().resource::<Navigation>().revision > revision);
    assert!(
        app.world().resource::<Navigation>().mesh.is_none(),
        "stale mesh usable during rebuild"
    );
    wait_mesh(&mut app);
    for _ in 0..60 {
        app.update();
    }
    assert!(position(&app, enemy).x < -5., "crossed disconnected wall");
    app.world_mut().despawn(wall);
    app.update();
    wait_mesh(&mut app);
    assert!(
        app.world()
            .resource::<Navigation>()
            .mesh
            .as_ref()
            .unwrap()
            .path(Vec2::new(-6., 0.), Vec2::new(6., 0.))
            .is_some()
    );
    app.world_mut().despawn(enemy);
    println!("PASS runtime wall change/removal, invalidation and reconnect");
    // Generated floor excludes the void between disconnected tiles.
    app.world_mut().resource_mut::<Game>().floor_tiles =
        vec![Vec2::new(-4., 0.), Vec2::new(4., 0.)];
    app.update();
    wait_mesh(&mut app);
    assert!(
        app.world()
            .resource::<Navigation>()
            .mesh
            .as_ref()
            .unwrap()
            .path(Vec2::new(-4., 0.), Vec2::new(4., 0.))
            .is_none()
    );
    app.world_mut()
        .get_mut::<Transform>(player)
        .unwrap()
        .translation
        .x = 4.;
    let follower = app
        .world_mut()
        .spawn((
            super::Follower {
                velocity: Vec2::ZERO,
                panic_timer: 0.,
                dying_timer: 0.,
                spit_timer: 0.,
            },
            Transform::from_xyz(-4., 0., 0.),
            Sprite::default(),
        ))
        .id();
    for _ in 0..60 {
        app.update();
        assert!(
            position(&app, follower).x < -3.,
            "follower left its floor tile"
        );
    }
    {
        let mut blob = app
            .world_mut()
            .get_mut::<super::Follower>(follower)
            .unwrap();
        blob.velocity = Vec2::X * 8.;
        blob.panic_timer = 0.6;
    }
    for _ in 0..40 {
        app.update();
        assert!(
            position(&app, follower).x <= -3.35,
            "panicked follower crossed floor edge at {:?}",
            position(&app, follower)
        );
    }
    app.world_mut().resource_mut::<Game>().floor_tiles =
        (-2..=2).map(|x| Vec2::new(x as f32 * 2., 0.)).collect();
    app.update();
    wait_mesh(&mut app);
    assert!(
        app.world()
            .resource::<Navigation>()
            .mesh
            .as_ref()
            .unwrap()
            .path(Vec2::new(-4., 0.), Vec2::new(4., 0.))
            .is_some()
    );
    for _ in 0..180 {
        app.update();
    }
    assert!(
        position(&app, follower).x > 2.,
        "same follower did not resume on added passage"
    );
    app.world_mut().despawn(follower);
    println!("PASS runtime follower stays off void and resumes after reconnect");
    app.world_mut().resource_mut::<Game>().floor_tiles.clear();
    let wall = app
        .world_mut()
        .spawn((
            Obstacle {
                center: Vec2::ZERO,
                half: Vec2::new(0.05, 3.),
            },
            Transform::default(),
        ))
        .id();
    app.update();
    wait_mesh(&mut app);
    println!("PASS runtime generated floor isolation and added passage");
    let phase = actor(&mut app, Vec2::new(-1., 0.), "dreamy_bullet");
    app.world_mut()
        .get_mut::<Transform>(player)
        .unwrap()
        .translation
        .x = 10.;
    for _ in 0..90 {
        app.update();
        let p = position(&app, phase);
        assert!(
            movement::obstacle_normal(p, Vec2::ZERO, Vec2::new(0.05, 3.), 0.45).is_none(),
            "Dreamy Bullet entered the solid wall at {p:?}"
        );
    }
    assert!(
        position(&app, phase).y.abs() > 3.,
        "Dreamy Bullet did not move around wall"
    );
    assert!(
        app.world()
            .resource::<Navigation>()
            .routes
            .contains_key(&phase)
    );
    app.world_mut().despawn(phase);
    app.world_mut()
        .get_mut::<Transform>(player)
        .unwrap()
        .translation
        .x = 6.;
    let ranged = actor(&mut app, Vec2::new(-6., 0.), "dreamy_bullet");

    for _ in 0..900 {
        app.update();
    }
    let p = position(&app, ranged);
    assert!(
        (p.distance(Vec2::new(6., 0.)) - 7.5).abs() < 1.3,
        "ranged distance wrong: {p:?}"
    );
    assert!(
        clear_segment(
            p,
            Vec2::new(6., 0.),
            0.,
            &app.world().resource::<Navigation>().obstacles
        ),
        "ranged has no firing line"
    );
    app.world_mut().despawn(ranged);
    println!("PASS runtime Dreamy Bullet respects walls and finds a ranged firing position");
    assert!(!clear_segment(
        Vec2::new(-4., 0.),
        Vec2::new(4., 0.),
        0.,
        &[Obstacle {
            center: Vec2::ZERO,
            half: Vec2::new(0.001, 3.)
        }]
    ));
    let mut actors = Vec::new();
    for i in 0..256 {
        actors.push(actor(
            &mut app,
            Vec2::new(-10. + (i % 16) as f32 * 0.45, -8. + (i / 16) as f32),
            "yes_king",
        ));
    }
    // Failed goal projection must consume the planning budget too.
    app.world_mut()
        .get_mut::<Transform>(player)
        .unwrap()
        .translation
        .x = 100.;
    app.update();
    let nav = app.world().resource::<Navigation>();
    assert!(
        nav.routes.len() <= nav.settings.as_ref().unwrap().requests_per_frame,
        "unreachable goals bypassed planning budget: {} routes",
        nav.routes.len()
    );
    app.world_mut()
        .get_mut::<Transform>(player)
        .unwrap()
        .translation
        .x = 6.;
    app.world_mut().resource_mut::<Navigation>().routes.clear();
    println!("PASS unreachable-goal planning budget");
    let mut costs = Vec::new();
    let mut peak_requests = 0;
    for _ in 0..600 {
        let start = Instant::now();
        app.update();
        costs.push(start.elapsed().as_secs_f64() * 1000.);
        let nav = app.world().resource::<Navigation>();
        peak_requests = peak_requests.max(nav.requests_last_frame);
        assert!(nav.requests_last_frame <= nav.settings.as_ref().unwrap().requests_per_frame);
        for entity in &actors {
            assert!(position(&app, *entity).is_finite());
        }
    }
    costs.sort_by(f64::total_cmp);
    println!(
        "PASS 256-agent headless ECS/movement: p50={:.3}ms p95={:.3}ms max={:.3}ms peak_path_queries={peak_requests}; NOT rendered FPS",
        costs[300], costs[570], costs[599]
    );
    app.world_mut().despawn(wall);
    for entity in actors {
        app.world_mut().despawn(entity);
    }
    // Exercise the actual generator and collider constructor, not copied prop math.
    app.init_asset::<Image>()
        .init_asset::<Scene>()
        .init_asset::<super::ShaderWallMaterial>();
    let theme = super::json("data/levels/theme_shop_aisles.json");
    let layout = super::worldgen::generate_seeded(1, &super::worldgen_theme(&theme), 67);
    assert!(layout.ok && !layout.floor_tiles.is_empty());
    let mut game = Game {
        hit_cooldown: f32::MAX,
        floor_tiles: layout
            .floor_tiles
            .iter()
            .map(|(x, z)| Vec2::new(*x as f32, *z as f32))
            .collect(),
        walkable_points: layout
            .walkable_points
            .iter()
            .map(|(x, _, z)| Vec2::new(*x as f32, *z as f32))
            .collect(),
        ..default()
    };
    game.map_bounds = movement::generated_floor_bounds(&game.floor_tiles);
    let (min, max) = game.map_bounds.unwrap();
    game.arena = max - min;
    let target = Vec2::new(layout.player_spawn.0 as f32, layout.player_spawn.2 as f32);
    app.world_mut()
        .get_mut::<Transform>(player)
        .unwrap()
        .translation = Vec3::new(target.x, 0., target.y);
    let assets = app.world().resource::<AssetServer>().clone();
    let mut queue = bevy::ecs::world::CommandQueue::default();
    super::build_world(
        &mut Commands::new(&mut queue, app.world()),
        &assets,
        &game,
        &theme,
        &layout,
    );
    queue.apply(app.world_mut());
    let walkable = game.walkable_points.clone();
    app.insert_resource(game);
    app.update();
    wait_mesh(&mut app);
    let nav = app.world().resource::<Navigation>();
    let mesh = nav.mesh.as_ref().unwrap();
    assert!(
        mesh.is_in_mesh(target),
        "generated player spawn outside navmesh"
    );
    let reachable: Vec<_> = walkable
        .iter()
        .copied()
        .filter(|p| mesh.is_in_mesh(*p) && mesh.path(*p, target).is_some())
        .collect();
    assert!(
        reachable.len() >= 256,
        "generated floor has too few connected navigation cells"
    );
    println!(
        "PASS actual worldgen/build_world: {} tiles, {} blockers, {}/{} connected walkable samples",
        layout.floor_tiles.len(),
        nav.obstacles.len(),
        reachable.len(),
        walkable.len()
    );
    let (prop, from, to) = layout
        .props
        .iter()
        .filter(|prop| {
            prop.role != "wall" && prop.placement != "on_wall" && prop.shape != "daylight_window"
        })
        .map(super::prop_obstacle)
        .find_map(|prop| {
            let nearby: Vec<_> = reachable
                .iter()
                .copied()
                .filter(|p| p.distance_squared(prop.center) < 100.)
                .collect();
            nearby.iter().find_map(|&from| {
                nearby.iter().find_map(|&to| {
                    (!clear_segment(from, to, 0., &[prop])
                        && from.distance(to) > 3.
                        && mesh.path(from, to).is_some_and(|path| path.length < 12.))
                    .then_some((prop, from, to))
                })
            })
        })
        .expect("generated fixture needs a furnished prop with a short detour");
    let follower = app
        .world_mut()
        .spawn((
            super::Follower {
                velocity: Vec2::ZERO,
                panic_timer: 0.,
                dying_timer: 0.,
                spit_timer: 0.,
            },
            Transform::from_xyz(from.x, 0., from.y),
            Sprite::default(),
        ))
        .id();
    let enemy = actor(&mut app, from, "yes_king");
    app.world_mut()
        .get_mut::<Transform>(player)
        .unwrap()
        .translation = Vec3::new(to.x, 0., to.y);
    for _ in 0..320 {
        app.update();
        for (id, radius) in [(follower, 0.35), (enemy, 0.5)] {
            let p = position(&app, id);
            assert!(
                movement::obstacle_normal(p, prop.center, prop.half, radius).is_none(),
                "agent {id:?} entered generated prop at {p:?}"
            );
        }
    }
    assert!(
        position(&app, follower).distance(to) < 1.6 && position(&app, enemy).distance(to) < 1.6,
        "agents failed to detour around generated rack: follower {:?}, enemy {:?}, target {to:?}",
        position(&app, follower),
        position(&app, enemy)
    );
    app.world_mut().despawn(follower);
    app.world_mut().despawn(enemy);
    app.world_mut()
        .get_mut::<Transform>(player)
        .unwrap()
        .translation = Vec3::new(target.x, 0., target.y);
    println!("PASS enemy and Blob take a collision-free detour around generated furniture");
    let mut spawn_points = walkable.clone();
    let mut rng = <rand::rngs::StdRng as rand::SeedableRng>::seed_from_u64(67);
    let mut starts = Vec::new();
    for _ in 0..512 {
        app.update();
        let mut nav = app.world_mut().resource_mut::<Navigation>();
        if let Some(start) =
            super::sample_enemy_spawn(&mut spawn_points, &walkable, &mut rng, |point| {
                nav.can_spawn(point, target)
            })
        {
            starts.push(start);
        }
        assert!(nav.requests_last_frame <= nav.settings.as_ref().unwrap().requests_per_frame);
        if starts.len() == 256 {
            break;
        }
    }
    assert_eq!(starts.len(), 256, "valid spawn sampling exhausted");
    let actors: Vec<_> = starts
        .into_iter()
        .map(|start| (actor(&mut app, start, "yes_king"), start))
        .collect();
    let mut costs = Vec::new();
    for _ in 0..600 {
        let start = Instant::now();
        app.update();
        costs.push(start.elapsed().as_secs_f64() * 1000.);
        let nav = app.world().resource::<Navigation>();
        assert!(nav.requests_last_frame <= nav.settings.as_ref().unwrap().requests_per_frame);
        for (entity, _) in &actors {
            assert!(
                nav.mesh
                    .as_ref()
                    .unwrap()
                    .is_in_mesh(position(&app, *entity))
            );
        }
    }
    let progressed = actors
        .iter()
        .filter(|(e, start)| {
            position(&app, *e).distance(*start) > 0.5 || start.distance(target) < 1.
        })
        .count();

    assert!(
        progressed == 256,
        "generated horde stuck: only {progressed}/256 moved"
    );
    costs.sort_by(f64::total_cmp);
    println!(
        "PASS actual generated 256-agent movement: {progressed}/256 progressed; p50={:.3}ms p95={:.3}ms max={:.3}ms; NOT rendered FPS",
        costs[300], costs[570], costs[599]
    );
    // Debug settings are changed only in this in-memory Save resource.
    app.world_mut().resource_mut::<Save>().0 =
        serde_json::json!({"meta":{"settings":{"navmesh_debug":true}}});
    app.update();
    let mesh_entity = app.world().resource::<Navigation>().mesh_entity.unwrap();
    assert!(app.world().get::<NavMeshDebug>(mesh_entity).is_some());
    app.world_mut().resource_mut::<Save>().0["meta"]["settings"]["navmesh_debug"] = false.into();
    app.update();
    assert!(app.world().get::<NavMeshDebug>(mesh_entity).is_none());
    println!("PASS in-memory debug toggle attaches/removes gizmos (not visual verification)");
    println!("Navigation runtime checks passed; no save load/persist or UI input invoked.");
}

impl Plugin for NavigationPlugin {
    fn build(&self, app: &mut App) {
        app.init_asset::<NavigationSettings>()
            .init_asset_loader::<SettingsLoader>()
            .add_plugins((
                VleueNavigatorPlugin,
                NavmeshUpdaterPlugin::<Obstacle, DynamicNavObstacle>::default(),
            ))
            .init_resource::<Navigation>()
            .add_systems(Startup, load_settings)
            .add_systems(
                Update,
                (
                    sync_geometry.after(secret_room::update).before(super::tick),
                    plan_routes.after(super::tick),
                )
                    .chain()
                    .after(movement::move_player)
                    .before(movement::move_enemies)
                    .before(movement::move_followers)
                    .run_if(in_state(Screen::Run)),
            )
            .add_systems(OnExit(Screen::Run), reset)
            .add_systems(Update, draw_debug.run_if(in_state(Screen::Run)));
    }
}

#[derive(Default)]
struct Route {
    points: Vec<Vec2>,
    next: usize,
    target: Vec2,
    age: f32,
    recovery: Option<Vec2>,
}
struct ParkedArena {
    entity: Entity,
    floor: Vec<Vec2>,
    arena: Vec2,
    obstacles: Vec<Obstacle>,
    mesh: Option<NavMesh>,
}

#[derive(Resource, Default)]
pub struct Navigation {
    handle: Handle<NavigationSettings>,
    pub settings: Option<NavigationSettings>,
    arena: Vec2,
    floor: Vec<Vec2>,
    pub obstacles: Vec<Obstacle>,
    mesh_entity: Option<Entity>,
    pocket: bool,
    parked_arena: Option<ParkedArena>,
    mesh: Option<NavMesh>,
    routes: HashMap<Entity, Route>,
    cursor: usize,
    pub requests_last_frame: usize,
    pub revision: u64,
}
fn load_settings(server: Res<AssetServer>, mut nav: ResMut<Navigation>) {
    nav.handle = server.load("balance://navigation.json");
}
fn reset(mut commands: Commands, mut nav: ResMut<Navigation>) {
    if let Some(entity) = nav.mesh_entity.take() {
        commands.entity(entity).try_despawn();
    }
    if let Some(parked) = nav.parked_arena.take() {
        commands.entity(parked.entity).try_despawn();
    }
    let handle = nav.handle.clone();
    *nav = Navigation {
        handle,
        ..default()
    };
}

fn rectangle(min: Vec2, max: Vec2) -> Vec<Vec2> {
    vec![min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)]
}
impl ObstacleSource for Obstacle {
    fn get_polygons(&self, _: &GlobalTransform, _: &Transform, _: (Dir3, f32)) -> Vec<Vec<Vec2>> {
        // Deliberately do not apply the render transform a second time.
        vec![rectangle(self.center - self.half, self.center + self.half)]
    }
}

fn floor_triangulation(arena: Vec2, floor: &[Vec2]) -> Triangulation {
    let (min, max) = movement::generated_floor_bounds(floor).unwrap_or((-arena * 0.5, arena * 0.5));
    let mut fixed = Triangulation::from_outer_edges(&rectangle(min, max));
    if !floor.is_empty() {
        // worldgen's authoritative floor tiles are 2m squares on a regular grid.
        let cells: HashSet<(i32, i32)> = floor
            .iter()
            .map(|p| {
                let c = ((*p - min - Vec2::ONE) / 2.).round().as_ivec2();
                (c.x, c.y)
            })
            .collect();
        let size = ((max - min) / 2.).round().as_ivec2();
        for y in 0..size.y {
            let mut x = 0;
            while x < size.x {
                if cells.contains(&(x, y)) {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < size.x && !cells.contains(&(x, y)) {
                    x += 1;
                }
                fixed.add_obstacle(rectangle(
                    min + Vec2::new(start as f32, y as f32) * 2.,
                    min + Vec2::new(x as f32, (y + 1) as f32) * 2.,
                ));
            }
        }
    }
    fixed
}
fn sync_geometry(
    mut commands: Commands,
    game: Res<Game>,
    assets: Res<Assets<NavigationSettings>>,
    obstacles: Query<&Obstacle>,
    mut removed: RemovedComponents<Obstacle>,
    changed: Query<(), Changed<Obstacle>>,
    mut nav: ResMut<Navigation>,
) {
    nav.requests_last_frame = 0;
    let removed = removed.read().count() > 0;
    let Some(settings) = assets.get(&nav.handle) else {
        return;
    };
    if nav.mesh_entity.is_some()
        && nav.settings.as_ref() == Some(settings)
        && nav.arena == game.arena
        && nav.floor == game.floor_tiles
        && changed.is_empty()
        && !removed
    {
        return;
    }
    let pocket = game.backroom.is_some();
    let mut blockers = obstacles
        .iter()
        .copied()
        .filter(|o| secret_room::active_position(&game, o.center))
        .collect::<Vec<_>>();
    blockers.sort_unstable_by(|a, b| {
        a.center
            .x
            .total_cmp(&b.center.x)
            .then(a.center.y.total_cmp(&b.center.y))
            .then(a.half.x.total_cmp(&b.half.x))
            .then(a.half.y.total_cmp(&b.half.y))
    });
    if pocket
        && !nav.pocket
        && nav.settings.as_ref() == Some(settings)
        && let Some(entity) = nav.mesh_entity.take()
    {
        nav.parked_arena = Some(ParkedArena {
            entity,
            floor: std::mem::take(&mut nav.floor),
            arena: nav.arena,
            obstacles: std::mem::take(&mut nav.obstacles),
            mesh: nav.mesh.take(),
        });
    }
    if let Some(entity) = nav.mesh_entity.take() {
        commands.entity(entity).try_despawn();
    }
    nav.mesh = None;
    nav.routes.clear();
    nav.revision += 1;
    nav.arena = game.arena;
    nav.floor.clone_from(&game.floor_tiles);
    let settings_unchanged = nav.settings.as_ref() == Some(settings);
    nav.settings = Some(settings.clone());
    nav.obstacles = blockers;
    nav.pocket = pocket;
    if !pocket && let Some(parked) = nav.parked_arena.take() {
        if settings_unchanged
            && parked.arena == nav.arena
            && parked.floor == nav.floor
            && parked
                .obstacles
                .iter()
                .map(|o| (o.center, o.half))
                .eq(nav.obstacles.iter().map(|o| (o.center, o.half)))
        {
            nav.mesh_entity = Some(parked.entity);
            nav.mesh = parked.mesh;
            return;
        }
        commands.entity(parked.entity).try_despawn();
    }
    // Build from one geometry snapshot. Re-inserting the same arena's blockers
    // into a prebuilt floor triangulation can split nearly coincident edges.
    let mut fixed = floor_triangulation(game.arena, &game.floor_tiles);
    fixed.add_obstacles(
        nav.obstacles
            .iter()
            .map(|o| rectangle(o.center - o.half, o.center + o.half)),
    );
    nav.mesh_entity = Some(
        commands
            .spawn((
                NavMeshSettings {
                    fixed,
                    agent_radius: settings.agent_radius + settings.clearance_skin,
                    agent_radius_on_outer_edge: true,
                    default_search_delta: settings.clearance_skin,
                    default_search_steps: 1,
                    build_timeout: Some(settings.mesh_build_timeout),
                    ..default()
                },
                NavMeshUpdateMode::Direct,
                // The default handle is shared. A pocket build must not overwrite the parked arena asset.
                ManagedNavMesh::from_id(if pocket { 0xA167_BACC } else { 0xA167_AEAA }),
                Transform::from_rotation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)),
                World,
            ))
            .id(),
    );
}

/// Segment/AABB slab intersection: no endpoint tunnelling, even during charge.
pub fn clear_segment(start: Vec2, end: Vec2, radius: f32, obstacles: &[Obstacle]) -> bool {
    !obstacles.iter().any(|o| {
        let min = o.center - o.half - Vec2::splat(radius);
        let max = o.center + o.half + Vec2::splat(radius);
        let delta = end - start;
        let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
        for axis in 0..2 {
            if delta[axis].abs() < f32::EPSILON {
                if start[axis] <= min[axis] || start[axis] >= max[axis] {
                    return false;
                }
            } else {
                let a = (min[axis] - start[axis]) / delta[axis];
                let b = (max[axis] - start[axis]) / delta[axis];
                lo = lo.max(a.min(b));
                hi = hi.min(a.max(b));
                if lo >= hi {
                    return false;
                }
            }
        }
        lo < hi
    })
}

fn firing_targets(position: Vec2, target: Vec2, range: f32, cfg: &NavigationSettings) -> Vec<Vec2> {
    let away = (position - target).normalize_or(Vec2::X);
    let distance = range * cfg.ranged_distance_ratio;
    let mut points: Vec<_> = (0..cfg.ranged_samples)
        .map(|i| {
            target
                + Vec2::from_angle(
                    away.to_angle() + i as f32 * std::f32::consts::TAU / cfg.ranged_samples as f32,
                ) * distance
        })
        .collect();
    points.sort_by(|a, b| {
        a.distance_squared(position)
            .total_cmp(&b.distance_squared(position))
    });
    points
}

fn plan_routes(
    time: Res<Time>,
    game: Res<Game>,
    player: Query<&Transform, With<Player>>,
    enemies: Query<(Entity, &Transform, &Enemy)>,
    meshes: Query<(&ManagedNavMesh, &NavMeshStatus)>,
    assets: Res<Assets<NavMesh>>,
    mut nav: ResMut<Navigation>,
) {
    if game.paused || game.ended || game.freeze_timer > 0. {
        return;
    }
    let Some(cfg) = nav.settings.clone() else {
        return;
    };
    let Some(entity) = nav.mesh_entity else {
        return;
    };
    let Ok((handle, status)) = meshes.get(entity) else {
        return;
    };
    if *status != NavMeshStatus::Built {
        nav.mesh = None;
        return;
    }
    let Some(mesh) = assets.get(handle.id()) else {
        return;
    };
    nav.mesh = Some(mesh.clone());
    let Ok(player) = player.single() else {
        return;
    };
    let target = Vec2::new(player.translation.x, player.translation.z);
    nav.routes.retain(|entity, _| enemies.contains(*entity));
    for route in nav.routes.values_mut() {
        route.age += time.delta_secs();
    }
    let mut agents: Vec<_> = enemies
        .iter()
        .filter(|(_, tr, e)| {
            !e.phases && e.hp > 0. && secret_room::active_position(&game, tr.translation.xz())
        })
        .collect();
    agents.sort_unstable_by_key(|(e, ..)| e.to_bits());
    if agents.is_empty() {
        return;
    }
    let mut attempts = 0;
    for _ in 0..agents.len() {
        if attempts >= cfg.requests_per_frame || nav.requests_last_frame >= cfg.requests_per_frame {
            break;
        }
        let index = nav.cursor % agents.len();
        nav.cursor = (index + 1) % agents.len();
        let (entity, transform, enemy) = agents[index];
        let position = Vec2::new(transform.translation.x, transform.translation.z);
        if nav.routes.get(&entity).is_some_and(|r| {
            r.age < cfg.repath_seconds && r.target.distance(target) < cfg.target_repath_distance
        }) {
            continue;
        }
        attempts += 1;
        let mut recovery = None;
        let start = if mesh.is_in_mesh(position) {
            position
        } else {
            // Only recover slight spawn/clearance overlap, never fall back to chasing
            // straight through a blocker. Physical blocker crossings are rejected.
            let candidate = game
                .walkable_points
                .iter()
                .copied()
                .filter(|p| {
                    p.distance(position) <= cfg.recovery_distance
                        && mesh.is_in_mesh(*p)
                        && clear_segment(
                            position,
                            *p,
                            enemy.radius.min(cfg.agent_radius),
                            &nav.obstacles,
                        )
                })
                .min_by(|a, b| {
                    a.distance_squared(position)
                        .total_cmp(&b.distance_squared(position))
                });
            let Some(point) = candidate else {
                nav.routes.remove(&entity);
                continue;
            };
            recovery = Some(point);
            point
        };
        let goals = if let Some(ranged) = &enemy.ranged {
            let ratio = position.distance(target) / ranged.range;
            if (ratio - cfg.ranged_distance_ratio).abs() <= cfg.ranged_tolerance
                && clear_segment(position, target, 0., &nav.obstacles)
            {
                vec![position]
            } else {
                firing_targets(position, target, ranged.range, &cfg)
            }
        } else if mesh.is_in_mesh(target) {
            vec![target]
        } else {
            // The player has a smaller hull and can stand closer to walls than a tank.
            // Approach a nearby mesh point instead of treating that valid player position
            // as an unreachable target. Never project through a physical wall.
            approachable_target(mesh, target, start, &cfg, &nav.obstacles)
                .into_iter()
                .collect()
        };
        let mut points = Vec::new();
        for goal in goals {
            if !mesh.is_in_mesh(goal)
                || (enemy.ranged.is_some() && !clear_segment(goal, target, 0., &nav.obstacles))
            {
                continue;
            }
            if nav.requests_last_frame >= cfg.requests_per_frame {
                break;
            }
            nav.requests_last_frame += 1;
            if let Some(path) = mesh.path(start, goal) {
                points = path.path;
                break;
            }
        }
        nav.routes.insert(
            entity,
            Route {
                points,
                next: 0,
                target,
                age: 0.,
                recovery,
            },
        );
    }
}
fn approachable_target(
    mesh: &NavMesh,
    target: Vec2,
    start: Vec2,
    cfg: &NavigationSettings,
    obstacles: &[Obstacle],
) -> Option<Vec2> {
    if mesh.is_in_mesh(target) {
        return Some(target);
    }
    let mesh = mesh.get();
    let layer = mesh.layers.first()?;
    let steps = (cfg.recovery_distance / cfg.clearance_skin).floor() as u32;
    let same_side = |point: &Vec2| clear_segment(*point, target, 0., obstacles);
    layer
        .get_closest_point_towards(target, cfg.clearance_skin, steps + 1, start)
        .filter(same_side)
        // A straight search towards the chaser can point into the wall the player is hugging.
        .or_else(|| {
            layer
                .get_closest_point(target, cfg.clearance_skin, steps)
                .filter(same_side)
        })
}

fn mesh_segment(mesh: &NavMesh, start: Vec2, end: Vec2, spacing: f32) -> bool {
    let count = (start.distance(end) / spacing).ceil().max(1.) as usize;
    (1..=count).all(|i| mesh.is_in_mesh(start.lerp(end, i as f32 / count as f32)))
}
impl Navigation {
    // The portal's return point must be on the enemy mesh, not merely player-walkable.
    pub fn portal_landing(&self, preferred: Vec2, spawn: Vec2, floor: &[Vec2]) -> Option<Vec2> {
        let mesh = self.mesh.as_ref()?;
        let cfg = self.settings.as_ref()?;
        let origin = approachable_target(mesh, spawn, preferred, cfg, &self.obstacles)?;
        let mut candidates: Vec<_> = std::iter::once(preferred)
            .chain(floor.iter().copied())
            .filter(|p| p.distance_squared(spawn) >= 36. && mesh.is_in_mesh(*p))
            .collect();
        candidates.sort_unstable_by(|a, b| {
            a.distance_squared(preferred)
                .total_cmp(&b.distance_squared(preferred))
        });
        candidates.dedup();
        candidates
            .into_iter()
            .find(|p| mesh.path(origin, *p).is_some())
            .or(Some(origin))
    }

    /// Spawn sampling shares the route budget and never populates isolated pockets.
    pub fn can_spawn(&mut self, point: Vec2, target: Vec2) -> bool {
        let (Some(mesh), Some(cfg)) = (&self.mesh, &self.settings) else {
            return false;
        };
        if self.requests_last_frame >= cfg.requests_per_frame {
            return false;
        }
        self.requests_last_frame += 1;
        if !mesh.is_in_mesh(point) {
            return false;
        }
        let Some(goal) = approachable_target(mesh, target, point, cfg, &self.obstacles) else {
            return false;
        };
        mesh.path(point, goal).is_some()
    }
    pub fn follower_path(&self, from: Vec2, target: Vec2) -> Option<Vec<Vec2>> {
        let (mesh, cfg) = (self.mesh.as_ref()?, self.settings.as_ref()?);
        let start = approachable_target(mesh, from, target, cfg, &self.obstacles)?;
        let end = approachable_target(mesh, target, start, cfg, &self.obstacles)?;
        let mut points = mesh.path(start, end)?.path;
        if start != from {
            points.insert(0, start);
        }
        Some(points)
    }
    pub fn follower_direct(&self, start: Vec2, target: Vec2, radius: f32) -> bool {
        // shortcut: sampling can miss a grazed void corner; use exact traversal if corner cuts matter.
        clear_segment(start, target, radius, &self.obstacles)
            && (self.floor.is_empty()
                || self.mesh.as_ref().is_some_and(|mesh| {
                    mesh.is_in_mesh(start) && mesh_segment(mesh, start, target, radius)
                }))
    }
    pub fn constrain_follower_step(&self, start: Vec2, end: Vec2, radius: f32) -> Vec2 {
        if self.floor.is_empty() {
            return end;
        }
        if let (Some(mesh), Some(settings)) = (&self.mesh, &self.settings)
            && mesh.is_in_mesh(start)
        {
            return [end, Vec2::new(end.x, start.y), Vec2::new(start.x, end.y)]
                .into_iter()
                .find(|point| {
                    mesh_segment(mesh, start, *point, settings.clearance_skin)
                        && movement::sweep_projectile_walls(start, *point, radius, &self.obstacles)
                            .is_none()
                })
                .unwrap_or(start);
        }
        // Allan can stand outside tank clearance; check physical floor during recovery.
        let count = (start.distance(end) / 0.15).ceil().max(1.) as usize;
        let mut safe = start;
        for i in 1..=count {
            let point = start.lerp(end, i as f32 / count as f32);
            if movement::slide_on_generated_floor(safe, point, radius, &self.floor) != point
                || movement::sweep_projectile_walls(safe, point, radius, &self.obstacles).is_some()
            {
                break;
            }
            safe = point;
        }
        safe
    }
    pub fn direction(&mut self, entity: Entity, position: Vec2) -> Vec2 {
        if self.mesh.is_none() {
            return Vec2::ZERO;
        }
        let Some(cfg) = &self.settings else {
            return Vec2::ZERO;
        };
        let Some(route) = self.routes.get_mut(&entity) else {
            return Vec2::ZERO;
        };
        // Don't cut a corner just because the next waypoint entered the arrival radius.
        while let Some(waypoint) = route.points.get(route.next) {
            let distance = position.distance(*waypoint);
            let may_skip = route.points.get(route.next + 1).is_some_and(|next| {
                distance <= cfg.waypoint_radius
                    && clear_segment(position, *next, 0.22, &self.obstacles)
            });
            if distance <= 0.065 || may_skip {
                route.next += 1;
            } else {
                break;
            }
        }
        route
            .points
            .get(route.next)
            .map_or(Vec2::ZERO, |point| (*point - position).normalize_or_zero())
    }
    pub fn recovery(&mut self, entity: Entity) -> Option<Vec2> {
        self.routes.get_mut(&entity)?.recovery.take()
    }
    pub fn step(&self, entity: Entity, start: Vec2, delta: Vec2, radius: f32) -> Vec2 {
        let Some(mesh) = &self.mesh else {
            return start;
        };
        let Some(cfg) = &self.settings else {
            return start;
        };
        let Some(route) = self.routes.get(&entity) else {
            return start;
        };
        let Some(goal) = route.points.get(route.next) else {
            return start;
        };
        let delta = delta.clamp_length_max(start.distance(*goal));
        for step in [delta, Vec2::new(delta.x, 0.), Vec2::new(0., delta.y)] {
            let end = start + step;
            if mesh.is_in_mesh(end)
                && clear_segment(start, end, 0., &self.obstacles)
                && movement::sweep_projectile_walls(start, end, radius, &self.obstacles).is_none()
            {
                // Mesh boundary/voids are also solid. The short sampling interval is
                // clearance-derived; the analytic sweep above protects thin walls.
                if mesh_segment(mesh, start, end, cfg.clearance_skin) {
                    return end;
                }
            }
        }
        start
    }
}
fn draw_debug(
    mut commands: Commands,
    save: Res<Save>,
    nav: Res<Navigation>,
    meshes: Query<(Entity, Option<&NavMeshDebug>), With<ManagedNavMesh>>,
    enemies: Query<(Entity, &Transform), With<Enemy>>,
    mut gizmos: Gizmos,
) {
    let enabled = cfg!(debug_assertions) && setting_bool(&save, "navmesh_debug", false);
    for (entity, debug) in &meshes {
        if enabled && debug.is_none() {
            commands
                .entity(entity)
                .insert(NavMeshDebug(Color::srgb(0.2, 0.8, 0.4)));
        }
        if !enabled && debug.is_some() {
            commands.entity(entity).remove::<NavMeshDebug>();
        }
    }
    if !enabled {
        return;
    }
    for (entity, transform) in &enemies {
        let Some(route) = nav.routes.get(&entity) else {
            continue;
        };
        let mut last = Vec3::new(transform.translation.x, 0.08, transform.translation.z);
        for point in &route.points[route.next..] {
            let next = Vec3::new(point.x, 0.08, point.y);
            gizmos.line(last, next, Color::srgb(1., 0.8, 0.1));
            last = next;
        }
    }
}
