mod card;
use bevy::{
    asset::{AssetApp, AssetPlugin, RenderAssetUsages, io::AssetSourceBuilder},
    audio::{AudioSink, AudioSinkPlayback, Volume},
    camera::{
        CameraMainTextureUsages, ScalingMode,
        visibility::{InheritedVisibility, RenderLayers, ViewVisibility},
    },
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    input::{
        gamepad::{GamepadRumbleIntensity, GamepadRumbleRequest},
        mouse::{MouseMotion, MouseScrollUnit, MouseWheel},
    },
    math::Affine2,
    pbr::{DefaultOpaqueRendererMethod, ExtendedMaterial, MaterialExtension, MaterialPlugin},
    prelude::*,
    reflect::TypePath,
    render::{
        RenderApp,
        batching::gpu_preprocessing::{GpuPreprocessingMode, GpuPreprocessingSupport},
        render_resource::{AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat},
    },
    scene::SceneRoot,
    shader::ShaderRef,
    sprite_render::{AlphaMode2d, Material2d, Material2dPlugin, MeshMaterial2d},
    ui::{ScrollPosition, UiScale, UiTargetCamera, UiTransform},
    ui_render::UiMaterialPlugin,
    window::{CursorGrabMode, CursorOptions, MonitorSelection, PrimaryWindow, WindowMode},
};
use bevy_hanabi::prelude::*;
use bevy_vector_shapes::prelude::*;
use rand::{Rng, SeedableRng, rngs::StdRng, seq::SliceRandom};
use std::{collections::HashMap, fs, path::Path, sync::OnceLock, time::Duration};

#[path = "Boss.rs"]
mod boss;
mod catalogs;
mod effect;

mod movement;
mod navigation;
mod secret_room;
mod shop_scene;
mod shopkeeper;
mod sprites;
mod ux;
mod workshop_weapons;
mod worldgen;

use ux::*;

use boss::Boss;
use catalogs::SpawnCatalogs;
use effect::{CombatEffects, Splat};

use sprites::billboard;

const WALL_SHADER_ASSET: &str = "shaders/wall_surface.wgsl";
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
struct WallExtension {
    #[uniform(100)]
    fade_origin_and_view: Vec4,
}

impl MaterialExtension for WallExtension {
    fn fragment_shader() -> ShaderRef {
        WALL_SHADER_ASSET.into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        WALL_SHADER_ASSET.into()
    }
}

type ShaderWallMaterial = ExtendedMaterial<StandardMaterial, WallExtension>;

#[derive(States, Default, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Screen {
    #[default]
    Intro,
    Run,
    Title,
    Hub,
    Credits,
}
#[derive(Resource, Default)]
struct RunFrameCaptureTimer(Option<Timer>);
fn handle_stale_entity_command(
    error: bevy_ecs::error::BevyError,
    context: bevy_ecs::error::ErrorContext,
) {
    let stale_entity = matches!(
        error.downcast_ref::<bevy_ecs::world::error::EntityMutableFetchError>(),
        Some(bevy_ecs::world::error::EntityMutableFetchError::NotSpawned(
            bevy_ecs::entity::EntityNotSpawnedError::Invalid(_)
        ))
    );
    if stale_entity {
        eprintln!("Handled stale ECS command ({context}): {error}");
    } else {
        bevy_ecs::error::panic(error, context);
    }
}
#[derive(Resource, Default)]
struct GameAudio {
    sfx: HashMap<String, Handle<AudioSource>>,
    last_played: HashMap<String, f32>,
    sfx_volume: f32,
    ui_volume: f32,
    enemy_taunts: HashMap<String, Vec<Handle<AudioSource>>>,
    reverse_taunts: HashMap<String, Vec<Handle<AudioSource>>>,
    taunt_chance: f32,
    taunt_interval: Vec2,
}
#[derive(Component)]
struct MusicTrack(&'static str);
#[derive(Component)]
struct EnemyAudio;
#[derive(Component)]
struct EnemyVoice {
    remaining: f32,
    playing: Option<Entity>,
}
impl Default for EnemyVoice {
    fn default() -> Self {
        Self {
            remaining: rand::rng().random_range(3.0..=7.0),
            playing: None,
        }
    }
}
#[derive(Component)]
struct CameraFollowState {
    base_translation: Vec3,
    zoom: f32,
}
#[derive(Resource, Default)]
struct BossCameraIntro {
    position: Vec3,
    origin: Vec3,
    elapsed: f32,
    origin_set: bool,
    active: bool,
}
fn set_music(
    commands: &mut Commands,
    tracks: &Query<(Entity, &MusicTrack)>,
    assets: &AssetServer,
    save: &Save,
    key: &'static str,
) {
    if tracks.iter().any(|(_, track)| track.0 == key) {
        return;
    }
    for (entity, _) in tracks.iter() {
        commands.entity(entity).despawn();
    }
    let Some(path) = project_asset_path(
        json("data/audio/audio_map.json")["music"][key]
            .as_str()
            .unwrap_or(""),
    ) else {
        return;
    };
    commands.spawn((
        AudioPlayer::new(assets.load(path)),
        PlaybackSettings::LOOP.with_volume(Volume::Linear(setting_float(save, "music_volume", 1.))),
        MusicTrack(key),
    ));
}
fn sfx_throttle_allows(last: Option<f32>, now: f32) -> bool {
    last.is_none_or(|last| now - last >= 0.018)
}
fn controller_rumble_profile(key: &str) -> Option<(f32, f32, f32)> {
    match key {
        "ui_focus" => Some((0.04, 0.10, 0.025)),
        "ui_confirm" => Some((0.12, 0.24, 0.06)),
        "ui_enter" => Some((0.16, 0.32, 0.08)),
        "ui_back" => Some((0.08, 0.18, 0.05)),
        "pickup" => Some((0.04, 0.12, 0.04)),
        "level_up" => Some((0.24, 0.42, 0.14)),
        "player_hit" => Some((0.65, 0.85, 0.18)),
        "shield_break" => Some((0.85, 1.0, 0.22)),
        _ => None,
    }
}
fn controller_feedback(
    audio: Res<GameAudio>,
    gamepads: Query<Entity, With<Gamepad>>,
    mut requests: MessageWriter<GamepadRumbleRequest>,
    mut handled: Local<HashMap<String, f32>>,
) {
    let mut pulse: Option<(f32, f32, f32)> = None;
    for (key, &played_at) in &audio.last_played {
        if handled.get(key) == Some(&played_at) {
            continue;
        }
        handled.insert(key.clone(), played_at);
        let Some(candidate) = controller_rumble_profile(key) else {
            continue;
        };
        if pulse.is_none_or(|current| candidate.0.max(candidate.1) > current.0.max(current.1)) {
            pulse = Some(candidate);
        }
    }
    if let Some((strong_motor, weak_motor, seconds)) = pulse {
        for gamepad in &gamepads {
            requests.write(GamepadRumbleRequest::Add {
                gamepad,
                intensity: GamepadRumbleIntensity {
                    strong_motor,
                    weak_motor,
                },
                duration: Duration::from_secs_f32(seconds),
            });
        }
    }
}
fn play_sfx(commands: &mut Commands, audio: &mut GameAudio, key: &str, now: f32) {
    let last = audio.last_played.get(key).copied();
    let allowed = if matches!(key, "enemy_hit" | "enemy_die" | "blob_hit") {
        true
    } else if key == "pickup" {
        last.is_none_or(|last| now - last >= 0.2)
    } else {
        sfx_throttle_allows(last, now)
    };
    if !allowed {
        return;
    }
    if let Some(handle) = audio.sfx.get(key) {
        audio.last_played.insert(key.to_owned(), now);
        let bus_volume = if key.starts_with("ui_") {
            audio.ui_volume
        } else {
            audio.sfx_volume
        };
        let volume = if matches!(key, "enemy_hit" | "enemy_die" | "blob_hit") {
            (bus_volume * 1.6).min(1.)
        } else {
            bus_volume
        };
        let entity = commands
            .spawn((
                AudioPlayer::new(handle.clone()),
                PlaybackSettings::DESPAWN.with_volume(Volume::Linear(volume)),
            ))
            .id();
        if matches!(
            key,
            "enemy_hit" | "enemy_die" | "blob_hit" | "player_hit" | "shield_break"
        ) {
            commands.entity(entity).insert(EnemyAudio);
        }
    }
}
fn play_enemy_taunt(
    commands: &mut Commands,
    audio: &GameAudio,
    enemy_id: &str,
    forced: bool,
    reversed: bool,
) -> Option<Entity> {
    let banks = if reversed {
        &audio.reverse_taunts
    } else {
        &audio.enemy_taunts
    };
    let pool = banks.get(enemy_id).filter(|pool| !pool.is_empty())?;
    let mut rng = rand::rng();
    if !forced && rng.random::<f32>() >= audio.taunt_chance {
        return None;
    }
    let index = rng.random_range(0..pool.len());
    Some(
        commands
            .spawn((
                AudioPlayer::new(pool[index].clone()),
                PlaybackSettings::DESPAWN
                    .with_volume(Volume::Linear((audio.sfx_volume * 1.2).min(1.))),
                EnemyAudio,
            ))
            .id(),
    )
}
fn project_asset_directory_paths(raw: &str) -> Vec<String> {
    let path = raw.trim_start_matches("res://");
    let path = path.strip_prefix("assets/").unwrap_or(path);
    let directory = Path::new("assets").join(path);
    let mut paths: Vec<String> = fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|ext| ext == "ogg" || ext == "mp3")
        })
        .filter_map(|entry| {
            entry
                .path()
                .strip_prefix("assets")
                .ok()
                .map(|path| path.to_string_lossy().replace('\\', "/"))
        })
        .collect();
    paths.sort();
    paths
}
#[derive(Resource)]
pub(crate) struct Game {
    pub(crate) level: u32,
    pub(crate) time: f32,
    pub(crate) duration: f32,
    pub(crate) boss: bool,
    pub(crate) blobs: u32,
    pub(crate) score: u32,
    pub(crate) kills: u32,
    pub(crate) objective: serde_json::Value,
    pub(crate) objective_progress: u32,
    pub(crate) objective_complete: bool,
    pub(crate) hearts: i32,
    pub(crate) arena: Vec2,
    pub(crate) walkable_points: Vec<Vec2>,
    pub(crate) floor_tiles: Vec<Vec2>,
    backroom_target: Option<Vec2>,
    backroom: Option<secret_room::Visit>,
    backroom_entered: bool,
    pub(crate) map_bounds: Option<(Vec2, Vec2)>,
    pub(crate) player_spawn: Vec2,
    pub(crate) seed: u64,
    pub(crate) fire_timer: f32,
    pub(crate) buritto_timer: f32,
    pub(crate) buritto_count: u32,
    pub(crate) buritto_delay: f32,
    pub(crate) damage: f32,
    pub(crate) fire_interval: f32,
    pub(crate) attack_range: f32,
    pub(crate) projectile_speed: f32,
    pub(crate) projectile_speed_mult: f32,
    pub(crate) projectile_range_mult: f32,
    pub(crate) projectile_split_count: u32,
    pub(crate) projectile_stun_chance: f32,
    pub(crate) projectile_stun_duration: f32,
    pub(crate) projectile_crit_chance: f32,
    pub(crate) projectile_crit_damage_mult: f32,
    pub(crate) stunned_damage_mult: f32,
    pub(crate) stun_spread_enabled: bool,
    pub(crate) move_speed: f32,
    pub(crate) move_acceleration: f32,
    pub(crate) ground_friction: f32,
    pub(crate) warning: f32,
    pub(crate) boss_spawned: bool,
    pub(crate) ended: bool,
    pub(crate) result_shown: bool,
    pub(crate) result_timer: f32,
    pub(crate) death_spotlight_shown: bool,
    pub(crate) victory: bool,
    pub(crate) victory_timer: f32,
    pub(crate) hit_cooldown: f32,
    pub(crate) hit_shake_timer: f32,
    pub(crate) hit_shake_strength: f32,
    pub(crate) follower_hit_cooldown: f32,
    pub(crate) config: serde_json::Value,
    pub(crate) spawn_timer: f32,
    pub(crate) spawn_counter: u64,
    pub(crate) blob_respawn: f32,
    pub(crate) blob_max: usize,
    pub(crate) blob_respawn_interval: f32,
    pub(crate) powerup_timer: f32,
    pub(crate) powerup_interval: Vec2,
    pub(crate) powerup_rate_mult: f32,
    pub(crate) damage_boost_mult: f32,
    pub(crate) damage_boosts: Vec<(f32, f32)>,
    pub(crate) speed_boost_mult: f32,
    pub(crate) speed_boosts: Vec<(f32, f32)>,
    pub(crate) invincible_timer: f32,
    pub(crate) freeze_timer: f32,
    pub(crate) vacuum_timer: f32,
    pub(crate) lootbox_chance: f32,
    pub(crate) run_loot_boxes: u32,
    pub(crate) result_previous_total: i64,
    pub(crate) result_blobs_gained: i64,
    pub(crate) paused: bool,
    pub(crate) xp: f32,
    pub(crate) run_level: u32,
    pub(crate) max_hearts: i32,
    pub(crate) shield: i32,
    pub(crate) damage_mult: f32,
    pub(crate) projectile_damage_mult: f32,
    pub(crate) speed_mult: f32,
    pub(crate) projectile_count: u32,
    pub(crate) projectile_bounces: u32,
    pub(crate) projectile_pierce: u32,
    pub(crate) projectile_scale: f32,
    pub(crate) shawarma_max_add: usize,
    pub(crate) shawarma_xp_mult: f32,
    pub(crate) shawarma_spawn_rate_mult: f32,
    pub(crate) shawarma_pickup_range_mult: f32,
    pub(crate) shawarma_pickup_speed_mult: f32,
    pub(crate) powerup_count_add: u32,
    pub(crate) nova_interval: f32,
    pub(crate) nova_timer: f32,
    pub(crate) orbital_count: u32,
    pub(crate) orbital_damage: f32,
    pub(crate) orbital_scale: f32,
    pub(crate) orbital_speed: f32,
    pub(crate) orbital_knockback: f32,
    pub(crate) orbital_angle: f32,
    pub(crate) orbital_hit_timer: f32,
    pub(crate) goon_blast_count: u32,
    pub(crate) goon_blast_range: f32,
    pub(crate) blob_spit_chance: f32,
    pub(crate) blob_spit_range: f32,
    pub(crate) blob_spit_speed: f32,
    pub(crate) goon_blast_delay: f32,
    pub(crate) goon_blast_timer: f32,
    pub(crate) goon_luck: f32,
    pub(crate) goon_stagger_duration: f32,
    pub(crate) swag_trail_count: u32,
    pub(crate) slick_speed: f32,
    pub(crate) running_damage: f32,
    pub(crate) motion_damage: f32,
    pub(crate) induction: bool,
    pub(crate) arc_coil: bool,
    pub(crate) flywheel_mine: bool,
    pub(crate) return_shots: bool,
    induction_timer: f32,
    pub(crate) swag_trail_duration: f32,
    pub(crate) swag_trail_width: f32,
    pub(crate) swag_trail_dps: f32,
    pub(crate) swag_trail_slow: f32,
    pub(crate) swag_trail_interval: f32,
    pub(crate) pending_choices: bool,
    pub(crate) card_choices: Vec<serde_json::Value>,
    pub(crate) card_selection: usize,
    pub(crate) card_stick_active: bool,
}
impl Default for Game {
    fn default() -> Self {
        Self {
            level: 1,
            time: 0.,
            duration: 60.,
            boss: false,
            blobs: 0,
            score: 0,
            kills: 0,
            objective: serde_json::Value::Null,
            objective_progress: 0,
            objective_complete: false,
            hearts: 3,
            arena: Vec2::splat(42.),
            walkable_points: Vec::new(),
            floor_tiles: Vec::new(),
            backroom_target: None,
            backroom: None,
            backroom_entered: false,
            map_bounds: None,
            player_spawn: Vec2::ZERO,
            seed: 7,
            fire_timer: 0.,
            buritto_timer: 5.,
            buritto_count: 0,
            buritto_delay: 5.,
            damage: 10.,
            fire_interval: 0.9,
            attack_range: 12.,
            projectile_speed: 14.,
            projectile_speed_mult: 1.,
            projectile_range_mult: 1.,
            projectile_split_count: 0,
            projectile_stun_chance: 0.,
            projectile_stun_duration: 0.,
            projectile_crit_chance: 0.,
            projectile_crit_damage_mult: 1.,
            stunned_damage_mult: 1.,
            stun_spread_enabled: false,
            move_speed: 4.4,
            move_acceleration: 75.,
            ground_friction: 5.2,
            warning: -1.,
            boss_spawned: false,
            ended: false,
            result_shown: false,
            result_timer: 0.,
            death_spotlight_shown: false,
            victory: false,
            victory_timer: 0.,
            hit_cooldown: 0.,
            hit_shake_timer: 0.,
            hit_shake_strength: 0.,
            follower_hit_cooldown: 0.,
            config: serde_json::Value::Null,
            spawn_timer: 1.5,
            spawn_counter: 0,
            blob_respawn: 0.,
            blob_max: 20,
            blob_respawn_interval: 2.5,
            powerup_timer: 20.,
            powerup_interval: Vec2::new(18., 32.),
            powerup_rate_mult: 1.,
            damage_boost_mult: 1.,
            damage_boosts: Vec::new(),
            speed_boost_mult: 1.,
            speed_boosts: Vec::new(),
            invincible_timer: 0.,
            freeze_timer: 0.,
            vacuum_timer: 0.,
            lootbox_chance: 0.15,
            run_loot_boxes: 0,
            result_previous_total: 0,
            result_blobs_gained: 0,
            paused: false,
            xp: 0.,
            run_level: 0,
            max_hearts: 3,
            shield: 0,
            damage_mult: 1.,
            projectile_damage_mult: 1.,
            speed_mult: 1.,
            projectile_count: 1,
            projectile_bounces: 0,
            projectile_pierce: 0,
            projectile_scale: 1.,
            shawarma_max_add: 0,
            shawarma_xp_mult: 1.,
            shawarma_spawn_rate_mult: 1.,
            shawarma_pickup_range_mult: 1.,
            shawarma_pickup_speed_mult: 1.,
            powerup_count_add: 0,
            nova_interval: 0.,
            nova_timer: 0.,
            orbital_count: 0,
            orbital_damage: 1.,
            orbital_scale: 1.,
            orbital_speed: 1.,
            orbital_knockback: 0.,
            orbital_angle: 0.,
            orbital_hit_timer: 0.,
            goon_blast_count: 0,
            goon_blast_range: 3.5,
            blob_spit_chance: 0.0,
            blob_spit_range: 4.0,
            blob_spit_speed: 12.0,
            goon_blast_delay: 10.,
            goon_blast_timer: 10.,
            goon_luck: 0.35,
            goon_stagger_duration: 1.5,
            swag_trail_count: 0,
            slick_speed: 0.,
            running_damage: 0.,
            motion_damage: 1.,
            induction: false,
            arc_coil: false,
            flywheel_mine: false,
            return_shots: false,
            induction_timer: 4.,
            swag_trail_duration: 5.0,
            swag_trail_width: 0.65,
            swag_trail_dps: 4.0,
            swag_trail_slow: 0.30,
            swag_trail_interval: 0.35,
            pending_choices: false,
            card_choices: Vec::new(),
            card_selection: 0,
            card_stick_active: false,
        }
    }
}
const SAVE_PATH: &str = "save_data/save.json";

#[derive(Resource)]
pub(crate) struct Save(pub(crate) serde_json::Value);
impl Save {
    fn load() -> Self {
        let loaded = fs::read_to_string(SAVE_PATH)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        let fresh = loaded.is_none();
        let value = loaded.unwrap_or_else(|| {
            serde_json::json!({
                "progress":{"highest_level_unlocked":1},
                "economy":{"blobs":0},
                "allans":{"owned":["player1"],"equipped":"player1"},
                "cards":{"owned":{},"equipped":[]},
            })
        });
        let mut save = Self(value);
        if fresh || migrate_legacy_tokens_to_blobs(&mut save) {
            save.persist();
        }
        save
    }
    fn persist(&self) {
        if let Err(error) = fs::create_dir_all("save_data") {
            eprintln!("Could not create save_data folder: {error}");
            return;
        }
        match serde_json::to_vec_pretty(&self.0) {
            Ok(data) => {
                if let Err(error) = fs::write(SAVE_PATH, data) {
                    eprintln!("Could not write {SAVE_PATH}: {error}");
                }
            }
            Err(error) => eprintln!("Could not serialize save data: {error}"),
        }
    }
    fn num(&self, p: &str, d: i64) -> i64 {
        self.0.pointer(p).and_then(|v| v.as_i64()).unwrap_or(d)
    }
}
fn setting_float(save: &Save, key: &str, default: f32) -> f32 {
    save.0
        .pointer(&format!("/meta/settings/{key}"))
        .and_then(|value| value.as_f64())
        .map(|value| value as f32)
        .unwrap_or(default)
        .clamp(0., 1.)
}
fn setting_bool(save: &Save, key: &str, default: bool) -> bool {
    save.0
        .pointer(&format!("/meta/settings/{key}"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(default)
}
const LEGACY_TOKEN_TO_BLOBS: i64 = 5;
fn migrate_legacy_tokens_to_blobs(save: &mut Save) -> bool {
    let Some(economy) = save
        .0
        .get_mut("economy")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return false;
    };
    let Some(tokens) = economy.remove("tokens") else {
        return false;
    };
    let tokens = tokens.as_i64().unwrap_or(0).max(0);
    let blobs = economy
        .get("blobs")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0)
        .max(0);
    economy.insert(
        "blobs".into(),
        serde_json::json!(blobs.saturating_add(tokens.saturating_mul(LEGACY_TOKEN_TO_BLOBS))),
    );
    true
}

#[derive(Component)]
struct TiledTexture {
    image: Handle<Image>,
    configured: bool,
}
#[derive(Component)]
struct Player {
    vel: Vec3,
    left: bool,
    frame: f32,
    eat_timer: f32,
    turn_timer: f32,
    mouse_pending: Vec2,
    mouse_direction: Vec2,
    auto_move_speed: f32,
}
#[derive(Component)]
struct Allan;
#[derive(Component)]
#[require(EnemyVoice)]
struct Enemy {
    id: String,
    hp: f32,
    speed: f32,
    damage: i32,
    velocity: Vec2,
    radius: f32,
    xp: f32,
    phases: bool,
    damage_taken_mult: f32,
    charge: Option<ChargeState>,
    ranged: Option<RangedState>,
    split_on_death: bool,
    sprite: Handle<Image>,
    hit_flash_timer: f32,
    pathing: EnemyPathing,
}
#[derive(Component)]
pub(crate) struct Staggered {
    pub(crate) timer: f32,
    pub(crate) origin: Vec2,
    pub(crate) shake_phase: f32,
    pub(crate) daze_timer: f32,
}
#[derive(Component)]
pub(crate) struct DazeParticle {
    pub(crate) timer: f32,
    pub(crate) velocity: Vec3,
}
#[derive(Component)]
pub(crate) struct StunSpread {
    pub(crate) remaining: f32,
}
#[derive(Component)]
pub(crate) struct GoonBlastVisual {
    pub(crate) timer: f32,
    pub(crate) duration: f32,
    pub(crate) radius: f32,
}
struct RangedState {
    timer: f32,
    interval: f32,
    range: f32,
    projectile_speed: f32,
}
struct ChargeState {
    timer: f32,
    interval: f32,
    windup: f32,
    dash_duration: f32,
    speed_mult: f32,
    trigger_range: f32,
    phase: u8,
    direction: Vec2,
}
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum EnemyPathKind {
    Chaser,
    Flanker,
    Zigzag,
    Interceptor,
    Orbit,
}
#[derive(Clone, Copy, Debug)]
struct EnemyPathing {
    kind: EnemyPathKind,
    phase: f32,
    side: f32,
    seed: u64,
}
fn enemy_pathing_from_seed(seed: u64) -> EnemyPathing {
    let mut rng = StdRng::seed_from_u64(seed);
    let kind = match rng.random_range(0..5) {
        0 => EnemyPathKind::Chaser,
        1 => EnemyPathKind::Flanker,
        2 => EnemyPathKind::Zigzag,
        3 => EnemyPathKind::Interceptor,
        _ => EnemyPathKind::Orbit,
    };
    EnemyPathing {
        kind,
        phase: rng.random_range(0.0..std::f32::consts::TAU),
        side: if rng.random::<bool>() { 1. } else { -1. },
        seed,
    }
}

#[derive(Component)]
struct BossDeathAnimation {
    active: bool,
    elapsed: f32,
    particle_timer: f32,
    base_y: f32,
    base_scale: Vec3,
    seed: u64,
}
fn begin_boss_death(
    commands: &mut Commands,
    game: &mut Game,
    boss_intro: &mut BossCameraIntro,
    effects: &CombatEffects,
    death: &mut BossDeathAnimation,
    transform: &Transform,
    seed: u64,
    show_splat: bool,
) {
    if game.ended {
        return;
    }
    game.victory = true;
    game.ended = true;
    game.victory_timer = 4.2;
    game.invincible_timer = 4.8;
    boss_intro.position = transform.translation;
    boss_intro.origin_set = false;
    boss_intro.elapsed = 0.;
    boss_intro.active = true;
    death.active = true;
    death.elapsed = 0.;
    death.particle_timer = 0.25;
    death.base_y = transform.translation.y;
    death.base_scale = transform.scale;
    death.seed = seed;
    effect::spawn_impact_particles(commands, effects.impact.clone(), transform.translation);
    if show_splat {
        let angle = (seed % 6283) as f32 / 1000.;
        effect::spawn_splat(
            commands,
            &effects.splat_mesh,
            &effects.splat_material,
            transform.translation,
            4.2,
            angle,
            true,
        );
    }
}
#[derive(Component)]
struct Shot {
    velocity: Vec2,
    damage: f32,
    radius: f32,
    ttl: f32,
    distance_travelled: f32,
    max_distance: f32,
    pierces_left: u32,
    bounces_left: u32,
    split_on_hit: bool,
    primary_projectile: bool,
    hit_entities: Vec<Entity>,
}
#[derive(Component)]
struct HostileShot {
    velocity: Vec2,
    damage: i32,
    boss_source: bool,
    ttl: f32,
}
#[derive(Component)]
struct Orbital(usize);
#[derive(Component)]
struct Blob;
#[derive(Component)]
struct Follower {
    velocity: Vec2,
    panic_timer: f32,
    dying_timer: f32,
    spit_timer: f32,
}
#[derive(Component)]
struct PowerupPickup(serde_json::Value);
#[derive(Component)]
struct PickupFloat {
    base_y: f32,
    phase: f32,
}
#[derive(Component)]
struct LootBoxPickup(String);
#[derive(Component)]
struct World;

#[derive(Component, Clone, Copy)]
struct Obstacle {
    center: Vec2,
    half: Vec2,
}

fn gameplay_camera_active(screen: Res<State<Screen>>) -> bool {
    matches!(screen.get(), Screen::Intro | Screen::Run)
}

fn main() {
    if std::env::args().any(|arg| arg == "--check-navigation") {
        navigation::self_check();
        return;
    }
    if std::env::args().any(|arg| arg == "--check-secret-room") {
        secret_room::self_check();
        return;
    }
    if std::env::args().any(|arg| arg == "--check-reward-wheel") {
        ux::check_reward_wheel();
        return;
    }
    if std::env::args().any(|arg| arg == "--check-loot-deck") {
        ux::check_loot_deck();
        return;
    }
    if std::env::args().any(|arg| arg == "--check-shopkeeper") {
        shopkeeper::self_check();
        return;
    }
    if std::env::args().any(|arg| arg == "--check-shop-sprite") {
        match ux::shop_self_check() {
            Ok(()) => println!("shop sprite: ok"),
            Err(e) => {
                eprintln!("shop sprite: FAIL - {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if std::env::args().any(|arg| arg == "--check-shop-props") {
        let raw = include_str!("../data/levels/theme_shop_aisles.json");
        let theme = worldgen_theme(&serde_json::from_str(raw).expect("valid shop theme"));
        let mut failures: Vec<String> = Vec::new();

        // Grey filler is the worldgen fallback: 1x1x1, #888888.
        let is_filler = |p: &worldgen::Prop| {
            (p.size[0] - 1.0).abs() < 0.01
                && (p.size[1] - 1.0).abs() < 0.01
                && (p.size[2] - 1.0).abs() < 0.01
                && p.color.eq_ignore_ascii_case("#888888")
        };
        let count = |layout: &worldgen::LayoutResult, size: [f64; 3]| {
            layout
                .props
                .iter()
                .filter(|p| p.size.iter().zip(size).all(|(a, b)| (a - b).abs() < 0.01))
                .count()
        };

        // The live build forces dungeon generation for themed stages.
        for algorithm in ["dungeon", "aisles"] {
            let mut themed = theme.clone();
            themed.generation.algorithm = algorithm.into();
            let layout = worldgen::generate_seeded(2, &themed, 0);
            let fillers = layout.props.iter().filter(|p| is_filler(p)).count();
            let shelf_mesh = layout
                .props
                .iter()
                .any(|p| p.mesh.as_deref().is_some_and(|m| m.contains("metal_shelf_01")));
            let mut native: Vec<&str> = Vec::new();
            if count(&layout, [2.6, 1.0, 1.0]) > 0 {
                native.push("workbench");
            }
            if count(&layout, [1.4, 1.1, 0.9]) > 0 {
                native.push("tool_cart");
            }
            if count(&layout, [1.2, 2.2, 1.2]) > 0 {
                native.push("lathe");
            }
            if count(&layout, [1.4, 1.3, 1.4]) > 0 {
                native.push("coil_drum");
            }
            println!(
                "{algorithm}: ok={} attempts={} props={} reachable={:.3} fillers={} workbench={} tool_cart={} lathe={} coil_drum={} shelf_mesh={}",
                layout.ok,
                layout.attempts,
                layout.props.len(),
                layout.reachable_ratio,
                fillers,
                count(&layout, [2.6, 1.0, 1.0]),
                count(&layout, [1.4, 1.1, 0.9]),
                count(&layout, [1.2, 2.2, 1.2]),
                count(&layout, [1.4, 1.3, 1.4]),
                shelf_mesh as u32,
            );
            if !layout.ok || (layout.reachable_ratio - 1.0).abs() > 0.01 {
                failures.push(format!("{algorithm}: layout invalid"));
            }
            if fillers > 0 {
                failures.push(format!("{algorithm}: {fillers} grey filler props"));
            }
            if algorithm == "dungeon" && native.len() < 2 {
                failures.push("dungeon: fewer than two native workshop props placed".into());
            }
        }

        // Regression guard: with the shelf role renamed away, aisles must still
        // build rows from a real furniture prop instead of grey filler.
        let mut no_shelf_role = theme.clone();
        for prop in no_shelf_role.props.iter_mut() {
            if prop.role == "shelf" {
                prop.role = "storage".into();
            }
        }
        no_shelf_role.generation.algorithm = "aisles".into();
        let layout = worldgen::generate_seeded(2, &no_shelf_role, 0);
        let shelf_mesh = layout
            .props
            .iter()
            .any(|p| p.mesh.as_deref().is_some_and(|m| m.contains("metal_shelf_01")));
        let fillers = layout.props.iter().filter(|p| is_filler(p)).count();
        println!(
            "aisles-no-shelf-role: ok={} props={} shelf_rows={} fillers={} reachable={:.3}",
            layout.ok,
            layout.props.len(),
            shelf_mesh as u32,
            fillers,
            layout.reachable_ratio,
        );
        if !layout.ok
            || fillers > 0
            || !shelf_mesh
            || (layout.reachable_ratio - 1.0).abs() > 0.01
        {
            failures.push("aisles without shelf role falls back to filler or no rows".into());
        }

        if failures.is_empty() {
            println!("shop props: PASS");
            return;
        }
        println!("shop props: FAIL — {}", failures.join("; "));
        std::process::exit(1);
    }
    let mut app = App::new();
    let test_boot_run = std::env::args().any(|arg| arg == "--test-boot-run");
    let navigation_render_check = std::env::args().any(|arg| arg == "--navigation-render-check");
    let powerups_root = std::env::current_dir()
        .unwrap_or_else(|_| Path::new(".").to_path_buf())
        .join("data/powerups/effects");
    app.register_asset_source(
        "powerups",
        AssetSourceBuilder::platform_default(&powerups_root.to_string_lossy(), None),
    );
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
    app.add_plugins(
        DefaultPlugins
            .set(AssetPlugin {
                file_path: std::env::current_dir()
                    .unwrap_or_else(|_| Path::new(".").to_path_buf())
                    .join("assets")
                    .to_string_lossy()
                    .into_owned(),
                ..default()
            })
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "AL67X Simulator".into(),
                    mode: if navigation_render_check {
                        WindowMode::Windowed
                    } else {
                        WindowMode::BorderlessFullscreen(MonitorSelection::Primary)
                    },
                    focused: !navigation_render_check,
                    present_mode: if navigation_render_check {
                        bevy::window::PresentMode::AutoNoVsync
                    } else {
                        default()
                    },
                    resolution: (1280, 720).into(),
                    ..default()
                }),
                ..default()
            }),
    );
    app.add_plugins(HanabiPlugin);
    app.insert_resource(DefaultOpaqueRendererMethod::forward());
    app.add_plugins(Shape2dPlugin::default());

    app.add_plugins(UiMaterialPlugin::<effect::PlayerHitFlashMaterial>::default());
    app.add_plugins(UiMaterialPlugin::<ux::wormhole::TunnelMaterial>::default());
    app.add_plugins(MaterialPlugin::<
        ExtendedMaterial<StandardMaterial, WallExtension>,
    >::default());
    app.add_plugins(MaterialPlugin::<effect::SplatMaterial>::default());
    app.add_plugins(MaterialPlugin::<effect::ProjectileMaterial>::default());
    app.add_plugins(MaterialPlugin::<secret_room::PortalMaterial>::default());
    app.insert_resource(bevy_ecs::error::DefaultErrorHandler(
        handle_stale_entity_command,
    ));
    app.get_sub_app_mut(RenderApp)
        .expect("render sub-app missing")
        .insert_resource(GpuPreprocessingSupport {
            max_supported_mode: GpuPreprocessingMode::None,
        });
    // The isolated acceptance harness returns before Save::load or normal UI hooks.
    if navigation_render_check {
        navigation::render_check(&mut app);
        return;
    }
    app.insert_resource(ClearColor(Color::srgb(0.09, 0.09, 0.12)))
        .insert_state(if test_boot_run {
            Screen::Run
        } else {
            Screen::Intro
        })
        .insert_resource(Save::load())
        .init_resource::<Game>()
        .init_resource::<DeckUi>()
        .init_resource::<ux::wormhole::Travel>()
        .init_resource::<HubNavigation>()
        .init_resource::<MenuNavigation>()
        .init_resource::<RunFrameCaptureTimer>()
        .init_resource::<GameAudio>()
        .init_resource::<ux::PickupSubtitles>()
        .init_resource::<SpawnCatalogs>()
        .init_resource::<BossCameraIntro>()
        .add_plugins(navigation::NavigationPlugin)
        .add_systems(
            Update,
            (
                ux::animate_pickup_subtitles,
                effect::animate_splats,
                effect::expire_particle_bursts,
                apply_audio_settings,
                apply_ui_scale,
                configure_tiled_textures,
                animate_results_counter,
                animate_death_spotlight,
                animate_lobby_walker,
                ux::animate_shop_button,
                animate_hub_backdrop,
            ),
        )
        .add_systems(
            PostUpdate,
            ux::animate_shader_popups
                .after(bevy::transform::TransformSystems::Propagate)
                .after(bevy::camera::CameraUpdateSystems),
        )
        .add_systems(Startup, setup)
        .add_systems(
            Startup,
            start_initial_gameplay
                .after(setup)
                .run_if(in_state(Screen::Run)),
        )
        .add_systems(OnExit(Screen::Title), ux::despawn_title_screen)
        .add_systems(
            OnEnter(Screen::Run),
            (ux::despawn_title_screen, arm_run_frame_capture).chain(),
        )
        .add_systems(Update, capture_run_frame.run_if(in_state(Screen::Run)))
        .add_systems(Update, ux::update_run_score.run_if(in_state(Screen::Run)))
        .add_systems(Update, ux::remove_title_screen_outside_title)
        .add_systems(Update, report_render_state)
        .add_systems(
            Update,
            effect::update_wall_fade.run_if(in_state(Screen::Run)),
        )
        .add_systems(Update, effect::init_player_hit_flash)
        .add_systems(Update, effect::animate_player_hit_flash)
        .add_systems(Update, animate_credits.run_if(in_state(Screen::Credits)))
        .add_systems(Update, vector_deck_accents)
        .add_systems(Update, init_menu_button_motion)
        .add_systems(Update, animate_menu_button_motion)
        .add_systems(Update, button_hover_sound)
        .add_systems(Update, animate_level_up_entrance)
        .add_systems(
            Update,
            ux::coverflow_input.before(click).after(menu_navigation),
        )
        .add_systems(Update, ux::animate_card_flip.after(click))
        .add_systems(Update, ux::wormhole::animate.after(click))
        .add_systems(Update, ux::update_loot_cinematic)
        .add_systems(Update, card_collection_scroll)
        .add_systems(
            Update,
            (
                init_button_art,
                level_up_navigation,
                hub_navigation,
                menu_navigation,
                settings_slider_control,
                update_settings_slider_ui,
                style_button_art,
                click,
                keyboard
                    .after(secret_room::update)
                    .run_if(secret_room::not_warping),
            )
                .chain(),
        )
        .add_systems(
            Update,
            (
                tick,
                buritto_blast,
                goon_blast,
                induction_burst,
                workshop_weapons::fire,
                workshop_weapons::fade,
            )
                .after(movement::move_player)
                .after(secret_room::update)
                .run_if(secret_room::not_warping)
                .run_if(in_state(Screen::Run)),
        )
        .add_systems(
            Update,
            (
                update_gameplay_hud_visibility,
                ux::update_vitals,
                ux::update_run_stats,
            )
                .run_if(in_state(Screen::Run)),
        )
        .add_systems(
            Update,
            enemy_taunts
                .after(secret_room::update)
                .run_if(secret_room::not_warping)
                .run_if(in_state(Screen::Run)),
        )
        .add_systems(
            Update,
            movement::spread_stun_on_death
                .after(movement::orbital_attack)
                .run_if(in_state(Screen::Run)),
        )
        .add_systems(Update, manage_cursor_capture)
        .add_systems(
            PostUpdate,
            sync_enemy_audio.before(bevy::transform::TransformSystems::Propagate),
        )
        .add_systems(OnExit(Screen::Run), despawn_enemy_audio)
        .add_systems(Update, controller_feedback)
        .add_systems(
            Update,
            movement::camera_follow
                .after(secret_room::update)
                .run_if(secret_room::not_warping)
                .run_if(gameplay_camera_active),
        )
        .add_systems(
            Update,
            (
                auto_fire.after(movement::move_player),
                boss::update_attacks,
                enemy_ranged_fire,
                movement::move_shots,
                movement::orbital_attack,
                movement::move_hostile_shots,
                movement::move_enemies,
                movement::swag_trail.after(movement::move_player),
                movement::animate_boss_death,
                movement::move_followers,
                movement::blob_spit,
                movement::animate_pickups,
                movement::animate_pickup_collection,
                collect,
                level_up,
                animate,
                hud,
                finish_run,
            )
                .after(secret_room::update)
                .run_if(secret_room::not_warping)
                .run_if(in_state(Screen::Run)),
        );
    app.add_systems(
        Update,
        movement::move_player
            .run_if(secret_room::not_warping)
            .run_if(in_state(Screen::Run)),
    );
    app.add_systems(
        Update,
        billboard
            .after(secret_room::update)
            .after(movement::camera_follow)
            .run_if(in_state(Screen::Run)),
    );
    app.add_systems(
        PostUpdate,
        (
            sprites::sync_world_sprite_meshes,
            sprites::include_sprites_in_lighting,
        )
            .before(bevy::transform::TransformSystems::Propagate),
    );
    ux::configure_intro(&mut app);
    ux::configure_reward_wheel(&mut app);
    app.add_systems(
        Update,
        secret_room::update
            .after(movement::move_player)
            .before(tick)
            .before(collect)
            .before(movement::camera_follow)
            .run_if(in_state(Screen::Run)),
    );
    app.add_systems(
        Update,
        shop_scene::budget_daylight_shadows.run_if(in_state(Screen::Run)),
    );
    app.add_systems(
        Update,
        (secret_room::update_portal_light, secret_room::update_timer)
            .after(secret_room::update)
            .run_if(in_state(Screen::Run)),
    );
    shopkeeper::configure(&mut app);
    app.run();
}
fn projectile_light(color: Color, intensity: f32) -> PointLight {
    PointLight {
        color,
        intensity,
        range: 4.0,
        shadows_enabled: false,
        ..default()
    }
}
fn arm_run_frame_capture(mut timer: ResMut<RunFrameCaptureTimer>) {
    timer.0 = Some(Timer::from_seconds(0.75, TimerMode::Once));
}
fn capture_run_frame(
    mut commands: Commands,
    time: Res<Time>,
    mut pending: ResMut<RunFrameCaptureTimer>,
) {
    let ready = pending.0.as_mut().is_some_and(|timer| {
        timer.tick(time.delta());
        timer.just_finished()
    });
    if !ready {
        return;
    }
    pending.0 = None;
    use bevy::render::view::screenshot::{Screenshot, save_to_disk};

    commands
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk("title_overlay_run.png"));
}
fn report_render_state(
    cameras: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    screen: Res<State<Screen>>,
    title_roots: Query<Entity, With<ux::TitleScreen>>,
    image_nodes: Query<Entity, With<ImageNode>>,
    players: Query<
        (
            &Transform,
            Option<&Visibility>,
            Option<&InheritedVisibility>,
            Option<&ViewVisibility>,
        ),
        With<Player>,
    >,
    meshes: Query<&ViewVisibility, With<Mesh3d>>,
    world_meshes: Query<&ViewVisibility, (With<Mesh3d>, With<World>)>,
    sprites: Query<&ViewVisibility, With<Sprite>>,
    mut last_reported: Local<Option<Screen>>,
) {
    if *last_reported == Some(*screen.get()) {
        return;
    }
    let (
        Ok((camera, camera_transform)),
        Ok((player_transform, visibility, inherited, player_view)),
    ) = (cameras.single(), players.single())
    else {
        return;
    };
    let visible_meshes = meshes.iter().filter(|visibility| visibility.get()).count();
    let visible_world_meshes = world_meshes
        .iter()
        .filter(|visibility| visibility.get())
        .count();
    let visible_sprites = sprites.iter().filter(|visibility| visibility.get()).count();
    info!(
        "Render probe: screen={:?}, title_roots={}, image_nodes={}, cameras={}, active={}, camera_pos={:?}, player_pos={:?}, player_visibility={:?}/{}/{}, visible_meshes={}/{}, visible_world_meshes={}/{}, visible_sprites={}/{}",
        screen.get(),
        title_roots.iter().count(),
        image_nodes.iter().count(),
        cameras.iter().count(),
        camera.is_active,
        camera_transform.translation(),
        player_transform.translation,
        visibility,
        inherited.is_some_and(|value| value.get()),
        player_view.is_some_and(|value| value.get()),
        visible_meshes,
        meshes.iter().count(),
        visible_world_meshes,
        world_meshes.iter().count(),
        visible_sprites,
        sprites.iter().count()
    );
    *last_reported = Some(*screen.get());
}
fn start_initial_gameplay(
    mut commands: Commands,
    assets: Res<AssetServer>,
    save: Res<Save>,
    mut game: ResMut<Game>,
    tracks: Query<(Entity, &MusicTrack)>,
) {
    info!("Startup: creating gameplay world for direct Run launch");
    start(&mut commands, &assets, &save, &mut game, &tracks);
}

const RUN_VIEW_HEIGHT: f32 = 12.5;
const SHOP_MESH_BOUNDS: &str = include_str!("../data/levels/prop_mesh_bounds.json");

fn shop_mesh_bounds(path: &str) -> Option<[[f64; 3]; 2]> {
    static BOUNDS: OnceLock<HashMap<String, [[f64; 3]; 2]>> = OnceLock::new();
    BOUNDS
        .get_or_init(|| serde_json::from_str(SHOP_MESH_BOUNDS).expect("valid shop mesh bounds"))
        .get(path)
        .copied()
}

fn setup(
    mut c: Commands,
    a: Res<AssetServer>,
    mut audio: ResMut<GameAudio>,
    s: ResMut<Save>,
    mut catalogs: ResMut<SpawnCatalogs>,
    mut effects: ResMut<Assets<EffectAsset>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut splat_materials: ResMut<Assets<effect::SplatMaterial>>,
    mut projectile_materials: ResMut<Assets<effect::ProjectileMaterial>>,
    mut fonts: ResMut<Assets<Font>>,
) {
    let fredoka = Font::try_from_bytes(include_bytes!("../assets/fonts/Fredoka.ttf").to_vec())
        .expect("bundled Fredoka font must be valid");
    fonts
        .insert(AssetId::default(), fredoka)
        .expect("default UI font");
    *catalogs = SpawnCatalogs::load();
    let world_camera = c
        .spawn((
            Camera3d::default(),
            Msaa::Off,
            AmbientLight {
                color: Color::srgb(0.64, 0.72, 1.),
                brightness: 46.,
                ..default()
            },
            // Shared per-fragment transparency for fading walls and gameplay sprites.
            bevy::core_pipeline::oit::OrderIndependentTransparencySettings {
                layer_count: 8,
                alpha_threshold: 1.0 / 255.0,
            },
            RenderLayers::layer(0).with(sprites::WORLD_SPRITE_LAYER),
            CameraMainTextureUsages::default(),
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::FixedVertical {
                    viewport_height: RUN_VIEW_HEIGHT,
                },
                scale: 1.,
                ..OrthographicProjection::default_3d()
            }),
            Transform::from_xyz(10., 10., 10.).looking_at(Vec3::ZERO, Vec3::Y),
            CameraFollowState {
                base_translation: Vec3::new(10., 10., 10.),
                zoom: 1.0,
            },
        ))
        .id();
    c.entity(world_camera).with_children(|children| {
        children.spawn((
            Camera2d,
            Camera {
                order: 1,
                // Clear this independent overlay instead of copying stale MSAA color.
                msaa_writeback: bevy::camera::MsaaWriteback::Off,
                clear_color: ClearColorConfig::Custom(Color::srgba(0.0, 0.0, 0.0, 0.0)),
                output_mode: bevy::camera::CameraOutputMode::Write {
                    blend_state: Some(bevy::render::render_resource::BlendState::ALPHA_BLENDING),
                    clear_color: ClearColorConfig::None,
                },
                ..default()
            },
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::FixedVertical {
                    viewport_height: RUN_VIEW_HEIGHT,
                },
                scale: 1.,
                ..OrthographicProjection::default_3d()
            }),
            Transform::IDENTITY,
        ));
    });
    let writer = ExprWriter::new();
    let init_age = SetAttributeModifier::new(Attribute::AGE, writer.lit(0.).expr());
    let init_lifetime = SetAttributeModifier::new(Attribute::LIFETIME, writer.lit(0.62).expr());
    let init_position = SetPositionSphereModifier {
        center: writer.lit(Vec3::ZERO).expr(),
        radius: writer.lit(0.08).expr(),
        dimension: ShapeDimension::Volume,
    };
    let init_velocity = SetVelocitySphereModifier {
        center: writer.lit(Vec3::ZERO).expr(),
        speed: writer.lit(3.1).expr(),
    };
    let mut impact_gradient = bevy_hanabi::Gradient::new();
    impact_gradient.add_key(0., Vec4::new(1., 1., 1., 1.));
    impact_gradient.add_key(0.36, Vec4::new(1., 0.76, 0.28, 0.92));
    impact_gradient.add_key(1., Vec4::new(1., 0.38, 0.09, 0.));
    let module = writer.finish();
    let splat_mesh = meshes.add(Rectangle::new(1., 1.));
    let splat_material = splat_materials.add(ExtendedMaterial {
        base: StandardMaterial {
            base_color: Color::srgba(1.0, 1.0, 1.0, 0.82),
            alpha_mode: bevy::render::alpha::AlphaMode::Blend,
            unlit: true,
            cull_mode: None,
            ..default()
        },
        extension: effect::SplatExtension {},
    });
    let impact_effect = effects.add(
        EffectAsset::new(24, SpawnerSettings::once(18.0.into()), module)
            .with_name("fluid_impact_splash")
            .with_simulation_space(SimulationSpace::Global)
            .init(init_position)
            .init(init_velocity)
            .init(init_age)
            .init(init_lifetime)
            .render(ColorOverLifetimeModifier::new(impact_gradient))
            .render(SetSizeModifier {
                size: Vec3::new(0.115, 0.24, 0.115).into(),
            })
            .render(OrientModifier::new(OrientMode::AlongVelocity)),
    );
    let projectile_material = projectile_materials.add(ExtendedMaterial {
        base: StandardMaterial {
            base_color: Color::srgb(0.45, 0.85, 1.0),
            unlit: true,
            ..default()
        },
        extension: effect::ProjectileExtension {},
    });
    let player_projectile_material = projectile_materials.add(ExtendedMaterial {
        base: StandardMaterial {
            base_color: Color::srgb(1.0, 0.55, 0.18),
            unlit: true,
            ..default()
        },
        extension: effect::ProjectileExtension {},
    });
    c.insert_resource(CombatEffects {
        impact: impact_effect,
        projectile_ball: meshes.add(Sphere::new(0.18).mesh().ico(2).unwrap()),
        projectile_material,
        player_projectile_material,
        splat_mesh,
        splat_material,
    });
    c.spawn((
        DirectionalLight {
            illuminance: 1550.,
            color: Color::srgb(1., 0.94, 0.84),
            shadows_enabled: true,
            ..default()
        },
        Transform::from_xyz(0., 12., 4.).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    let audio_map = json("data/audio/audio_map.json");
    audio.sfx = audio_map["sfx"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| {
            let path = project_asset_path(value.as_str()?)?;
            Some((key.clone(), a.load(path)))
        })
        .collect();
    for (key, path) in [
        ("warp_enter", "audio/sfx/Warpzone/Allanwarpzone1.mp3"),
        ("warp_exit", "audio/sfx/Warpzone/Allanwarpzone2.mp3"),
    ] {
        audio.sfx.insert(key.into(), a.load(path));
    }
    audio
        .sfx
        .insert("ui_focus".into(), a.load("audio/UI/gta-confirm.ogg"));
    audio
        .sfx
        .insert("ui_confirm".into(), a.load("audio/UI/gta-confirm.ogg"));
    audio
        .sfx
        .insert("ui_back".into(), a.load("audio/UI/gta-back.ogg"));
    audio
        .sfx
        .insert("ui_enter".into(), a.load("audio/UI/gta-menu-enter.ogg"));
    audio
        .sfx
        .insert("pickup".into(), a.load("audio/UI/gta-pick-up.ogg"));
    audio.sfx_volume = setting_float(&s, "sfx_volume", 1.);
    audio.ui_volume = setting_float(&s, "ui_volume", 1.);
    audio.enemy_taunts = audio_map["enemy_taunts"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, directory)| {
            let paths = project_asset_directory_paths(directory.as_str()?);
            (!paths.is_empty()).then(|| {
                let reversed = paths
                    .iter()
                    .filter_map(|path| {
                        let mut parents = Path::new(path).ancestors();
                        let name = parents.next()?.file_name()?.to_str()?;
                        let enemy = parents.nth(1)?.file_name()?.to_str()?;
                        let path = format!("audio/backrooms/{enemy}/{name}.ogg");
                        Path::new("assets")
                            .join(&path)
                            .is_file()
                            .then(|| a.load(path))
                    })
                    .collect();
                audio.reverse_taunts.insert(id.clone(), reversed);
                (
                    id.clone(),
                    paths.into_iter().map(|path| a.load(path)).collect(),
                )
            })
        })
        .collect();
    audio.taunt_chance = audio_map["taunt_on_kill_chance"].as_f64().unwrap_or(0.06) as f32;
    let interval = &audio_map["taunt_interval_sec"];
    audio.taunt_interval = Vec2::new(
        interval[0].as_f64().unwrap_or(8.) as f32,
        interval[1].as_f64().unwrap_or(16.) as f32,
    );
}
fn despawn_enemy_audio(mut commands: Commands, voices: Query<Entity, With<EnemyAudio>>) {
    despawn_entities(&mut commands, voices.iter());
}
fn sync_enemy_audio(
    mut commands: Commands,
    mut voices: Query<(Entity, &mut PlaybackSettings, Option<&AudioSink>), With<EnemyAudio>>,
    screen: Res<State<Screen>>,
    game: Res<Game>,
) {
    for (entity, mut settings, sink) in &mut voices {
        if *screen.get() != Screen::Run || game.ended {
            commands.entity(entity).despawn();
            continue;
        }
        // Settings cover queued assets; the sink preserves already-playing position.
        settings.paused = game.paused;
        if let Some(sink) = sink {
            if game.paused {
                sink.pause();
            } else if sink.is_paused() {
                sink.play();
            }
        }
    }
}
fn worldgen_theme(value: &serde_json::Value) -> worldgen::Theme {
    let generation = &value["generation"];
    let props = value["props"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|prop| {
            let mut size = prop["size"]
                .as_array()
                .map(|values| {
                    [
                        values.first().and_then(|v| v.as_f64()).unwrap_or(1.),
                        values.get(1).and_then(|v| v.as_f64()).unwrap_or(1.),
                        values.get(2).and_then(|v| v.as_f64()).unwrap_or(1.),
                    ]
                })
                .unwrap_or([1.; 3]);
            let mesh = prop["mesh"].as_str();
            let mesh_scale = prop["mesh_scale"].as_f64();
            if let Some(bounds) = mesh
                .and_then(project_asset_path)
                .as_deref()
                .and_then(shop_mesh_bounds)
            {
                let scale = mesh_scale.unwrap_or(1.);
                size = std::array::from_fn(|i| (bounds[1][i] - bounds[0][i]) * scale);
            }
            worldgen::PropDef {
                shape: prop["shape"].as_str().map(str::to_owned),
                size: Some(size),
                color: prop["color"].as_str().map(str::to_owned),
                weight: prop["weight"].as_f64().unwrap_or(1.),
                role: prop["role"].as_str().unwrap_or("").to_owned(),
                placement: prop["placement"].as_str().unwrap_or("floor").to_owned(),
                mesh: mesh.map(str::to_owned),
                mesh_scale,
                mount_height: prop["mount_height"].as_f64(),
            }
        })
        .collect();
    worldgen::Theme {
        id: value["id"].as_str().unwrap_or("unknown").to_owned(),
        generation: worldgen::GenParams {
            arena_size: [
                generation["arena_size"][0].as_f64().unwrap_or(42.),
                generation["arena_size"][1].as_f64().unwrap_or(42.),
            ],
            min_clearance: generation["min_clearance"].as_f64().unwrap_or(3.),
            spawn_clear_radius: generation["spawn_clear_radius"].as_f64().unwrap_or(4.5),
            algorithm: "dungeon".into(),
            prop_density: generation["prop_density"].as_f64().unwrap_or(0.03),
        },
        props,
    }
}
fn shop_texture_candidates(surface: &str) -> Vec<String> {
    fn collect(dir: &Path, root: &Path, out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect(&path, root, out);
            } else if path
                .extension()
                .is_some_and(|extension| extension == "webp")
            {
                let is_root_image = path.parent() == Some(root);
                let is_diffuse = path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .is_some_and(|stem| stem.starts_with("diffuse"));
                if is_root_image || is_diffuse {
                    let path_text = path.to_string_lossy();
                    if let Some(relative) = path_text.strip_prefix("assets/") {
                        out.push(relative.to_owned());
                    }
                }
            }
        }
    }
    let root = Path::new("assets/textures/Theme/Default Shop").join(surface);
    let mut paths = Vec::new();
    collect(&root, &root, &mut paths);
    paths.sort();
    paths
}

fn stage_texture_index(
    count: usize,
    seed: u64,
    day: u32,
    theme_index: usize,
    salt: u64,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let mut rng = StdRng::seed_from_u64(world_seed_for_day(seed, 1, theme_index) ^ salt);
    Some((rng.random_range(0..count) + day.saturating_sub(1) as usize) % count)
}

fn stage_texture(
    paths: &[String],
    seed: u64,
    day: u32,
    theme_index: usize,
    salt: u64,
) -> Option<String> {
    stage_texture_index(paths.len(), seed, day, theme_index, salt).map(|index| paths[index].clone())
}

fn world_seed_for_day(seed: u64, day: u32, theme_index: usize) -> u64 {
    let mut value = seed
        ^ (day as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (theme_index as u64).wrapping_mul(0xD1B5_4A32_D192_ED03);
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

fn apply_base_player_stats(g: &mut Game, cfg: &serde_json::Value) {
    g.max_hearts = cfg["player_base"]["max_hearts"].as_i64().unwrap_or(3) as i32;
    g.move_speed = cfg["player_base"]["move_speed"].as_f64().unwrap_or(4.4) as f32;
    g.move_acceleration = cfg["player_base"]["move_acceleration"]
        .as_f64()
        .unwrap_or(75.) as f32;
    g.ground_friction = cfg["player_base"]["ground_friction"]
        .as_f64()
        .unwrap_or(5.2) as f32;
    g.projectile_count = cfg["player_base"]["projectile_count"].as_u64().unwrap_or(1) as u32;
    g.damage = cfg["player_base"]["damage"].as_f64().unwrap_or(10.) as f32;
    g.fire_interval = cfg["player_base"]["fire_interval_sec"]
        .as_f64()
        .unwrap_or(0.9) as f32;
    g.attack_range = cfg["player_base"]["attack_range"].as_f64().unwrap_or(12.) as f32;
    g.projectile_speed = cfg["player_base"]["projectile_speed"]
        .as_f64()
        .unwrap_or(14.) as f32;
    g.hearts = g.max_hearts;
}

fn start(
    c: &mut Commands,
    a: &AssetServer,
    s: &Save,
    g: &mut Game,
    tracks: &Query<(Entity, &MusicTrack)>,
) {
    *g = Game::default();
    g.level = s.num("/progress/highest_level_unlocked", 1).max(1) as u32;
    let cfg = json("data/balance/run_curves.json");
    g.duration = survival(g.level, &cfg);
    g.config = cfg.clone();
    let objectives = json("data/balance/objectives.json");
    let choices = objectives["objectives"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if !choices.is_empty() {
        let index = (g.level as usize - 1) % choices.len();
        g.objective = choices[index].clone();
        g.objective_progress = 0;
        g.objective_complete = false;
    }
    g.spawn_timer = 1.5;
    g.spawn_counter = 0;
    g.blob_respawn = 0.;
    g.powerup_rate_mult = 1.;
    g.damage_boost_mult = 1.;
    g.damage_boosts.clear();
    g.speed_boost_mult = 1.;
    g.speed_boosts.clear();
    g.invincible_timer = 0.;
    g.freeze_timer = 0.;
    g.vacuum_timer = 0.;
    g.paused = false;
    g.xp = 0.;
    g.run_level = 0;
    g.shield = 0;
    g.damage_mult = 1.;
    g.projectile_damage_mult = 1.;
    g.speed_mult = 1.;
    g.projectile_speed_mult = 1.;
    g.projectile_range_mult = 1.;
    g.projectile_split_count = 0;
    g.projectile_stun_chance = 0.;
    g.projectile_stun_duration = 0.;
    g.projectile_crit_chance = 0.;
    g.projectile_crit_damage_mult = 1.;
    g.stunned_damage_mult = 1.;
    g.stun_spread_enabled = false;
    g.projectile_bounces = 0;
    g.projectile_pierce = 0;
    g.projectile_scale = 1.;
    g.shawarma_max_add = 0;
    g.shawarma_xp_mult = 1.;
    g.shawarma_spawn_rate_mult = 1.;
    g.shawarma_pickup_range_mult = 1.;
    g.shawarma_pickup_speed_mult = 1.;
    g.powerup_count_add = 0;
    g.nova_interval = 0.;
    g.nova_timer = 0.;
    g.orbital_count = 0;
    g.orbital_damage = 1.;
    g.orbital_scale = 1.;
    g.orbital_speed = 1.;
    g.orbital_knockback = 0.;
    g.orbital_angle = 0.;
    g.orbital_hit_timer = 0.;
    g.pending_choices = false;
    g.card_choices.clear();
    g.time = 0.;
    g.boss = false;
    g.blobs = 0;
    g.seed = rand::rng().random::<u64>();
    g.warning = -1.;
    g.boss_spawned = false;
    g.ended = false;
    g.result_shown = false;
    g.result_timer = 0.;
    g.victory = false;
    g.victory_timer = 0.;
    g.hit_cooldown = 0.;
    g.hit_shake_timer = 0.;
    g.hit_shake_strength = 0.;
    g.follower_hit_cooldown = 0.;
    g.fire_timer = 0.;
    g.buritto_timer = 5.;
    g.buritto_count = 0;
    g.buritto_delay = 5.;
    g.goon_blast_count = 0;
    g.goon_blast_range = 3.5;
    g.blob_spit_chance = 0.0;
    g.blob_spit_range = 4.0;
    g.blob_spit_speed = 12.0;
    g.goon_blast_delay = 10.;
    g.goon_blast_timer = 10.;
    g.goon_luck = 0.35;
    g.goon_stagger_duration = 1.5;
    g.swag_trail_count = 0;
    g.swag_trail_duration = 5.0;
    g.swag_trail_width = 0.65;
    g.swag_trail_dps = 4.0;
    g.swag_trail_slow = 0.30;
    g.swag_trail_interval = 0.35;
    apply_base_player_stats(g, &cfg);
    card::apply_loadout(g, s);
    let mut themes = fs::read_dir("data/levels")
        .unwrap()
        .flatten()
        .filter_map(|e| serde_json::from_slice::<serde_json::Value>(&fs::read(e.path()).ok()?).ok())
        .filter(|v| v.get("generation").is_some() && v["id"] != "shop_classic")
        .collect::<Vec<_>>();
    themes.sort_by_key(|v| v["order"].as_u64().unwrap_or(999));
    let selected_theme_index = g.level.saturating_sub(1) as usize % themes.len();
    let mut theme = themes[selected_theme_index].clone();
    // Keep each stage multi-room while preserving its selected props and textures.
    theme["generation"]["algorithm"] = serde_json::json!("dungeon");
    let world_seed = world_seed_for_day(g.seed, g.level, selected_theme_index);
    let floor_textures = shop_texture_candidates("floor");
    let wall_textures = shop_texture_candidates("wall");
    if let Some(path) = stage_texture(
        &floor_textures,
        g.seed,
        g.level,
        selected_theme_index,
        0xF100_2F1,
    ) {
        theme["textures"]["floor"] = serde_json::json!(format!("res://assets/{path}"));
    }
    if let Some(path) = stage_texture(
        &wall_textures,
        g.seed,
        g.level,
        selected_theme_index,
        0xA11_7A11,
    ) {
        theme["textures"]["wall"] = serde_json::json!(format!("res://assets/{path}"));
    }
    info!(
        "Stage textures: floor={}, wall={}",
        theme["textures"]["floor"], theme["textures"]["wall"]
    );
    let room_prop_pool = json("data/levels/room_prop_pool.json");
    if let (Some(theme_props), Some(pool_props)) = (
        theme["props"].as_array_mut(),
        room_prop_pool["props"].as_array(),
    ) {
        theme_props.extend(pool_props.iter().cloned());
    }
    let layout = worldgen::generate_seeded(g.level as i32, &worldgen_theme(&theme), world_seed);
    info!(
        "Worldgen level {} theme {} seed {}: {} props, {} walkable cells, {:.1}% reachable, {} attempt(s)",
        layout.level,
        layout.theme_id,
        world_seed,
        layout.props.len(),
        layout.walkable_points.len(),
        layout.reachable_ratio * 100.,
        layout.attempts
    );
    if !layout.ok {
        warn!(
            "Worldgen exhausted retries; using open fallback for {}",
            layout.theme_id
        );
    }
    apply_layout_geometry(g, &layout);
    g.backroom_target = Some(secret_room::portal_position(g, &layout.props));
    secret_room::preload(c, a);
    g.blob_max = theme["spawns"]["shawarma_max"].as_u64().unwrap_or(20) as usize;
    g.blob_respawn_interval = theme["spawns"]["shawarma_respawn_sec"]
        .as_f64()
        .unwrap_or(2.5) as f32;
    let interval = theme["spawns"]["powerup_interval_sec"].as_array();
    g.powerup_interval = interval
        .map(|a| {
            Vec2::new(
                a[0].as_f64().unwrap_or(18.) as f32,
                a[1].as_f64().unwrap_or(32.) as f32,
            )
        })
        .unwrap_or(Vec2::new(18., 32.));
    g.powerup_timer = g.powerup_interval.x;
    g.lootbox_chance = theme["spawns"]["lootbox_chance"].as_f64().unwrap_or(0.15) as f32;

    let floor_texture = theme["textures"]["floor"]
        .as_str()
        .and_then(project_asset_path)
        .map(|path| a.load::<Image>(path));
    let tile_mesh = a.add(Cuboid::new(1., 0.05, 1.).into());
    let floor_materials = [
        a.add(StandardMaterial {
            base_color: hex(theme["colors"]["floor"].as_str().unwrap_or("#4a4f57")),
            base_color_texture: floor_texture.clone(),
            uv_transform: Affine2::from_scale(Vec2::splat(2.)),
            perceptual_roughness: 0.95,
            ..default()
        }),
        a.add(StandardMaterial {
            base_color: hex(theme["colors"]["floor_alt"].as_str().unwrap_or("#42464e")),
            base_color_texture: floor_texture.clone(),
            uv_transform: Affine2::from_scale(Vec2::splat(2.)),
            perceptual_roughness: 0.95,
            ..default()
        }),
    ];
    if let Some(image) = floor_texture {
        c.spawn((
            TiledTexture {
                image,
                configured: false,
            },
            World,
        ));
    }
    if !layout.floor_tiles.is_empty() {
        let room_materials = shop_scene::floor_materials(a);
        for (index, &(x, z)) in layout.floor_tiles.iter().enumerate() {
            c.spawn((
                Mesh3d(tile_mesh.clone()),
                MeshMaterial3d(
                    layout
                        .floor_roles
                        .get(&(x.round() as i32, z.round() as i32))
                        .map(|role| room_materials[shop_scene::room_index(*role)].clone())
                        .unwrap_or_else(|| floor_materials[index & 1].clone()),
                ),
                Transform::from_xyz(x as f32, -0.025, z as f32).with_scale(Vec3::new(2., 1., 2.)),
                World,
            ));
        }
    } else {
        let tiles_x = g.arena.x.ceil() as i32;
        let tiles_z = g.arena.y.ceil() as i32;
        for x in 0..tiles_x {
            for z in 0..tiles_z {
                let start_x = -g.arena.x * 0.5 + x as f32;
                let start_z = -g.arena.y * 0.5 + z as f32;
                let sx = (g.arena.x * 0.5 - start_x).min(1.);
                let sz = (g.arena.y * 0.5 - start_z).min(1.);
                c.spawn((
                    Mesh3d(tile_mesh.clone()),
                    MeshMaterial3d(floor_materials[((x + z) & 1) as usize].clone()),
                    Transform::from_xyz(start_x + sx * 0.5, -0.025, start_z + sz * 0.5)
                        .with_scale(Vec3::new(sx, 1., sz)),
                    World,
                ));
            }
        }
    }
    let mut decal_tiles = g.floor_tiles.clone();
    if decal_tiles.is_empty() {
        for x in 0..g.arena.x.ceil() as i32 {
            for z in 0..g.arena.y.ceil() as i32 {
                let start_x = -g.arena.x * 0.5 + x as f32;
                let start_z = -g.arena.y * 0.5 + z as f32;
                let sx = (g.arena.x * 0.5 - start_x).min(1.);
                let sz = (g.arena.y * 0.5 - start_z).min(1.);
                decal_tiles.push(Vec2::new(start_x + sx * 0.5, start_z + sz * 0.5));
            }
        }
    }
    effect::spawn_map_decals(c, a, &decal_tiles, g.player_spawn, world_seed);
    build_world(c, a, g, &theme, &layout);
    let skin =
        s.0.pointer("/allans/equipped")
            .and_then(|x| x.as_str())
            .unwrap_or("player1");
    let player = c
        .spawn((
            Player {
                vel: Vec3::ZERO,
                left: false,
                frame: 0.,
                eat_timer: 0.,
                turn_timer: 0.,
                mouse_pending: Vec2::ZERO,
                mouse_direction: Vec2::ZERO,
                auto_move_speed: 1.0,
            },
            Transform::from_xyz(
                layout.player_spawn.0 as f32,
                layout.player_spawn.1 as f32,
                layout.player_spawn.2 as f32,
            ),
            (
                Visibility::default(),
                InheritedVisibility::VISIBLE,
                ViewVisibility::default(),
            ),
            World,
        ))
        .id();
    c.entity(player).with_children(|ch| {
        ch.spawn((
            Sprite {
                image: a.load(format!("sprites/allan/{skin}.webp")),
                rect: Some(Rect::new(0., 0., 879., 1185.)),
                ..default()
            },
            Transform::from_xyz(0., 1.07, 0.).with_scale(Vec3::splat(0.0018)),
            Allan,
            World,
        ));
    });
    let initial_blobs = g.blob_max.saturating_add(g.shawarma_max_add);
    spawn_blobs(c, a, g, initial_blobs);
    spawn_orbitals(c, a);
    ux::run_hud(c, a, g);
    set_music(c, tracks, a, s, "gameplay");
}
fn spawn_nova(
    commands: &mut Commands,
    game: &Game,
    effects: &CombatEffects,
    origin: Vec2,
    count: u32,
) {
    for i in 0..count {
        let angle = std::f32::consts::TAU * i as f32 / count.max(1) as f32;
        let ttl = 2.;
        let velocity = Vec2::from_angle(angle) * game.projectile_speed * game.projectile_speed_mult;
        commands.spawn((
            Shot {
                velocity,
                damage: game.damage
                    * game.damage_mult
                    * game.damage_boost_mult
                    * game.motion_damage
                    * game.projectile_damage_mult,
                radius: 0.3 * game.projectile_scale,
                ttl,
                distance_travelled: 0.,
                max_distance: game.projectile_speed * ttl * game.projectile_range_mult,
                pierces_left: game.projectile_pierce,
                bounces_left: game.projectile_bounces,
                split_on_hit: game.projectile_split_count > 0,
                primary_projectile: true,
                hit_entities: Vec::new(),
            },
            projectile_light(Color::srgb(1.0, 0.55, 0.18), 500.0),
            Mesh3d(effects.projectile_ball.clone()),
            MeshMaterial3d(effects.player_projectile_material.clone()),
            Transform::from_xyz(origin.x, 0.7, origin.y)
                .with_scale(Vec3::splat(game.projectile_scale)),
            World,
        ));
    }
}
fn spawn_orbitals(commands: &mut Commands, assets: &AssetServer) {
    let bearing_scene = assets.load("models/Other/bearing.glb#Scene0");
    for i in 0..12 {
        commands.spawn((
            Orbital(i),
            SceneRoot(bearing_scene.clone()),
            Transform::from_xyz(0., -10., 0.).with_scale(Vec3::splat(0.015)),
            World,
        ));
    }
}
fn random_walkable_position(game: &Game, rng: &mut StdRng, min_from_start: f32) -> Vec2 {
    if !game.walkable_points.is_empty() {
        for _ in 0..64 {
            let point = game.walkable_points[rng.random_range(0..game.walkable_points.len())];
            if point.distance(game.player_spawn) >= min_from_start {
                return point;
            }
        }
        return *game
            .walkable_points
            .iter()
            .max_by(|a, b| {
                a.distance_squared(game.player_spawn)
                    .total_cmp(&b.distance_squared(game.player_spawn))
            })
            .unwrap();
    }
    loop {
        let point = Vec2::new(
            rng.random_range(-game.arena.x * 0.5 + 1.5..game.arena.x * 0.5 - 1.5),
            rng.random_range(-game.arena.y * 0.5 + 1.5..game.arena.y * 0.5 - 1.5),
        );
        if point.distance(game.player_spawn) >= min_from_start {
            return point;
        }
    }
}

fn spawn_powerup(
    commands: &mut Commands,
    assets: &AssetServer,
    game: &mut Game,
    catalogs: &SpawnCatalogs,
) {
    let pool = &catalogs.powerups;
    if pool.is_empty() {
        return;
    }

    let mut rng = StdRng::seed_from_u64(game.seed.wrapping_add(game.spawn_counter));
    game.spawn_counter += 1;
    let total: f32 = pool
        .iter()
        .map(|d| d["weight"].as_f64().unwrap_or(1.) as f32)
        .sum();
    let mut roll = rng.random_range(0.0..total.max(0.001));
    let def = pool
        .iter()
        .find(|d| {
            roll -= d["weight"].as_f64().unwrap_or(1.) as f32;
            roll <= 0.
        })
        .unwrap_or(&pool[0])
        .clone();
    let icon = def["image"]
        .as_str()
        .unwrap_or("sprites/items/powerups/default.webp")
        .to_owned();
    let pos = random_walkable_position(game, &mut rng, 4.0);
    commands.spawn((
        PowerupPickup(def),
        PickupFloat {
            base_y: 0.6,
            phase: rng.random_range(0.0..std::f32::consts::TAU),
        },
        Sprite {
            image: assets.load(icon.to_owned()),
            custom_size: Some(Vec2::splat(0.7)),
            ..default()
        },
        Transform::from_xyz(pos.x, 0.6, pos.y),
        World,
    ));
}
fn spawn_blobs(commands: &mut Commands, assets: &AssetServer, game: &mut Game, count: usize) {
    let mut rng = StdRng::seed_from_u64(game.seed.wrapping_add(game.spawn_counter));
    game.spawn_counter += 1;
    for _ in 0..count {
        let pos = random_walkable_position(game, &mut rng, 4.0);
        let file = if rng.random_bool(0.5) {
            "sprites/items/blobs/shawarma.webp"
        } else {
            "sprites/items/blobs/doinair.webp"
        };
        spawn_blob_at(
            commands,
            assets,
            pos,
            file,
            rng.random_range(0.0..std::f32::consts::TAU),
        );
    }
}

fn spawn_blob_at(
    c: &mut Commands,
    a: &AssetServer,
    position: Vec2,
    image: &'static str,
    phase: f32,
) {
    c.spawn((
        Blob,
        PickupFloat { base_y: 0.4, phase },
        Sprite {
            image: a.load(image),
            custom_size: Some(Vec2::new(0.8, 0.53)),
            ..default()
        },
        Transform::from_xyz(position.x, 0.4, position.y),
        World,
    ));
}

fn wall_inward_normal(x: f32, z: f32, along_x: bool, floor_tiles: &[(f64, f64)]) -> Vec3 {
    let has_floor = |fx: f32, fz: f32| {
        floor_tiles
            .iter()
            .any(|&(tx, tz)| (tx - fx as f64).abs() < 0.01 && (tz - fz as f64).abs() < 0.01)
    };
    if along_x {
        if has_floor(x, z + 1.) {
            Vec3::Z
        } else {
            Vec3::NEG_Z
        }
    } else if has_floor(x + 1., z) {
        Vec3::X
    } else {
        Vec3::NEG_X
    }
}

fn spawn_wall_print(
    commands: &mut Commands,
    assets: &AssetServer,
    position: Vec3,
    normal: Vec3,
    size: Vec2,
    image_material: Handle<StandardMaterial>,
    paper_material: Handle<StandardMaterial>,
    pin_material: Handle<StandardMaterial>,
) {
    let rotation = Quat::from_rotation_y(normal.x.atan2(normal.z));
    let center = position + normal * 0.112;
    let backing = assets.add(Cuboid::new(size.x + 0.07, size.y + 0.07, 0.014).into());
    let image = assets.add(Rectangle::new(size.x, size.y).into());
    commands.spawn((
        Mesh3d(backing),
        MeshMaterial3d(paper_material),
        Transform::from_translation(center).with_rotation(rotation),
        World,
    ));
    commands.spawn((
        Mesh3d(image),
        MeshMaterial3d(image_material),
        Transform::from_translation(center + normal * 0.009).with_rotation(rotation),
        World,
    ));
    commands.spawn((
        Mesh3d(assets.add(Cuboid::new(0.045, 0.045, 0.03).into())),
        MeshMaterial3d(pin_material),
        Transform::from_translation(center + Vec3::Y * (size.y * 0.5 - 0.025) + normal * 0.018)
            .with_rotation(rotation),
        World,
    ));
}

fn apply_layout_geometry(g: &mut Game, layout: &worldgen::LayoutResult) {
    g.floor_tiles = layout
        .floor_tiles
        .iter()
        .map(|(x, z)| Vec2::new(*x as f32, *z as f32))
        .collect();
    g.map_bounds = movement::generated_floor_bounds(&g.floor_tiles);
    if let Some((min, max)) = g.map_bounds {
        g.arena = max - min;
    } else {
        g.arena = Vec2::new(layout.arena_size.0 as f32, layout.arena_size.1 as f32);
    }
    g.walkable_points = layout
        .walkable_points
        .iter()
        .map(|(x, _, z)| Vec2::new(*x as f32, *z as f32))
        .collect();
    g.player_spawn = Vec2::new(layout.player_spawn.0 as f32, layout.player_spawn.2 as f32);
}

fn prop_obstacle(prop: &worldgen::Prop) -> Obstacle {
    let (sin, cos) = (prop.rot as f32).to_radians().sin_cos();
    let (x, z) = (prop.size[0] as f32, prop.size[2] as f32);
    Obstacle {
        center: Vec2::new(prop.pos.0 as f32, prop.pos.1 as f32),
        half: Vec2::new(
            (cos.abs() * x + sin.abs() * z) * 0.5,
            (sin.abs() * x + cos.abs() * z) * 0.5,
        ) + Vec2::splat(0.35),
    }
}

fn build_world(
    c: &mut Commands,
    a: &AssetServer,
    g: &Game,
    t: &serde_json::Value,
    layout: &worldgen::LayoutResult,
) {
    let h = g.arena * 0.5;
    let wall_texture = t["textures"]["wall"]
        .as_str()
        .and_then(project_asset_path)
        .map(|path| a.load(path));
    if let Some(image) = wall_texture.clone() {
        c.spawn((
            TiledTexture {
                image,
                configured: false,
            },
            World,
        ));
    }
    if !layout.floor_tiles.is_empty() {
        shop_scene::floor_occlusion(c, a, layout);
        let wall_height = 3.2;
        let wall_thickness = 0.2;
        let wall_color = hex(t["colors"]["wall"].as_str().unwrap_or("#4a4f57"));
        let raster = a.add(ShaderWallMaterial {
            base: StandardMaterial {
                base_color: wall_color,
                base_color_texture: wall_texture.clone(),
                uv_transform: Affine2::from_scale(Vec2::splat(2.)),
                perceptual_roughness: 0.95,
                alpha_mode: bevy::render::alpha::AlphaMode::Blend,
                ..default()
            },
            extension: WallExtension {
                fade_origin_and_view: Vec4::ZERO,
            },
        });
        let meshes = [
            a.add(Cuboid::new(2.0, wall_height, wall_thickness).into()),
            a.add(Cuboid::new(wall_thickness, wall_height, 2.0).into()),
        ];
        let wall_segments = code_wall_segments(&layout.floor_tiles);
        let windows: HashMap<_, _> = layout
            .props
            .iter()
            .filter(|p| p.shape == "daylight_window")
            .map(|p| {
                (
                    (
                        (p.pos.0 * 10.).round() as i32,
                        (p.pos.1 * 10.).round() as i32,
                    ),
                    p,
                )
            })
            .collect();

        let mut rng = StdRng::seed_from_u64(g.seed ^ 0xA11A_77E5);
        let poster_index =
            (!wall_segments.is_empty()).then(|| rng.random_range(0..wall_segments.len()));
        let mut photo_paths = fs::read_dir("assets/UI/Allan")
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| matches!(extension.to_str(), Some("jpg" | "png")))
            })
            .filter_map(|path| path.strip_prefix("assets/").ok().map(Path::to_path_buf))
            .map(|path| path.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        photo_paths.sort();
        photo_paths.shuffle(&mut rng);
        let mut photo_slots = (0..wall_segments.len())
            .filter(|index| Some(*index) != poster_index)
            .collect::<Vec<_>>();
        photo_slots.shuffle(&mut rng);
        let photo_placements = photo_slots
            .into_iter()
            .zip(photo_paths.into_iter().take(4))
            .collect::<HashMap<_, _>>();
        let paper_material = a.add(StandardMaterial {
            base_color: Color::srgb(0.93, 0.90, 0.81),
            unlit: true,
            ..default()
        });
        let pin_material = a.add(StandardMaterial {
            base_color: Color::srgb(0.66, 0.08, 0.06),
            unlit: true,
            ..default()
        });
        let poster_material = a.add(StandardMaterial {
            base_color_texture: Some(a.load("textures/decal/Poster01.webp")),
            unlit: true,
            cull_mode: None,
            ..default()
        });
        for (index, (x, z, along_x)) in wall_segments.into_iter().enumerate() {
            if let Some(window) = windows.get(&((x * 10.).round() as i32, (z * 10.).round() as i32))
            {
                shop_scene::window(c, a, window, raster.clone());
                continue;
            }
            let mesh_handle = meshes[usize::from(!along_x)].clone();
            let center = Vec3::new(x, wall_height * 0.5, z);
            let half = if along_x {
                Vec3::new(1.0, wall_height * 0.5, wall_thickness * 0.5)
            } else {
                Vec3::new(wall_thickness * 0.5, wall_height * 0.5, 1.0)
            };
            c.spawn((
                Mesh3d(mesh_handle.clone()),
                MeshMaterial3d(raster.clone()),
                Transform::from_translation(center),
                Obstacle {
                    center: Vec2::new(x, z),
                    half: Vec2::new(half.x, half.z),
                },
                World,
            ));
            let normal = wall_inward_normal(x, z, along_x, &layout.floor_tiles);
            if Some(index) == poster_index {
                spawn_wall_print(
                    c,
                    a,
                    Vec3::new(x, 1.85, z),
                    normal,
                    Vec2::new(0.72, 1.04),
                    poster_material.clone(),
                    paper_material.clone(),
                    pin_material.clone(),
                );
            }
            if let Some(path) = photo_placements.get(&index) {
                let image_material = a.add(StandardMaterial {
                    base_color_texture: Some(a.load(path.clone())),
                    unlit: true,
                    cull_mode: None,
                    ..default()
                });
                spawn_wall_print(
                    c,
                    a,
                    Vec3::new(x, 1.62, z),
                    normal,
                    Vec2::new(0.38, 0.50),
                    image_material,
                    paper_material.clone(),
                    pin_material.clone(),
                );
            }
            if index % 5 == 0 {
                let decal_rotation = if along_x {
                    Quat::IDENTITY
                } else {
                    Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)
                };
                c.spawn((
                    Sprite {
                        image: a.load("textures/decal/leak-stain.webp"),
                        color: Color::srgba(1., 1., 1., 0.82),
                        custom_size: Some(Vec2::new(0.55, 0.75)),
                        ..default()
                    },
                    Transform::from_xyz(
                        x + if along_x { 0.0 } else { 0.106 },
                        0.9 + (index % 3) as f32 * 0.55,
                        z + if along_x { 0.106 } else { 0.0 },
                    )
                    .with_rotation(decal_rotation),
                    World,
                ));
            }
        }
    }
    if layout.floor_tiles.is_empty() {
        for (p, size) in [
            (
                Vec3::new(0., 1., -h.y - 0.5),
                Vec3::new(g.arena.x + 2., 2., 1.),
            ),
            (
                Vec3::new(0., 1., h.y + 0.5),
                Vec3::new(g.arena.x + 2., 2., 1.),
            ),
            (Vec3::new(-h.x - 0.5, 1., 0.), Vec3::new(1., 2., g.arena.y)),
            (Vec3::new(h.x + 0.5, 1., 0.), Vec3::new(1., 2., g.arena.y)),
        ] {
            let wall = c
                .spawn((
                    Mesh3d(a.add(Cuboid::new(size.x, size.y, size.z).into())),
                    MeshMaterial3d(a.add(ShaderWallMaterial {
                        base: StandardMaterial {
                            base_color: hex(t["colors"]["wall"].as_str().unwrap_or("#6b5a45")),
                            base_color_texture: wall_texture.clone(),
                            uv_transform: Affine2::from_scale(Vec2::splat(6.)),
                            alpha_mode: bevy::render::alpha::AlphaMode::Blend,
                            perceptual_roughness: 0.95,
                            ..default()
                        },
                        extension: WallExtension {
                            fade_origin_and_view: Vec4::ZERO,
                        },
                    })),
                    Transform::from_translation(p),
                    Obstacle {
                        center: Vec2::new(p.x, p.z),
                        half: Vec2::new(size.x * 0.5, size.z * 0.5),
                    },
                    World,
                ))
                .id();
            if let Some(image) = wall_texture.clone() {
                c.entity(wall).insert(TiledTexture {
                    image,
                    configured: false,
                });
            }
        }
    }
    for prop in &layout.props {
        if prop.shape == "daylight_window" {
            continue;
        }
        let size = Vec3::new(
            prop.size[0] as f32,
            prop.size[1] as f32,
            prop.size[2] as f32,
        );
        let pos = Vec2::new(prop.pos.0 as f32, prop.pos.1 as f32);
        let floor_mesh = prop.shape == "mesh" && prop.placement != "on_wall";
        let y = prop.mount_height.unwrap_or_else(|| {
            if floor_mesh {
                0.0
            } else {
                (size.y * 0.5) as f64
            }
        }) as f32;
        let rotation = Quat::from_rotation_y((prop.rot as f32).to_radians());
        let obstacle = prop_obstacle(prop);

        let color = hex(&prop.color);
        let base_color_texture = if prop.role == "wall" {
            wall_texture.clone()
        } else {
            None
        };
        let path = prop
            .mesh
            .as_deref()
            .unwrap_or("")
            .trim_start_matches("res://");
        let transform = Transform::from_xyz(pos.x, y, pos.y).with_rotation(rotation);
        if prop.shape == "counter" {
            shop_scene::counter(c, a, transform);
            c.spawn((obstacle, transform, World));
        } else if prop.shape == "mesh" && !path.is_empty() && Path::new(path).is_file() {
            let asset_path = path.strip_prefix("assets/").unwrap_or(path);
            let scale = prop.mesh_scale.unwrap_or(1.) as f32;
            let mut transform = transform.with_scale(Vec3::splat(scale));
            if let Some([min, max]) = shop_mesh_bounds(asset_path) {
                let offset = Vec3::new(
                    ((min[0] + max[0]) * 0.5) as f32,
                    if floor_mesh { min[1] as f32 } else { 0. },
                    ((min[2] + max[2]) * 0.5) as f32,
                );
                transform.translation -= rotation * (offset * scale);
            }
            if prop.placement == "on_wall" {
                c.spawn((
                    SceneRoot(a.load(format!("{asset_path}#Scene0"))),
                    transform.with_scale(Vec3::splat(scale)),
                    World,
                ));
            } else {
                c.spawn((
                    SceneRoot(a.load(format!("{asset_path}#Scene0"))),
                    transform.with_scale(Vec3::splat(scale)),
                    obstacle,
                    World,
                ));
            }
        } else if prop.shape == "cylinder" {
            let mesh = Mesh3d(a.add(Cylinder::new(size.x * 0.5, size.y).into()));
            let material = MeshMaterial3d(a.add(StandardMaterial {
                base_color: color,
                base_color_texture: base_color_texture.clone(),
                uv_transform: Affine2::from_scale(Vec2::splat(2.)),
                ..default()
            }));
            if prop.placement == "on_wall" {
                c.spawn((mesh, material, transform, World));
            } else {
                c.spawn((mesh, material, transform, obstacle, World));
            }
        } else if prop.role == "wall" {
            let mesh_handle = a.add(Cuboid::new(size.x, size.y, size.z).into());
            let raster_material = a.add(ShaderWallMaterial {
                base: StandardMaterial {
                    base_color: color,
                    base_color_texture: base_color_texture.clone(),
                    uv_transform: Affine2::from_scale(Vec2::splat(2.)),
                    alpha_mode: bevy::render::alpha::AlphaMode::Blend,
                    ..default()
                },
                extension: WallExtension {
                    fade_origin_and_view: Vec4::ZERO,
                },
            });
            let mesh = Mesh3d(mesh_handle.clone());
            if prop.placement == "on_wall" {
                c.spawn((mesh, MeshMaterial3d(raster_material), transform, World));
            } else {
                c.spawn((
                    mesh,
                    MeshMaterial3d(raster_material),
                    transform,
                    obstacle,
                    World,
                ));
            }
        } else {
            let mesh = Mesh3d(a.add(Cuboid::new(size.x, size.y, size.z).into()));
            let material = MeshMaterial3d(a.add(StandardMaterial {
                base_color: color,
                base_color_texture: base_color_texture.clone(),
                uv_transform: Affine2::from_scale(Vec2::splat(2.)),
                ..default()
            }));
            if prop.placement == "on_wall" {
                c.spawn((mesh, material, transform, World));
            } else {
                c.spawn((mesh, material, transform, obstacle, World));
            }
        }
    }
}
fn tick_boosts(boosts: &mut Vec<(f32, f32)>, dt: f32) -> f32 {
    for (_, remaining) in boosts.iter_mut() {
        *remaining -= dt;
    }
    boosts.retain(|(_, remaining)| *remaining > 0.);
    boosts.iter().map(|(multiplier, _)| *multiplier).product()
}
fn tick(
    time: Res<Time>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    catalogs: Res<SpawnCatalogs>,
    effects: Res<CombatEffects>,
    mut game: ResMut<Game>,
    player: Query<&Transform, With<Player>>,
    blobs: Query<(), With<Blob>>,
    obstacles: Query<&Obstacle>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    enemies: Query<&Transform, With<Enemy>>,
    mut navigation: ResMut<navigation::Navigation>,
) {
    if game.ended || game.paused {
        return;
    }
    let dt = time.delta_secs();
    let in_backrooms = game.backroom.is_some();
    if !in_backrooms {
        game.time += dt;
    }
    game.hit_cooldown = (game.hit_cooldown - dt).max(0.);
    game.hit_shake_timer = (game.hit_shake_timer - dt).max(0.);
    game.follower_hit_cooldown = (game.follower_hit_cooldown - dt).max(0.);
    game.invincible_timer = (game.invincible_timer - dt).max(0.);
    game.freeze_timer = (game.freeze_timer - dt).max(0.);
    game.vacuum_timer = (game.vacuum_timer - dt).max(0.);
    game.damage_boost_mult = tick_boosts(&mut game.damage_boosts, dt);
    game.speed_boost_mult = tick_boosts(&mut game.speed_boosts, dt);
    if game.nova_interval > 0. {
        game.nova_timer -= dt;
        if game.nova_timer <= 0. {
            spawn_nova(
                &mut commands,
                &game,
                &effects,
                player
                    .single()
                    .map(|p| Vec2::new(p.translation.x, p.translation.z))
                    .unwrap_or(Vec2::ZERO),
                20,
            );
            game.nova_timer = game.nova_interval;
        }
    }
    let spawn_camera = camera.single().ok();
    if in_backrooms {
        game.spawn_timer -= dt;
        if game.spawn_timer <= 0. {
            if let Ok(player) = player.single() {
                spawn_wave(
                    &mut commands,
                    &assets,
                    &mut game,
                    player.translation.xz(),
                    &catalogs,
                    &mut navigation,
                    spawn_camera,
                    &enemies,
                );
            }
            game.spawn_timer = 1.35;
        }
        return;
    }
    game.powerup_timer -= dt;
    if game.powerup_timer <= 0. {
        for _ in 0..=game.powerup_count_add {
            spawn_powerup(&mut commands, &assets, &mut game, &catalogs);
        }
        let mut rng = StdRng::seed_from_u64(game.seed.wrapping_add(game.spawn_counter));
        game.powerup_timer = rng.random_range(game.powerup_interval.x..=game.powerup_interval.y)
            / game.powerup_rate_mult.max(0.1);
    }
    let blob_cap = game.blob_max.saturating_add(game.shawarma_max_add);
    if blobs.iter().len() < blob_cap {
        game.blob_respawn -= dt;
        if game.blob_respawn <= 0. {
            let count = (blob_cap - blobs.iter().len()).min(1);
            spawn_blobs(&mut commands, &assets, &mut game, count);
            game.blob_respawn = game.blob_respawn_interval / game.shawarma_spawn_rate_mult.max(0.1);
        }
    } else {
        game.blob_respawn = game.blob_respawn_interval / game.shawarma_spawn_rate_mult.max(0.1);
    }
    if !game.boss {
        game.spawn_timer -= dt;
        if game.spawn_timer <= 0. {
            let player_pos = player
                .single()
                .ok()
                .map(|p| Vec2::new(p.translation.x, p.translation.z))
                .unwrap_or(Vec2::ZERO);
            spawn_wave(
                &mut commands,
                &assets,
                &mut game,
                player_pos,
                &catalogs,
                &mut navigation,
                spawn_camera,
                &enemies,
            );
            game.spawn_timer = spawn_interval(game.level, game.time, &game.config);
        }
    }
    // Day 3 still teaches portal entry before the boss, without blocking ordinary waves.
    if !game.boss && game.time >= game.duration && (game.level != 3 || game.backroom_entered) {
        game.boss = true;
        game.warning = 2.5;
    } else if game.boss && !game.boss_spawned {
        game.warning -= dt;
        if game.warning <= 0. {
            let obstacle_bounds = obstacles.iter().copied().collect::<Vec<_>>();
            boss::spawn_boss(
                &mut commands,
                &assets,
                &mut game,
                &catalogs,
                &obstacle_bounds,
            );
        }
    }
}
fn enemy_taunts(
    mut commands: Commands,
    time: Res<Time>,
    game: Res<Game>,
    audio: Res<GameAudio>,
    mut enemies: Query<(&Enemy, &Transform, &ViewVisibility, &mut EnemyVoice)>,
    voices: Query<(), With<EnemyAudio>>,
) {
    if game.paused || game.ended || audio.enemy_taunts.is_empty() {
        return;
    }
    for (enemy, transform, visibility, mut voice) in &mut enemies {
        if enemy.hp <= 0.
            || !secret_room::active_position(&game, transform.translation.xz())
            || !visibility.get()
            || !audio
                .enemy_taunts
                .get(&enemy.id)
                .is_some_and(|pool| !pool.is_empty())
            || voice.playing.is_some_and(|entity| voices.contains(entity))
        {
            continue;
        }
        voice.remaining -= time.delta_secs();
        if voice.remaining <= 0. {
            voice.playing = play_enemy_taunt(
                &mut commands,
                &audio,
                &enemy.id,
                true,
                game.backroom.is_some(),
            );
            voice.remaining =
                rand::rng().random_range(audio.taunt_interval.x..=audio.taunt_interval.y);
        }
    }
}
fn ranged_state(def: &serde_json::Value) -> Option<RangedState> {
    let behavior = &def["behavior"];
    (behavior["type"] == "ranged").then(|| {
        let interval = behavior["interval"].as_f64().unwrap_or(2.5) as f32;
        RangedState {
            timer: interval * 0.5,
            interval,
            range: behavior["range"].as_f64().unwrap_or(9.) as f32,
            projectile_speed: behavior["projectile_speed"].as_f64().unwrap_or(5.) as f32,
        }
    })
}
fn spawn_splitters(commands: &mut Commands, parent: &Enemy, center: Vec2) {
    if !parent.split_on_death {
        return;
    }
    for (index, direction) in [Vec2::X, Vec2::NEG_X].into_iter().enumerate() {
        let pos = center + direction * parent.radius * 0.7;
        let radius = parent.radius * 0.62;
        let image = parent.sprite.clone();
        commands.spawn((
            Enemy {
                id: parent.id.clone(),
                hp: 14.,
                speed: parent.speed * 1.25,
                damage: parent.damage,
                velocity: Vec2::ZERO,
                radius,
                xp: 1.,
                phases: parent.phases,
                damage_taken_mult: parent.damage_taken_mult,
                charge: None,
                ranged: None,
                split_on_death: false,
                sprite: image.clone(),
                hit_flash_timer: 0.,
                pathing: enemy_pathing_from_seed(
                    parent.pathing.seed.wrapping_add(index as u64 + 1),
                ),
            },
            Sprite {
                image,
                flip_y: secret_room::pocket_position(center),
                custom_size: Some(Vec2::new(radius * 1.6, radius * 2.)),
                ..default()
            },
            Transform::from_xyz(pos.x, radius, pos.y),
            World,
        ));
    }
}

fn enemy_ranged_fire(
    mut commands: Commands,
    time: Res<Time>,
    game: Res<Game>,
    effects: Res<CombatEffects>,
    player: Query<&Transform, (With<Player>, Without<Enemy>)>,
    mut enemies: Query<(&Transform, &mut Enemy)>,
) {
    if game.paused || game.ended {
        return;
    }
    let Ok(player) = player.single() else {
        return;
    };
    let target = Vec2::new(player.translation.x, player.translation.z);
    for (transform, mut enemy) in &mut enemies {
        if !secret_room::active_position(&game, transform.translation.xz()) {
            continue;
        }
        let Some(ranged) = enemy.ranged.as_mut() else {
            continue;
        };
        ranged.timer -= time.delta_secs();
        let origin = Vec2::new(transform.translation.x, transform.translation.z);
        if ranged.timer <= 0. && origin.distance(target) <= ranged.range {
            ranged.timer = ranged.interval;
            commands.spawn((
                HostileShot {
                    velocity: movement::ranged_shot_direction(origin, target)
                        * ranged.projectile_speed,
                    damage: enemy.damage,
                    boss_source: false,
                    ttl: 4.,
                },
                projectile_light(Color::srgb(0.45, 0.85, 1.0), 500.0),
                Mesh3d(effects.projectile_ball.clone()),
                MeshMaterial3d(effects.projectile_material.clone()),
                Transform::from_xyz(origin.x, 0.5, origin.y),
                World,
            ));
        }
    }
}
fn charge_state(def: &serde_json::Value) -> Option<ChargeState> {
    let behavior = &def["behavior"];
    (behavior["type"] == "charge").then(|| ChargeState {
        timer: behavior["interval"].as_f64().unwrap_or(3.5) as f32,
        interval: behavior["interval"].as_f64().unwrap_or(3.5) as f32,
        windup: behavior["windup_sec"].as_f64().unwrap_or(0.7) as f32,
        dash_duration: behavior["dash_sec"].as_f64().unwrap_or(0.5) as f32,
        speed_mult: behavior["dash_speed_mult"].as_f64().unwrap_or(4.) as f32,
        trigger_range: behavior["trigger_range"].as_f64().unwrap_or(8.) as f32,
        phase: 0,
        direction: Vec2::ZERO,
    })
}
fn enemy_spawn_candidates(points: &[Vec2], player: Vec2) -> Vec<Vec2> {
    let safe: Vec<Vec2> = points
        .iter()
        .copied()
        .filter(|point| point.distance(player) >= 8.)
        .collect();
    if safe.is_empty() {
        points.to_vec()
    } else {
        safe
    }
}
fn farthest_floor_point(
    points: &[Vec2],
    from: Vec2,
    arena: Vec2,
    margin: f32,
    obstacles: &[Obstacle],
    radius: f32,
) -> Option<Vec2> {
    let half = arena * 0.5 - Vec2::splat(margin.max(0.));
    points
        .iter()
        .copied()
        .filter(|point| point.x.abs() <= half.x && point.y.abs() <= half.y)
        .filter(|point| {
            obstacles.iter().all(|obstacle| {
                (point.x - obstacle.center.x).abs() >= obstacle.half.x + radius
                    || (point.y - obstacle.center.y).abs() >= obstacle.half.y + radius
            })
        })
        .max_by(|a, b| {
            a.distance_squared(from)
                .total_cmp(&b.distance_squared(from))
        })
}
fn sample_enemy_spawn(
    points: &mut Vec<Vec2>,
    all_floor: &[Vec2],
    rng: &mut StdRng,
    mut accepts: impl FnMut(Vec2) -> bool,
) -> Option<Vec2> {
    if points.is_empty() {
        points.extend_from_slice(all_floor);
    }
    for _ in 0..points.len() {
        let index = rng.random_range(0..points.len());
        let center = points.swap_remove(index);
        let jittered =
            center + Vec2::new(rng.random_range(-0.4..=0.4), rng.random_range(-0.4..=0.4));
        if accepts(jittered) {
            return Some(jittered);
        }
    }
    None
}
fn paced_enemy_speed(base: f32, elapsed: f32, duration: f32) -> f32 {
    base * (0.52 + 0.36 * (elapsed / duration.max(1.)).clamp(0., 1.))
}

fn spawn_hidden(
    point: Vec2,
    player: Vec2,
    camera: Option<(&Camera, &GlobalTransform)>,
    blockers: &[Obstacle],
) -> bool {
    if point.distance_squared(player) < 8.5_f32.powi(2) {
        return false;
    }
    match camera.and_then(|(camera, transform)| {
        camera.world_to_ndc(transform, Vec3::new(point.x, 1., point.y))
    }) {
        Some(ndc) => ndc.x.abs() > 1.18 || ndc.y.abs() > 1.28,
        None => !navigation::clear_segment(player, point, 0., blockers),
    }
}

fn spawn_wave(
    commands: &mut Commands,
    assets: &AssetServer,
    game: &mut Game,
    player: Vec2,
    catalogs: &SpawnCatalogs,
    navigation: &mut navigation::Navigation,
    camera: Option<(&Camera, &GlobalTransform)>,
    enemies: &Query<&Transform, With<Enemy>>,
) {
    let defs: Vec<&serde_json::Value> = catalogs
        .enemies
        .iter()
        .filter(|enemy| enemy["min_level"].as_u64().unwrap_or(1) <= game.level as u64)
        .collect();
    if defs.is_empty() {
        return;
    }
    let cfg = &game.config["enemy_spawn"];
    let batch = if game.level <= 1 {
        1
    } else {
        let by_level = (game.level.saturating_sub(1) as f32
            / cfg["batch_per_levels"].as_f64().unwrap_or(3.) as f32) as u32;
        let by_time = (game.time / cfg["batch_time_sec"].as_f64().unwrap_or(70.) as f32) as u32;
        (1 + by_level + by_time).min(cfg["batch_max"].as_u64().unwrap_or(6) as u32)
    };
    if game.walkable_points.is_empty() {
        return;
    }
    let mut occupied: Vec<_> = enemies
        .iter()
        .filter(|t| secret_room::active_position(game, t.translation.xz()))
        .map(|t| t.translation.xz())
        .collect();
    let mut spawn_points = enemy_spawn_candidates(&game.walkable_points, player);
    let safe = |point: Vec2, blockers: &[Obstacle]| spawn_hidden(point, player, camera, blockers);
    spawn_points.retain(|p| safe(*p, &navigation.obstacles));
    let mut rng = StdRng::seed_from_u64(game.seed.wrapping_add(game.spawn_counter));
    game.spawn_counter += 1;
    let (elapsed, duration) = game
        .backroom
        .as_ref()
        .map_or((game.time, game.duration), |visit| {
            (
                secret_room::VISIT_SECONDS - visit.remaining,
                secret_room::VISIT_SECONDS,
            )
        });
    for _ in 0..batch as usize {
        if spawn_points.is_empty() {
            break;
        }
        let weight_sum: f32 = defs
            .iter()
            .map(|e| e["weight"].as_f64().unwrap_or(1.) as f32)
            .sum();
        let mut roll = rng.random_range(0.0..weight_sum.max(0.001));
        let def = defs
            .iter()
            .find(|e| {
                roll -= e["weight"].as_f64().unwrap_or(1.) as f32;
                roll <= 0.
            })
            .unwrap_or(&defs[0]);
        let Some(pos) = sample_enemy_spawn(&mut spawn_points, &[], &mut rng, |point| {
            safe(point, &navigation.obstacles)
                && occupied
                    .iter()
                    .all(|p| p.distance_squared(point) >= 2.4_f32.powi(2))
                && navigation.can_spawn(point, player)
        }) else {
            continue;
        };
        occupied.push(pos);
        let Some(sprite_path) = project_asset_path(def["sprite"].as_str().unwrap_or("")) else {
            continue;
        };
        let inverted = game.backroom.is_some();
        let negative = format!(
            "UI/Backrooms/{}.webp",
            def["id"].as_str().unwrap_or_default()
        );
        let image = assets.load(
            if inverted && Path::new("assets").join(&negative).is_file() {
                negative
            } else {
                sprite_path
            },
        );
        let h = def["size_m"].as_f64().unwrap_or(1.4) as f32;
        commands.spawn((
            Enemy {
                id: def["id"].as_str().unwrap_or_default().to_owned(),
                hp: def["hp"].as_f64().unwrap_or(20.) as f32,
                speed: paced_enemy_speed(
                    def["speed"].as_f64().unwrap_or(2.5) as f32,
                    elapsed,
                    duration,
                ),
                damage: configured_damage_hearts(def["damage"].as_f64().unwrap_or(10.) as f32),
                velocity: Vec2::ZERO,
                radius: def["radius"].as_f64().unwrap_or(0.5) as f32,
                xp: def["xp"].as_f64().unwrap_or(1.) as f32,
                phases: def["phases"].as_bool().unwrap_or(false),
                damage_taken_mult: if def["behavior"]["type"] == "tank" {
                    0.7
                } else {
                    1.
                },
                charge: charge_state(def),
                ranged: ranged_state(def),
                split_on_death: def["behavior"]["type"] == "splitter",
                sprite: image.clone(),
                hit_flash_timer: 0.,
                pathing: enemy_pathing_from_seed(rng.random()),
            },
            Sprite {
                image,
                flip_y: inverted,
                custom_size: Some(Vec2::new(h * 0.8, h)),
                ..default()
            },
            Transform::from_xyz(pos.x, h * 0.5, pos.y),
            World,
        ));
    }
}
fn boss_sprite_size(size_m: f32, scale: f32) -> Vec2 {
    let height = size_m * scale;
    Vec2::new(height * 0.8, height)
}

fn manage_cursor_capture(
    mut windows: Query<(&mut Window, &mut CursorOptions)>,
    screen: Res<State<Screen>>,
    game: Res<Game>,
) {
    let Ok((mut window, mut cursor)) = windows.single_mut() else {
        return;
    };
    let captured = *screen.get() == Screen::Run && !game.paused && !game.ended && game.hearts > 0;
    let grab_mode = if captured {
        CursorGrabMode::Locked
    } else {
        CursorGrabMode::None
    };
    if cursor.visible == captured {
        cursor.visible = !captured;
    }
    if cursor.grab_mode != grab_mode {
        cursor.grab_mode = grab_mode;
    }
    if captured {
        let center = window.size() * 0.5;
        if window
            .cursor_position()
            .is_some_and(|position| position.distance_squared(center) > 1.)
        {
            window.set_cursor_position(Some(center));
        }
    }
}

fn auto_fire(
    mut commands: Commands,
    time: Res<Time>,
    mut game: ResMut<Game>,
    effects: Res<CombatEffects>,
    player: Query<&Transform, With<Player>>,
    enemies: Query<(&Transform, &Enemy)>,
) {
    if game.hearts <= 0 || game.ended || game.paused {
        return;
    }
    game.fire_timer -= time.delta_secs();
    if game.fire_timer > 0. {
        return;
    }
    let Ok(player) = player.single() else {
        return;
    };
    let origin = Vec2::new(player.translation.x, player.translation.z);
    let target = enemies
        .iter()
        .map(|(tr, _)| Vec2::new(tr.translation.x, tr.translation.z))
        .filter_map(|pos| {
            let d = pos.distance(origin);
            (d <= game.attack_range).then_some((pos, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1));
    let Some((target, _)) = target else {
        return;
    };
    let target_dir = (target - origin).normalize_or_zero();
    for index in 0..game.projectile_count {
        let spread = ((index as f32 - game.projectile_count.saturating_sub(1) as f32 * 0.5) * 10.)
            .to_radians();
        let velocity = Vec2::from_angle(target_dir.y.atan2(target_dir.x) + spread)
            * game.projectile_speed
            * game.projectile_speed_mult;
        let ttl = 3.;
        let mut projectile = commands.spawn((
            Shot {
                velocity,
                damage: game.damage
                    * game.damage_mult
                    * game.damage_boost_mult
                    * game.motion_damage
                    * game.projectile_damage_mult,
                radius: 0.3 * game.projectile_scale,
                ttl,
                distance_travelled: 0.,
                max_distance: game.projectile_speed * ttl * game.projectile_range_mult,
                pierces_left: game.projectile_pierce,
                bounces_left: game.projectile_bounces,
                split_on_hit: game.projectile_split_count > 0,
                primary_projectile: true,
                hit_entities: Vec::new(),
            },
            projectile_light(Color::srgb(1.0, 0.55, 0.18), 500.0),
            Mesh3d(effects.projectile_ball.clone()),
            MeshMaterial3d(effects.player_projectile_material.clone()),
            Transform::from_xyz(origin.x, 0.7, origin.y)
                .with_scale(Vec3::splat(game.projectile_scale)),
            World,
        ));
        if game.return_shots {
            projectile.insert(movement::ReturningShot(false));
        }
    }
    game.fire_timer = game.fire_interval;
}
fn induction_burst(
    mut c: Commands,
    time: Res<Time>,
    mut game: ResMut<Game>,
    effects: Res<CombatEffects>,
    player: Query<&Transform, With<Player>>,
) {
    if !game.induction || game.paused || game.ended || game.hearts <= 0 {
        return;
    }
    game.induction_timer -= time.delta_secs();
    if game.induction_timer > 0. {
        return;
    }
    let Ok(player) = player.single() else {
        return;
    };
    game.induction_timer += 4.;
    let speed = game.projectile_speed * game.projectile_speed_mult;
    for index in 0..8 {
        let velocity = Vec2::from_angle(index as f32 * std::f32::consts::TAU / 8.) * speed;
        c.spawn((
            Shot {
                velocity,
                damage: game.damage
                    * game.damage_mult
                    * game.damage_boost_mult
                    * game.motion_damage
                    * game.projectile_damage_mult
                    * 0.8,
                radius: 0.24 * game.projectile_scale,
                ttl: 1.6,
                distance_travelled: 0.,
                max_distance: speed * 1.6 * game.projectile_range_mult,
                pierces_left: game.projectile_pierce,
                bounces_left: game.projectile_bounces,
                split_on_hit: game.projectile_split_count > 0,
                primary_projectile: true,
                hit_entities: Vec::new(),
            },
            Mesh3d(effects.projectile_ball.clone()),
            MeshMaterial3d(effects.player_projectile_material.clone()),
            projectile_light(Color::srgb(0.3, 0.75, 1.), 380.),
            Transform::from_xyz(player.translation.x, 0.8, player.translation.z)
                .with_scale(Vec3::splat(game.projectile_scale * 0.85)),
            World,
        ));
    }
}
fn buritto_blast(
    mut commands: Commands,
    time: Res<Time>,
    mut game: ResMut<Game>,
    effects: Res<CombatEffects>,
    player: Query<&Transform, With<Player>>,
) {
    if game.hearts <= 0 || game.ended || game.paused || game.buritto_count == 0 {
        return;
    }
    game.buritto_timer -= time.delta_secs();
    if game.buritto_timer > 0. {
        return;
    }
    let Ok(player) = player.single() else {
        return;
    };
    let origin = Vec2::new(player.translation.x, player.translation.z);
    for index in 0..game.buritto_count {
        let velocity = Vec2::from_angle(
            std::f32::consts::TAU * index as f32 / game.buritto_count.max(1) as f32,
        ) * game.projectile_speed
            * game.projectile_speed_mult;
        let ttl = 3.;
        commands.spawn((
            Shot {
                velocity,
                damage: game.damage
                    * game.damage_mult
                    * game.damage_boost_mult
                    * game.motion_damage
                    * game.projectile_damage_mult,
                radius: 0.3 * game.projectile_scale,
                ttl,
                distance_travelled: 0.,
                max_distance: game.projectile_speed * ttl * game.projectile_range_mult,
                pierces_left: game.projectile_pierce,
                bounces_left: game.projectile_bounces,
                split_on_hit: game.projectile_split_count > 0,
                primary_projectile: true,
                hit_entities: Vec::new(),
            },
            projectile_light(Color::srgb(1.0, 0.55, 0.18), 500.0),
            Mesh3d(effects.projectile_ball.clone()),
            MeshMaterial3d(effects.player_projectile_material.clone()),
            Transform::from_xyz(origin.x, 0.7, origin.y)
                .with_scale(Vec3::splat(game.projectile_scale)),
            World,
        ));
    }
    game.buritto_timer = game.buritto_delay.max(1.5);
}
fn goon_blast(
    mut commands: Commands,
    time: Res<Time>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut game: ResMut<Game>,
    player: Query<&Transform, With<Player>>,
    enemies: Query<(Entity, &Transform), With<Enemy>>,
) {
    if game.ended || game.paused || game.goon_blast_count == 0 || game.hearts <= 0 {
        return;
    }
    game.goon_blast_timer -= time.delta_secs();
    if game.goon_blast_timer > 0. {
        return;
    }
    game.goon_blast_timer = game.goon_blast_delay.max(2.0);
    let Ok(player) = player.single() else {
        return;
    };
    let center = Vec2::new(player.translation.x, player.translation.z);
    let wave_duration = 0.55;
    commands.spawn((
        Mesh3d(meshes.add(Annulus::new(0.86, 1.0))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgba(0.2, 0.85, 1.0, 0.55),
            emissive: LinearRgba::new(0.1, 1.1, 2.0, 1.0),
            alpha_mode: bevy::prelude::AlphaMode::Blend,
            unlit: true,
            ..default()
        })),
        Transform::from_xyz(center.x, 0.035, center.y)
            .with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2))
            .with_scale(Vec3::splat(0.02)),
        GoonBlastVisual {
            timer: wave_duration,
            duration: wave_duration,
            radius: game.goon_blast_range,
        },
        World,
    ));
    let mut rng = rand::rng();
    for (entity, transform) in &enemies {
        let pos = Vec2::new(transform.translation.x, transform.translation.z);
        if pos.distance(center) <= game.goon_blast_range && rng.random::<f32>() < game.goon_luck {
            commands.entity(entity).insert(Staggered {
                timer: game.goon_stagger_duration,
                origin: pos,
                shake_phase: 0.,
                daze_timer: 0.1,
            });
        }
    }
}
fn spawn_ground_telegraph(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    center: Vec2,
    radius: f32,
    color: Color,
) -> Entity {
    commands
        .spawn((
            Mesh3d(meshes.add(Circle::new(1.0))),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: color,
                alpha_mode: bevy::prelude::AlphaMode::Blend,
                unlit: true,
                ..default()
            })),
            Transform::from_xyz(center.x, 0.025, center.y)
                .with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2))
                .with_scale(Vec3::splat(radius)),
            World,
        ))
        .id()
}
fn format_quantity(value: f32) -> String {
    if !value.is_finite() {
        return "0".into();
    }
    let rounded = (value as f64 * 100.).round() / 100.;
    if rounded == 0. {
        return "0".into();
    }
    format!("{rounded:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}
const PLAYER_HIT_IFRAMES: f32 = 1.2;
const ENEMY_DAMAGE_PER_HEART: f32 = 10.;

fn configured_damage_hearts(damage: f32) -> i32 {
    if !damage.is_finite() {
        return 1;
    }
    (damage.max(1.) / ENEMY_DAMAGE_PER_HEART).ceil().max(1.) as i32
}
fn consume_player_hit(game: &mut Game, damage: i32) -> (bool, bool) {
    let had_shield = game.shield > 0;
    if had_shield {
        game.shield -= 1;
    } else {
        game.hearts -= damage.max(1);
    }
    game.hit_cooldown = PLAYER_HIT_IFRAMES;
    game.hit_shake_timer = 0.35;
    game.hit_shake_strength = if had_shield {
        0.8
    } else if damage > 1 {
        1.8
    } else {
        1.
    };
    if game.hearts <= 0 && game.shield <= 0 {
        game.ended = true;
    }
    (had_shield, had_shield && game.shield == 0)
}
fn apply_player_hit(
    commands: &mut Commands,
    _assets: &AssetServer,
    game: &mut Game,
    damage: i32,
    position: Vec3,
    _source: &str,
) -> bool {
    let (had_shield, shield_broke) = consume_player_hit(game, damage);
    let flash = if had_shield {
        0.18
    } else if damage > 1 {
        0.4
    } else {
        0.25
    };
    let color = if had_shield {
        Vec3::new(0.15, 0.65, 1.)
    } else {
        Vec3::new(1., 0.08, 0.12)
    };
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.),
            top: Val::Px(0.),
            width: Val::Percent(100.),
            height: Val::Percent(100.),
            ..default()
        },
        GlobalZIndex(1000),
        effect::PlayerHitFlash {
            remaining: 0.28,
            peak: flash,
            color,
        },
        Ui,
    ));
    effect::spawn_player_damage_popup(commands, position, damage, had_shield);
    shield_broke
}
fn spawn_combat_feedback(
    commands: &mut Commands,
    _assets: &AssetServer,
    impact: &Handle<EffectAsset>,
    splat_mesh: &Handle<Mesh>,
    splat_material: &Handle<effect::SplatMaterial>,
    position: Vec3,
    damage: f32,
    seed: u64,
    killed: bool,
    show_numbers: bool,
    show_splats: bool,
    gameplay_splats: bool,
) {
    if show_numbers {
        effect::spawn_damage_number(commands, position, damage, killed);
    }
    effect::spawn_impact_particles(commands, impact.clone(), position);
    if !show_splats && !gameplay_splats {
        return;
    }
    let angle = (seed % 6283) as f32 / 1000.;
    if seed % 100 < 45 {
        effect::spawn_splat(
            commands,
            splat_mesh,
            splat_material,
            position,
            0.5,
            angle,
            show_splats,
        );
    }
    if killed {
        effect::spawn_splat(
            commands,
            splat_mesh,
            splat_material,
            position,
            1.4,
            angle,
            show_splats,
        );
        for i in 0..3 {
            let a = angle + std::f32::consts::TAU * i as f32 / 3.;
            effect::spawn_splat(
                commands,
                splat_mesh,
                splat_material,
                position + Vec3::new(a.cos() * 0.8, 0., a.sin() * 0.8),
                0.45,
                a,
                show_splats,
            );
        }
    }
}

fn code_wall_segments(floor_tiles: &[(f64, f64)]) -> Vec<(f32, f32, bool)> {
    if floor_tiles.is_empty() {
        return Vec::new();
    }
    let min_x = floor_tiles
        .iter()
        .map(|p| p.0)
        .fold(f64::INFINITY, f64::min);
    let min_z = floor_tiles
        .iter()
        .map(|p| p.1)
        .fold(f64::INFINITY, f64::min);
    let cells: std::collections::HashSet<(i32, i32)> = floor_tiles
        .iter()
        .map(|&(x, z)| {
            (
                ((x - min_x) / 2.0).round() as i32,
                ((z - min_z) / 2.0).round() as i32,
            )
        })
        .collect();
    let mut segments = Vec::new();
    for &(x, z) in floor_tiles {
        let cell = (
            ((x - min_x) / 2.0).round() as i32,
            ((z - min_z) / 2.0).round() as i32,
        );
        for (neighbor, wall) in [
            ((cell.0 - 1, cell.1), (x - 1.0, z, false)),
            ((cell.0 + 1, cell.1), (x + 1.0, z, false)),
            ((cell.0, cell.1 - 1), (x, z - 1.0, true)),
            ((cell.0, cell.1 + 1), (x, z + 1.0, true)),
        ] {
            if !cells.contains(&neighbor) {
                segments.push((wall.0 as f32, wall.1 as f32, wall.2));
            }
        }
    }
    segments.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.cmp(&b.2))
    });
    segments.dedup();
    segments
}

fn hit_flash_active(timer: &mut f32, delta_secs: f32) -> bool {
    *timer = (*timer - delta_secs.max(0.)).max(0.);
    *timer > 0.
}

fn xp_threshold(game: &Game) -> f32 {
    (game.config["player_xp"]["base_kills_to_level"]
        .as_f64()
        .unwrap_or(6.) as f32
        * (game.config["player_xp"]["kills_growth_per_level"]
            .as_f64()
            .unwrap_or(1.25) as f32)
            .powi(game.run_level as i32))
    .ceil()
}
fn award_xp(game: &mut Game, amount: f32) {
    game.xp += amount;
    if !game.paused && game.xp >= xp_threshold(game) {
        game.xp -= xp_threshold(game);
        game.run_level += 1;
        game.pending_choices = true;
        game.paused = true;
    }
}

fn collect(
    mut c: Commands,
    mut p: Query<(&Transform, &mut Player)>,
    mut b: Query<(Entity, &mut Transform), (With<Blob>, Without<PowerupPickup>, Without<Player>)>,
    followers: Query<(), With<Follower>>,
    nav: Res<navigation::Navigation>,
    assets: Res<AssetServer>,
    effects: Res<CombatEffects>,
    powerups: Query<
        (Entity, &Transform, &PowerupPickup),
        (Without<Blob>, Without<Player>, Without<LootBoxPickup>),
    >,
    lootboxes: Query<
        (Entity, &Transform, &LootBoxPickup),
        (Without<Blob>, Without<Player>, Without<PowerupPickup>),
    >,
    time: Res<Time>,
    mut save: ResMut<Save>,
    mut g: ResMut<Game>,
    mut audio: ResMut<GameAudio>,
) {
    if g.paused || g.ended {
        return;
    }
    let Ok((pt, mut player)) = p.single_mut() else {
        return;
    };
    let target = Vec2::new(pt.translation.x, pt.translation.z);
    let mut follower_count = followers.iter().count();
    for (e, mut tr) in &mut b {
        let pos = Vec2::new(tr.translation.x, tr.translation.z);
        if !secret_room::active_position(&g, pos) {
            continue;
        }
        let clear = pos.distance_squared(target) < 100.
            && navigation::clear_segment(pos, target, 0.12, &nav.obstacles);
        if g.vacuum_timer > 0. && clear {
            let next = pos.move_towards(target, 9. * time.delta_secs());
            tr.translation.x = next.x;
            tr.translation.z = next.y;
        }
        if clear && tr.translation.xz().distance(target) < 1.2 * g.shawarma_pickup_range_mult {
            if !g.objective_complete && g.objective["kind"] == "collect_blobs" {
                g.objective_progress = g.objective_progress.saturating_add(1);
                let target = g.objective["target"].as_u64().unwrap_or(1) as u32;
                if g.objective_progress >= target {
                    g.objective_complete = true;
                    let reward = g.objective["reward_blobs"].as_u64().unwrap_or(0) as u32;
                    g.blobs = g.blobs.saturating_add(reward);
                }
            }
            if g.shawarma_pickup_speed_mult > 1. {
                let multiplier = g.shawarma_pickup_speed_mult;
                g.speed_boosts.push((multiplier, 3.));
                g.speed_boost_mult *= multiplier;
            }
            player.eat_timer = 0.28;
            play_sfx(&mut c, &mut audio, "pickup", time.elapsed_secs());
            g.blobs += 1;
            g.score = g.score.saturating_add(25);
            if follower_count < 600 {
                let angle = g.spawn_counter as f32 * 2.3999632;
                g.spawn_counter += 1;
                let spawn = pos + Vec2::from_angle(angle) * 0.6;
                let skin = save
                    .0
                    .pointer("/allans/equipped")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("player1");
                c.spawn((
                    Follower {
                        velocity: Vec2::ZERO,
                        panic_timer: 0.,
                        dying_timer: 0.,
                        spit_timer: rand::rng().random_range(0.3..1.3),
                    },
                    Sprite {
                        image: assets.load(format!("sprites/allan/{skin}.webp")),
                        rect: Some(allan_frame_rect(0)),
                        custom_size: Some(Vec2::new(0.8 * 879. / 1185., 0.8)),
                        ..default()
                    },
                    Transform::from_xyz(spawn.x, 0.4, spawn.y),
                    World,
                ));
                follower_count += 1;
            }
            let xp = g.config["player_xp"]["blob_xp_value"]
                .as_f64()
                .unwrap_or(0.6) as f32;
            let xp_mult = g.shawarma_xp_mult;
            let gained_xp = xp * xp_mult;
            ux::spawn_shader_popup(
                &mut c,
                format!("+1 SHAWARMA\n+{} XP", format_quantity(gained_xp)),
                tr.translation,
                Vec3::new(0.32, 1., 0.48),
                18.,
                1.,
            );
            award_xp(&mut g, gained_xp);
            movement::begin_pickup_collection(&mut c, e, &tr, pt.translation);
        }
    }
    for (entity, transform, pickup) in &powerups {
        if Vec2::new(transform.translation.x, transform.translation.z).distance(target) > 1.2 {
            continue;
        }
        play_sfx(&mut c, &mut audio, "pickup", time.elapsed_secs());
        g.score = g.score.saturating_add(50);
        let def = &pickup.0;
        ux::spawn_pickup_subtitle(
            &mut c,
            def["popup"].as_str().unwrap_or("POWER-UP!").to_owned(),
            Vec3::new(1.0, 0.86, 0.3),
        );
        if let Some(path) = def["audio"].as_str() {
            c.spawn((
                AudioPlayer::new(assets.load(path.to_owned())),
                PlaybackSettings::DESPAWN
                    .with_volume(Volume::Linear((audio.sfx_volume * 1.2).min(1.))),
            ));
        }
        let duration = def["duration_sec"].as_f64().unwrap_or(5.) as f32;
        match def["type"].as_str().unwrap_or("") {
            "heart_restore" => {
                g.hearts = (g.hearts + def["value"].as_i64().unwrap_or(1) as i32).min(g.max_hearts)
            }
            "damage_boost" => {
                let multiplier = def["multiplier"].as_f64().unwrap_or(1.5) as f32;
                g.damage_boosts.push((multiplier, duration));
                g.damage_boost_mult *= multiplier;
            }
            "speed_boost" => {
                let multiplier = def["multiplier"].as_f64().unwrap_or(1.3) as f32;
                g.speed_boosts.push((multiplier, duration));
                g.speed_boost_mult *= multiplier;
            }
            "invincibility" => g.invincible_timer = duration,
            "freeze" => g.freeze_timer = duration,
            "succ" => g.vacuum_timer = duration,
            "goon_nova" => spawn_nova(
                &mut c,
                &g,
                &effects,
                target,
                def["count"].as_u64().unwrap_or(28) as u32,
            ),
            _ => {}
        }
        movement::begin_pickup_collection(&mut c, entity, transform, pt.translation);
    }
    for (entity, transform, pickup) in &lootboxes {
        if Vec2::new(transform.translation.x, transform.translation.z).distance(target) < 1.0 {
            play_sfx(&mut c, &mut audio, "pickup", time.elapsed_secs());
            let count = save.num(&format!("/economy/loot_boxes/{}", pickup.0), 0) + 1;
            save.0["economy"]["loot_boxes"][&pickup.0] = serde_json::json!(count);
            g.run_loot_boxes += 1;
            ux::spawn_pickup_subtitle(&mut c, "+1 LOOT".into(), Vec3::new(1., 0.78, 0.22));
            save.persist();
            movement::begin_pickup_collection(&mut c, entity, transform, pt.translation);
        }
    }
}
fn allan_frame_rect(frame: usize) -> Rect {
    let column = frame % 8;
    let row = frame / 8;
    Rect::new(
        column as f32 * 879.,
        row as f32 * 1185.,
        (column + 1) as f32 * 879.,
        (row + 1) as f32 * 1185.,
    )
}
fn allan_frame(hearts: i32, succ: f32, eat: f32, turn: f32, velocity: Vec3, frame: f32) -> usize {
    if hearts <= 0 {
        8
    } else if succ > 0. {
        7
    } else if eat > 0. {
        if eat > 0.14 { 5 } else { 6 }
    } else if turn > 0. {
        9
    } else if velocity.length_squared() > 0.01 {
        frame as usize % 5
    } else {
        0
    }
}
fn animate(
    t: Res<Time>,
    game: Res<Game>,
    mut p: Query<(&mut Player, &Children)>,
    mut s: Query<(&mut Sprite, &mut Transform), With<Allan>>,
) {
    for (mut p, ch) in &mut p {
        p.frame += t.delta_secs() * 9.;
        p.eat_timer = (p.eat_timer - t.delta_secs()).max(0.);
        p.turn_timer = (p.turn_timer - t.delta_secs()).max(0.);
        let frame = allan_frame(
            game.hearts,
            game.vacuum_timer,
            p.eat_timer,
            p.turn_timer,
            p.vel,
            p.frame,
        );
        for e in ch.iter() {
            if let Ok((mut sp, mut tr)) = s.get_mut(e) {
                sp.rect = Some(allan_frame_rect(frame));
                if game.hit_cooldown > 0. && (game.time * 16.).sin() > 0. {
                    sp.color = Color::srgb(1., 0.22, 0.2);
                } else {
                    sp.color = Color::WHITE;
                }
                tr.scale.x = if p.left { -0.0018 } else { 0.0018 };
            }
        }
    }
}
fn boss_intro_focus(intro: &mut BossCameraIntro, player: Vec3, dt: f32) -> Vec3 {
    if !intro.active {
        return player;
    }
    if !intro.origin_set {
        intro.origin = player;
        intro.origin_set = true;
    }
    intro.elapsed += dt.max(0.);
    const PAN_OUT: f32 = 1.4;
    const HOLD: f32 = 0.65;
    const PAN_BACK: f32 = 1.6;
    let return_start = PAN_OUT + HOLD;
    if intro.elapsed < PAN_OUT {
        intro
            .origin
            .lerp(intro.position, smooth_camera_ease(intro.elapsed / PAN_OUT))
    } else if intro.elapsed < return_start {
        intro.position
    } else if intro.elapsed < return_start + PAN_BACK {
        intro.position.lerp(
            player,
            smooth_camera_ease((intro.elapsed - return_start) / PAN_BACK),
        )
    } else {
        intro.active = false;
        player
    }
}
fn smooth_camera_ease(progress: f32) -> f32 {
    let t = progress.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn finish_run(
    mut commands: Commands,
    time: Res<Time>,
    assets: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    mut game: ResMut<Game>,
    mut next_screen: ResMut<NextState<Screen>>,
    mut save: ResMut<Save>,
    ui: Query<Entity, With<Ui>>,
    world: Query<Entity, (With<World>, Without<ChildOf>)>,
    tracks: Query<(Entity, &MusicTrack)>,
) {
    if !game.ended || game.result_shown {
        return;
    }
    if shopkeeper::pending(&game, &save) {
        return;
    }
    if game.victory && game.victory_timer > 0. {
        game.victory_timer = (game.victory_timer - time.delta_secs()).max(0.);
        return;
    }
    if !game.victory {
        set_music(&mut commands, &tracks, &assets, &save, "death");
        if !game.death_spotlight_shown {
            let (width, height) = (256, 144);
            let mut image = Image::new_fill(
                Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                &[0, 0, 0, 0],
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::default(),
            );
            image.data = Some(
                (0..height)
                    .flat_map(|y| {
                        (0..width)
                            .flat_map(move |x| [0, 0, 0, spotlight_alpha(x, y, width, height)])
                    })
                    .collect(),
            );
            let texture = images.add(image);
            commands.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.),
                    height: Val::Percent(100.),
                    ..default()
                },
                ImageNode::new(texture),
                DeathSpotlight { elapsed: 0. },
                ZIndex(100),
                Ui,
            ));
            game.death_spotlight_shown = true;
        }
    }
    if death_presentation_pending(&mut game, time.delta_secs()) {
        return;
    }
    game.result_shown = true;
    let previous_total = save.num("/economy/blobs", 0);
    let banked = game.blobs as i64;
    save.0["economy"]["blobs"] = serde_json::json!(previous_total + banked);
    if game.victory {
        ux::grant_victory_spin(&mut save);
        save.0["progress"]["highest_level_unlocked"] = serde_json::json!(
            save.num("/progress/highest_level_unlocked", 1)
                .max((game.level + 1) as i64)
        );
    }
    let openings = shopkeeper::open_run_boxes(&mut save, game.run_loot_boxes);
    game.result_previous_total = previous_total;
    game.result_blobs_gained = save
        .num("/economy/blobs", previous_total)
        .saturating_sub(previous_total);
    save.persist();
    for entity in &ui {
        commands.entity(entity).despawn();
    }
    for entity in &world {
        commands.entity(entity).despawn();
    }
    next_screen.set(Screen::Hub);
    if openings.is_empty() {
        ux::show_run_outcome(&mut commands, &assets, &game, &save);
    } else {
        ux::spawn_loot_cinematic(&mut commands, &assets, openings);
    }
}
fn json(p: &str) -> serde_json::Value {
    serde_json::from_slice(&fs::read(p).unwrap()).unwrap()
}
fn project_asset_path(raw: &str) -> Option<String> {
    let path = raw.trim_start_matches("res://");
    let path = path.strip_prefix("assets/").unwrap_or(path);
    (!path.is_empty() && Path::new("assets").join(path).is_file()).then(|| path.to_owned())
}
fn hex(s: &str) -> Color {
    let v = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0x777777);
    Color::srgb(
        ((v >> 16) & 255) as f32 / 255.,
        ((v >> 8) & 255) as f32 / 255.,
        (v & 255) as f32 / 255.,
    )
}
fn survival(level: u32, c: &serde_json::Value) -> f32 {
    let x = &c["survival_timer"];
    let mut s = x["base_seconds"].as_f64().unwrap_or(60.) as f32;
    for i in 0..level.saturating_sub(1) {
        s *= 1.
            + x["growth_rate"].as_f64().unwrap_or(0.2) as f32
                * (x["growth_decay"].as_f64().unwrap_or(0.93) as f32).powi(i as i32);
    }
    s.min(x["cap_seconds"].as_f64().unwrap_or(480.) as f32)
}
fn spawn_interval(level: u32, time: f32, config: &serde_json::Value) -> f32 {
    let cfg = &config["enemy_spawn"];
    let base = cfg["base_interval_sec"].as_f64().unwrap_or(2.) as f32;
    let min = cfg["min_interval_sec"].as_f64().unwrap_or(0.28) as f32;
    let level_factor = cfg["level_factor"].as_f64().unwrap_or(0.11) as f32;
    let time_factor = cfg["time_factor"].as_f64().unwrap_or(0.016) as f32;
    let mut interval =
        (base / (1. + level_factor * level.saturating_sub(1) as f32 + time_factor * time)).max(min);
    if level <= 1 {
        interval *= cfg["level1_interval_mult"].as_f64().unwrap_or(1.7) as f32;
    }
    interval
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn level_up_card_direction_accepts_dpad_left_and_right() {
        assert_eq!(ux::horizontal_menu_direction(true, false), Some(-1));
        assert_eq!(ux::horizontal_menu_direction(false, true), Some(1));
        assert_eq!(ux::horizontal_menu_direction(false, false), None);
        assert_eq!(ux::horizontal_menu_direction(true, true), Some(-1));
    }

    #[test]
    fn wall_decal_normals_face_into_the_floor_plan() {
        let floor = [(0., 0.)];
        assert_eq!(wall_inward_normal(0., -1., true, &floor), Vec3::Z);
        assert_eq!(wall_inward_normal(0., 1., true, &floor), Vec3::NEG_Z);
        assert_eq!(wall_inward_normal(-1., 0., false, &floor), Vec3::X);
        assert_eq!(wall_inward_normal(1., 0., false, &floor), Vec3::NEG_X);
    }

    #[test]
    fn stale_entity_command_does_not_panic() {
        let mut app = App::new();
        app.insert_resource(bevy_ecs::error::DefaultErrorHandler(
            handle_stale_entity_command,
        ));
        let target = app.world_mut().spawn_empty().id();
        app.add_systems(Update, move |mut commands: Commands| {
            commands.entity(target).despawn();
            commands.entity(target).insert(Visibility::Hidden);
        });
        app.update();
        assert!(app.world().get_entity(target).is_err());
    }
    #[test]
    fn enemy_spawns_stay_on_generated_floor_and_spread_across_it() {
        let floor = (-5..=5)
            .flat_map(|x| (-5..=5).map(move |z| Vec2::new(x as f32 * 2., z as f32 * 2.)))
            .collect::<Vec<_>>();
        let mut rng = StdRng::seed_from_u64(9021);
        let mut pool = enemy_spawn_candidates(&floor, Vec2::ZERO);
        let mut regions = std::collections::HashSet::new();
        for _ in 0..6 {
            let position = sample_enemy_spawn(&mut pool, &floor, &mut rng, |_| true).unwrap();
            let center = floor
                .iter()
                .find(|center| (position - **center).abs().max_element() <= 0.4)
                .expect("spawn remains inside a generated floor tile");
            assert!(center.distance(Vec2::ZERO) >= 8.);
            regions.insert((center.x.signum() as i32, center.y.signum() as i32));
        }
        assert!(
            regions.len() >= 3,
            "spawn batch covers multiple floor regions"
        );
    }
    #[test]
    fn boss_and_minion_spawn_helpers_only_return_generated_floor_points() {
        let floor = [
            Vec2::new(-10., -4.),
            Vec2::new(0., 0.),
            Vec2::new(8., 6.),
            Vec2::new(14., -2.),
        ];
        let boss =
            farthest_floor_point(&floor, Vec2::ZERO, Vec2::new(24., 20.), 3., &[], 0.55).unwrap();
        assert!(floor.contains(&boss));
        assert_eq!(boss, Vec2::new(8., 6.));
        let blocking_prop = [Obstacle {
            center: Vec2::new(8., 6.),
            half: Vec2::splat(1.),
        }];
        let clear_boss = farthest_floor_point(
            &floor,
            Vec2::ZERO,
            Vec2::new(24., 20.),
            3.,
            &blocking_prop,
            0.55,
        )
        .unwrap();
        assert_eq!(clear_boss, Vec2::ZERO);
    }
    fn test_remove_pause_overlay(mut commands: Commands, panels: Query<Entity, With<PausePanel>>) {
        despawn_entities(&mut commands, panels.iter());
    }
    #[test]
    fn resume_cleanup_keeps_run_hud_alive() {
        let mut app = App::new();
        let hud = app.world_mut().spawn((Ui, RunHud::Vitals)).id();
        let pause = app.world_mut().spawn((Ui, PausePanel)).id();
        let pause_child = app.world_mut().spawn_empty().id();
        app.world_mut().entity_mut(pause).add_child(pause_child);
        app.add_systems(Update, test_remove_pause_overlay);
        app.update();
        assert!(app.world().get_entity(hud).is_ok());
        assert!(app.world().get_entity(pause).is_err());
        assert!(app.world().get_entity(pause_child).is_err());
    }
    #[test]
    fn title_hub_run_schedule_removes_title_ui_hierarchy_only() {
        let mut app = App::new();
        app.add_plugins(bevy::state::app::StatesPlugin)
            .init_state::<Screen>()
            .add_systems(OnExit(Screen::Title), ux::despawn_title_screen)
            .add_systems(OnEnter(Screen::Run), ux::despawn_title_screen);
        app.world_mut()
            .resource_mut::<NextState<Screen>>()
            .set(Screen::Title);
        app.update();

        let title_root = app
            .world_mut()
            .spawn((Ui, ux::TitleScreen, Node::default(), ImageNode::default()))
            .id();
        let title_image_child = app
            .world_mut()
            .spawn((Node::default(), ImageNode::default()))
            .id();
        let nested_image = app.world_mut().spawn(ImageNode::default()).id();
        app.world_mut()
            .entity_mut(title_root)
            .add_child(title_image_child);
        app.world_mut()
            .entity_mut(title_image_child)
            .add_child(nested_image);
        let hub_root = app.world_mut().spawn((Ui, Node::default())).id();
        let unrelated_image = app.world_mut().spawn(ImageNode::default()).id();
        let run_hud = app.world_mut().spawn((Ui, RunHud::Vitals)).id();

        app.world_mut()
            .resource_mut::<NextState<Screen>>()
            .set(Screen::Hub);
        app.update();
        assert_eq!(*app.world().resource::<State<Screen>>().get(), Screen::Hub);
        assert!(app.world().get_entity(title_root).is_err());
        assert!(app.world().get_entity(title_image_child).is_err());
        assert!(app.world().get_entity(nested_image).is_err());
        assert!(app.world().get_entity(hub_root).is_ok());
        assert!(app.world().get_entity(unrelated_image).is_ok());
        assert!(app.world().get_entity(run_hud).is_ok());

        app.world_mut()
            .resource_mut::<NextState<Screen>>()
            .set(Screen::Run);
        app.update();
        assert_eq!(*app.world().resource::<State<Screen>>().get(), Screen::Run);
        assert!(app.world().get_entity(hub_root).is_ok());
        assert!(app.world().get_entity(unrelated_image).is_ok());
        assert!(app.world().get_entity(run_hud).is_ok());
        assert_eq!(
            app.world_mut()
                .query::<&ImageNode>()
                .iter(app.world())
                .count(),
            1
        );
    }
    #[test]
    fn pause_hides_run_hud_and_resume_restores_it() {
        assert_eq!(
            gameplay_hud_visibility(true, false, false),
            Visibility::Hidden
        );
        assert_eq!(
            gameplay_hud_visibility(false, false, false),
            Visibility::Inherited
        );
        assert_eq!(
            gameplay_hud_visibility(false, true, false),
            Visibility::Hidden
        );
        assert_eq!(
            gameplay_hud_visibility(false, true, true),
            Visibility::Inherited
        );
    }
    #[test]
    fn selected_menu_button_scales_up_smoothly() {
        let resting = button_scale_step(1., 1., 0.1, false);
        let selected = button_scale_step(1., 1., 0.1, true);
        assert!(selected > resting);
        assert!(button_scale_step(1., 0., 0., true).is_finite());
    }
    #[test]
    fn card_controller_scroll_handles_dpad_and_stick() {
        assert_eq!(controller_scroll_delta(0., true, false, 0.016), 180.);
        assert_eq!(controller_scroll_delta(0., false, true, 0.016), -180.);
        assert!(controller_scroll_delta(1., false, false, 0.1) > 0.);
        assert!(controller_scroll_delta(-1., false, false, 0.1) < 0.);
        assert_eq!(controller_scroll_delta(0.1, false, false, 0.1), 0.);
    }
    #[test]
    fn menu_track_uses_existing_case_sensitive_asset() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(root.join("assets/audio/music/Menu.ogg").is_file());
        assert_eq!(
            json("data/audio/audio_map.json")["music"]["hub"],
            "res://assets/audio/music/Menu.ogg"
        );
    }
    #[test]
    fn all_five_enemy_path_types_spawn_deterministically() {
        let first = enemy_pathing_from_seed(23);
        assert_eq!(first.kind, enemy_pathing_from_seed(23).kind);
        let kinds = (0..100)
            .map(|seed| enemy_pathing_from_seed(seed).kind)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(kinds.len(), 5);
    }
    #[test]
    fn enemy_pathing_behaviors_split_from_shared_route() {
        let position = Vec2::new(-8., 0.);
        let player = Vec2::ZERO;
        let player_velocity = Vec2::new(0., 2.);
        let route = Vec2::X;
        let make = |kind| EnemyPathing {
            kind,
            phase: 0.7,
            side: 1.,
            seed: 0,
        };
        let chase = movement::enemy_path_direction(
            make(EnemyPathKind::Chaser),
            position,
            player,
            player_velocity,
            route,
            0.4,
        );
        let flank = movement::enemy_path_direction(
            make(EnemyPathKind::Flanker),
            position,
            player,
            player_velocity,
            route,
            0.4,
        );
        let zigzag = movement::enemy_path_direction(
            make(EnemyPathKind::Zigzag),
            position,
            player,
            player_velocity,
            route,
            0.4,
        );
        let intercept = movement::enemy_path_direction(
            make(EnemyPathKind::Interceptor),
            position,
            player,
            player_velocity,
            route,
            0.4,
        );
        let orbit = movement::enemy_path_direction(
            make(EnemyPathKind::Orbit),
            position,
            player,
            player_velocity,
            route,
            0.4,
        );
        assert_eq!(chase, Vec2::X);
        assert!(flank.y > 0.5);
        assert!(zigzag.y > 0.4);
        assert!(intercept.dot(player_velocity) > 0.1);
        assert!(orbit.y > orbit.x);
    }
    #[test]
    fn enemy_billboard_facing_is_reduced() {
        let yaw = std::f32::consts::FRAC_PI_2;
        let full = sprites::billboard_rotation(yaw, 1.);
        let subtle = sprites::billboard_rotation(yaw, 0.55);
        assert!(subtle.angle_between(Quat::IDENTITY) < full.angle_between(Quat::IDENTITY));
    }
    #[test]
    fn boss_death_pose_sinks_and_fades_to_floor() {
        let start = movement::boss_death_pose(0., 2., Vec3::ONE);
        let middle = movement::boss_death_pose(2.1, 2., Vec3::ONE);
        let end = movement::boss_death_pose(4.2, 2., Vec3::ONE);
        assert!(middle.0 < start.0 && end.0 < middle.0);
        assert!(middle.1.y < start.1.y && end.1.y < middle.1.y);
        assert!(middle.2 < start.2 && end.2 == 0.);
    }
    #[test]
    fn projectile_range_expiration_detects_ttl_and_arena_edges() {
        let arena = Vec2::new(20., 12.);
        assert!(!movement::projectile_range_expired(
            0.1,
            Vec2::new(9., 5.),
            arena
        ));
        assert!(movement::projectile_range_expired(0., Vec2::ZERO, arena));
        assert!(movement::projectile_range_expired(
            0.1,
            Vec2::new(11., 0.),
            arena
        ));
        assert!(movement::projectile_range_expired(
            0.1,
            Vec2::new(0., -7.),
            arena
        ));
    }

    #[test]
    fn player_stays_on_generated_floor_shape_and_crosses_adjacent_tiles() {
        let floors = [Vec2::ZERO, Vec2::new(2.0, 0.0)];
        assert_eq!(
            movement::generated_floor_bounds(&floors),
            Some((Vec2::new(-1.0, -1.0), Vec2::new(3.0, 1.0)))
        );
        assert_eq!(
            movement::slide_on_generated_floor(Vec2::ZERO, Vec2::new(2.0, 0.0), 0.42, &floors),
            Vec2::new(2.0, 0.0)
        );
        assert_eq!(
            movement::slide_on_generated_floor(Vec2::ZERO, Vec2::new(0.0, 2.0), 0.42, &floors),
            Vec2::ZERO
        );
    }
    #[test]
    fn generated_wall_segments_follow_floor_shell_edges() {
        let floors = [(0.0, 0.0), (0.0, 2.0)];
        let segments = code_wall_segments(&floors);
        assert_eq!(
            segments,
            vec![
                (-1.0, 0.0, false),
                (-1.0, 2.0, false),
                (0.0, -1.0, true),
                (0.0, 3.0, true),
                (1.0, 0.0, false),
                (1.0, 2.0, false),
            ]
        );
        let concave = [(0.0, 0.0), (2.0, 0.0), (0.0, 2.0)];
        let outline = code_wall_segments(&concave);
        assert_eq!(outline.len(), 8);
        assert!(outline.contains(&(1.0, 2.0, false)));
        assert!(outline.contains(&(2.0, 1.0, true)));
    }
    #[test]
    fn player_and_enemy_slide_along_obstacles_without_crossing_them() {
        let obstacle = Obstacle {
            center: Vec2::ZERO,
            half: Vec2::ONE,
        };
        assert_eq!(
            movement::slide_around_obstacles(
                Vec2::new(-1.4, 0.),
                Vec2::new(0.4, 0.2),
                0.2,
                &[obstacle],
            ),
            Vec2::new(-1.4, 0.2)
        );
    }
    #[test]
    fn active_effect_hud_shows_remaining_timers_and_empty_state() {
        let mut game = Game::default();
        assert_eq!(active_effects_label(&game), "EFFECTS · NONE");
        game.damage_boosts.push((1.5, 3.2));
        game.speed_boosts.push((1.3, 0.2));
        game.invincible_timer = 1.01;
        assert_eq!(
            active_effects_label(&game),
            "EFFECTS · DAMAGE 4s  ·  SPEED 1s  ·  INVULN 2s"
        );
    }
    #[test]
    fn collection_distinguishes_locked_and_unlocked_cards() {
        let mut save = Save(serde_json::json!({"cards":{"owned":{}}}));
        let locked = serde_json::json!({"id":"rare_card","base":false});
        let base = serde_json::json!({"id":"base_card","base":true});
        assert!(!card_is_unlocked(&save, &locked));
        assert!(card_is_unlocked(&save, &base));
        save.0["cards"]["owned"]["rare_card"] = serde_json::json!({"count":1});
        assert!(card_is_unlocked(&save, &locked));
    }
    #[test]
    fn collection_scroll_moves_and_stays_inside_content_bounds() {
        assert_eq!(scroll_offset(0., -44., 500., 100.), 44.);
        assert_eq!(scroll_offset(380., -44., 500., 100.), 400.);
        assert_eq!(scroll_offset(100., 44., 500., 100.), 56.);
        assert_eq!(scroll_offset(10., -44., 90., 100.), 0.);
    }
    #[test]
    fn lootbox_roll_respects_probability_limits_and_is_reproducible() {
        assert!(!lootbox_drop_roll(42, 0.));
        assert!(!lootbox_drop_roll(42, f32::NAN));
        assert!(lootbox_drop_roll(42, 1.));
        assert_eq!(lootbox_drop_roll(42, 0.15), lootbox_drop_roll(42, 0.15));
    }
    #[test]
    fn automatic_opening_includes_kill_drops_and_boss_bonus_only_on_victory() {
        assert_eq!(run_auto_open_count(0, false), 0);
        assert_eq!(run_auto_open_count(3, false), 3);
        assert_eq!(run_auto_open_count(3, true), 4);
    }
    #[test]
    fn opening_basic_box_unlocks_a_card_and_consumes_only_that_box() {
        let mut save = Save(serde_json::json!({
            "cards":{"owned":{},"equipped":[]},
            "economy":{"blobs":0,"boxes_opened":0,"loot_boxes":{"basic_box":1}}
        }));
        let locked = card::card_catalog()
            .into_iter()
            .find(|card| card["base"] != true)
            .unwrap();
        assert!(!card_is_unlocked(&save, &locked));
        assert!(open_box(&mut save, "basic_box").is_some());
        assert!(
            card::card_catalog()
                .iter()
                .any(|card| card["base"] != true && card_is_unlocked(&save, card)),
            "opened save: {}",
            save.0
        );
        assert_eq!(save.num("/economy/loot_boxes/basic_box", 0), 0);
    }
    #[test]
    fn map_and_overlay_projections_share_camera_zoom() {
        let mut map = Projection::Orthographic(OrthographicProjection::default_3d());
        let mut overlay = Projection::Orthographic(OrthographicProjection::default_3d());
        movement::apply_camera_zoom(&mut map, 1.4);
        movement::apply_camera_zoom(&mut overlay, 1.4);
        let scale = |projection: &Projection| match projection {
            Projection::Orthographic(orthographic) => orthographic.scale,
            _ => panic!("expected orthographic projection"),
        };
        assert_eq!(scale(&map), 1.4);
        assert_eq!(scale(&overlay), scale(&map));
    }

    #[test]
    fn camera_follow_smoothing_is_frame_rate_invariant_and_shake_is_transient() {
        let desired = Vec3::new(4., 2., -1.);
        let mut at_30 = Vec3::ZERO;
        let mut at_60 = Vec3::ZERO;
        for _ in 0..30 {
            movement::camera_follow_position(&mut at_30, desired, 1. / 30., true, Vec2::ZERO);
        }
        for _ in 0..60 {
            movement::camera_follow_position(&mut at_60, desired, 1. / 60., true, Vec2::ZERO);
        }
        assert!(at_30.distance(at_60) < 0.0001);
        at_60 = desired;
        let shaken = movement::camera_follow_position(&mut at_60, desired, 1. / 60., true, Vec2::X);
        assert!((shaken.x - desired.x - 1.).abs() < 0.0001);
        let settled =
            movement::camera_follow_position(&mut at_60, desired, 1. / 60., true, Vec2::ZERO);
        assert!(settled.distance(desired) < 0.0001);
    }
    #[test]
    fn right_stick_peeks_camera_and_neutral_recenters_target() {
        let right = movement::camera_peek_offset(Vec2::X, Vec3::X, Vec3::NEG_Z);
        assert!((right - Vec3::new(0.55, 0., 0.)).length() < 0.0001);
        assert_eq!(
            movement::camera_peek_offset(Vec2::splat(0.1), Vec3::X, Vec3::NEG_Z),
            Vec3::ZERO
        );
        assert_eq!(
            movement::camera_peek_offset(Vec2::ZERO, Vec3::X, Vec3::NEG_Z),
            Vec3::ZERO
        );
    }
    #[test]
    fn controller_rumble_has_distinct_navigation_and_damage_pulses() {
        let focus = controller_rumble_profile("ui_focus").unwrap();
        let hit = controller_rumble_profile("player_hit").unwrap();
        assert!(hit.0.max(hit.1) > focus.0.max(focus.1));
        assert!(controller_rumble_profile("enemy_hit").is_none());
    }
    #[test]
    fn themed_layouts_always_use_multi_room_generation() {
        let theme = worldgen_theme(&serde_json::json!({
            "id": "shop_aisles",
            "generation": {"arena_size": [40, 40], "algorithm": "aisles"}
        }));
        assert_eq!(theme.generation.algorithm, "dungeon");
    }
    #[test]
    fn boss_intro_focus_shows_boss_then_returns_to_player() {
        let boss = Vec3::new(0., 0., -8.);
        let player = Vec3::ZERO;
        let mut intro = BossCameraIntro {
            position: boss,
            origin: Vec3::ZERO,
            elapsed: 0.,
            origin_set: false,
            active: true,
        };
        assert_eq!(boss_intro_focus(&mut intro, player, 1.4), boss);
        assert_eq!(boss_intro_focus(&mut intro, player, 0.65), boss);
        let returning = boss_intro_focus(&mut intro, player, 0.8);
        assert!(returning.distance(player) > 0. && returning.distance(boss) > 0.);
        assert_eq!(boss_intro_focus(&mut intro, player, 0.9), player);
        assert!(!intro.active);
    }
    #[test]
    fn xp_progress_is_clamped_to_the_bar() {
        assert_eq!(xp_progress(0., 10.), 0.);
        assert_eq!(xp_progress(5., 10.), 0.5);
        assert_eq!(xp_progress(12., 10.), 1.);
    }
    #[test]
    fn enemy_hit_flash_expires_after_its_timer() {
        let mut timer = 0.12;
        assert!(hit_flash_active(&mut timer, 0.04));
        assert!(!hit_flash_active(&mut timer, 0.08));
        assert!(timer < 0.000001);
    }
    #[test]
    fn generic_menu_navigation_uses_screen_direction_not_entity_order() {
        let positions = [
            Vec2::new(0., 0.),
            Vec2::new(0., 100.),
            Vec2::new(200., 0.),
            Vec2::new(200., 100.),
            Vec2::new(0., 200.),
        ];
        assert_eq!(spatial_menu_target(0, Vec2::Y, &positions), 1);
        assert_eq!(spatial_menu_target(0, Vec2::X, &positions), 2);
        assert_eq!(spatial_menu_target(3, Vec2::Y, &positions), 4);
    }
    #[test]
    fn lobby_walker_cycles_frames_and_scales_down_the_hall() {
        let (start_frame, start_zoom, start_alpha) = lobby_walker_visual(0.);
        let (mid_frame, mid_zoom, _) = lobby_walker_visual(3.5);
        let (end_frame, end_zoom, end_alpha) = lobby_walker_visual(6.9);
        let (reset_frame, reset_zoom, reset_alpha) = lobby_walker_visual(7.);
        assert_eq!(start_frame, 0);
        assert_eq!(mid_frame, 3);
        assert_eq!(end_frame, 0);
        assert_eq!(reset_frame, 1);
        assert!(start_zoom < mid_zoom && mid_zoom < end_zoom);
        assert!(reset_zoom < end_zoom);
        assert_eq!(start_alpha, 1.);
        assert!(end_alpha < start_alpha);
        assert_eq!(reset_alpha, 1.);
    }
    #[test]
    fn seeded_shop_textures_repeat_by_seed_and_rotate_each_stage() {
        let textures = vec![
            "floor-a.webp".to_owned(),
            "floor-b.webp".to_owned(),
            "floor-c.webp".to_owned(),
        ];
        let first = stage_texture(&textures, 17, 1, 2, 0xA11).unwrap();
        assert_eq!(first, stage_texture(&textures, 17, 1, 2, 0xA11).unwrap());
        assert_ne!(first, stage_texture(&textures, 17, 2, 2, 0xA11).unwrap());
        assert_ne!(
            stage_texture(&textures, 17, 1, 2, 0xA11),
            stage_texture(&textures, 17, 1, 2, 0xB22)
        );
        assert_eq!(stage_texture(&[], 17, 1, 2, 0xA11), None);
    }

    #[test]
    fn shop_texture_catalogs_only_include_color_textures() {
        let floors = shop_texture_candidates("floor");
        let walls = shop_texture_candidates("wall");
        assert!(!floors.is_empty());
        assert!(!walls.is_empty());
        assert!(
            floors
                .iter()
                .all(|path| path.starts_with("textures/Theme/Default Shop/floor/"))
        );
        assert!(
            walls
                .iter()
                .all(|path| path.starts_with("textures/Theme/Default Shop/wall/"))
        );
        assert!(
            walls
                .iter()
                .all(|path| !path.ends_with("normal.webp") && !path.ends_with("roughness.webp"))
        );
    }

    #[test]
    fn multi_room_world_seed_changes_by_day_and_theme() {
        let theme = 4;
        assert_ne!(
            world_seed_for_day(13, 1, theme),
            world_seed_for_day(13, 100, theme)
        );
        assert_ne!(
            world_seed_for_day(13, 100, theme),
            world_seed_for_day(13, 100, theme + 1)
        );
    }

    #[test]
    fn every_selectable_theme_generates_distinct_level_layouts() {
        let pool = json("data/levels/room_prop_pool.json");
        let mut themes = std::fs::read_dir("data/levels")
            .unwrap()
            .flatten()
            .filter_map(|entry| {
                serde_json::from_slice::<serde_json::Value>(&std::fs::read(entry.path()).ok()?).ok()
            })
            .filter(|theme| theme.get("generation").is_some() && theme["id"] != "shop_classic")
            .collect::<Vec<_>>();
        themes.sort_by_key(|theme| theme["order"].as_u64().unwrap_or(999));
        for (theme_index, mut source) in themes.into_iter().enumerate() {
            source["generation"]["algorithm"] = serde_json::json!("dungeon");
            source["props"]
                .as_array_mut()
                .unwrap()
                .extend(pool["props"].as_array().unwrap().iter().cloned());
            let theme = worldgen_theme(&source);
            let mut layouts = Vec::new();
            for level in 1..=8 {
                let seed = world_seed_for_day(0x5EED_CAFE_1234, level, theme_index);
                let layout = worldgen::generate_seeded(level as i32, &theme, seed);
                assert!(layout.ok, "{} failed at level {level}", source["id"]);
                assert!(!layout.floor_tiles.is_empty());
                assert!(!layout.props.is_empty());
                assert!(
                    !layouts.contains(&layout.floor_tiles),
                    "{} repeated its floor plan at level {level}",
                    source["id"]
                );
                layouts.push(layout.floor_tiles);
            }
            let first_run =
                worldgen::generate_seeded(1, &theme, world_seed_for_day(0x1111, 1, theme_index));
            let next_run =
                worldgen::generate_seeded(1, &theme, world_seed_for_day(0x2222, 1, theme_index));
            assert!(
                first_run.floor_tiles != next_run.floor_tiles,
                "{} repeated the same-level map across runs",
                source["id"]
            );
        }
    }

    #[test]
    fn spawn_catalogs_load_required_runtime_data() {
        let catalogs = SpawnCatalogs::load();
        assert!(
            catalogs
                .enemies
                .iter()
                .any(|enemy| enemy["id"] == "yes_king")
        );
        assert!(!catalogs.bosses.is_empty());
        assert_eq!(catalogs.powerups.len(), 5);
        assert!(catalogs.powerups.iter().all(|powerup| {
            let media_exists = |key: &str| {
                powerup[key]
                    .as_str()
                    .and_then(|path| path.strip_prefix("powerups://"))
                    .is_some_and(|path| Path::new("data/powerups/effects").join(path).is_file())
            };
            media_exists("image") && media_exists("audio") && powerup["popup"].is_string()
        }));
    }
    #[test]
    fn death_spotlight_keeps_center_clear_and_fades_in() {
        assert_eq!(spotlight_alpha(128, 72, 256, 144), 0);
        assert!(spotlight_alpha(0, 0, 256, 144) > 200);
        assert_eq!(spotlight_fade(0.), 0.);
        assert!((spotlight_fade(0.9) - 1.).abs() < f32::EPSILON);
    }
    #[test]
    fn death_and_reward_transitions_finish_at_expected_times() {
        let mut game = Game::default();
        game.hearts = 0;
        assert!(death_presentation_pending(&mut game, 0.45));
        assert!(death_presentation_pending(&mut game, 0.40));
        assert!(!death_presentation_pending(&mut game, 0.10));
        assert_eq!(count_up_blobs(12, 8, 0.5, 1.), (4, 16));
        assert_eq!(count_up_blobs(12, 8, 1., 1.), (8, 20));
        assert!(!death_presentation_pending(&mut Game::default(), 1.));
    }
    #[test]
    fn source_texture_paths_strip_godot_and_asset_root_prefixes() {
        assert_eq!(
            project_asset_path("res://assets/textures/Theme/Default Shop/floor/tile_checker.webp")
                .as_deref(),
            Some("textures/Theme/Default Shop/floor/tile_checker.webp")
        );
        assert!(project_asset_path("res://assets/textures/missing.webp").is_none());
    }
    #[test]
    fn settings_clamp_volume_toggle_and_ui_scale_range() {
        let mut save = Save(
            serde_json::json!({"meta":{"settings":{"music_volume":0.95,"goo_splats":true,"ui_scale":1.2}}}),
        );
        change_setting(&mut save, 0, 1.);
        assert_eq!(setting_float(&save, "music_volume", 0.), 1.);
        change_setting(&mut save, 6, 0.05);
        assert!(!setting_bool(&save, "goo_splats", true));
        change_setting(&mut save, 8, 0.05);
        assert!(
            save.0
                .pointer("/meta/settings/ray_traced_lighting")
                .is_none()
        );
        change_setting(&mut save, 1, 0.9);
        assert!((setting_float(&save, "sfx_volume", 0.) - 0.9).abs() < 0.001);
        change_setting(&mut save, 3, 0.2);
        assert!((setting_slider_value(&save, 3).unwrap() - 1.35).abs() < 0.001);
    }
    #[test]
    fn each_source_theme_generates_a_connected_layout() {
        let mut count = 0;
        for entry in fs::read_dir("data/levels").unwrap().flatten() {
            let path = entry.path();
            if path.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            let Ok(value) =
                serde_json::from_slice::<serde_json::Value>(&fs::read(path).unwrap_or_default())
            else {
                continue;
            };
            if value.get("generation").is_none() {
                continue;
            }
            let layout = worldgen::generate(1, &worldgen_theme(&value));
            assert!(layout.ok, "theme {} failed connectivity", layout.theme_id);
            assert!(layout.reachable_ratio >= 0.93);
            assert!(layout.walkable_points.len() >= 50);
            if value["id"].as_str() == Some("shop_backrooms") {
                for placement in ["floor", "by_wall", "on_wall"] {
                    assert!(
                        layout.props.iter().any(|prop| prop.placement == placement),
                        "backrooms generated no {placement} props"
                    );
                }
            }
            count += 1;
        }
        assert_eq!(count, 5);
    }
    #[test]
    fn sfx_throttle_limits_repeats_per_sound() {
        assert!(sfx_throttle_allows(None, 1.));
        assert!(!sfx_throttle_allows(Some(1.), 1.01));
        assert!(sfx_throttle_allows(Some(1.), 1.02));
    }
    #[test]
    fn camera_relative_controls_follow_screen_right_and_up() {
        let right = Vec3::new(1., 0., -1.).normalize();
        let up = Vec3::new(-1., 0., -1.).normalize();
        let screen_right = movement::camera_relative_move(Vec2::X, right, up);
        assert!(screen_right.x > 0. && screen_right.z < 0.);
        let screen_left = movement::camera_relative_move(Vec2::NEG_X, right, up);
        assert!(screen_left.x < 0. && screen_left.z > 0.);
        let screen_up = movement::camera_relative_move(Vec2::Y, right, up);
        assert!(screen_up.x < 0. && screen_up.z < 0.);
        let screen_down = movement::camera_relative_move(Vec2::NEG_Y, right, up);
        assert!(screen_down.x > 0. && screen_down.z > 0.);
    }
    #[test]
    fn mouse_swipe_keeps_screen_direction_and_ignores_tiny_motion() {
        assert_eq!(
            movement::mouse_swipe_direction(Vec2::new(0., -24.)),
            Some(Vec2::Y)
        );
        assert_eq!(
            movement::mouse_swipe_direction(Vec2::new(0., 24.)),
            Some(Vec2::NEG_Y)
        );
        assert_eq!(
            movement::mouse_swipe_direction(Vec2::X * 24.),
            Some(Vec2::X)
        );
        assert_eq!(movement::mouse_swipe_direction(Vec2::splat(10.)), None);
    }
    #[test]
    fn gamepad_stick_uses_radial_deadzone_and_normalizes_direction() {
        assert_eq!(movement::gamepad_stick_direction(Vec2::splat(0.1)), None);
        assert_eq!(
            movement::gamepad_stick_direction(Vec2::new(0., 0.8)),
            Some(Vec2::Y)
        );
        let diagonal = movement::gamepad_stick_direction(Vec2::new(0.6, 0.8)).unwrap();
        assert!((diagonal.length() - 1.).abs() < 1e-6);
    }
    #[test]
    fn allan_atlas_frames_wrap_into_second_row() {
        assert_eq!(allan_frame_rect(7), Rect::new(6153., 0., 7032., 1185.));
        assert_eq!(allan_frame_rect(8), Rect::new(0., 1185., 879., 2370.));
        assert_eq!(allan_frame_rect(9), Rect::new(879., 1185., 1758., 2370.));
    }
    #[test]
    fn allan_animation_uses_death_powerup_eat_turn_and_walk_frames() {
        assert_eq!(allan_frame(0, 1., 1., 1., Vec3::X, 3.), 8);
        assert_eq!(allan_frame(3, 1., 1., 1., Vec3::X, 3.), 7);
        assert_eq!(allan_frame(3, 0., 0.2, 1., Vec3::X, 3.), 5);
        assert_eq!(allan_frame(3, 0., 0.1, 0., Vec3::ZERO, 3.), 6);
        assert_eq!(allan_frame(3, 0., 0., 0.05, Vec3::ZERO, 3.), 9);
        assert_eq!(allan_frame(3, 0., 0., 0., Vec3::X, 3.), 3);
        assert_eq!(allan_frame(3, 0., 0., 0., Vec3::ZERO, 3.), 0);
    }
    #[test]
    fn card_upgrades_charge_blobs_and_stop_when_empty() {
        let mut save =
            Save(serde_json::json!({"economy":{"blobs":20},"cards":{"owned":{},"equipped":[]}}));
        let card = serde_json::json!({"id":"test_card","base":true,"upgrades":["damage"]});
        let config = serde_json::json!({"upgrade_types":{"damage":{"cost_base":5,"cost_growth":1.25,"currency":"blobs"}}});
        assert_eq!(
            purchase_card_upgrade(&mut save, &card, "damage", &config),
            Some((1, "blobs".into()))
        );
        assert_eq!(
            purchase_card_upgrade(&mut save, &card, "damage", &config),
            Some((2, "blobs".into()))
        );
        assert_eq!(
            purchase_card_upgrade(&mut save, &card, "damage", &config),
            Some((3, "blobs".into()))
        );
        assert_eq!(save.num("/economy/blobs", -1), 0);
        assert_eq!(save.num("/cards/owned/test_card/upgrades/damage", 0), 3);
        assert!(purchase_card_upgrade(&mut save, &card, "damage", &config).is_none());
    }

    #[test]
    fn equipped_cards_and_persistent_upgrades_apply_to_run_stats() {
        let mut game = Game::default();
        game.fire_interval = 0.9;
        game.attack_range = 12.;
        game.projectile_count = 1;
        let save = Save(
            serde_json::json!({"cards":{"equipped":["overclocked_rotor","deep_groove_bearings","copper_plating","spice_route"],"owned":{"deep_groove_bearings":{"upgrades":{"range":1}},"overclocked_rotor":{"upgrades":{"fire_rate":2}},"copper_plating":{"upgrades":{"shields":1}},"spice_route":{"upgrades":{"shawarma_xp":2}}}}}),
        );
        apply_loadout(&mut game, &save);
        assert!((game.fire_interval - 0.9 / 1.2 / 1.05_f32.powi(2)).abs() < 0.001);
        assert!((game.attack_range - 12.4).abs() < 0.001);
        assert_eq!(game.projectile_pierce, 1);
        assert_eq!(game.max_hearts, 4);
        assert_eq!(game.hearts, 4);
        assert_eq!(game.shield, 1);
        assert!((game.shawarma_xp_mult - 1.5 * 1.08_f32.powi(2)).abs() < 0.001);
    }
    #[test]
    fn horde_steering_separates_nearby_enemies_and_deflects_from_props() {
        let mut neighbors = HashMap::new();
        neighbors.insert((0, 0), vec![(2, Vec2::new(0.5, 0.))]);
        let separated = movement::steer_velocity(
            1,
            Vec2::ZERO,
            Vec2::ZERO,
            Vec2::X * 5.,
            2.,
            0.1,
            &neighbors,
            &[],
        );
        assert!(separated.x > 0. && separated.x < 2.);
        let overlaps = HashMap::from([((0, 0), vec![(1, Vec2::ZERO), (2, Vec2::ZERO)])]);
        let a = movement::steer_velocity(
            1,
            Vec2::ZERO,
            Vec2::ZERO,
            Vec2::X * 5.,
            2.,
            0.1,
            &overlaps,
            &[],
        );
        let b = movement::steer_velocity(
            2,
            Vec2::ZERO,
            Vec2::ZERO,
            Vec2::X * 5.,
            2.,
            0.1,
            &overlaps,
            &[],
        );
        assert!(a.is_finite() && b.is_finite());
        assert!(a.x > b.x);
        let obstacle = Obstacle {
            center: Vec2::new(2., 0.),
            half: Vec2::splat(0.5),
        };
        let deflected = movement::steer_velocity(
            1,
            Vec2::ZERO,
            Vec2::ZERO,
            Vec2::X * 5.,
            2.,
            0.1,
            &HashMap::new(),
            &[obstacle],
        );
        assert!(deflected.x > 0. && deflected.y > 0.);
    }
    #[test]
    fn quantities_keep_fractional_amounts_visible() {
        assert_eq!(format_quantity(0.6), "0.6");
        assert_eq!(format_quantity(0.9), "0.9");
    }
    #[test]
    fn configured_enemy_damage_maps_to_hearts_and_uses_full_shield_absorption() {
        assert_eq!(configured_damage_hearts(6.), 1);
        assert_eq!(configured_damage_hearts(10.), 1);
        assert_eq!(configured_damage_hearts(14.), 2);
        assert_eq!(configured_damage_hearts(20.), 2);
        assert_eq!(configured_damage_hearts(f32::NAN), 1);

        let mut game = Game::default();
        game.shield = 1;
        assert_eq!(consume_player_hit(&mut game, 2), (true, true));
        assert_eq!(game.hearts, 3);
        assert_eq!(game.shield, 0);
        assert_eq!(game.hit_shake_strength, 0.8);
        game.hit_cooldown = 0.;
        assert_eq!(consume_player_hit(&mut game, 2), (false, false));
        assert_eq!(game.hearts, 1);
        assert_eq!(game.hit_shake_strength, 1.8);
        assert_eq!(game.hit_shake_timer, 0.35);
        assert_eq!(game.hit_cooldown, PLAYER_HIT_IFRAMES);
    }
    #[test]
    fn player_hit_flash_decays_quadratically() {
        assert_eq!(effect::hit_flash_alpha(0.28, 0.4), 0.4);
        assert!((effect::hit_flash_alpha(0.14, 0.4) - 0.1).abs() < 0.0001);
        assert_eq!(effect::hit_flash_alpha(-0.1, 0.4), 0.);
    }
    #[test]
    fn timed_boosts_stack_and_expire_independently() {
        let mut boosts = vec![(1.5, 2.), (2., 1.)];
        assert_eq!(tick_boosts(&mut boosts, 0.5), 3.);
        assert_eq!(tick_boosts(&mut boosts, 0.6), 1.5);
        assert_eq!(tick_boosts(&mut boosts, 2.), 1.);
        assert!(boosts.is_empty());
    }
    #[test]
    fn follower_motion_tracks_player_and_holds_nearby() {
        let empty = HashMap::new();
        let (p, v) =
            movement::follower_step(1, Vec2::new(12., 0.), Vec2::ZERO, Vec2::ZERO, 0.1, &empty);
        assert!(p.x < 12. && v.x < 0.);
        let (p, v) =
            movement::follower_step(1, Vec2::new(1., 0.), Vec2::ZERO, Vec2::ZERO, 0.1, &empty);
        assert_eq!((p, v), (Vec2::new(1., 0.), Vec2::ZERO));
        let mut crowded = HashMap::new();
        crowded.insert((0, 0), vec![(1, Vec2::ZERO), (2, Vec2::new(0.2, 0.))]);
        let (_, crowded_v) =
            movement::follower_step(1, Vec2::ZERO, Vec2::ZERO, Vec2::new(5., 0.), 0.1, &crowded);
        let (_, free_v) =
            movement::follower_step(1, Vec2::ZERO, Vec2::ZERO, Vec2::new(5., 0.), 0.1, &empty);
        assert!(crowded_v.x < free_v.x);
    }
    #[test]
    fn follower_scatter_uses_random_fixed_speed_directions() {
        let mut left_rng = StdRng::seed_from_u64(1);
        let mut right_rng = StdRng::seed_from_u64(2);
        let left = movement::random_scatter_velocity(&mut left_rng);
        let right = movement::random_scatter_velocity(&mut right_rng);
        assert!((left.length() - 5.).abs() < 1e-5);
        assert!((right.length() - 5.).abs() < 1e-5);
        assert_ne!(left, right);
    }
    #[test]
    fn charge_behavior_eases_into_windup_then_dashes_and_cools_down() {
        let mut charge = ChargeState {
            timer: 0.1,
            interval: 3.5,
            windup: 0.2,
            dash_duration: 0.1,
            speed_mult: 4.,
            trigger_range: 8.,
            phase: 0,
            direction: Vec2::ZERO,
        };
        let mut velocity = Vec2::ZERO;
        let normal = Vec2::X * 2.;
        let first =
            movement::charge_step(&mut charge, Vec2::X * 5., &mut velocity, 2., 0.1, normal);
        assert!(first.x > 0.);
        assert_eq!(charge.phase, 1);
        let eased =
            movement::charge_step(&mut charge, Vec2::X * 5., &mut velocity, 2., 0.025, normal);
        assert!((velocity.x - 1.4).abs() < 0.001);
        assert!(eased.x > 0.);
        let dash = movement::charge_step(&mut charge, Vec2::X * 5., &mut velocity, 2., 0.2, normal);
        assert_eq!(charge.phase, 2);
        assert_eq!(dash, Vec2::X * 1.6);
        let end = movement::charge_step(&mut charge, Vec2::X * 5., &mut velocity, 2., 0.1, normal);
        assert_eq!(end, Vec2::X * 0.8);
        assert_eq!((charge.phase, charge.timer), (0, charge.interval));
    }
    #[test]
    fn box_purchases_use_blobs_only_and_cost_from_config() {
        let mut save = Save(serde_json::json!({"economy":{"blobs":99}}));
        assert!(purchase_box(&mut save, "basic_box").is_none());
        assert_eq!(save.num("/economy/blobs", 0), 99);
        assert!(purchase_box(&mut save, "premium_box").is_none());
        save.0["economy"]["blobs"] = serde_json::json!(250);
        assert!(
            purchase_box(&mut save, "premium_box")
                .unwrap()
                .contains("250 blobs")
        );
        assert_eq!(save.num("/economy/blobs", 0), 0);
        assert_eq!(save.num("/economy/loot_boxes/premium_box", 0), 1);
        save.0["economy"]["blobs"] = serde_json::json!(100);
        assert!(purchase_box(&mut save, "basic_box").is_some());
        assert_eq!(save.num("/economy/blobs", 0), 0);
        assert!(purchase_box(&mut save, "missing_box").is_none());
    }
    #[test]
    fn shop_odds_display_source_weight_percentages() {
        assert_eq!(
            box_odds_text("basic_box"),
            "common 70% / rare 25% / epic 5%"
        );
        assert!(box_odds_text("premium_box").contains("%"));
    }
    #[test]
    fn opening_box_consumes_once_and_banks_rewards() {
        let mut save =
            Save(serde_json::json!({"economy":{"loot_boxes":{"basic_box":1},"blobs":0}}));
        let result = open_box(&mut save, "basic_box").expect("owned basic box should open");
        assert_eq!(result.box_id, "basic_box");
        assert_eq!(result.rewards.len(), 2);
        assert_eq!(save.num("/economy/loot_boxes/basic_box", 0), 0);
        assert_eq!(save.num("/economy/blobs", 0), 40);
        assert_eq!(result.duplicate_count, 0);
        assert_eq!(save.num("/economy/boxes_opened", 0), 1);
        assert_eq!(
            save.0["cards"]["owned"]
                .as_object()
                .unwrap()
                .values()
                .map(|c| c["count"].as_i64().unwrap())
                .sum::<i64>(),
            2
        );
        assert!(open_box(&mut save, "basic_box").is_none());
    }
    #[test]
    fn opening_premium_box_consumes_premium_not_basic() {
        let mut save = Save(
            serde_json::json!({"economy":{"loot_boxes":{"basic_box":1,"premium_box":1},"blobs":0}}),
        );
        let result = open_box(&mut save, "premium_box").expect("owned premium box should open");
        assert_eq!(result.box_id, "premium_box");
        assert_eq!(save.num("/economy/loot_boxes/basic_box", 0), 1);
        assert_eq!(save.num("/economy/loot_boxes/premium_box", 0), 0);
    }
    #[test]
    fn legacy_tokens_convert_to_blobs_once_without_value_loss() {
        let mut save = Save(serde_json::json!({"economy":{"blobs":12,"tokens":38}}));
        assert!(migrate_legacy_tokens_to_blobs(&mut save));
        assert_eq!(
            save.num("/economy/blobs", 0),
            12 + 38 * LEGACY_TOKEN_TO_BLOBS
        );
        assert!(save.0.pointer("/economy/tokens").is_none());
        assert!(!migrate_legacy_tokens_to_blobs(&mut save));
    }
    #[test]
    fn duplicate_cards_convert_to_rarity_scaled_blobs_when_collection_is_complete() {
        let mut owned = serde_json::Map::new();
        for card in card::card_catalog() {
            if card["base"] != true {
                if let Some(id) = card["id"].as_str() {
                    owned.insert(id.to_owned(), serde_json::json!({"count":1}));
                }
            }
        }
        let mut save = Save(serde_json::json!({
            "economy":{"loot_boxes":{"basic_box":1},"blobs":0},
            "cards":{"owned":owned,"equipped":[]}
        }));
        let reveal = open_box(&mut save, "basic_box").expect("box should open");
        assert_eq!(reveal.duplicate_count, 2);
        assert!(
            reveal
                .rewards
                .iter()
                .all(|reward| reward.duplicate_blobs > 0)
        );
        assert!(reveal.blobs > 40);
        assert_eq!(save.num("/economy/blobs", 0), reveal.blobs);
        assert_eq!(duplicate_card_blobs("common"), 20);
        assert_eq!(duplicate_card_blobs("rare"), 40);
        assert_eq!(duplicate_card_blobs("epic"), 80);
        assert_eq!(duplicate_card_blobs("legendary"), 160);
    }
    #[test]
    fn source_json_and_assets() {
        let c = json("data/balance/run_curves.json");
        assert_eq!(survival(1, &c), 60.);
        assert_eq!(spawn_interval(1, 0., &c), 3.4);
        assert!(spawn_interval(4, 90., &c) < spawn_interval(1, 0., &c));

        let mut game = Game::default();
        game.config = c.clone();
        award_xp(&mut game, 6.);
        assert!(game.paused && game.pending_choices && game.run_level == 1);
        card::apply_card(
            &mut game,
            &serde_json::json!({"effect":{"type":"projectile_add","value":1}}),
        );
        assert_eq!(game.projectile_count, 2);
        card::apply_card(
            &mut game,
            &serde_json::json!({"effect":{"type":"orbital_add","value":1}}),
        );
        assert_eq!(game.orbital_count, 1);
        card::apply_card(
            &mut game,
            &serde_json::json!({"effect":{"type":"projectile_scale_mult","value":1.3}}),
        );
        card::apply_card(
            &mut game,
            &serde_json::json!({"effect":{"type":"shawarma_max_add","value":8}}),
        );
        card::apply_card(
            &mut game,
            &serde_json::json!({"effect":{"type":"shawarma_xp_mult","value":1.5}}),
        );
        card::apply_card(
            &mut game,
            &serde_json::json!({"effect":{"type":"powerup_count_add","value":1}}),
        );
        card::apply_card(
            &mut game,
            &serde_json::json!({"effect":{"type":"nova_add","value":6}}),
        );
        assert_eq!((game.shawarma_max_add, game.powerup_count_add), (8, 1));
        assert_eq!(game.projectile_scale, 1.3);
        assert_eq!(game.shawarma_xp_mult, 1.5);
        assert_eq!(game.nova_interval, 6.);
        card::apply_card(
            &mut game,
            &serde_json::json!({"effect":{"type":"nova_add","value":6}}),
        );
        assert_eq!(game.nova_interval, 4.8);
        card::apply_card(
            &mut game,
            &serde_json::json!({"effect":{"type":"projectile_bounce_add","value":2}}),
        );
        card::apply_card(
            &mut game,
            &serde_json::json!({"effect":{"type":"pierce_add","value":1}}),
        );
        assert_eq!((game.projectile_bounces, game.projectile_pierce), (2, 1));
        assert_eq!(
            movement::reflect_velocity(Vec2::X, Vec2::NEG_X),
            Vec2::NEG_X
        );
        assert!(
            movement::obstacle_normal(Vec2::new(1.2, 0.), Vec2::ZERO, Vec2::ONE, 0.3).is_some()
        );
        assert!(movement::obstacle_normal(Vec2::new(3., 0.), Vec2::ZERO, Vec2::ONE, 0.3).is_none());
        card::apply_card(
            &mut game,
            &serde_json::json!({"effect":{"type":"powerup_rate_mult","value":1.3}}),
        );
        assert!((game.powerup_rate_mult - 1.3).abs() < 0.001);
        let powerups = SpawnCatalogs::load().powerups;
        assert_eq!(powerups.len(), 5);
        let theme = json("data/levels/theme_shop_classic.json");
        assert_eq!(theme["spawns"]["shawarma_max"], 38);
        assert_eq!(theme["spawns"]["shawarma_respawn_sec"], 1.4);
        assert_eq!(json("data/enemies/yes_king.json")["id"], "yes_king");
        assert_eq!(json("data/enemies/dreamy_bullet.json")["phases"], false);
        assert!(Path::new("assets/audio/music/Background.ogg").exists());
    }
    #[test]
    fn boss_sprite_uses_configured_world_height_once() {
        let size = boss_sprite_size(1.4, 2.4);
        assert!((size.x - 2.688).abs() < 0.0001);
        assert!((size.y - 3.36).abs() < 0.0001);
    }
    #[test]
    fn loot_motor_scene_bobs_spins_and_cleans_up_its_shine() {
        use bevy::ecs::system::RunSystemOnce;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Scene>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .add_systems(Update, movement::animate_pickups);
        let assets = app.world().resource::<AssetServer>().clone();
        let mut game = Game::default();
        game.walkable_points = vec![Vec2::new(4., 8.)];
        spawn_loot_box(&mut app.world_mut().commands(), &assets, &mut game);
        app.world_mut().flush();
        let mut query = app
            .world_mut()
            .query_filtered::<Entity, With<LootBoxPickup>>();
        let entity = query.single(app.world()).unwrap();
        let scene = app.world().get::<SceneRoot>(entity).unwrap();
        let path = assets.get_path(scene.id()).unwrap();
        assert_eq!(
            path.path().to_str().unwrap(),
            "models/floor_props/Electric-motor0/Electric-motor0.glb"
        );
        assert_eq!(path.label(), Some("Scene0"));
        assert!(Path::new("assets").join(path.path()).is_file());
        assert!(app.world().get::<Mesh3d>(entity).is_none());
        let children: Vec<Entity> = app
            .world()
            .get::<Children>(entity)
            .unwrap()
            .iter()
            .collect();
        assert!(
            children
                .iter()
                .any(|&e| app.world().get::<PointLight>(e).is_some())
        );
        assert!(
            children
                .iter()
                .any(|&e| app.world().get::<Mesh3d>(e).is_some())
        );
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_secs_f32(0.2));
        app.world_mut()
            .run_system_once(movement::animate_pickups)
            .unwrap();
        let pose = *app.world().get::<Transform>(entity).unwrap();
        assert!(pose.rotation.angle_between(Quat::IDENTITY) > 0.1);
        assert!((pose.translation.y - 0.55).abs() <= 0.16);
        assert!(pose.scale.x > 1.);
        movement::begin_pickup_collection(
            &mut app.world_mut().commands(),
            entity,
            &pose,
            Vec3::ZERO,
        );
        app.world_mut().flush();
        assert!(app.world().get::<LootBoxPickup>(entity).is_none());
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_secs_f32(0.4));
        app.world_mut()
            .run_system_once(movement::animate_pickup_collection)
            .unwrap();
        assert!(app.world().get_entity(entity).is_err());
        assert!(children.iter().all(|&e| app.world().get_entity(e).is_err()));
    }
    #[test]
    fn enemy_audio_overlaps_and_survives_pause_until_run_exit() {
        use bevy::camera::visibility::SetViewVisibility;
        let mut app = App::new();
        app.insert_resource(Game::default())
            .insert_resource(State::new(Screen::Run))
            .insert_resource(Time::<()>::default())
            .insert_resource(GameAudio {
                enemy_taunts: HashMap::from([("test".into(), vec![Handle::default()])]),
                taunt_interval: Vec2::new(2., 4.),
                ..default()
            })
            .add_systems(Update, enemy_taunts)
            .add_systems(PostUpdate, sync_enemy_audio);
        let mut emitters = Vec::new();
        for _ in 0..2 {
            let visibility = ViewVisibility::default();
            let entity = app
                .world_mut()
                .spawn((
                    Enemy {
                        id: "test".into(),
                        hp: 1.,
                        speed: 0.,
                        damage: 1,
                        velocity: Vec2::ZERO,
                        radius: 1.,
                        xp: 1.,
                        phases: false,
                        damage_taken_mult: 1.,
                        charge: None,
                        ranged: None,
                        split_on_death: false,
                        sprite: Handle::default(),
                        hit_flash_timer: 0.,
                        pathing: enemy_pathing_from_seed(1),
                    },
                    visibility,
                    Transform::default(),
                ))
                .id();
            // Required component covers normal, boss and split-child spawns.
            app.world_mut()
                .get_mut::<ViewVisibility>(entity)
                .unwrap()
                .set_visible();
            app.world_mut()
                .get_mut::<EnemyVoice>(entity)
                .unwrap()
                .remaining = 0.;
            emitters.push(entity);
        }
        app.update();
        let voices: Vec<Entity> = emitters
            .iter()
            .map(|&entity| {
                app.world()
                    .get::<EnemyVoice>(entity)
                    .unwrap()
                    .playing
                    .unwrap()
            })
            .collect();
        assert_ne!(voices[0], voices[1]); // No global gate serializes speakers.
        app.update();
        assert_eq!(
            app.world_mut()
                .query_filtered::<Entity, With<EnemyAudio>>()
                .iter(app.world())
                .count(),
            2
        ); // No self-overlap before completion.
        let ui = app.world_mut().spawn(PlaybackSettings::DESPAWN).id();
        app.world_mut().resource_mut::<Game>().paused = true;
        app.update();
        for &voice in &voices {
            assert!(app.world().get::<PlaybackSettings>(voice).unwrap().paused);
        }
        assert!(!app.world().get::<PlaybackSettings>(ui).unwrap().paused);
        app.world_mut().resource_mut::<Game>().paused = false;
        app.update();
        for &voice in &voices {
            assert!(!app.world().get::<PlaybackSettings>(voice).unwrap().paused);
        }
        app.world_mut().insert_resource(State::new(Screen::Hub));
        app.update();
        for &voice in &voices {
            assert!(app.world().get_entity(voice).is_err());
        }
        assert!(app.world().get_entity(ui).is_ok());
    }
    #[test]
    fn enemy_assets_and_per_enemy_taunts_resolve() {
        use bevy::audio::Decodable;
        let map = json("data/audio/audio_map.json");
        for (key, filename) in [("enemy_die", "death.mp3"), ("level_up", "levelup.ogg")] {
            let raw = map["sfx"][key].as_str().unwrap();
            assert!(raw.ends_with(filename));
            let path = project_asset_path(raw).unwrap();
            let source = AudioSource {
                bytes: fs::read(Path::new("assets").join(path)).unwrap().into(),
            };
            assert!(source.decoder().count() > 0, "empty audio: {raw}");
        }
        for key in ["enemy_hit", "enemy_die", "level_up"] {
            let path = map["sfx"][key].as_str().unwrap();
            assert!(project_asset_path(path).is_some(), "missing {key}: {path}");
        }
        for enemy_id in [
            "big_tank",
            "bully_dream",
            "dreamy_bull",
            "dreamy_bullet",
            "love_life_tv",
            "yes_king",
        ] {
            let directory = map["enemy_taunts"][enemy_id].as_str().unwrap();
            let taunts = project_asset_directory_paths(directory);
            assert!(!taunts.is_empty(), "no audio assigned for {enemy_id}");
            assert!(
                taunts
                    .iter()
                    .all(|path| Path::new("assets").join(path).is_file())
            );
        }
        for entry in fs::read_dir("data/enemies").unwrap().flatten() {
            if entry
                .path()
                .extension()
                .and_then(|extension| extension.to_str())
                != Some("json")
            {
                continue;
            }
            let definition = json(entry.path().to_str().unwrap());
            let path = project_asset_path(definition["sprite"].as_str().unwrap()).unwrap();
            assert!(
                Path::new("assets").join(path).is_file(),
                "missing sprite for {}",
                definition["id"]
            );
        }
    }
    #[test]
    fn hub_navigation_reaches_credits_in_visual_button_order() {
        let cells = [(0, 0, 0), (1, 0, 1), (2, 0, 2), (3, 0, 3), (4, 0, 4)];
        assert_eq!(hub_grid_target(3, 0, 1, &cells), Some(4));
        assert_eq!(hub_grid_target(4, 0, 1, &cells), Some(0));
        assert_eq!(hub_grid_target(0, 0, -1, &cells), Some(4));
        assert_eq!(hub_grid_target(4, 0, -1, &cells), Some(3));
        assert_eq!(hub_grid_target(2, 1, 0, &cells), None);
    }
    #[test]
    fn level_up_card_navigation_wraps_three_choices() {
        assert_eq!(advance_card_selection(0, -1, 3), 2);
        assert_eq!(advance_card_selection(2, 1, 3), 0);
        assert_eq!(advance_card_selection(1, -1, 3), 0);
        assert_eq!(advance_card_selection(0, 1, 0), 0);
    }
}
