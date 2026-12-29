use super::*;

const PORTRAIT: &str = "sprites/NPC/ShopKeeper/full-Man.webp";
const MOTOR: &str = "models/floor_props/Electric-motor0/Electric-motor0.glb#Scene0";
const SCRIPT: &str = include_str!("../assets/sprites/NPC/ShopKeeper/Voice Lines/DAY1.txt");
const STAND_TIME: f32 = 4.0;
const LETTERS_PER_SECOND: f32 = 42.;

fn visible_text(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

fn voice_finished(exists: bool, empty: Option<bool>, failed: bool, elapsed: f32) -> bool {
    // No audio device/decoder or stalled loading must not trap the conversation.
    !exists || failed || empty.unwrap_or(elapsed >= 8.)
}

fn advance_line(pressed: bool, complete: bool, npc: bool, voice_done: bool) -> bool {
    complete && (pressed || (npc && voice_done))
}

fn portrait_motion(elapsed: f32, talking: bool) -> (f32, f32, f32) {
    let arrival = (elapsed / 0.85).clamp(0., 1.);
    let settle = 1. - (1. - arrival).powi(3);
    let strength = if talking { 1. } else { 0.3 };
    (
        -24. * (1. - settle) + (elapsed * 5.).sin() * 0.65 * strength,
        35. + (elapsed * 2.2).sin() * 0.3 * strength,
        86. + 8. * settle + (arrival * std::f32::consts::PI).sin() * 5.,
    )
}

fn lines() -> Vec<(Option<&'static str>, &'static str)> {
    SCRIPT
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            if let Some(rest) = line.strip_prefix('(') {
                let (audio, text) = rest.split_once(')').expect("DAY1 audio marker");
                (Some(audio), text.trim())
            } else {
                (None, line)
            }
        })
        .collect()
}

pub(super) fn unlocked(save: &Save) -> bool {
    save.0
        .pointer("/progress/shopkeeper_rescued")
        .and_then(serde_json::Value::as_bool)
        == Some(true)
}

pub(super) fn pending(game: &Game, save: &Save) -> bool {
    game.ended && game.victory && game.level == 1 && !unlocked(save)
}

#[derive(Resource, Default)]
struct Encounter {
    elapsed: f32,
    line: Option<usize>,
    npc: Option<Entity>,
    voice: Option<Entity>,
    line_elapsed: f32,
    revealed: usize,
    tick: Option<Entity>,
    tick_elapsed: f32,
    panel: Option<Entity>,
    origin: Vec3,
}
#[derive(Component)]
struct EncounterPart;
#[derive(Component)]
struct DialogueText;
#[derive(Component)]
struct DialoguePortrait;
#[derive(Component)]
struct MotorPreview;

pub(super) fn configure(app: &mut App) {
    app.init_resource::<Encounter>()
        .add_systems(
            Update,
            update
                .after(movement::camera_follow)
                .after(ux::keyboard)
                .before(finish_run)
                .run_if(in_state(Screen::Run)),
        )
        .add_systems(OnExit(Screen::Run), cleanup);
}

fn cleanup(
    mut commands: Commands,
    parts: Query<Entity, (With<EncounterPart>, Without<ChildOf>)>,
    mut encounter: ResMut<Encounter>,
) {
    for entity in &parts {
        commands.entity(entity).despawn();
    }
    *encounter = Encounter::default();
}

fn pose(elapsed: f32, origin: Vec3, yaw: f32) -> Transform {
    let stand = ((elapsed - 1.6) / 2.4).clamp(0., 1.);
    let stand = stand * stand * (3. - 2. * stand);
    let lift = (stand * std::f32::consts::PI).sin();
    let shake = if (0.5..1.6).contains(&elapsed) {
        (elapsed * 55.).sin() * 0.12
    } else {
        0.
    };
    Transform {
        translation: origin + Vec3::new(shake, 0.07 + 1.8 * stand + 0.65 * lift, 0.),
        rotation: Quat::from_rotation_y(yaw)
            * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2 * (1. - stand))
            * Quat::from_rotation_z(lift * 0.12),
        scale: Vec3::new(1. - lift * 0.08, 1. + lift * 0.12, 1.),
    }
}

fn update(
    mut commands: Commands,
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    pads: Query<&Gamepad>,
    mut game: ResMut<Game>,
    mut save: ResMut<Save>,
    assets: Res<AssetServer>,
    mut encounter: ResMut<Encounter>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    tracks: Query<(Entity, &MusicTrack)>,
    mut intro: ResMut<BossCameraIntro>,
    camera: Query<&Transform, With<Camera3d>>,
    mut transforms: Query<
        (Entity, &mut Transform, Has<MotorPreview>),
        (With<EncounterPart>, Without<Camera3d>),
    >,
    mut texts: Query<&mut Text, With<DialogueText>>,
    polish: (
        Query<Entity, (With<EncounterPart>, Without<ChildOf>)>,
        Res<GameAudio>,
        Query<(&AudioPlayer, Option<&AudioSink>)>,
        Query<Entity>,
        Query<&mut Node, With<DialoguePortrait>>,
    ),
) {
    let (parts, audio, sounds, entities, mut portraits) = polish;
    if !pending(&game, &save) {
        return;
    }
    let Ok(camera) = camera.single() else {
        return;
    };
    let script = lines();
    if encounter.npc.is_none() {
        // The boss death position is shared by every lethal-damage route.
        encounter.origin = Vec3::new(intro.position.x, 0., intro.position.z);
        encounter.npc = Some(
            commands
                .spawn((
                    Mesh3d(meshes.add(Rectangle::new(3.6 * 627. / 1603., 3.6))),
                    MeshMaterial3d(materials.add(StandardMaterial {
                        base_color_texture: Some(assets.load(PORTRAIT)),
                        alpha_mode: bevy::prelude::AlphaMode::Blend,
                        unlit: true,
                        cull_mode: None,
                        ..default()
                    })),
                    pose(0., encounter.origin, 0.),
                    EncounterPart,
                ))
                .id(),
        );
        return;
    }
    encounter.elapsed += time.delta_secs();
    // Hold the existing death camera on the rescued NPC until the conversation ends.
    intro.position = encounter.origin + Vec3::Y;
    intro.elapsed = 1.5;
    intro.active = true;
    let direction = camera.translation - encounter.origin;
    if let Some(npc) = encounter.npc {
        if let Ok((_, mut transform, _)) = transforms.get_mut(npc) {
            *transform = pose(
                encounter.elapsed,
                encounter.origin,
                direction.x.atan2(direction.z),
            );
        }
    }
    if encounter.elapsed < STAND_TIME {
        return;
    }
    if encounter.panel.is_none() {
        let root = commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.),
                    height: Val::Percent(100.),
                    ..default()
                },
                BackgroundColor(Color::srgba(0., 0., 0., 0.62)),
                GlobalZIndex(120),
                EncounterPart,
            ))
            .id();
        commands.entity(root).with_children(|parent| {
            parent.spawn((
                ImageNode::new(assets.load(PORTRAIT)),
                DialoguePortrait,
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Percent(35.),
                    bottom: Val::Percent(-24.),
                    height: Val::Percent(86.),
                    aspect_ratio: Some(627. / 1603.),
                    ..default()
                },
            ));
            parent
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Percent(12.),
                        bottom: Val::Percent(3.),
                        width: Val::Percent(76.),
                        min_height: Val::Percent(23.),
                        padding: UiRect::all(Val::Px(26.)),
                        border: UiRect::all(Val::Px(2.)),
                        border_radius: BorderRadius::all(Val::Px(28.)),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(16.),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0., 0., 0., 0.86)),
                    BorderColor::all(Color::srgb(0.30, 0.49, 0.8)),
                ))
                .with_children(|panel| {
                    panel.spawn((
                        Text::new(""),
                        TextFont {
                            font_size: 27.,
                            ..default()
                        },
                        TextColor(Color::WHITE),
                        DialogueText,
                    ));
                    panel.spawn((
                        Text::new(
                            "✕ / Space  ·  Reveal / Continue   |   Allan speaks automatically",
                        ),
                        TextFont {
                            font_size: 18.,
                            ..default()
                        },
                        TextColor(Color::srgb(0.75, 0.83, 1.)),
                    ));
                });
        });
        encounter.panel = Some(root);
        for (entity, _) in &tracks {
            commands.entity(entity).despawn();
        }
        commands.spawn((
            AudioPlayer::new(assets.load("audio/music/Dialogue.mp3")),
            PlaybackSettings::LOOP.with_volume(Volume::Linear(setting_float(
                &save,
                "music_volume",
                1.,
            ))),
            MusicTrack("dialogue"),
            EncounterPart,
        ));
        encounter.line = Some(0);
        play_line(&mut commands, &assets, &save, &mut encounter, script[0].0);
        return;
    }
    let motor_line = script
        .iter()
        .position(|(_, text)| *text == "PLAYER: You know how to open these?")
        .unwrap();
    if encounter.line == Some(motor_line) {
        for (_, mut transform, is_motor) in &mut transforms {
            if is_motor {
                transform.translation = camera.translation
                    + camera.forward() * 5.
                    + camera.right() * 4.
                    + camera.up() * 1.;
                transform.rotation = Quat::from_rotation_y(encounter.elapsed * 1.4);
            }
        }
    }
    let pressed = keys.just_pressed(KeyCode::Space)
        || pads
            .iter()
            .any(|pad| pad.just_pressed(GamepadButton::South));
    let (spoken, full_text) = script[encounter.line.unwrap()];
    encounter.line_elapsed += time.delta_secs();
    encounter.tick_elapsed += time.delta_secs();
    let count = full_text.chars().count();
    let was_complete = encounter.revealed >= count;
    let previous = encounter.revealed;
    encounter.revealed = if pressed && !was_complete {
        count
    } else {
        encounter
            .revealed
            .max((encounter.line_elapsed * LETTERS_PER_SECOND) as usize)
            .min(count)
    };
    for mut text in &mut texts {
        if previous != encounter.revealed {
            **text = visible_text(full_text, encounter.revealed);
        }
    }
    // Reuse the UI focus sample, at most one quiet tick at a time; no catch-up bursts.
    if !pressed
        && encounter.revealed > previous
        && full_text
            .chars()
            .nth(encounter.revealed - 1)
            .is_some_and(char::is_alphanumeric)
        && encounter.tick_elapsed >= 0.075
        && encounter
            .tick
            .is_none_or(|entity| !entities.contains(entity))
        && setting_float(&save, "ui_volume", 1.) > 0.
    {
        if let Some(handle) = audio.sfx.get("ui_focus") {
            encounter.tick = Some(
                commands
                    .spawn((
                        AudioPlayer::new(handle.clone()),
                        PlaybackSettings::DESPAWN.with_volume(Volume::Linear(
                            setting_float(&save, "ui_volume", 1.) * 0.12,
                        )),
                        EncounterPart,
                    ))
                    .id(),
            );
            encounter.tick_elapsed = 0.;
        }
    }
    let done = encounter.voice.is_none_or(|entity| {
        let sound = sounds.get(entity).ok();
        voice_finished(
            entities.contains(entity),
            sound.and_then(|(_, sink)| sink.map(AudioSinkPlayback::empty)),
            sound.is_some_and(|(player, _)| {
                matches!(
                    assets.load_state(player.0.id()),
                    bevy::asset::LoadState::Failed(_)
                )
            }),
            encounter.line_elapsed,
        )
    });
    let (bottom, left, height) =
        portrait_motion(encounter.elapsed - STAND_TIME, spoken.is_some() && !done);
    for mut node in &mut portraits {
        node.bottom = Val::Percent(bottom);
        node.left = Val::Percent(left);
        node.height = Val::Percent(height);
    }
    // A reveal press cannot also advance, even if the voice ended this frame.
    if (pressed && !was_complete)
        || !advance_line(pressed, encounter.revealed >= count, spoken.is_some(), done)
    {
        return;
    }
    let next = encounter.line.unwrap() + 1;
    if let Some(voice) = encounter.voice.take() {
        commands.entity(voice).try_despawn();
    }
    if next == script.len() {
        if !unlocked(&save) {
            complete(&mut save);
            game.run_loot_boxes = game.run_loot_boxes.saturating_add(1);
        }
        save.persist();
        intro.active = false;
        game.victory_timer = 0.;
        for entity in &parts {
            if tracks.get(entity).is_err() {
                commands.entity(entity).try_despawn();
            }
        }
        // Results retain normal hub music; no dialogue track leaks into another run.
        set_music(&mut commands, &tracks, &assets, &save, "hub");
        *encounter = Encounter::default();
        return;
    }
    if encounter.line == Some(motor_line) {
        for (entity, _, is_motor) in &mut transforms {
            if is_motor {
                commands.entity(entity).despawn();
            }
        }
    }
    encounter.line = Some(next);
    for mut text in &mut texts {
        **text = String::new();
    }
    play_line(
        &mut commands,
        &assets,
        &save,
        &mut encounter,
        script[next].0,
    );
    if next == motor_line {
        commands.spawn((
            SceneRoot(assets.load(MOTOR)),
            Transform::from_translation(
                camera.translation + camera.forward() * 5. + camera.right() * 4. + camera.up() * 1.,
            )
            .with_scale(Vec3::splat(3.)),
            MotorPreview,
            EncounterPart,
        ));
    }
}

fn play_line(
    commands: &mut Commands,
    assets: &AssetServer,
    save: &Save,
    encounter: &mut Encounter,
    audio: Option<&str>,
) {
    encounter.line_elapsed = 0.;
    encounter.revealed = 0;
    encounter.voice = audio.map(|audio| {
        commands
            .spawn((
                AudioPlayer::new(
                    assets.load(format!("sprites/NPC/ShopKeeper/Voice Lines/{audio}")),
                ),
                PlaybackSettings::DESPAWN.with_volume(Volume::Linear(setting_float(
                    save,
                    "sfx_volume",
                    1.,
                ))),
                EncounterPart,
            ))
            .id()
    });
}

fn complete(save: &mut Save) {
    if unlocked(save) {
        return;
    }
    save.0["progress"]["shopkeeper_rescued"] = serde_json::json!(true);
    let count = save.num("/economy/loot_boxes/basic_box", 0).max(0);
    save.0["economy"]["loot_boxes"]["basic_box"] = serde_json::json!(count.saturating_add(1));
}

pub(super) struct OpenedBox {
    pub(super) cards: Vec<(String, String, i64)>,
    pub(super) blobs: i64,
}

pub(super) fn transact(save: &mut Save, id: &str, buy: bool) -> Option<String> {
    if !buy {
        let reward = open_box(save, id)?;
        let names = reward
            .cards
            .iter()
            .map(|(_, name, refund)| {
                if *refund > 0 {
                    format!("{name} (+{} card XP)", card::DUPLICATE_XP)
                } else {
                    name.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" / ");
        return Some(format!("{names} · +{} blobs", reward.blobs));
    }
    if !unlocked(save) || !matches!(id, "basic_box" | "premium_box") {
        return None;
    }
    let config = json(&format!("data/loot_boxes/{id}.json"));
    let count = save.num(&format!("/economy/loot_boxes/{id}"), 0).max(0);
    let balance = save.num("/economy/blobs", 0).max(0);
    let price = config["cost"]["amount"]
        .as_i64()
        .filter(|price| *price >= 0)?;
    let name = config["name"].as_str()?;
    if config["cost"]["currency"] != "blobs" || balance < price {
        return None;
    }
    save.0["economy"]["blobs"] = serde_json::json!(balance - price);
    save.0["economy"]["loot_boxes"][id] = serde_json::json!(count.saturating_add(1));
    Some(format!("Bought {name} for {price} blobs"))
}

fn open_box(save: &mut Save, id: &str) -> Option<OpenedBox> {
    if !unlocked(save) || !matches!(id, "basic_box" | "premium_box") {
        return None;
    }
    let count = save.num(&format!("/economy/loot_boxes/{id}"), 0).max(0);
    let balance = save.num("/economy/blobs", 0).max(0);
    let config = json(&format!("data/loot_boxes/{id}.json"));
    if count == 0 {
        return None;
    }
    let catalog = card::card_catalog();
    let eligible: Vec<_> = catalog.iter().filter(|card| card["base"] != true).collect();
    if eligible.is_empty() {
        return None;
    }
    let drops = config["drops"].as_array()?;
    let total: u64 = drops
        .iter()
        .filter_map(|drop| drop["weight"].as_u64())
        .sum();
    if total == 0 {
        return None;
    }
    let mut rng = rand::rng();
    let mut rewards = Vec::new();
    let mut blobs = config["rewards"]["blobs"].as_i64()?.max(0);
    for _ in 0..config["rewards"]["cards"].as_u64()? {
        let mut roll = rng.random_range(0..total);
        let rarity = drops.iter().find(|drop| {
            let weight = drop["weight"].as_u64().unwrap_or(0);
            if roll < weight {
                true
            } else {
                roll -= weight;
                false
            }
        })?["rarity"]
            .as_str()?;
        let pool: Vec<_> = eligible
            .iter()
            .copied()
            .filter(|card| card["rarity"] == rarity)
            .collect();
        let pool = if pool.is_empty() { &eligible } else { &pool };
        let reward = pool[rng.random_range(0..pool.len())];
        let card_id = reward["id"].as_str()?;
        let duplicate = save
            .0
            .pointer("/cards/owned")
            .is_some_and(|owned| owned.get(card_id).is_some())
            || rewards.iter().any(|(id, _, _)| id == card_id);
        let refund = if duplicate {
            match reward["rarity"].as_str().unwrap_or("common") {
                "legendary" => 160,
                "epic" => 80,
                "rare" => 40,
                _ => 20,
            }
        } else {
            0
        };
        blobs += refund;
        rewards.push((
            card_id.to_owned(),
            reward["name"].as_str().unwrap_or(card_id).to_owned(),
            refund,
        ));
    }
    // Validate all rewards before consuming currency/inventory.
    for (id, _, refund) in &rewards {
        card::record_card_drop(save, id, *refund > 0);
    }
    save.0["economy"]["loot_boxes"][id] = serde_json::json!(count - 1);
    save.0["economy"]["blobs"] = serde_json::json!(balance.saturating_add(blobs));
    save.0["economy"]["boxes_opened"] =
        serde_json::json!(save.num("/economy/boxes_opened", 0).saturating_add(1));
    Some(OpenedBox {
        cards: rewards,
        blobs,
    })
}

pub(super) fn open_run_boxes(
    save: &mut Save,
    earned: u32,
) -> std::collections::VecDeque<OpenedBox> {
    (0..earned)
        .map_while(|_| open_box(save, "basic_box"))
        .collect()
}

pub(super) fn spawn_drop(
    commands: &mut Commands,
    assets: &AssetServer,
    game: &Game,
    save: &Save,
    position: Vec3,
    seed: u64,
) {
    if !unlocked(save)
        || !game.lootbox_chance.is_finite()
        || StdRng::seed_from_u64(seed).random::<f32>() >= game.lootbox_chance.clamp(0., 1.)
    {
        return;
    }
    commands.spawn((
        SceneRoot(assets.load(MOTOR)),
        Transform::from_xyz(position.x, 0.65, position.z),
        LootBoxPickup("basic_box".into()),
        PickupFloat {
            base_y: 0.65,
            phase: 0.,
        },
        World,
    ));
}

pub(super) fn hub(commands: &mut Commands, save: &Save, body: Entity) {
    let panel = commands
        .spawn((
            Node {
                width: Val::Percent(88.),
                max_width: Val::Px(750.),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(Val::Px(16.)),
                row_gap: Val::Px(10.),
                border_radius: BorderRadius::all(Val::Px(18.)),
                ..default()
            },
            BackgroundColor(Color::srgb(0.08, 0.12, 0.19)),
        ))
        .id();
    commands.entity(body).add_child(panel);
    ux::txt(commands, panel, "SHOP", 26.);
    if !unlocked(save) {
        ux::txt(
            commands,
            panel,
            "Rescue Allan after the Day 1 boss to unlock loot boxes.",
            20.,
        );
        if save.num("/progress/highest_level_unlocked", 1) > 1 {
            ux::deck_button(
                commands,
                panel,
                "REVISIT DAY 1",
                Action::ReplayDayOne,
                150.,
                48.,
                16.,
            );
        }
        return;
    }
    for (index, id) in ["basic_box", "premium_box"].into_iter().enumerate() {
        let config = json(&format!("data/loot_boxes/{id}.json"));
        let row = commands
            .spawn(Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.),
                ..default()
            })
            .id();
        commands.entity(panel).add_child(row);
        let details = commands
            .spawn(Node {
                flex_grow: 1.,
                flex_direction: FlexDirection::Column,
                ..default()
            })
            .id();
        commands.entity(row).add_child(details);
        ux::txt(
            commands,
            details,
            &format!(
                "{} · Owned {}",
                config["name"].as_str().unwrap_or(id),
                save.num(&format!("/economy/loot_boxes/{id}"), 0)
            ),
            19.,
        );
        let drops = config["drops"].as_array().unwrap();
        let total: f64 = drops
            .iter()
            .map(|d| d["weight"].as_f64().unwrap_or(0.))
            .sum();
        ux::txt(
            commands,
            details,
            &drops
                .iter()
                .map(|d| {
                    format!(
                        "{} {:.0}%",
                        d["rarity"].as_str().unwrap_or(""),
                        d["weight"].as_f64().unwrap_or(0.) / total * 100.
                    )
                })
                .collect::<Vec<_>>()
                .join(" / "),
            14.,
        );
        ux::deck_button(
            commands,
            row,
            &format!("BUY · {}", config["cost"]["amount"]),
            Action::Housing(index, true),
            98.,
            48.,
            16.,
        );
        ux::deck_button(
            commands,
            row,
            "OPEN",
            Action::Housing(index, false),
            98.,
            48.,
            16.,
        );
    }
}

// Headless check: invoked before App/Save::load, never touches a real save or UI.
pub(super) fn self_check() {
    // Initialize the real system to catch Bevy query-access conflicts without a window/input.
    let mut world = bevy::prelude::World::new();
    let mut system = IntoSystem::into_system(update);
    system.initialize(&mut world);
    assert_eq!(visible_text("I’m Allan—", 3), "I’m");
    assert_eq!(visible_text("Allan", 99), "Allan");
    assert_eq!(visible_text("Allan", 0), "");
    assert!(!advance_line(false, true, true, false)); // Never auto-cut speech.
    assert!(!advance_line(false, false, true, true)); // Text must finish too.
    assert!(advance_line(false, true, true, true));
    assert!(!advance_line(false, true, false, true)); // Player waits for input.
    assert!(!advance_line(true, false, false, true)); // First press reveals.
    assert!(advance_line(true, true, false, true));
    assert!(!voice_finished(true, None, false, 1.)); // Loading.
    assert!(voice_finished(true, None, false, 8.)); // Missing audio device.
    assert!(voice_finished(true, None, true, 0.)); // Failed asset.
    assert!(!voice_finished(true, Some(false), false, 99.)); // Long real speech.
    assert!(voice_finished(true, Some(true), false, 1.));
    assert!(voice_finished(false, None, false, 1.)); // Auto-despawned voice.
    assert_eq!(portrait_motion(0., false), (-24., 35., 86.));
    assert!(portrait_motion(2., true).0.abs() > portrait_motion(2., false).0.abs());
    let script = lines();
    assert_eq!(script.len(), 11);
    assert_eq!(
        script.iter().filter(|(audio, _)| audio.is_some()).count(),
        6
    );
    assert_eq!(script[7].1, "PLAYER: You know how to open these?");
    for (audio, _) in &script {
        if let Some(audio) = audio {
            assert!(
                Path::new("assets/sprites/NPC/ShopKeeper/Voice Lines")
                    .join(audio)
                    .is_file()
            );
        }
    }
    assert!(Path::new("assets").join(PORTRAIT).is_file());
    assert!(
        Path::new("assets")
            .join(MOTOR.split('#').next().unwrap())
            .is_file()
    );
    assert!(Path::new("assets/audio/music/Dialogue.mp3").is_file());
    let lying = pose(0., Vec3::ZERO, 0.);
    let standing = pose(STAND_TIME, Vec3::ZERO, 0.);
    assert!(lying.translation.y < 0.1 && standing.translation.y > 1.8);
    assert!(standing.rotation.abs_diff_eq(Quat::IDENTITY, 0.001));
    assert!(pose(0.6, Vec3::ZERO, 0.).translation.x.abs() > 0.001);
    let mut save = Save(
        serde_json::json!({"progress":{"highest_level_unlocked":1},"economy":{"blobs":250},"cards":{"owned":{},"equipped":[]}}),
    );
    let mut game = Game {
        level: 1,
        ended: true,
        victory: true,
        ..default()
    };
    assert!(pending(&game, &save));
    game.level = 2;
    assert!(!pending(&game, &save));
    game.level = 1;
    game.victory = false;
    assert!(!pending(&game, &save));
    game.victory = true;
    let before = save.0.clone();
    assert!(transact(&mut save, "basic_box", true).is_none());
    assert!(transact(&mut save, "basic_box", false).is_none());
    assert_eq!(save.0, before);
    complete(&mut save);
    complete(&mut save);
    assert!(!pending(&game, &save));
    assert_eq!(save.num("/economy/loot_boxes/basic_box", 0), 1);
    assert!(transact(&mut save, "premium_box", true).is_some());
    assert_eq!(save.num("/economy/blobs", 0), 0);
    let before = save.0.clone();
    assert!(transact(&mut save, "basic_box", true).is_none());
    assert!(transact(&mut save, "../invalid", true).is_none());
    assert_eq!(save.0, before);
    assert!(transact(&mut save, "basic_box", false).is_some());
    assert_eq!(save.num("/economy/loot_boxes/basic_box", 0), 0);
    assert_eq!(save.num("/economy/loot_boxes/premium_box", 0), 1);
    assert!(transact(&mut save, "basic_box", false).is_none());
    assert!(transact(&mut save, "premium_box", false).is_some());
    save.0["economy"]["loot_boxes"]["basic_box"] = serde_json::json!(3);
    let opened_before = save.num("/economy/boxes_opened", 0);
    let balance_before = save.num("/economy/blobs", 0);
    let earned = open_run_boxes(&mut save, 2);
    assert_eq!(earned.len(), 2);
    assert!(earned.iter().all(|box_| box_.cards.len() == 2));
    assert_eq!(save.num("/economy/loot_boxes/basic_box", 0), 1);
    assert_eq!(save.num("/economy/boxes_opened", 0), opened_before + 2);
    assert_eq!(
        save.num("/economy/blobs", 0),
        balance_before + earned.iter().map(|box_| box_.blobs).sum::<i64>()
    );
    let serialized = serde_json::to_string(&save.0).unwrap();
    assert!(unlocked(&Save(serde_json::from_str(&serialized).unwrap())));
    for def in card::card_catalog()
        .iter()
        .filter(|def| def["base"] != true)
    {
        let id = def["id"].as_str().unwrap();
        save.0["cards"]["owned"][id] = serde_json::json!({"count": 1, "upgrades": {"test": 3}});
    }
    let duplicates = open_run_boxes(&mut save, 1);
    assert_eq!(duplicates.len(), 1);
    let cards = &duplicates[0].cards;
    assert_eq!(cards.len(), 2);
    let reloaded = Save(serde_json::from_str(&serde_json::to_string(&save.0).unwrap()).unwrap());
    for (id, _, rebate) in cards {
        assert!(*rebate > 0);
        let drops = cards.iter().filter(|(other, _, _)| other == id).count() as i64;
        assert_eq!(
            card::card_experience(&reloaded, id),
            drops * card::DUPLICATE_XP
        );
        assert_eq!(
            reloaded.num(&format!("/cards/owned/{id}/count"), 0),
            1 + drops
        );
        assert_eq!(
            reloaded.num(&format!("/cards/owned/{id}/upgrades/test"), 0),
            3
        );
    }
    println!(
        "duplicate XP check passed: real box, legacy ownership, copy count, retained upgrades and save reload"
    );
    println!(
        "shopkeeper check passed: exact transcript/audio assets, typewriter Unicode, NPC auto-advance/player manual, voice failure fallback, portrait motion, lying/shake/stand, day/victory gate, one-time unlock, transactions, save roundtrip (memory only)"
    );
}
