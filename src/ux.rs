use super::*;

mod loadout;
mod rpg_card;
mod wheel;
pub(crate) mod wormhole;
pub(super) use loadout::coverflow_input;
use loadout::spawn_deck;
pub(super) use rpg_card::animate_card_flip;
pub(crate) use wheel::{
    configure as configure_reward_wheel, grant_victory as grant_victory_spin,
    self_check as check_reward_wheel,
};

#[derive(Component)]
pub(super) struct Ui;

#[derive(Resource, Default)]
pub(super) struct DeckUi {
    open: bool,
    selected: Option<String>,
    message: String,
    slide: f32,
    details: bool,
}
#[derive(Resource, Default)]
pub(super) struct HubNavigation {
    selected: usize,
    stick_active: bool,
    synthetic_release: Option<usize>,
}
#[derive(Resource, Default)]
pub(super) struct MenuNavigation {
    selected: usize,
    focus: Option<Entity>,
    signature: Vec<Entity>,
    stick_active: bool,
    repeat_timer: f32,
    synthetic_release: Option<Entity>,
}
#[derive(Component, Default)]
pub(super) struct CardCollectionScroll {
    target_y: f32,
}
#[derive(Component, Clone, Copy)]
pub(super) struct SettingsSlider(usize);
#[derive(Component, Clone, Copy)]
pub(super) struct SettingsSliderFill(usize);
#[derive(Component, Clone, Copy)]
pub(super) struct SettingsSliderLabel(usize);
#[derive(Component, Clone, Copy)]
pub(super) struct SettingsToggleLabel(usize);

pub(super) fn scroll_offset(current: f32, delta: f32, content: f32, visible: f32) -> f32 {
    (current - delta).clamp(0., (content - visible).max(0.))
}

pub(super) fn controller_scroll_delta(stick_y: f32, up: bool, down: bool, dt: f32) -> f32 {
    if up {
        180.
    } else if down {
        -180.
    } else if stick_y.abs() > 0.25 {
        stick_y * 520. * dt
    } else {
        0.
    }
}
pub(super) fn card_collection_scroll(
    mut wheel: MessageReader<MouseWheel>,
    time: Res<Time>,
    gamepads: Query<&Gamepad>,
    mut lists: Query<(
        &mut ScrollPosition,
        &ComputedNode,
        &mut CardCollectionScroll,
    )>,
) {
    for event in wheel.read() {
        let delta = match event.unit {
            MouseScrollUnit::Line => event.y * 44.,
            MouseScrollUnit::Pixel => event.y,
        };
        for (_position, node, mut scroll) in &mut lists {
            let scale = node.inverse_scale_factor;
            let logical_delta = match event.unit {
                MouseScrollUnit::Line => delta,
                MouseScrollUnit::Pixel => delta * scale,
            };
            scroll.target_y = scroll_offset(
                scroll.target_y,
                logical_delta,
                node.content_size.y * scale,
                node.size.y * scale,
            );
        }
    }
    let stick_y = gamepads
        .iter()
        .map(|gamepad| gamepad.left_stick().y)
        .max_by(|a, b| a.abs().total_cmp(&b.abs()))
        .unwrap_or(0.);
    let up = gamepads
        .iter()
        .any(|gamepad| gamepad.just_pressed(GamepadButton::DPadUp));
    let down = gamepads
        .iter()
        .any(|gamepad| gamepad.just_pressed(GamepadButton::DPadDown));
    let dt = time.delta_secs();
    let delta = controller_scroll_delta(stick_y, up, down, dt);
    if delta != 0. {
        for (_position, node, mut scroll) in &mut lists {
            let scale = node.inverse_scale_factor;
            scroll.target_y = scroll_offset(
                scroll.target_y,
                delta,
                node.content_size.y * scale,
                node.size.y * scale,
            );
        }
    }
    for (mut position, node, mut scroll) in &mut lists {
        let scale = node.inverse_scale_factor;
        scroll.target_y = scroll
            .target_y
            .clamp(0., (node.content_size.y - node.size.y).max(0.) * scale);
        let blend = 1. - (-dt * 14.).exp();
        position.0.y += (scroll.target_y - position.0.y) * blend;
        if (scroll.target_y - position.0.y).abs() < 0.1 {
            position.0.y = scroll.target_y;
        }
    }
}
pub(super) fn vector_deck_accents(
    mut painter: ShapePainter,
    deck: Res<DeckUi>,
    time: Res<Time>,
    cameras: Query<&GlobalTransform, With<Camera2d>>,
) {
    if !deck.open {
        return;
    }
    let Ok(camera) = cameras.single() else {
        return;
    };
    painter.reset();
    painter.set_2d();
    painter.hollow = true;
    painter.thickness = 0.035;
    let mut origin = camera.compute_transform();
    origin.translation -= origin.forward().as_vec3() * 0.3;
    let pulse = 1. + 0.08 * (time.elapsed_secs() * 2.).sin();
    for (index, position) in [
        Vec3::new(-13.4, -6.8, 0.),
        Vec3::new(13.4, -6.8, 0.),
        Vec3::new(-13.4, 6.8, 0.),
        Vec3::new(13.4, 6.8, 0.),
    ]
    .into_iter()
    .enumerate()
    {
        painter.transform = origin;
        painter.translate(position);
        painter.color = if index % 2 == 0 {
            Color::srgba(0.2, 0.78, 1., 0.65)
        } else {
            Color::srgba(1., 0.65, 0.24, 0.65)
        };
        painter.thickness = 0.035;
        painter.hollow = true;
        painter.circle(0.28 * pulse);
        painter.color = Color::srgba(0.3, 0.75, 1., 0.22);
        painter.thickness = 0.018;
        painter.circle(0.46 * pulse);
        let phase = time.elapsed_secs() * 1.4 + index as f32 * std::f32::consts::FRAC_PI_2;
        painter.translate(Vec3::new(phase.cos() * 0.46, phase.sin() * 0.46, 0.));
        painter.color = Color::srgba(0.55, 0.9, 1., 0.9);
        painter.hollow = false;
        painter.circle(0.065);
    }
}

pub(super) fn active_effects_label(game: &Game) -> String {
    let mut active = Vec::new();
    for (label, remaining) in [
        (
            "DAMAGE",
            game.damage_boosts
                .iter()
                .map(|(_, remaining)| *remaining)
                .fold(0., f32::max),
        ),
        (
            "SPEED",
            game.speed_boosts
                .iter()
                .map(|(_, remaining)| *remaining)
                .fold(0., f32::max),
        ),
        ("INVULN", game.invincible_timer),
        ("FREEZE", game.freeze_timer),
        ("SUCC", game.vacuum_timer),
    ] {
        if remaining > 0. {
            active.push(format!("{label} {:.0}s", remaining.ceil()));
        }
    }
    if active.is_empty() {
        "EFFECTS · NONE".into()
    } else {
        format!("EFFECTS · {}", active.join("  ·  "))
    }
}

pub(super) fn enter_title(mut c: Commands, server: Res<AssetServer>, save: Res<Save>) {
    let background = server.load("UI/Elements/Start Screen.webp");
    let music = server.load("audio/music/Menu.ogg");
    spawn_title(&mut c, &server, background);
    c.spawn((
        AudioPlayer::new(music),
        PlaybackSettings::LOOP.with_volume(Volume::Linear(setting_float(
            &save,
            "music_volume",
            1.,
        ))),
        MusicTrack("hub"),
    ));
}

#[derive(Component, Clone, Copy)]
pub(super) enum RunHud {
    Vitals,
    Kills,
    Objective,
    RunData,
}
#[derive(Component, Default)]
pub(super) struct RunScore {
    shown: u32,
    from: u32,
    target: u32,
    age: f32,
}

fn count_up(from: i64, to: i64, t: f32) -> i64 {
    if t <= 0. {
        return from;
    }
    if t >= 1. {
        return to;
    }
    let eased = 1. - (1. - t as f64).powi(2);
    (from as f64 + (to as f64 - from as f64) * eased).floor() as i64
}

pub(super) fn update_run_score(
    time: Res<Time>,
    game: Res<Game>,
    mut labels: Query<(&mut RunScore, &mut Text, &mut UiTransform)>,
) {
    for (mut score, mut text, mut transform) in &mut labels {
        if score.target != game.score {
            score.target = game.score;
            score.from = score.shown;
            score.age = 0.;
        } else if score.shown == score.target && score.age >= 0.36 {
            continue;
        }
        score.age += time.delta_secs();
        let progress = (score.age / 0.36).min(1.);
        let shown = count_up(score.from as i64, score.target as i64, progress) as u32;
        if shown != score.shown {
            score.shown = shown;
            text.0 = format!("{shown} PTS");
        }
        transform.scale = Vec2::splat(1. + 0.18 * (1. - progress).powi(2));
    }
}

#[derive(Component)]
pub(super) struct EffectStatusHud;
#[derive(Component)]
pub(super) struct XpBarFill;
#[derive(Component, Default)]
pub(super) struct SmoothBar {
    value: f32,
    target: f32,
}
#[derive(Component)]
pub(super) struct XpHudLabel;
#[derive(Component)]
pub(super) struct BossHud;
#[derive(Component)]
pub(super) struct GameplayHud;
#[derive(Component)]
pub(super) struct HudPause;
pub(super) fn hide_gameplay_hud(mut panels: Query<&mut Visibility, With<GameplayHud>>) {
    for mut visibility in &mut panels {
        *visibility = Visibility::Hidden;
    }
}
#[derive(Component)]
pub(super) struct MenuButtonMotion {
    age: f32,
    scale: f32,
}
#[derive(Component)]
pub(super) struct LevelUpEntrance(f32);
#[derive(Component)]
pub(super) struct BossBarFill;
#[derive(Component)]
pub(super) struct BossHealthLabel;
#[derive(Component)]
pub(super) struct CardPanel;
#[derive(Component)]
pub(super) struct UpgradeCard(pub(super) usize);
#[derive(Component)]
pub(super) struct PausePanel;
#[derive(Component)]
pub(super) struct ReturnConfirmPanel;
#[derive(Component)]
pub(super) struct HubButton(pub(super) usize);
#[derive(Component)]
pub(super) struct HubGridPosition {
    column: usize,
    row: usize,
}
#[derive(Component)]
pub(super) struct HubWalker {
    elapsed: f32,
}
#[derive(Component, Default)]
pub(super) struct HubLogo(f32);

const SHOP_ORIGIN_X: f32 = 79.0;
const SHOP_CELL_W: f32 = 250.0;
const SHOP_CELL_H: f32 = 240.0;
const SHOP_W: f32 = 2143.0;
const SHOP_H: f32 = 480.0;

#[derive(Component)]
pub(super) struct ShopButtonAnim {
    icon: Entity,
    elapsed: f32,
    playing: bool,
}

fn shop_frame_rect(col: usize, row: usize) -> Rect {
    let x = SHOP_ORIGIN_X + col as f32 * SHOP_CELL_W;
    let y = row as f32 * SHOP_CELL_H;
    Rect::new(x, y, x + SHOP_CELL_W, y + SHOP_CELL_H)
}

/// Pure frame selection so the timing rules can be asserted without a scene.
/// Returns (column, finished). Idle loops the top row at 8 fps; a click runs the
/// bottom row at 12 fps and only finishes after the last frame's full interval.
fn shop_frame_at(elapsed: f32, playing: bool) -> (usize, bool) {
    if playing {
        if elapsed >= 8.0 / 12.0 {
            (0, true)
        } else {
            (((elapsed * 12.0) as usize).min(7), false)
        }
    } else {
        (((elapsed * 8.0) as usize) % 8, false)
    }
}

pub(super) fn shop_self_check() -> Result<(), String> {
    for t in [0.0, 0.125, 0.875, 1.0, 3.7] {
        let (col, finished) = shop_frame_at(t, false);
        if finished || col > 7 {
            return Err(format!("idle frame broken at t={t}: col={col} finished={finished}"));
        }
    }
    if shop_frame_at(0.0, true).0 != 0 {
        return Err("click did not start on bottom frame 0".into());
    }
    if shop_frame_at(7.0 / 12.0 + 0.001, true).1 {
        return Err("click finished before the last frame got its interval".into());
    }
    if !shop_frame_at(8.0 / 12.0, true).1 {
        return Err("click did not finish after 8 frames".into());
    }
    for row in 0..2 {
        for col in 0..8 {
            let r = shop_frame_rect(col, row);
            if r.min.x < 0.0 || r.min.y < 0.0 || r.max.x > SHOP_W || r.max.y > SHOP_H {
                return Err(format!("frame rect out of bounds: col={col} row={row}"));
            }
        }
    }
    Ok(())
}

pub(super) fn animate_shop_button(
    time: Res<Time>,
    mut anims: Query<(&mut ShopButtonAnim, Entity)>,
    mut images: Query<&mut ImageNode>,
    mut c: Commands,
    s: Res<Save>,
    ui: Query<Entity, With<Ui>>,
) {
    for (mut anim, _) in &mut anims {
        anim.elapsed += time.delta_secs();
        let (col, finished) = shop_frame_at(anim.elapsed, anim.playing);
        let row = if anim.playing { 1 } else { 0 };
        if let Ok(mut image) = images.get_mut(anim.icon) {
            image.rect = Some(shop_frame_rect(col, row));
        }
        if finished {
            anim.playing = false;
            anim.elapsed = 0.0;
            despawn_entities(&mut c, ui.iter());
            spawn_housing(&mut c, &s, None);
        }
    }
}
#[derive(Component)]
pub(super) struct HubBackdrop;
#[derive(Component)]
pub(super) struct CreditsMover {
    position: Vec2,
    velocity: Vec2,
    size: Vec2,
    phase: f32,
}
#[derive(Component)]
pub(super) struct CreditsScroller {
    y: f32,
    initialized: bool,
}
#[derive(Component, Clone, Copy)]
pub(super) enum Action {
    EnterHub,
    Play,
    Continue,
    ResultsShop,
    OpenHousing,
    OpenWheel,
    Housing(usize, bool),
    ReplayDayOne,
    Resume,
    RunPause,
    BackHub,

    OpenDeck,
    ToggleDeckCard(usize),
    SelectDeckCard(usize),
    FlipDeckCard,
    BuyCardUpgrade(usize, usize),
    Upgrade(usize),
    OpenSettings,
    OpenCredits,
    CloseCredits,
    CloseSettings,
    ChangeSetting(usize),
    OpenReturnConfirm,
    CancelReturnConfirm,
    ConfirmReturnHub,
}
#[derive(Component)]
pub(super) struct ButtonAction(pub(super) Action);
#[derive(Component)]
pub(super) struct ButtonArt {
    normal: Handle<Image>,
    selected: Handle<Image>,
}
#[derive(Component)]
pub(super) struct ButtonLabel;

#[derive(Component)]
pub(super) struct TitleScreen;

pub(super) fn txt(c: &mut Commands, p: Entity, s: &str, size: f32) -> Entity {
    let e = c
        .spawn((
            Text::new(s.to_string()),
            TextFont {
                font_size: size,
                ..default()
            },
            TextColor(Color::WHITE),
        ))
        .id();
    c.entity(p).add_child(e);
    e
}
pub(super) fn init_button_art(
    mut commands: Commands,
    assets: Res<AssetServer>,
    buttons: Query<
        Entity,
        (
            Added<ButtonAction>,
            Without<HubButton>,
            Without<HudPause>,
            Without<UpgradeCard>,
        ),
    >,
) {
    if buttons.is_empty() {
        return;
    }
    let normal = assets
        .load("UI/Vector/UI_Aurora_By_Verzatiledev/Individual/UI_Mobile_InterfaceButtons_g209.png");
    let selected = assets
        .load("UI/Vector/UI_Aurora_By_Verzatiledev/Individual/UI_Mobile_InterfaceButtons_g210.png");
    for entity in &buttons {
        commands.entity(entity).insert((
            ImageNode::new(normal.clone()),
            ButtonArt {
                normal: normal.clone(),
                selected: selected.clone(),
            },
        ));
    }
}
pub(super) fn style_button_art(
    navigation: Res<MenuNavigation>,
    mut buttons: Query<(Entity, &Interaction, &ButtonArt, &mut ImageNode)>,
) {
    for (entity, interaction, art, mut image) in &mut buttons {
        let selected = navigation.focus == Some(entity) || *interaction != Interaction::None;
        let texture = if selected { &art.selected } else { &art.normal };
        if image.image != *texture {
            image.image = texture.clone();
        }
    }
}
pub(super) fn button(c: &mut Commands, p: Entity, s: &str, act: Action) {
    let e = c
        .spawn((
            Button,
            Node {
                width: Val::Px(420.),
                height: Val::Px(78.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::NONE),
            ButtonAction(act),
        ))
        .id();
    let label = txt(c, e, s, 30.);
    c.entity(label).insert(ButtonLabel);
    c.entity(p).add_child(e);
}
pub(super) fn button_scale_step(current: f32, age: f32, dt: f32, selected: bool) -> f32 {
    let entry = (age / 0.2).clamp(0., 1.);
    let entry = entry * entry * (3. - 2. * entry);
    let pulse = if selected {
        1.045 + 0.008 * (age * 7.).sin()
    } else {
        1.
    };
    let target = (0.88 + 0.12 * entry) * pulse;
    current + (target - current) * (1. - (-18. * dt.max(0.)).exp())
}
pub(super) fn init_menu_button_motion(
    mut commands: Commands,
    buttons: Query<Entity, (Added<Button>, Without<MenuButtonMotion>)>,
) {
    for entity in &buttons {
        commands.entity(entity).insert((
            UiTransform::from_scale(Vec2::splat(0.88)),
            MenuButtonMotion {
                age: 0.,
                scale: 0.88,
            },
        ));
    }
}
pub(super) fn animate_menu_button_motion(
    time: Res<Time>,
    screen: Res<State<Screen>>,
    navigation: Res<MenuNavigation>,
    hub_navigation: Res<HubNavigation>,
    game: Res<Game>,
    mut buttons: Query<(
        Entity,
        &Interaction,
        &mut UiTransform,
        &mut MenuButtonMotion,
        Option<&HubButton>,
        Option<&UpgradeCard>,
    )>,
) {
    for (entity, interaction, mut transform, mut motion, hub_button, upgrade_card) in &mut buttons {
        motion.age += time.delta_secs();
        let focused = *interaction != Interaction::None
            || navigation.focus == Some(entity)
            || (*screen.get() == Screen::Hub
                && hub_button.is_some_and(|button| button.0 == hub_navigation.selected))
            || (game.paused && upgrade_card.is_some_and(|card| card.0 == game.card_selection));
        motion.scale = button_scale_step(motion.scale, motion.age, time.delta_secs(), focused);
        let play = hub_button.is_some_and(|button| button.0 == 0);
        let pulse = if play {
            1. + 0.045 * (1. - (motion.age * 3.7).cos())
        } else {
            1.
        };
        let scale = if *interaction == Interaction::Pressed {
            0.94
        } else {
            motion.scale * pulse
        };
        transform.scale = Vec2::splat(scale);
    }
}
pub(super) fn button_hover_sound(
    mut commands: Commands,
    buttons: Query<&Interaction, (With<Button>, Changed<Interaction>)>,
    mut audio: ResMut<GameAudio>,
    time: Res<Time>,
) {
    for interaction in &buttons {
        if *interaction == Interaction::Hovered {
            play_sfx(&mut commands, &mut audio, "ui_focus", time.elapsed_secs());
        }
    }
}
pub(super) fn animate_level_up_entrance(
    time: Res<Time>,
    mut panels: Query<(&mut BackgroundColor, &mut LevelUpEntrance)>,
) {
    for (mut background, mut entrance) in &mut panels {
        entrance.0 = (entrance.0 + time.delta_secs()).min(0.24);
        let fade = (entrance.0 / 0.24).clamp(0., 1.);
        background.0 = Color::srgba(0.01, 0.02, 0.04, 0.92 * fade);
    }
}
pub(super) fn setting_slider_definition(
    index: usize,
) -> Option<(&'static str, &'static str, f32, f32)> {
    match index {
        0 => Some(("music_volume", "MUSIC", 0., 1.)),
        1 => Some(("sfx_volume", "GAME SFX", 0., 1.)),
        2 => Some(("ui_volume", "UI SOUNDS", 0., 1.)),
        3 => Some(("ui_scale", "UI SCALE", 0.75, 1.5)),
        4 => Some(("screen_shake", "SCREEN SHAKE", 0., 1.)),
        _ => None,
    }
}
pub(super) fn setting_slider_value(save: &Save, index: usize) -> Option<f32> {
    let (key, _, min, max) = setting_slider_definition(index)?;
    let raw = if index == 3 {
        save.0
            .pointer(&format!("/meta/settings/{key}"))
            .and_then(|value| value.as_f64())
            .map(|value| value as f32)
            .unwrap_or(min)
    } else {
        setting_float(save, key, min)
    };
    Some(raw.clamp(min, max))
}
pub(super) fn change_setting(save: &mut Save, index: usize, direction: f32) {
    if let Some((key, _, min, max)) = setting_slider_definition(index) {
        let current = setting_slider_value(save, index).unwrap_or(min);
        let value = (current + direction * (max - min)).clamp(min, max);
        save.0["meta"]["settings"][key] = serde_json::json!((value * 100.).round() / 100.);
    } else if let Some(key) = match index {
        5 => Some("camera_smoothing"),
        6 => Some("goo_splats"),
        7 => Some("damage_numbers"),
        9 if cfg!(debug_assertions) => Some("navmesh_debug"),
        _ => None,
    } {
        let value = !setting_bool(save, key, key != "navmesh_debug");
        save.0["meta"]["settings"][key] = serde_json::json!(value);
    }
}
pub(super) fn apply_audio_settings(
    save: Res<Save>,
    mut audio: ResMut<GameAudio>,
    mut music: Query<&mut AudioSink, With<MusicTrack>>,
) {
    audio.sfx_volume = setting_float(&save, "sfx_volume", 1.);
    audio.ui_volume = setting_float(&save, "ui_volume", 1.);
    let volume = Volume::Linear(setting_float(&save, "music_volume", 1.));
    for mut sink in &mut music {
        sink.set_volume(volume);
    }
}
pub(super) fn configure_tiled_textures(
    mut images: ResMut<Assets<Image>>,
    mut textures: Query<&mut TiledTexture>,
) {
    for mut texture in &mut textures {
        if texture.configured {
            continue;
        }
        let Some(image) = images.get_mut(&texture.image) else {
            continue;
        };
        image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            address_mode_w: ImageAddressMode::Repeat,
            ..default()
        });
        texture.configured = true;
    }
}
pub(super) fn settings_button(c: &mut Commands, parent: Entity, label: &str, index: usize) {
    let e = c
        .spawn((
            Button,
            Node {
                width: Val::Percent(100.),
                height: Val::Px(44.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgb(0.18, 0.2, 0.28)),
            ButtonAction(Action::ChangeSetting(index)),
        ))
        .id();
    let label = txt(c, e, label, 16.);
    c.entity(label)
        .insert((ButtonLabel, SettingsToggleLabel(index)));
    c.entity(parent).add_child(e);
}
pub(super) fn settings_slider(c: &mut Commands, parent: Entity, save: &Save, index: usize) {
    let Some((_, label, min, max)) = setting_slider_definition(index) else {
        return;
    };
    let value = setting_slider_value(save, index).unwrap_or(min);
    let row = c
        .spawn((
            Button,
            Node {
                width: Val::Percent(100.),
                height: Val::Px(44.),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Stretch,
                padding: UiRect::axes(Val::Px(16.), Val::Px(6.)),
                row_gap: Val::Px(4.),
                ..default()
            },
            BackgroundColor(Color::srgb(0.12, 0.16, 0.24)),
            ButtonAction(Action::ChangeSetting(index)),
            SettingsSlider(index),
        ))
        .id();
    let title = txt(c, row, &format!("{label}: {:.0}%", value * 100.), 17.);
    c.entity(title).insert(SettingsSliderLabel(index));
    let track = c
        .spawn((
            Node {
                width: Val::Percent(100.),
                height: Val::Px(9.),
                border_radius: BorderRadius::all(Val::Px(5.)),
                ..default()
            },
            BackgroundColor(Color::srgb(0.025, 0.04, 0.07)),
        ))
        .id();
    let fill = c
        .spawn((
            Node {
                width: Val::Percent((value - min) / (max - min) * 100.),
                height: Val::Percent(100.),
                border_radius: BorderRadius::all(Val::Px(5.)),
                ..default()
            },
            BackgroundColor(Color::srgb(0.12, 0.78, 1.)),
            SettingsSliderFill(index),
        ))
        .id();
    c.entity(track).add_child(fill);
    c.entity(row).add_child(track);
    c.entity(parent).add_child(row);
}
pub(super) fn settings_slider_control(
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    navigation: Res<MenuNavigation>,
    sliders: Query<&SettingsSlider>,
    mut save: ResMut<Save>,
    mut stick_latched: Local<bool>,
) {
    let Some(focus) = navigation.focus else {
        *stick_latched = false;
        return;
    };
    let Ok(slider) = sliders.get(focus) else {
        *stick_latched = false;
        return;
    };
    let mut direction = if keys.just_pressed(KeyCode::ArrowLeft)
        || keys.just_pressed(KeyCode::KeyA)
        || gamepads
            .iter()
            .any(|pad| pad.just_pressed(GamepadButton::DPadLeft))
    {
        Some(-1.)
    } else if keys.just_pressed(KeyCode::ArrowRight)
        || keys.just_pressed(KeyCode::KeyD)
        || gamepads
            .iter()
            .any(|pad| pad.just_pressed(GamepadButton::DPadRight))
    {
        Some(1.)
    } else {
        None
    };
    let stick = gamepads
        .iter()
        .map(Gamepad::left_stick)
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        .unwrap_or(Vec2::ZERO);
    if stick.length() <= 0.25 {
        *stick_latched = false;
    } else if !*stick_latched && stick.length() >= 0.65 && stick.x.abs() > stick.y.abs() {
        *stick_latched = true;
        direction.get_or_insert(if stick.x < 0. { -1. } else { 1. });
    }
    if let Some(direction) = direction {
        change_setting(&mut save, slider.0, direction * 0.05);
        save.persist();
    }
}
pub(super) fn update_settings_slider_ui(
    save: Res<Save>,
    mut labels: Query<(&SettingsSliderLabel, &mut Text), Without<SettingsToggleLabel>>,
    mut fills: Query<(&SettingsSliderFill, &mut Node)>,
    mut toggles: Query<(&SettingsToggleLabel, &mut Text), Without<SettingsSliderLabel>>,
) {
    for (label, mut text) in &mut labels {
        if let Some((_, title, min, _)) = setting_slider_definition(label.0) {
            text.0 = format!(
                "{title}: {:.0}%",
                setting_slider_value(&save, label.0).unwrap_or(min) * 100.
            );
        }
    }
    for (toggle, mut text) in &mut toggles {
        let (key, title) = match toggle.0 {
            5 => ("camera_smoothing", "CAMERA SMOOTHING"),
            6 => ("goo_splats", "GOO SPLATS"),
            7 => ("damage_numbers", "DAMAGE NUMBERS"),
            9 if cfg!(debug_assertions) => ("navmesh_debug", "NAVMESH DEBUG"),
            _ => continue,
        };
        text.0 = format!(
            "{title}: {}",
            if setting_bool(&save, key, key != "navmesh_debug") {
                "ON"
            } else {
                "OFF"
            }
        );
    }
    for (fill, mut node) in &mut fills {
        if let Some((_, _, min, max)) = setting_slider_definition(fill.0) {
            let value = setting_slider_value(&save, fill.0).unwrap_or(min);
            node.width = Val::Percent((value - min) / (max - min) * 100.);
        }
    }
}
pub(super) fn apply_ui_scale(
    save: Res<Save>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut scale: ResMut<UiScale>,
    hub: Query<(), With<HubBackdrop>>,
) {
    let preferred = setting_slider_value(&save, 3).unwrap_or(1.);
    let limit = windows
        .single()
        .map(|window| {
            (window.width() / 844.)
                .min(window.height() / 390.)
                .max(0.35)
        })
        .unwrap_or(preferred);
    // The lobby uses a single 844×390 logical layout; keep other screens on their existing scale.
    let fit = if hub.is_empty() {
        preferred.min(limit)
    } else {
        limit * (0.82 + (preferred - 0.75) * 0.24)
    };
    if scale.0 != fit {
        scale.0 = fit;
    }
}
pub(super) fn controller_hints(c: &mut Commands, _a: &AssetServer, parent: Entity) {
    txt(
        c,
        parent,
        "D-pad / Stick: Move   ·   Cross: Accept   ·   Circle: Back",
        13.,
    );
}

pub(super) fn spawn_settings(c: &mut Commands, _a: &AssetServer, save: &Save) {
    let root = c
        .spawn((
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(6.),
                ..default()
            },
            BackgroundColor(Color::srgba(0., 0., 0., 0.92)),
            Ui,
        ))
        .id();
    txt(c, root, "SETTINGS", 34.);
    let columns = c
        .spawn(Node {
            width: Val::Percent(90.),
            max_width: Val::Px(1050.),
            column_gap: Val::Px(12.),
            ..default()
        })
        .id();
    c.entity(root).add_child(columns);
    let [sliders, toggles] = [0, 1].map(|_| {
        let column = c
            .spawn(Node {
                flex_basis: Val::Px(0.),
                flex_grow: 1.,
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(5.),
                ..default()
            })
            .id();
        c.entity(columns).add_child(column);
        column
    });
    for index in 0..5 {
        settings_slider(c, sliders, save, index);
    }
    for (index, key, label) in [
        (5, "camera_smoothing", "CAMERA SMOOTHING"),
        (6, "goo_splats", "GOO SPLATS"),
        (7, "damage_numbers", "DAMAGE NUMBERS"),
    ] {
        settings_button(
            c,
            toggles,
            &format!(
                "{label}: {}",
                if setting_bool(save, key, true) {
                    "ON"
                } else {
                    "OFF"
                }
            ),
            index,
        );
    }
    if cfg!(debug_assertions) {
        settings_button(
            c,
            toggles,
            if setting_bool(save, "navmesh_debug", false) {
                "NAVMESH DEBUG: ON"
            } else {
                "NAVMESH DEBUG: OFF"
            },
            9,
        );
    }
    let footer = c
        .spawn(Node {
            column_gap: Val::Px(12.),
            ..default()
        })
        .id();
    c.entity(root).add_child(footer);
    deck_button(c, footer, "CREDITS", Action::OpenCredits, 138., 48., 17.);
    deck_button(c, footer, "CLOSE", Action::CloseSettings, 138., 48., 17.);
}
pub(super) fn spawn_title(c: &mut Commands, a: &AssetServer, background: Handle<Image>) {
    let root = c
        .spawn((
            ImageNode::new(background),
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::FlexEnd,
                align_items: AlignItems::Center,
                row_gap: Val::Px(8.),
                padding: UiRect::bottom(Val::Px(28.)),
                ..default()
            },
            Ui,
            TitleScreen,
        ))
        .id();
    button(c, root, "CLICK OR PRESS ANY BUTTON", Action::EnterHub);
    controller_hints(c, a, root);
}
pub(super) fn spawn_credits(
    commands: &mut Commands,
    assets: &AssetServer,
    catalogs: &SpawnCatalogs,
) {
    let root = commands
        .spawn((
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(Color::srgb(0.01, 0.015, 0.03)),
            Ui,
        ))
        .id();

    let mut images = Vec::new();
    for enemy in &catalogs.enemies {
        if let Some(path) = project_asset_path(enemy["sprite"].as_str().unwrap_or("")) {
            if !images.contains(&path) {
                images.push(path);
            }
        }
    }
    let mut faces: Vec<String> = fs::read_dir("assets/sprites/allan/frames")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "webp"))
        .filter_map(|entry| {
            entry
                .path()
                .strip_prefix("assets")
                .ok()
                .map(|path| path.to_string_lossy().replace('\\', "/"))
        })
        .collect();
    faces.sort();
    if !faces.is_empty() {
        images.extend(faces.iter().cycle().take(16).cloned());
    }
    let mut rng = rand::rng();
    for path in images {
        let size = if path.starts_with("sprites/allan/frames/") {
            Vec2::new(0.075, 0.11)
        } else {
            Vec2::new(0.09, 0.12)
        };
        let position = Vec2::new(
            rng.random_range(0.0..1.0 - size.x),
            rng.random_range(0.0..1.0 - size.y),
        );
        let velocity = Vec2::from_angle(rng.random_range(0.0..std::f32::consts::TAU))
            * rng.random_range(0.07..0.16);
        let image = commands
            .spawn((
                ImageNode::new(assets.load(path)),
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Percent(position.x * 100.),
                    top: Val::Percent(position.y * 100.),
                    width: Val::Percent(size.x * 100.),
                    height: Val::Percent(size.y * 100.),
                    ..default()
                },
                CreditsMover {
                    position,
                    velocity,
                    size,
                    phase: rng.random_range(0.0..std::f32::consts::TAU),
                },
            ))
            .id();
        commands.entity(root).add_child(image);
    }

    let panel = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(16.),
                width: Val::Percent(68.),
                top: Val::Px(0.),
                bottom: Val::Px(68.),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(Color::srgba(0.01, 0.015, 0.03, 0.72)),
        ))
        .id();
    commands.entity(root).add_child(panel);
    let credits = fs::read_to_string("data/credits.txt")
        .unwrap_or_else(|error| format!("Credits could not load: {error}"));
    let text = commands
        .spawn((
            Text::new(credits),
            TextFont {
                font_size: 18.,
                ..default()
            },
            TextColor(Color::srgb(0.96, 0.89, 0.68)),
            TextLayout::new(Justify::Center, LineBreak::WordBoundary),
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.),
                padding: UiRect::horizontal(Val::Px(28.)),
                ..default()
            },
            CreditsScroller {
                y: 0.,
                initialized: false,
            },
        ))
        .id();
    commands.entity(panel).add_child(text);

    let footer = commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(0.),
            bottom: Val::Px(12.),
            width: Val::Percent(100.),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(4.),
            ..default()
        })
        .id();
    deck_button(
        commands,
        footer,
        "BACK TO SETTINGS",
        Action::CloseCredits,
        180.,
        48.,
        16.,
    );
    commands.entity(root).add_child(footer);
}

pub(super) fn animate_credits(
    time: Res<Time>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut movers: Query<(&mut Node, &mut CreditsMover), Without<CreditsScroller>>,
    mut scrollers: Query<(&mut Node, &ComputedNode, &mut CreditsScroller)>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let dt = time.delta_secs().min(0.05);
    for (mut node, mut mover) in &mut movers {
        mover.phase += dt;
        let phase = mover.phase;
        let drift = Vec2::new((phase * 1.3).sin(), (phase * 0.9).cos()) * 0.025;
        let velocity = mover.velocity;
        mover.position += (velocity + drift) * dt;
        if mover.position.x < 0. {
            mover.position.x = 0.;
            mover.velocity.x = mover.velocity.x.abs();
        } else if mover.position.x + mover.size.x > 1. {
            mover.position.x = 1. - mover.size.x;
            mover.velocity.x = -mover.velocity.x.abs();
        }
        if mover.position.y < 0. {
            mover.position.y = 0.;
            mover.velocity.y = mover.velocity.y.abs();
        } else if mover.position.y + mover.size.y > 1. {
            mover.position.y = 1. - mover.size.y;
            mover.velocity.y = -mover.velocity.y.abs();
        }
        node.left = Val::Percent(mover.position.x * 100.);
        node.top = Val::Percent(mover.position.y * 100.);
    }
    for (mut node, computed, mut scroller) in &mut scrollers {
        if !scroller.initialized {
            scroller.y = window.height();
            scroller.initialized = true;
        } else {
            scroller.y -= 28. * dt;
            if scroller.y + computed.size.y < 0. {
                scroller.y = window.height();
            }
        }
        node.top = Val::Px(scroller.y);
    }
}

pub(super) fn lobby_walker_visual(elapsed: f32) -> (usize, f32, f32) {
    let elapsed = elapsed.max(0.);
    let progress = (elapsed % 7.) / 7.;
    let zoom = 0.84 + progress * 0.27;
    let frame = (elapsed * 8.) as usize % 5;
    let alpha = if progress > 0.9 {
        1. - (progress - 0.9) * 5.
    } else {
        1.
    };
    (frame, zoom, alpha)
}
pub(super) fn animate_lobby_walker(
    time: Res<Time>,
    mut walkers: Query<
        (&mut HubWalker, &mut ImageNode, &mut Node, &mut UiTransform),
        Without<HubLogo>,
    >,
    mut logos: Query<(&mut HubLogo, &mut UiTransform), Without<HubWalker>>,
) {
    for (mut walker, mut image, mut node, mut transform) in &mut walkers {
        walker.elapsed += time.delta_secs();
        let (frame, zoom, alpha) = lobby_walker_visual(walker.elapsed);
        node.height = Val::Percent(86. * zoom);
        transform.translation = Val2::px(0., -4. + 4. * (walker.elapsed * 3.6).sin());
        image.rect = Some(allan_frame_rect(frame));
        image.color = Color::srgba(1., 1., 1., alpha);
    }
    for (mut logo, mut transform) in &mut logos {
        logo.0 += time.delta_secs();
        let entry = (logo.0 / 0.65).min(1.);
        let idle = ((logo.0 - 0.65).max(0.) * 2.4).sin();
        transform.scale = Vec2::splat(
            1. - 0.22 * (1. - entry).powi(3)
                + 0.05 * (entry * std::f32::consts::PI).sin()
                + 0.018 * idle,
        );
        transform.translation = Val2::px(0., -16. * (1. - entry).powi(3) + 3. * idle);
    }
}
pub(super) fn animate_hub_backdrop(
    time: Res<Time>,
    mut backdrop: Query<&mut UiTransform, With<HubBackdrop>>,
) {
    for mut transform in &mut backdrop {
        transform.translation = Val2::px(0., -(time.elapsed_secs() * 10.) % 128.);
    }
}

pub(super) fn spawn_hub(c: &mut Commands, a: &AssetServer, s: &mut Save) {
    // Layout and palette reference: assets/UI/Hub-Reference.txt.
    s.persist();
    let plate = ImageNode {
        image_mode: bevy::ui::widget::NodeImageMode::Stretch,
        ..ImageNode::new(a.load("UI/Hub/plate.webp"))
    };
    let root = c
        .spawn((
            ImageNode::new(a.load("UI/Hub/arena.webp")),
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                ..default()
            },
            Ui,
        ))
        .id();
    c.entity(root).with_child((
        HubBackdrop,
        ImageNode {
            image_mode: bevy::ui::widget::NodeImageMode::Tiled {
                tile_x: true,
                tile_y: true,
                stretch_value: 1.,
            },
            ..ImageNode::new(a.load("UI/Hub/blob-pattern.webp"))
        },
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(0.),
            bottom: Val::Px(-128.),
            width: Val::Percent(100.),
            ..default()
        },
    ));
    let stage = c
        .spawn(Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.),
            height: Val::Px(220.),
            bottom: Val::Px(102.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::End,
            ..default()
        })
        .id();
    c.entity(root).add_child(stage);
    c.entity(stage).with_child((
        ImageNode::new(a.load("UI/Hub/ground-shadow.webp")),
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(-8.),
            width: Val::Px(145.),
            height: Val::Px(28.),
            ..default()
        },
    ));
    let skin =
        s.0.pointer("/allans/equipped")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("player1");
    c.entity(stage).with_child((
        ImageNode {
            image: a.load(format!("sprites/allan/{skin}.webp")),
            rect: Some(allan_frame_rect(0)),
            ..default()
        },
        Node {
            height: Val::Percent(80.),
            aspect_ratio: Some(879. / 1185.),
            ..default()
        },
        HubWalker { elapsed: 0. },
    ));
    c.entity(root).with_child((
        HubLogo::default(),
        Name::new("AL67X Simulator: Expanded and Enhanced Edition"),
        ImageNode::new(a.load("UI/Elements/AL67XTITLE.webp")),
        UiTransform::from_scale(Vec2::splat(0.78)),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(24.),
            top: Val::Px(4.),
            width: Val::Px(160.),
            height: Val::Px(90.),
            ..default()
        },
    ));

    let header = c
        .spawn(Node {
            position_type: PositionType::Absolute,
            right: Val::Px(32.),
            top: Val::Px(22.),
            height: Val::Px(52.),
            align_items: AlignItems::Center,
            column_gap: Val::Px(12.),
            ..default()
        })
        .id();
    c.entity(root).add_child(header);
    let wallet = c
        .spawn((
            Name::new("Blob currency"),
            BackgroundColor(hex("#070F26")),
            BorderColor::all(hex("#293D6A")),
            Node {
                min_width: Val::Px(109.),
                height: Val::Px(33.),
                padding: UiRect {
                    left: Val::Px(33.),
                    right: Val::Px(14.),
                    ..default()
                },
                border: UiRect::all(Val::Px(2.)),
                border_radius: BorderRadius::all(Val::Px(5.)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .id();
    c.entity(header).add_child(wallet);
    c.entity(wallet).with_child((
        ImageNode::new(a.load("UI/Currency/Blob.webp")),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(-9.),
            width: Val::Px(36.),
            height: Val::Px(36.),
            ..default()
        },
    ));
    let amount = txt(c, wallet, &s.num("/economy/blobs", 0).to_string(), 20.);
    c.entity(amount).insert((
        TextLayout::new_with_no_wrap(),
        bevy::ui::widget::TextShadow::default(),
    ));

    let rail = c
        .spawn(Node {
            position_type: PositionType::Absolute,
            left: Val::Px(32.),
            top: Val::Percent(28.),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(10.),
            ..default()
        })
        .id();
    c.entity(root).add_child(rail);

    let mode = c
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(50.),
                bottom: Val::Px(24.),
                width: Val::Px(206.),
                height: Val::Px(65.),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            UiTransform::from_translation(Val2::percent(-50., 0.)),
            plate.clone(),
        ))
        .id();
    c.entity(root).add_child(mode);
    let mode_label = txt(c, mode, "STORY MODE", 12.);
    c.entity(mode_label).insert(TextColor(hex("#9AB1FA")));
    let day = s.num("/progress/highest_level_unlocked", 1).max(1);
    txt(c, mode, &format!("DAY {day}"), 20.);

    for (index, column, row, parent, label, icon, action, width, height) in [
        (
            4,
            1,
            0,
            header,
            "Reward wheel",
            None,
            Action::OpenWheel,
            163.,
            48.,
        ),
        (
            1,
            2,
            0,
            header,
            "Settings",
            Some(
                "UI/Vector/UI_Aurora_By_Verzatiledev/Individual/UI_Mobile_InterfaceButtons_g188.png",
            ),
            Action::OpenSettings,
            52.,
            48.,
        ),
        (
            3,
            0,
            1,
            rail,
            "Shop",
            Some("UI/Hub/ShopSpriteSheet.webp"),
            Action::OpenHousing,
            93.,
            62.,
        ),
        (
            2,
            0,
            2,
            rail,
            "Loadout",
            Some(
                "UI/Vector/UI_Autumn_By_VerzatileDev/UI_Autumn_Individual_by_VerzatileDev/UI_Autmn_g35.png",
            ),
            Action::OpenDeck,
            93.,
            62.,
        ),
        (0, 2, 2, root, "Play", None, Action::Play, 193., 70.),
    ] {
        let primary = index == 0;
        let mut node = Node {
            width: Val::Px(width),
            height: Val::Px(height),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        };
        let skin = if primary {
            node.position_type = PositionType::Absolute;
            node.right = Val::Px(32.);
            node.bottom = Val::Px(24.);
            ImageNode {
                image: a.load("UI/Hub/play.webp"),
                ..plate.clone()
            }
        } else {
            plate.clone()
        };
        let button = c
            .spawn((
                Button,
                ButtonAction(action),
                Name::new(label),
                HubButton(index),
                HubGridPosition { column, row },
                skin,
                node,
            ))
            .id();
        c.entity(parent).add_child(button);
        if let Some(path) = icon {
            if matches!(action, Action::OpenHousing) {
                let mut image = ImageNode::new(a.load(path));
                image.rect = Some(shop_frame_rect(0, 0));
                let icon_entity = c
                    .spawn((
                        image,
                        Node {
                            width: Val::Px(42.),
                            height: Val::Px(40.),
                            ..default()
                        },
                    ))
                    .id();
                c.entity(button).add_child(icon_entity);
                c.entity(button).insert(ShopButtonAnim {
                    icon: icon_entity,
                    elapsed: 0.0,
                    playing: false,
                });
            } else {
                c.entity(button).with_child((
                    ImageNode::new(a.load(path)),
                    Node {
                        width: Val::Px(26.),
                        height: Val::Px(26.),
                        ..default()
                    },
                ));
            }
            if index != 1 {
                let caption = txt(c, button, &label.to_ascii_uppercase(), 13.);
                c.entity(caption)
                    .insert(bevy::ui::widget::TextShadow::default());
            }
        } else if primary {
            let caption = txt(c, button, "PLAY", 27.);
            c.entity(caption).insert(TextColor(hex("#151525")));
        } else {
            let timer = txt(c, button, &wheel::countdown(s), 15.);
            c.entity(timer)
                .insert((wheel::WheelCountdown, TextLayout::new_with_no_wrap()));
        }
    }
}

fn spawn_housing(c: &mut Commands, save: &Save, message: Option<&str>) {
    let root = c
        .spawn((
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(10.),
                ..default()
            },
            BackgroundColor(Color::srgb(0.04, 0.06, 0.1)),
            Ui,
        ))
        .id();
    if let Some(message) = message {
        txt(c, root, message, 20.);
    }
    shopkeeper::hub(c, save, root);
    deck_button(c, root, "BACK TO HUB", Action::BackHub, 170., 48., 17.);
}
pub(super) fn deck_button(
    c: &mut Commands,
    parent: Entity,
    label: &str,
    action: Action,
    width: f32,
    height: f32,
    size: f32,
) -> Entity {
    let entity = c
        .spawn((
            Button,
            Node {
                width: Val::Px(width),
                height: Val::Px(height),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgb(0.2, 0.25, 0.34)),
            ButtonAction(action),
        ))
        .id();
    let text = txt(c, entity, label, size);
    c.entity(text).insert(ButtonLabel);
    c.entity(parent).add_child(entity);
    entity
}
fn rarity_style(rarity: &str) -> (&'static str, Color) {
    match rarity {
        "uncommon" => ("green", Color::srgb(0.48, 0.94, 0.52)),
        "rare" => ("cyan", Color::srgb(0.37, 0.85, 1.)),
        "epic" => ("purple", Color::srgb(0.77, 0.62, 1.)),
        "legendary" => ("yellow", Color::srgb(1., 0.8, 0.27)),
        _ => ("white", Color::srgb(0.89, 0.92, 0.96)),
    }
}

fn card_frame(a: &AssetServer, rarity: &str) -> ImageNode {
    let (frame, _) = rarity_style(rarity);
    ImageNode::new(a.load(format!("UI/Cards/Rpg/{frame}.webp")))
}

fn card_face(
    c: &mut Commands,
    a: &AssetServer,
    root: Entity,
    card: &serde_json::Value,
    compact: bool,
) {
    let rarity = card["rarity"].as_str().unwrap_or("common");
    let (_, tint) = rarity_style(rarity);

    let badge = txt(
        c,
        root,
        &rarity.to_uppercase(),
        if compact { 10. } else { 14. },
    );
    c.entity(badge).insert((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(6.),
            ..default()
        },
        TextColor(tint),
    ));
    let effect = card["effect"]["type"].as_str().unwrap_or_default();
    let icon = if effect.contains("speed") {
        "speedster"
    } else if effect.contains("spawn_rate") {
        "supplier"
    } else if effect.contains("orbital") || effect.contains("stun") {
        "defender"
    } else if effect.starts_with("projectile") || effect.contains("blast") {
        "attacker"
    } else {
        "allrounder"
    };
    c.entity(root).with_child((
        ImageNode::new(a.load(format!(
            "UI/Vector/ArenaHeroCards_v1.0/PNG/500x700/icons/icon_{icon}.png"
        ))),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(26.),
            height: Val::Percent(33.),
            aspect_ratio: Some(1.),
            ..default()
        },
    ));
    let name = txt(
        c,
        root,
        card["name"].as_str().unwrap_or("Card"),
        if compact { 11. } else { 18. },
    );
    c.entity(name).insert((
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Percent(5.),
            width: Val::Percent(88.),
            ..default()
        },
        TextColor(tint),
        TextLayout::new(Justify::Center, LineBreak::WordBoundary),
        bevy::text::LineHeight::RelativeToFont(1.),
    ));
}

#[derive(Component)]
pub(super) struct VitalsBar(bool);

pub(super) fn update_vitals(
    time: Res<Time>,
    game: Res<Game>,
    mut bars: Query<(&VitalsBar, &mut Node, &mut SmoothBar)>,
) {
    for (kind, mut node, mut step) in &mut bars {
        let ratio = if kind.0 {
            game.shield as f32 / game.max_hearts.max(1) as f32
        } else {
            game.hearts as f32 / game.max_hearts.max(1) as f32
        };
        step.value = smooth_bar_step(step.value, ratio.clamp(0., 1.), time.delta_secs());
        node.width = Val::Percent(100. * step.value);
    }
}

#[derive(Component)]
pub(super) struct RunStat(usize);

const RUN_STAT_ROWS: usize = 8;

#[derive(Component, Default)]
pub(super) struct RunCardSummary {
    gained: usize,
    latest: String,
}

pub(super) fn update_run_stats(
    g: Res<Game>,
    save: Res<Save>,
    mut base: Local<Option<Game>>,
    mut rows: Query<(&RunStat, &mut Text, &mut TextColor, &mut Node)>,
    mut cards: Query<(&RunCardSummary, &mut Text), Without<RunStat>>,
) {
    let b = base.get_or_insert_with(|| {
        let mut b = Game::default();
        apply_base_player_stats(&mut b, &json("data/balance/run_curves.json"));
        b
    });
    let equipped = save
        .0
        .pointer("/cards/equipped")
        .and_then(|value| value.as_array())
        .map_or(0, Vec::len);
    for (summary, mut text) in &mut cards {
        let mut label = format!("{equipped} EQUIPPED · {} GAINED", summary.gained);
        if !summary.latest.is_empty() {
            label.push_str("\nLast: ");
            label.push_str(&summary.latest);
        }
        if text.0 != label {
            text.0 = label;
        }
    }
    let values = run_stat_values(&g, b);
    for (row, mut text, mut color, mut node) in &mut rows {
        let display = if let Some((label, delta)) = values.get(row.0) {
            if text.0 != *label {
                text.0.clone_from(label);
            }
            color.set_if_neq(TextColor(if *delta < 0. {
                hex("#FF827A")
            } else if *delta > 0. {
                hex("#8BF6B1")
            } else {
                hex("#CAD8E8")
            }));
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
}

fn run_stat_values(g: &Game, b: &Game) -> Vec<(String, f32)> {
    let percent = |value: f32| ((value - 1.) * 100.).round();
    let damage = g.damage * g.damage_mult * g.projectile_damage_mult;
    let speed = g.move_speed * g.speed_mult;
    let mut values = Vec::with_capacity(RUN_STAT_ROWS);
    for (name, value, precision, delta, unit) in [
        ("Damage", damage, 1, percent(damage / b.damage), "%"),
        ("Move", speed, 1, percent(speed / b.move_speed), "%"),
        (
            "Fire/s",
            g.fire_interval.recip(),
            2,
            percent(b.fire_interval / g.fire_interval),
            "%",
        ),
        (
            "Range",
            g.attack_range,
            1,
            ((g.attack_range - b.attack_range) * 10.).round() / 10.,
            "",
        ),
        (
            "Shots",
            g.projectile_count as f32,
            0,
            g.projectile_count as f32 - b.projectile_count as f32,
            "",
        ),
    ] {
        let mut label = format!("{name} {value:.precision$}");
        if delta != 0. {
            label.push_str(&format!(" {delta:+}{unit}"));
        }
        values.push((label, delta));
    }
    for (name, active) in [
        ("+ Arc Coil", g.arc_coil),
        ("+ Flywheel Mine", g.flywheel_mine),
    ] {
        if active {
            values.push((name.into(), 1.));
        }
    }
    let priority_rows = values.len();
    for (name, delta, unit) in [
        ("Max HP", (g.max_hearts - b.max_hearts) as f32, ""),
        ("Shot size", percent(g.projectile_scale), "%"),
        ("Shot speed", percent(g.projectile_speed_mult), "%"),
        ("Travel", percent(g.projectile_range_mult), "%"),
        ("Bounces", g.projectile_bounces as f32, ""),
        ("Pierce", g.projectile_pierce as f32, ""),
        ("Pickup", percent(g.shawarma_pickup_range_mult), "%"),
        ("Split shots", g.projectile_split_count as f32, ""),
        ("Goo speed", (g.slick_speed * 100.).round(), "%"),
        ("Pickup XP", percent(g.shawarma_xp_mult), "%"),
        ("Pickup speed", percent(g.shawarma_pickup_speed_mult), "%"),
        ("Food respawn", percent(g.shawarma_spawn_rate_mult), "%"),
        (
            "Crit chance",
            (g.projectile_crit_chance * 100.).round(),
            "pp",
        ),
        ("Crit damage", percent(g.projectile_crit_damage_mult), "%"),
        (
            "Stun chance",
            (g.projectile_stun_chance * 100.).round(),
            "pp",
        ),
        ("Stunned dmg", percent(g.stunned_damage_mult), "%"),
        ("Orbitals", g.orbital_count as f32, ""),
    ] {
        if delta != 0. {
            values.push((format!("{name} {delta:+.0}{unit}"), delta));
        }
    }
    let abilities = [
        ("+ Return Shots", g.return_shots),
        ("+ Induction Burst", g.induction),
        ("+ Swag Trail", g.swag_trail_count > 0),
        ("+ Running Hot", g.running_damage > 0.),
        ("+ Goon Blast", g.goon_blast_count > 0),
        ("+ Buritto Blast", g.buritto_count > 0),
        ("+ Stun Spread", g.stun_spread_enabled),
        ("+ Blob Spitfire", g.blob_spit_chance > 0.),
    ];
    for (name, active) in abilities {
        if active {
            values.push((name.into(), 1.));
        }
    }
    values[priority_rows..].sort_by_key(|(_, delta)| *delta >= 0.);
    if values.len() > RUN_STAT_ROWS {
        let overflow = values.len() - (RUN_STAT_ROWS - 1);
        values.truncate(RUN_STAT_ROWS - 1);
        values.push((format!("+{overflow} more"), 0.));
    }
    values
}

#[cfg(test)]
#[test]
fn run_stat_preview_combines_equipped_and_gained_cards() {
    let save = Save(serde_json::json!({"cards": {"equipped": ["heavy_windings"]}}));
    let mut game = Game::default();
    apply_base_player_stats(&mut game, &json("data/balance/run_curves.json"));
    card::apply_loadout(&mut game, &save);
    let mut app = App::new();
    app.insert_resource(game)
        .insert_resource(save)
        .add_systems(Update, update_run_stats);
    let world = app.world_mut();
    let row = |world: &mut bevy::ecs::world::World, index| {
        world.spawn((RunStat(index), Text::default())).id()
    };
    let damage = row(world, 0);
    let speed = row(world, 1);
    let first_extra = row(world, 5);
    let last_extra = row(world, 7);
    let summary = world
        .spawn((RunCardSummary::default(), Text::default()))
        .id();
    app.update();
    assert_eq!(
        app.world().get::<TextColor>(speed).unwrap().0,
        hex("#FF827A")
    );
    assert!(app.world().get::<Text>(speed).unwrap().0.ends_with("-10%"));

    let world = app.world_mut();
    for id in ["arc_coil", "bank_shot"] {
        let gained = card::card_catalog()
            .iter()
            .find(|entry| entry["id"] == id)
            .unwrap();
        card::apply_card(&mut world.resource_mut::<Game>(), gained);
    }
    *world.get_mut::<RunCardSummary>(summary).unwrap() = RunCardSummary {
        gained: 2,
        latest: "Bank Shot".into(),
    };
    app.update();
    let world = app.world();
    assert_eq!(world.get::<TextColor>(damage).unwrap().0, hex("#FF827A"));
    assert!(world.get::<Text>(damage).unwrap().0.ends_with("-15%"));
    assert_eq!(world.get::<Text>(first_extra).unwrap().0, "+ Arc Coil");
    assert_eq!(
        world.get::<TextColor>(last_extra).unwrap().0,
        hex("#8BF6B1")
    );
    assert_eq!(world.get::<Text>(last_extra).unwrap().0, "Bounces +2");
    assert_eq!(
        world.get::<Text>(summary).unwrap().0,
        "1 EQUIPPED · 2 GAINED\nLast: Bank Shot"
    );
}

pub(super) fn run_hud(commands: &mut Commands, assets: &AssetServer, game: &Game) {
    let root = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Percent(3.),
                left: Val::Percent(4.),
                right: Val::Percent(4.),
                align_items: AlignItems::Start,
                justify_content: JustifyContent::SpaceBetween,
                ..default()
            },
            GameplayHud,
            Ui,
        ))
        .id();
    let vitals = commands
        .spawn((
            Node {
                width: Val::Percent(25.),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(3.),
                padding: UiRect::all(Val::Px(7.)),
                border_radius: BorderRadius::all(Val::Px(8.)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.04, 0.06, 0.11, 0.88)),
        ))
        .id();
    commands.entity(root).add_child(vitals);
    let hp = txt(commands, vitals, "HP", 13.);
    commands.entity(hp).insert(RunHud::Vitals);
    for (shield, tint, height) in [
        (false, Color::srgb(0.36, 0.87, 0.49), 9.),
        (true, Color::srgb(0.27, 0.73, 0.98), 4.),
    ] {
        let track = commands
            .spawn((
                Node {
                    width: Val::Percent(100.),
                    height: Val::Px(height),
                    border_radius: BorderRadius::MAX,
                    overflow: Overflow::clip(),
                    ..default()
                },
                BackgroundColor(Color::srgb(0.16, 0.20, 0.28)),
            ))
            .id();
        commands.entity(vitals).add_child(track);
        let value = ((if shield { game.shield } else { game.hearts }) as f32
            / game.max_hearts.max(1) as f32)
            .clamp(0., 1.);
        commands.entity(track).with_child((
            VitalsBar(shield),
            SmoothBar { value, ..default() },
            Node {
                border_radius: BorderRadius::MAX,
                width: Val::Percent(100. * value),
                height: Val::Percent(100.),
                ..default()
            },
            BackgroundColor(tint),
        ));
    }
    let effects = txt(commands, vitals, "", 12.);
    commands.entity(effects).insert((
        EffectStatusHud,
        TextColor(hex("#83DDFF")),
        bevy::ui::widget::TextShadow::default(),
    ));
    let kills = txt(commands, vitals, "0 KILLS", 17.);
    commands.entity(kills).insert((
        RunHud::Kills,
        TextColor(Color::srgb(1., 0.86, 0.57)),
        TextLayout::new_with_no_wrap(),
    ));
    let stats = commands
        .spawn((Node {
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(1.),
            padding: UiRect::top(Val::Px(4.)),
            ..default()
        },))
        .id();
    commands.entity(vitals).add_child(stats);
    let header = txt(commands, stats, "STATS · VS BASE", 13.);
    commands.entity(header).insert(TextColor(hex("#83DDFF")));
    let summary = txt(commands, stats, "", 12.);
    commands
        .entity(summary)
        .insert((RunCardSummary::default(), TextColor(hex("#CAD8E8"))));
    for index in 0..RUN_STAT_ROWS {
        let label = txt(commands, stats, "", 13.);
        commands
            .entity(label)
            .insert((RunStat(index), TextLayout::new_with_no_wrap()));
    }
    let middle = commands
        .spawn(Node {
            width: Val::Percent(44.),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            ..default()
        })
        .id();
    commands.entity(root).add_child(middle);
    let score = txt(commands, middle, "0 PTS", 25.);
    commands.entity(score).insert((
        RunScore::default(),
        TextColor(Color::srgb(1., 0.87, 0.45)),
        bevy::ui::widget::TextShadow::default(),
    ));
    let objective = txt(commands, middle, "DAY 1", 13.);
    commands.entity(objective).insert((
        RunHud::Objective,
        TextLayout::new(Justify::Center, LineBreak::WordBoundary),
        bevy::ui::widget::TextShadow::default(),
    ));
    let utility = commands
        .spawn(Node {
            width: Val::Percent(25.),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::End,
            column_gap: Val::Px(6.),
            ..default()
        })
        .id();
    commands.entity(root).add_child(utility);
    let bank = txt(commands, utility, "0", 13.);
    commands
        .entity(bank)
        .insert((RunHud::RunData, bevy::ui::widget::TextShadow::default()));
    let pause = commands.spawn((Button, HudPause, ButtonAction(Action::RunPause), Name::new("Pause"),
        ImageNode::new(assets.load("UI/Vector/UI_Aurora_By_Verzatiledev/Individual/UI_Mobile_InterfaceButtons_g192.png")), Node {
        width: Val::Px(44.), height: Val::Px(44.), flex_shrink: 0., justify_content: JustifyContent::Center,
        align_items: AlignItems::Center, column_gap: Val::Px(5.), ..default()
    })).id();
    commands.entity(utility).add_child(pause);
    for _ in 0..2 {
        commands.entity(pause).with_child((
            BackgroundColor(Color::WHITE),
            Node {
                width: Val::Px(5.),
                height: Val::Px(15.),
                border_radius: BorderRadius::MAX,
                ..default()
            },
        ));
    }

    let xp_track = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(32.),
                bottom: Val::Percent(4.),
                width: Val::Percent(36.),
                height: Val::Px(18.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border_radius: BorderRadius::MAX,
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(Color::srgba(0.02, 0.04, 0.07, 0.92)),
            Visibility::Inherited,
            GameplayHud,
            Ui,
        ))
        .id();
    commands.entity(xp_track).with_children(|children| {
        children.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.),
                top: Val::Px(0.),
                width: Val::Percent(0.),
                height: Val::Percent(100.),
                ..default()
            },
            BackgroundColor(Color::srgb(0.02, 0.75, 0.86)),
            XpBarFill,
            SmoothBar::default(),
        ));
    });
    let xp_label = txt(commands, xp_track, "LV 0  ·  XP 0/0", 13.);
    commands.entity(xp_label).insert(XpHudLabel);

    let boss_track = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(30.),
                top: Val::Percent(20.),
                width: Val::Percent(40.),
                height: Val::Px(18.),
                border_radius: BorderRadius::MAX,
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(Color::srgba(0.06, 0.025, 0.035, 0.94)),
            Visibility::Hidden,
            BossHud,
            GameplayHud,
            Ui,
        ))
        .id();
    commands.entity(boss_track).with_children(|children| {
        children.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.),
                top: Val::Px(0.),
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                ..default()
            },
            BackgroundColor(Color::srgb(0.95, 0.24, 0.13)),
            BossBarFill,
            SmoothBar::default(),
        ));
    });
    let label = txt(commands, boss_track, "TARGET", 12.);
    commands.entity(label).insert((
        BossHealthLabel,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.),
            right: Val::Px(0.),
            top: Val::Px(0.),
            bottom: Val::Px(0.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
    ));
}

pub(super) fn despawn_entities(commands: &mut Commands, entities: impl Iterator<Item = Entity>) {
    for entity in entities {
        commands
            .entity(entity)
            .despawn_related::<Children>()
            .try_despawn();
    }
}
pub(super) fn despawn_title_screen(
    mut commands: Commands,
    roots: Query<Entity, With<TitleScreen>>,
) {
    despawn_entities(&mut commands, roots.iter());
}
pub(super) fn remove_title_screen_outside_title(
    mut commands: Commands,
    roots: Query<Entity, With<TitleScreen>>,
    screen: Res<State<Screen>>,
) {
    if *screen.get() != Screen::Title {
        despawn_entities(&mut commands, roots.iter());
    }
}

pub(super) fn click(
    mut c: Commands,
    mut q: Query<
        (Entity, &Interaction, &ButtonAction, Option<&mut ShopButtonAnim>),
        Changed<Interaction>,
    >,
    mut next_screen: ResMut<NextState<Screen>>,
    mut s: ResMut<Save>,
    mut game: ResMut<Game>,
    mut deck: ResMut<DeckUi>,
    mut audio: ResMut<GameAudio>,
    catalogs: Res<SpawnCatalogs>,
    a: Res<AssetServer>,
    time: Res<Time>,
    ui: Query<Entity, With<Ui>>,
    world: Query<Entity, (With<World>, Without<ChildOf>)>,
    tracks: Query<(Entity, &MusicTrack)>,
    panels: Query<Entity, Or<(With<CardPanel>, With<PausePanel>)>>,
    confirm_panels: Query<Entity, With<ReturnConfirmPanel>>,
    (mut journey, mut run_cards): (wormhole::TravelUi, Query<&mut RunCardSummary>),
) {
    let arrived = journey.travel.take_arrival();
    let pressed = q
        .iter_mut()
        .filter_map(|(_, i, b, anim)| (*i == Interaction::Pressed).then_some((anim, b.0)));
    let idle = !journey.travel.active();
    let actions: Vec<_> = arrived
        .into_iter()
        .map(|a| (None, a))
        .chain(pressed.filter(|_| idle))
        .collect();
    for (anim, action) in actions {
        if arrived.is_none()
            && matches!(
                action,
                Action::Play | Action::ReplayDayOne | Action::ResultsShop
            )
        {
            play_sfx(&mut c, &mut audio, "ui_enter", time.elapsed_secs());
            journey.begin(&mut c, &a, &s, action);
            break;
        }
        if matches!(&action, Action::OpenHousing)
            && anim.as_ref().is_some_and(|a| a.playing)
        {
            continue;
        }
        let b = ButtonAction(action);
        let sound = match b.0 {
            Action::EnterHub => "ui_enter",
            Action::Resume
            | Action::BackHub
            | Action::CloseSettings
            | Action::CloseCredits
            | Action::CancelReturnConfirm => "ui_back",
            _ => "ui_confirm",
        };
        play_sfx(&mut c, &mut audio, sound, time.elapsed_secs());
        match b.0 {
            Action::OpenWheel => {
                despawn_entities(&mut c, ui.iter());
                wheel::spawn(&mut c, false);
            }
            Action::OpenHousing => match anim {
                Some(mut a) => {
                    a.playing = true;
                    a.elapsed = 0.0;
                }
                None => {
                    despawn_entities(&mut c, ui.iter());
                    spawn_housing(&mut c, &s, None);
                }
            },
            Action::Housing(index, buy) => {
                let message = ["basic_box", "premium_box"]
                    .get(index)
                    .and_then(|id| shopkeeper::transact(&mut s, id, buy))
                    .unwrap_or_else(|| {
                        "Housing locked, insufficient blobs, or no owned housing.".into()
                    });
                despawn_entities(&mut c, ui.iter());
                s.persist();
                spawn_housing(&mut c, &s, Some(&message));
            }
            Action::EnterHub => {
                next_screen.set(Screen::Hub);
                set_music(&mut c, &tracks, &a, &s, "hub");
                spawn_hub(&mut c, &a, &mut s);
            }
            Action::Play | Action::ReplayDayOne => {
                deck.open = false;
                despawn_entities(&mut c, ui.iter());
                despawn_entities(&mut c, world.iter());
                if matches!(b.0, Action::ReplayDayOne) {
                    // Replay uses an in-memory day override, never rolls back saved progress.
                    let mut replay = Save(s.0.clone());
                    replay.0["progress"]["highest_level_unlocked"] = serde_json::json!(1);
                    start(&mut c, &a, &replay, &mut game, &tracks);
                } else {
                    start(&mut c, &a, &s, &mut game, &tracks);
                }
                next_screen.set(Screen::Run);
            }
            Action::Continue | Action::ResultsShop => {
                despawn_entities(&mut c, ui.iter());
                game.ended = false;
                game.result_shown = false;
                game.boss = false;
                game.boss_spawned = false;
                next_screen.set(Screen::Hub);
                set_music(&mut c, &tracks, &a, &s, "hub");
                if matches!(action, Action::ResultsShop) {
                    spawn_housing(&mut c, &s, None);
                } else {
                    spawn_hub(&mut c, &a, &mut s);
                }
            }
            Action::RunPause => {
                if !game.paused && !game.ended && !game.pending_choices {
                    game.paused = true;
                    set_music(&mut c, &tracks, &a, &s, "hub");
                    spawn_pause(&mut c, &s, &a);
                }
            }
            Action::Resume => {
                game.paused = false;
                set_music(
                    &mut c,
                    &tracks,
                    &a,
                    &s,
                    if game.backroom.is_some() {
                        "backrooms"
                    } else {
                        "gameplay"
                    },
                );
                despawn_entities(&mut c, panels.iter());
            }
            Action::BackHub => {
                despawn_entities(&mut c, ui.iter());
                next_screen.set(Screen::Hub);
                set_music(&mut c, &tracks, &a, &s, "hub");
                deck.open = false;
                s.persist();
                spawn_hub(&mut c, &a, &mut s);
            }
            Action::OpenDeck => {
                despawn_entities(&mut c, ui.iter());
                deck.open = true;
                deck.details = false;
                deck.message.clear();
                s.persist();
                spawn_deck(&mut c, &a, &mut s, &mut deck);
            }
            Action::ToggleDeckCard(index) => {
                let cards = card::card_catalog();
                if let Some(card) = cards.get(index) {
                    let id = card["id"].as_str().unwrap_or("").to_owned();
                    let owned = s.0.pointer("/cards/owned").and_then(|v| v.as_object());
                    if card["base"] == true || owned.is_some_and(|items| items.contains_key(&id)) {
                        let mut equipped =
                            s.0.pointer("/cards/equipped")
                                .and_then(|v| v.as_array())
                                .cloned()
                                .unwrap_or_default();
                        if let Some(position) =
                            equipped.iter().position(|v| v.as_str() == Some(&id))
                        {
                            equipped.remove(position);
                            deck.message = format!("Unequipped {id}");
                        } else if equipped.len() < 6 {
                            equipped.push(serde_json::json!(id));
                            deck.message = "Card equipped".into();
                        } else {
                            deck.message = "Deck full: six cards maximum".into();
                        }
                        s.0["cards"]["equipped"] = serde_json::json!(equipped);
                        deck.selected = Some(id);
                    }
                }
                despawn_entities(&mut c, ui.iter());
                s.persist();
                spawn_deck(&mut c, &a, &mut s, &mut deck);
            }
            Action::FlipDeckCard => {
                deck.details = !deck.details;
            }
            Action::SelectDeckCard(index) => {
                if let Some(card) = card::card_catalog().get(index) {
                    let previous = card::card_catalog()
                        .iter()
                        .position(|c| c["id"].as_str() == deck.selected.as_deref())
                        .unwrap_or(index);
                    deck.slide = (index as f32 - previous as f32).signum() * 55.;
                    deck.selected = card["id"].as_str().map(str::to_owned);
                    deck.details = false;
                    deck.message.clear();
                }
                despawn_entities(&mut c, ui.iter());
                spawn_deck(&mut c, &a, &mut s, &mut deck);
            }
            Action::BuyCardUpgrade(card_index, upgrade_index) => {
                let cards = card::card_catalog();
                let config = json("data/balance/card_upgrades.json");
                if let Some(card) = cards.get(card_index) {
                    let types = card::card_upgrade_types(card, &config);
                    if let Some(kind) = types.get(upgrade_index) {
                        deck.message =
                            match card::purchase_card_upgrade(&mut s, card, kind, &config) {
                                Some((level, currency)) => format!(
                                    "Upgrade purchased: level {level} ({})",
                                    currency.to_uppercase()
                                ),
                                None => "Card unavailable or currency balance too low".into(),
                            };
                    }
                }
                despawn_entities(&mut c, ui.iter());
                s.persist();
                spawn_deck(&mut c, &a, &mut s, &mut deck);
            }
            Action::OpenCredits => {
                despawn_entities(&mut c, ui.iter());
                next_screen.set(Screen::Credits);
                set_music(&mut c, &tracks, &a, &s, "credits");
                spawn_credits(&mut c, &a, &catalogs);
            }
            Action::CloseCredits => {
                despawn_entities(&mut c, ui.iter());
                next_screen.set(Screen::Hub);
                set_music(&mut c, &tracks, &a, &s, "hub");
                spawn_settings(&mut c, &a, &s);
            }
            Action::OpenSettings => {
                despawn_entities(&mut c, ui.iter());
                spawn_settings(&mut c, &a, &s);
            }
            Action::CloseSettings => {
                despawn_entities(&mut c, ui.iter());
                if game.paused {
                    spawn_pause(&mut c, &s, &a);
                } else {
                    spawn_hub(&mut c, &a, &mut s);
                }
            }
            Action::ChangeSetting(index) => {
                change_setting(&mut s, index, 0.05);
                audio.sfx_volume = setting_float(&s, "sfx_volume", 1.);
                audio.ui_volume = setting_float(&s, "ui_volume", 1.);
                s.persist();
            }
            Action::OpenReturnConfirm => spawn_return_confirmation(&mut c, &a),
            Action::CancelReturnConfirm => {
                despawn_entities(&mut c, confirm_panels.iter());
            }
            Action::ConfirmReturnHub => {
                despawn_entities(&mut c, ui.iter());
                despawn_entities(&mut c, world.iter());
                game.paused = false;
                game.pending_choices = false;
                game.card_choices.clear();
                game.boss_spawned = false;
                game.ended = false;
                game.result_shown = false;
                next_screen.set(Screen::Hub);
                set_music(&mut c, &tracks, &a, &s, "hub");
                spawn_hub(&mut c, &a, &mut s);
            }

            Action::Upgrade(index) => {
                if let Some(card) = game.card_choices.get(index).cloned() {
                    card::apply_card(&mut game, &card);
                    for mut summary in &mut run_cards {
                        summary.gained += 1;
                        summary.latest = card["name"].as_str().unwrap_or_default().to_owned();
                    }
                    game.paused = false;
                    award_xp(&mut game, 0.);
                    despawn_entities(&mut c, panels.iter());
                }
            }
        }
    }
}
pub(super) fn spawn_pause(commands: &mut Commands, save: &Save, assets: &AssetServer) {
    let root = commands
        .spawn((
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(10.),
                ..default()
            },
            BackgroundColor(Color::srgba(0., 0., 0., 0.88)),
            Ui,
            PausePanel,
        ))
        .id();
    txt(commands, root, "PAUSED", 44.);
    button(commands, root, "RESUME", Action::Resume);
    let music = setting_float(save, "music_volume", 1.);
    let sfx = setting_float(save, "sfx_volume", 1.);
    settings_button(
        commands,
        root,
        &format!("MUSIC  {:.0}%  −", music * 100.),
        0,
    );
    settings_button(
        commands,
        root,
        &format!("MUSIC  {:.0}%  +", music * 100.),
        1,
    );
    settings_button(commands, root, &format!("SFX  {:.0}%  −", sfx * 100.), 2);
    settings_button(commands, root, &format!("SFX  {:.0}%  +", sfx * 100.), 3);
    txt(commands, root, "CONTROLS", 24.);
    txt(
        commands,
        root,
        "Move: Mouse or left stick    ·    Pause: Esc or Options",
        18.,
    );
    txt(commands, root, "DAMAGE RULES", 20.);
    txt(
        commands,
        root,
        "Shields absorb one hit. Configured contact/projectile damage costs 1 or 2 hearts; heart loss grants 1.2s invulnerability.",
        15.,
    );
    txt(
        commands,
        root,
        "Enemy hits a Shawarma follower: lose 1 follower; remaining followers panic for 3s.",
        15.,
    );
    button(commands, root, "RETURN TO HUB", Action::OpenReturnConfirm);
    controller_hints(commands, assets, root);
}
pub(super) fn spawn_return_confirmation(commands: &mut Commands, assets: &AssetServer) {
    let root = commands
        .spawn((
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(18.),
                ..default()
            },
            BackgroundColor(Color::srgba(0., 0., 0., 0.94)),
            Ui,
            ReturnConfirmPanel,
        ))
        .id();
    txt(commands, root, "RETURN TO HUB?", 38.);
    txt(commands, root, "ALL YOUR RUN DATA WILL BE LOST.", 24.);
    button(commands, root, "RETURN TO HUB", Action::ConfirmReturnHub);
    button(commands, root, "CANCEL", Action::CancelReturnConfirm);
    controller_hints(commands, assets, root);
}
pub(super) fn menu_navigation(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    screen: Res<State<Screen>>,
    mut audio: ResMut<GameAudio>,
    time: Res<Time>,
    confirm_panels: Query<Entity, With<ReturnConfirmPanel>>,
    mut navigation: ResMut<MenuNavigation>,
    mut buttons: Query<
        (
            Entity,
            &ButtonAction,
            &bevy::ui::UiGlobalTransform,
            &mut Interaction,
        ),
        (With<ButtonArt>, Without<HubButton>, Without<UpgradeCard>),
    >,
) {
    let mut entries = buttons
        .iter_mut()
        .map(|(entity, action, transform, _)| {
            (entity, action.0, transform.to_scale_angle_translation().2)
        })
        .collect::<Vec<_>>();
    if !confirm_panels.is_empty() {
        entries.retain(|(_, action, _)| {
            matches!(
                action,
                Action::ConfirmReturnHub | Action::CancelReturnConfirm
            )
        });
    }
    entries.sort_by_key(|(entity, _, _)| entity.to_bits());
    let signature = entries
        .iter()
        .map(|(entity, _, _)| *entity)
        .collect::<Vec<_>>();
    if navigation.signature != signature {
        navigation.signature = signature;
        navigation.selected = entries
            .iter()
            .position(|(_, action, _)| matches!(action, Action::CancelReturnConfirm))
            .unwrap_or(0);
        navigation.stick_active = false;
        navigation.repeat_timer = 0.;
        navigation.synthetic_release = None;
    }
    if let Some(entity) = navigation.synthetic_release.take() {
        if let Ok((_, _, _, mut interaction)) = buttons.get_mut(entity) {
            if *interaction == Interaction::Pressed {
                *interaction = Interaction::None;
            }
        }
    }
    if entries.is_empty() {
        navigation.focus = None;
        return;
    }
    if *screen.get() == Screen::Title {
        navigation.focus = None;
        return;
    }
    navigation.selected = navigation.selected.min(entries.len() - 1);
    let just_up = keys.just_pressed(KeyCode::ArrowUp) || keys.just_pressed(KeyCode::KeyW);
    let just_down = keys.just_pressed(KeyCode::ArrowDown) || keys.just_pressed(KeyCode::KeyS);
    let just_left = keys.just_pressed(KeyCode::ArrowLeft) || keys.just_pressed(KeyCode::KeyA);
    let just_right = keys.just_pressed(KeyCode::ArrowRight) || keys.just_pressed(KeyCode::KeyD);
    let held_up = keys.pressed(KeyCode::ArrowUp) || keys.pressed(KeyCode::KeyW);
    let held_down = keys.pressed(KeyCode::ArrowDown) || keys.pressed(KeyCode::KeyS);
    let held_left = keys.pressed(KeyCode::ArrowLeft) || keys.pressed(KeyCode::KeyA);
    let held_right = keys.pressed(KeyCode::ArrowRight) || keys.pressed(KeyCode::KeyD);
    let dpad_up = gamepads
        .iter()
        .any(|gamepad| gamepad.just_pressed(GamepadButton::DPadUp));
    let dpad_down = gamepads
        .iter()
        .any(|gamepad| gamepad.just_pressed(GamepadButton::DPadDown));
    let dpad_left = gamepads
        .iter()
        .any(|gamepad| gamepad.just_pressed(GamepadButton::DPadLeft));
    let dpad_right = gamepads
        .iter()
        .any(|gamepad| gamepad.just_pressed(GamepadButton::DPadRight));
    let just_direction = if just_up || dpad_up {
        Some(Vec2::NEG_Y)
    } else if just_down || dpad_down {
        Some(Vec2::Y)
    } else if just_left || dpad_left {
        Some(Vec2::NEG_X)
    } else if just_right || dpad_right {
        Some(Vec2::X)
    } else {
        None
    };
    let held_direction = if held_up {
        Some(Vec2::NEG_Y)
    } else if held_down {
        Some(Vec2::Y)
    } else if held_left {
        Some(Vec2::NEG_X)
    } else if held_right {
        Some(Vec2::X)
    } else {
        None
    };
    let mut direction = just_direction;
    if just_direction.is_some() {
        navigation.repeat_timer = 0.28;
    } else if let Some(held) = held_direction {
        navigation.repeat_timer -= time.delta_secs();
        if navigation.repeat_timer <= 0. {
            direction = Some(held);
            navigation.repeat_timer = 0.12;
        }
    } else {
        navigation.repeat_timer = 0.;
    }
    let stick = gamepads
        .iter()
        .map(|gamepad| gamepad.left_stick())
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        .unwrap_or(Vec2::ZERO);
    if stick.length() <= 0.25 {
        navigation.stick_active = false;
    } else if !navigation.stick_active && stick.length() >= 0.65 {
        navigation.stick_active = true;
        let stick_direction = if stick.x.abs() > stick.y.abs() {
            if stick.x > 0. { Vec2::X } else { Vec2::NEG_X }
        } else if stick.y > 0. {
            Vec2::NEG_Y
        } else {
            Vec2::Y
        };
        direction.get_or_insert(stick_direction);
    }
    let positions = entries
        .iter()
        .map(|(_, _, position)| *position)
        .collect::<Vec<_>>();
    if let Some(direction) = direction {
        let previous = navigation.selected;
        navigation.selected = spatial_menu_target(navigation.selected, direction, &positions);
        if navigation.selected != previous {
            play_sfx(&mut commands, &mut audio, "ui_focus", time.elapsed_secs());
        }
    }
    let mut activate = if keys.just_pressed(KeyCode::Enter)
        || keys.just_pressed(KeyCode::Space)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::South))
    {
        entries
            .get(navigation.selected)
            .map(|(entity, _, _)| *entity)
    } else {
        None
    };
    let cancel = keys.just_pressed(KeyCode::Escape)
        || keys.just_pressed(KeyCode::Backspace)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::East));
    if cancel {
        if let Some((index, (entity, _, _))) =
            entries.iter().enumerate().find(|(_, (_, action, _))| {
                matches!(
                    action,
                    Action::Resume
                        | Action::BackHub
                        | Action::CloseSettings
                        | Action::CloseCredits
                        | Action::CancelReturnConfirm
                )
            })
        {
            navigation.selected = index;
            activate = Some(*entity);
        }
    }
    navigation.focus = entries
        .get(navigation.selected)
        .map(|(entity, _, _)| *entity);
    if let Some(entity) = activate {
        if let Ok((_, _, _, mut interaction)) = buttons.get_mut(entity) {
            *interaction = Interaction::Pressed;
            navigation.synthetic_release = Some(entity);
        }
    }
}
pub(super) fn spatial_menu_target(selected: usize, direction: Vec2, positions: &[Vec2]) -> usize {
    if positions.len() < 2 {
        return selected.min(positions.len().saturating_sub(1));
    }
    let selected = selected.min(positions.len() - 1);
    let origin = positions[selected];
    let candidate = |index: usize| {
        if index == selected {
            return None;
        }
        let delta = positions[index] - origin;
        let forward = delta.dot(direction);
        let lateral = (delta - direction * forward).length();
        (forward > 8.).then_some((forward + lateral * 1.25, index))
    };
    positions
        .iter()
        .enumerate()
        .filter_map(|(index, _)| candidate(index))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, index)| index)
        .or_else(|| {
            positions
                .iter()
                .enumerate()
                .filter_map(|(index, _)| {
                    if index == selected {
                        return None;
                    }
                    let delta = positions[index] - origin;
                    let forward = delta.dot(direction);
                    let lateral = (delta - direction * forward).length();
                    (forward < -8.).then_some((-forward - lateral * 0.5, index))
                })
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, index)| index)
        })
        .unwrap_or(selected)
}
pub(super) fn hub_grid_target(
    selected: usize,
    dx: i8,
    dy: i8,
    cells: &[(usize, usize, usize)],
) -> Option<usize> {
    let (_, column, row) = cells.iter().find(|cell| cell.0 == selected).copied()?;
    if dx != 0 {
        let target_column = if dx < 0 {
            column.checked_sub(1)?
        } else {
            column + 1
        };
        return cells
            .iter()
            .filter(|(_, candidate_column, _)| *candidate_column == target_column)
            .min_by_key(|(_, _, candidate_row)| row.abs_diff(*candidate_row))
            .map(|cell| cell.0);
    }
    let same_column = cells
        .iter()
        .filter(|(_, candidate_column, _)| *candidate_column == column)
        .collect::<Vec<_>>();
    if dy < 0 {
        same_column
            .iter()
            .filter(|(_, _, candidate_row)| *candidate_row < row)
            .max_by_key(|(_, _, candidate_row)| *candidate_row)
            .or_else(|| {
                same_column
                    .iter()
                    .max_by_key(|(_, _, candidate_row)| *candidate_row)
            })
            .map(|cell| cell.0)
    } else if dy > 0 {
        same_column
            .iter()
            .filter(|(_, _, candidate_row)| *candidate_row > row)
            .min_by_key(|(_, _, candidate_row)| *candidate_row)
            .or_else(|| {
                same_column
                    .iter()
                    .min_by_key(|(_, _, candidate_row)| *candidate_row)
            })
            .map(|cell| cell.0)
    } else {
        None
    }
}
pub(super) fn hub_navigation(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    screen: Res<State<Screen>>,
    mut audio: ResMut<GameAudio>,
    time: Res<Time>,
    mut navigation: ResMut<HubNavigation>,
    mut buttons: Query<(
        &HubButton,
        &HubGridPosition,
        &mut Interaction,
        &mut ImageNode,
    )>,
) {
    if *screen.get() != Screen::Hub {
        navigation.selected = 0;
        navigation.stick_active = false;
        navigation.synthetic_release = None;
        return;
    }
    let cells = buttons
        .iter_mut()
        .map(|(button, position, _, _)| (button.0, position.column, position.row))
        .collect::<Vec<_>>();
    let count = cells.len();
    if count == 0 {
        return;
    }
    navigation.selected = navigation.selected.min(count - 1);
    let mut direction = if keys.just_pressed(KeyCode::ArrowUp)
        || keys.just_pressed(KeyCode::KeyW)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::DPadUp))
    {
        Some((0, -1))
    } else if keys.just_pressed(KeyCode::ArrowDown)
        || keys.just_pressed(KeyCode::KeyS)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::DPadDown))
    {
        Some((0, 1))
    } else if keys.just_pressed(KeyCode::ArrowLeft)
        || keys.just_pressed(KeyCode::KeyA)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::DPadLeft))
    {
        Some((-1, 0))
    } else if keys.just_pressed(KeyCode::ArrowRight)
        || keys.just_pressed(KeyCode::KeyD)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::DPadRight))
    {
        Some((1, 0))
    } else {
        None
    };
    let stick = gamepads
        .iter()
        .map(|gamepad| gamepad.left_stick())
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        .unwrap_or(Vec2::ZERO);
    if stick.length() <= 0.25 {
        navigation.stick_active = false;
    } else if !navigation.stick_active && stick.length() >= 0.65 {
        navigation.stick_active = true;
        let stick_direction = if stick.x.abs() > stick.y.abs() {
            if stick.x > 0. { (1, 0) } else { (-1, 0) }
        } else if stick.y > 0. {
            (0, -1)
        } else {
            (0, 1)
        };
        direction.get_or_insert(stick_direction);
    }
    if let Some((dx, dy)) = direction {
        let previous = navigation.selected;
        navigation.selected = hub_grid_target(previous, dx, dy, &cells).unwrap_or(previous);
        if navigation.selected != previous {
            play_sfx(&mut commands, &mut audio, "ui_focus", time.elapsed_secs());
        }
    }
    let selected = navigation.selected;
    let confirm = keys.just_pressed(KeyCode::Enter)
        || keys.just_pressed(KeyCode::Space)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::South));
    let release = navigation.synthetic_release.take();
    for (hub_button, _, mut interaction, mut image) in &mut buttons {
        if release == Some(hub_button.0) && *interaction == Interaction::Pressed {
            *interaction = Interaction::None;
        }
        let focused = hub_button.0 == selected;
        let active = focused || *interaction != Interaction::None;
        let tint = if *interaction == Interaction::Pressed {
            Color::srgb(0.78, 0.78, 0.78)
        } else if active {
            Color::WHITE
        } else {
            Color::srgb(0.91, 0.91, 0.95)
        };
        if image.color != tint {
            image.color = tint;
        }
        if confirm && focused {
            *interaction = Interaction::Pressed;
            navigation.synthetic_release = Some(hub_button.0);
        }
    }
}
pub(super) fn hud(
    time: Res<Time>,
    mut q: Query<
        (&RunHud, &mut Text),
        (
            Without<ResultsCounter>,
            Without<EffectStatusHud>,
            Without<BossHealthLabel>,
        ),
    >,
    mut xp_labels: Query<
        &mut Text,
        (
            With<XpHudLabel>,
            Without<RunHud>,
            Without<ResultsCounter>,
            Without<EffectStatusHud>,
            Without<BossHealthLabel>,
        ),
    >,
    mut effect_labels: Query<
        &mut Text,
        (
            With<EffectStatusHud>,
            Without<RunHud>,
            Without<XpHudLabel>,
            Without<ResultsCounter>,
            Without<BossHealthLabel>,
        ),
    >,
    bosses: Query<&Boss>,
    g: Res<Game>,
    mut xp_fill: Query<(&mut Node, &mut SmoothBar), (With<XpBarFill>, Without<BossBarFill>)>,
    mut boss_fill: Query<(&mut Node, &mut SmoothBar), (With<BossBarFill>, Without<XpBarFill>)>,
    mut boss_labels: Query<
        &mut Text,
        (
            With<BossHealthLabel>,
            Without<RunHud>,
            Without<XpHudLabel>,
            Without<EffectStatusHud>,
        ),
    >,
) {
    let boss_health = bosses
        .iter()
        .next()
        .map(|boss| (boss.hp / boss.max_hp.max(1.)).clamp(0., 1.));
    let dt = time.delta_secs();
    for (mut node, mut bar) in &mut xp_fill {
        bar.target = xp_progress(g.xp, xp_threshold(&g));
        bar.value = smooth_bar_step(bar.value, bar.target, dt);
        node.width = Val::Percent(bar.value * 100.);
    }
    for mut label in &mut xp_labels {
        *label = Text::new(format!(
            "LV {}  XP {:.0}/{:.0}",
            g.run_level,
            g.xp,
            xp_threshold(&g)
        ));
    }
    for (mut node, mut bar) in &mut boss_fill {
        bar.target = boss_health.unwrap_or(0.);
        bar.value = smooth_bar_step(bar.value, bar.target, dt);
        node.width = Val::Percent(bar.value * 100.);
    }
    let minutes = (g.duration - g.time).max(0.) as u32 / 60;
    let seconds = (g.duration - g.time).max(0.) as u32 % 60;
    let phase = if g.ended {
        if g.victory {
            "EXTRACTION"
        } else {
            "SIGNAL LOST"
        }
    } else if g.boss_spawned {
        "ELIMINATE TARGET"
    } else if g.boss {
        "TARGET INBOUND"
    } else {
        "SURVIVE THE WAVE"
    };
    for mut label in &mut boss_labels {
        *label = Text::new(format!(
            "TARGET  ·  {:0.0}%",
            100. * boss_health.unwrap_or(0.)
        ));
    }
    for mut label in &mut effect_labels {
        let value = active_effects_label(&g);
        if label.0 != value {
            label.0 = value;
        }
    }
    for (field, mut text) in &mut q {
        let value = match *field {
            RunHud::Vitals => format!("HP {}/{}  ·  SHIELD {}", g.hearts, g.max_hearts, g.shield),
            RunHud::Kills => format!(
                "{} {}",
                g.kills,
                if g.kills == 1 { "KILL" } else { "KILLS" }
            ),
            RunHud::Objective if g.backroom.is_some() => String::new(),
            RunHud::Objective if g.level == 3 && !g.backroom_entered => {
                "DAY 03 · FIND THE WORMHOLE\nWalk into the portal".to_owned()
            }
            RunHud::Objective => format!(
                "DAY {:02} · {} · {:02}:{:02}",
                g.level,
                if g.objective.is_null() {
                    phase.to_owned()
                } else {
                    format!(
                        "{} {}/{}{}",
                        g.objective["title"].as_str().unwrap_or("OBJECTIVE"),
                        g.objective_progress
                            .min(g.objective["target"].as_u64().unwrap_or(1) as u32),
                        g.objective["target"].as_u64().unwrap_or(1),
                        if g.objective_complete {
                            " · COMPLETE"
                        } else {
                            ""
                        }
                    )
                },
                minutes,
                seconds
            ),
            RunHud::RunData => format!("{} BLOBS\n{} BOXES", g.blobs, g.run_loot_boxes),
        };
        if text.0 != value {
            text.0 = value;
        }
    }
}
pub(super) fn gameplay_hud_visibility(
    paused: bool,
    boss_panel: bool,
    boss_active: bool,
) -> Visibility {
    if paused || (boss_panel && !boss_active) {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    }
}
pub(super) fn update_gameplay_hud_visibility(
    game: Res<Game>,
    bosses: Query<(), With<Boss>>,
    mut panels: Query<(&mut Visibility, Option<&BossHud>), With<GameplayHud>>,
) {
    let boss_active = !bosses.is_empty();
    for (mut visibility, boss_panel) in &mut panels {
        *visibility = gameplay_hud_visibility(game.paused, boss_panel.is_some(), boss_active);
    }
}
pub(super) fn xp_progress(xp: f32, threshold: f32) -> f32 {
    (xp / threshold.max(1.)).clamp(0., 1.)
}
pub(super) fn smooth_bar_step(current: f32, target: f32, dt: f32) -> f32 {
    let alpha = 1. - (-8. * dt.max(0.)).exp();
    current + (target - current) * alpha
}
pub(super) fn count_up_blobs(
    previous: i64,
    gained: i64,
    elapsed: f32,
    duration: f32,
) -> (i64, i64) {
    let amount = (gained as f32 * (elapsed / duration.max(0.001)).clamp(0., 1.)) as i64;
    (amount, previous + amount)
}
pub(super) fn animate_results_counter(
    time: Res<Time>,
    mut counters: Query<(&mut Text, &mut ResultsCounter), (Without<RunHud>,)>,
) {
    for (mut text, mut counter) in &mut counters {
        counter.elapsed = (counter.elapsed + time.delta_secs()).min(counter.duration);
        let (earned, total) = count_up_blobs(
            counter.previous,
            counter.gained,
            counter.elapsed,
            counter.duration,
        );
        *text = Text::new(format!("+{earned} blobs secured   ·   Total: {total}"));
    }
}
pub(super) fn death_presentation_pending(game: &mut Game, delta: f32) -> bool {
    if game.hearts > 0 {
        return false;
    }
    game.result_timer += delta.max(0.);
    game.result_timer < 0.9
}
type LootQueue = std::collections::VecDeque<shopkeeper::OpenedBox>;

#[derive(Default)]
struct LootStack {
    id: String,
    name: String,
    count: u32,
    rebate: i64,
    xp: i64,
    unlocked: bool,
}

fn stack_loot(boxes: LootQueue) -> (usize, i64, Vec<LootStack>) {
    let count = boxes.len();
    let mut stacks = std::collections::BTreeMap::<String, LootStack>::new();
    let mut blobs = 0_i64;
    for opening in boxes {
        blobs = blobs.saturating_add(opening.blobs);
        for (id, name, rebate) in opening.cards {
            let stack = stacks.entry(id.clone()).or_insert_with(|| LootStack {
                id,
                name,
                ..default()
            });
            stack.count = stack.count.saturating_add(1);
            stack.rebate = stack.rebate.saturating_add(rebate);
            if rebate > 0 {
                stack.xp = stack.xp.saturating_add(card::DUPLICATE_XP);
            }
            stack.unlocked |= rebate == 0;
        }
    }
    (count, blobs, stacks.into_values().collect())
}

pub(super) fn check_loot_deck() {
    let (boxes, blobs, cards) = stack_loot(LootQueue::from([
        shopkeeper::OpenedBox {
            cards: vec![("a".into(), "A".into(), 0)],
            blobs: 20,
        },
        shopkeeper::OpenedBox {
            cards: vec![("a".into(), "A".into(), 20), ("b".into(), "B".into(), 40)],
            blobs: 80,
        },
    ]));
    assert_eq!((boxes, blobs, cards.len()), (2, 100, 2));
    assert_eq!((cards[0].xp, cards[1].xp), (25, 25));
    assert_eq!(
        (cards[0].count, cards[0].rebate, cards[0].unlocked),
        (2, 20, true)
    );
    assert_eq!(
        (cards[1].count, cards[1].rebate, cards[1].unlocked),
        (1, 40, false)
    );
    println!("loot deck check passed: totals, repeat counts, rebates, new unlocks");
}

#[derive(Component)]
pub(super) struct LootCinematic {
    age: f32,
    blobs: i64,
    page: usize,
    pages: usize,
}
#[derive(Component)]
pub(super) struct LootBlobCount;
#[derive(Component)]
pub(super) struct LootPageNumber;
#[derive(Component)]
pub(super) enum LootBeat {
    Crate,
    Rewards,
    Card(usize),
    Previous,
    Next,
    Done,
}
#[derive(Component)]
pub(super) struct LootFlash;
#[derive(Component)]
pub(super) struct LootCrateArt;

pub(super) fn spawn_loot_cinematic(c: &mut Commands, a: &AssetServer, boxes: LootQueue) {
    if boxes.is_empty() {
        return;
    }
    let (box_count, blobs, stacks) = stack_loot(boxes);
    let pages = stacks.len();
    let root = c
        .spawn((
            Ui,
            LootCinematic {
                age: 0.,
                blobs,
                page: 0,
                pages,
            },
            GlobalZIndex(180),
            BackgroundColor(Color::srgb(0.018, 0.027, 0.065)),
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .id();
    let crate_stage = c
        .spawn((
            LootBeat::Crate,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                row_gap: Val::Px(14.),
                ..default()
            },
        ))
        .id();
    c.entity(root).add_child(crate_stage);
    txt(
        c,
        crate_stage,
        &format!("OPENING ×{box_count} HOUSINGS"),
        25.,
    );
    c.entity(crate_stage).with_child((
        LootCrateArt,
        ImageNode {
            image: a.load("sprites/Motor-LootBox/Common/Motor-box0.webp"),
            rect: Some(Rect::new(0., 0., 407., 539.)),
            ..default()
        },
        Node {
            height: Val::Percent(49.),
            aspect_ratio: Some(407. / 539.),
            ..default()
        },
    ));
    let reward_stage = c
        .spawn((
            LootBeat::Rewards,
            Visibility::Hidden,
            Node {
                width: Val::Percent(92.),
                height: Val::Percent(75.),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(6.),
                ..default()
            },
        ))
        .id();
    c.entity(root).add_child(reward_stage);
    txt(
        c,
        reward_stage,
        &format!("×{box_count} HOUSINGS OPENED"),
        24.,
    );
    let blobs = txt(c, reward_stage, "+0 BLOBS", 21.);
    c.entity(blobs)
        .insert((LootBlobCount, TextColor(Color::srgb(1., 0.80, 0.32))));
    let row = c
        .spawn(Node {
            width: Val::Percent(100.),
            flex_grow: 1.,
            min_height: Val::Px(0.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        })
        .id();
    c.entity(reward_stage).add_child(row);
    let catalog = card::card_catalog();
    for (index, stack) in stacks.into_iter().enumerate() {
        let column = c
            .spawn((
                LootBeat::Card(index),
                Visibility::Hidden,
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.),
                    height: Val::Percent(100.),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(3.),
                    ..default()
                },
            ))
            .id();
        c.entity(row).add_child(column);
        if let Some(card) = catalog.iter().find(|card| card["id"] == stack.id) {
            let rarity = card["rarity"].as_str().unwrap_or("common");
            let pile = c
                .spawn(Node {
                    width: Val::VMin(27.),
                    height: Val::VMin(37.8),
                    flex_shrink: 0.,
                    ..default()
                })
                .id();
            c.entity(column).add_child(pile);
            for angle in [-0.20_f32, 0.20].into_iter().take(pages.saturating_sub(1)) {
                c.entity(pile).with_child((
                    ImageNode::new(
                        a.load("UI/Vector/ArenaHeroCards_v1.0/PNG/500x700/backs/back_white.png"),
                    ),
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Percent(100.),
                        height: Val::Percent(100.),
                        ..default()
                    },
                    UiTransform {
                        rotation: Rot2::radians(angle),
                        translation: Val2::px(angle * 105., 2.),
                        ..default()
                    },
                ));
            }
            let face = c
                .spawn((
                    card_frame(a, rarity),
                    Node {
                        width: Val::Percent(100.),
                        height: Val::Percent(100.),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ))
                .id();
            c.entity(pile).add_child(face);
            card_face(c, a, face, card, false);
        } else {
            txt(c, column, &stack.name, 20.);
        }
        let mut description = format!("×{}", stack.count);
        if stack.unlocked {
            description.push_str("  ·  NEW CARD");
        }
        if stack.rebate > 0 {
            description.push_str(&format!(
                "  ·  +{} CARD XP  ·  +{} BLOBS",
                stack.xp, stack.rebate
            ));
        }
        txt(c, column, &description, 15.);
    }
    let position = txt(c, reward_stage, "", 13.);
    c.entity(position).insert(LootPageNumber);
    let toolbar = c
        .spawn(Node {
            column_gap: Val::Px(9.),
            ..default()
        })
        .id();
    c.entity(root).add_child(toolbar);
    for (part, label, width, tint) in [
        (
            LootBeat::Previous,
            "PREV",
            76.,
            Color::srgb(0.46, 0.59, 0.78),
        ),
        (
            LootBeat::Done,
            "CONTINUE",
            130.,
            Color::srgb(1., 0.77, 0.27),
        ),
        (LootBeat::Next, "NEXT", 76., Color::srgb(0.46, 0.59, 0.78)),
    ] {
        let button = c
            .spawn((
                part,
                Visibility::Hidden,
                Button,
                BackgroundColor(tint),
                Node {
                    width: Val::Px(width),
                    height: Val::Px(44.),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border_radius: BorderRadius::all(Val::Px(10.)),
                    ..default()
                },
            ))
            .id();
        c.entity(toolbar).add_child(button);
        let text = txt(c, button, label, 16.);
        c.entity(text)
            .insert(TextColor(Color::srgb(0.04, 0.08, 0.15)));
    }
    c.entity(root).with_child((
        LootFlash,
        Pickable::IGNORE,
        BackgroundColor(Color::NONE),
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.),
            height: Val::Percent(100.),
            ..default()
        },
    ));
}

pub(super) fn update_loot_cinematic(
    save: Res<Save>,
    mut c: Commands,
    a: Res<AssetServer>,
    time: Res<Time>,
    game: Res<Game>,
    keys: Res<ButtonInput<KeyCode>>,
    pads: Query<&Gamepad>,
    mut audio: ResMut<GameAudio>,
    mut openings: Query<(Entity, &mut LootCinematic)>,
    mut parts: Query<(
        &LootBeat,
        &mut Visibility,
        &mut UiTransform,
        Option<Ref<Interaction>>,
    )>,
    mut flashes: Query<&mut BackgroundColor, With<LootFlash>>,
    mut crate_art: Query<&mut ImageNode, With<LootCrateArt>>,
    touches: Res<Touches>,
    mut labels: Query<
        (&mut Text, Has<LootBlobCount>),
        Or<(With<LootBlobCount>, With<LootPageNumber>)>,
    >,
) {
    let Ok((root, mut opening)) = openings.single_mut() else {
        return;
    };
    const REVEAL: f32 = 1.10;
    const COUNT: f32 = 0.72;
    const READY: f32 = REVEAL + COUNT;
    let previous = opening.age;
    opening.age += time.delta_secs();
    let age = opening.age;
    if age >= REVEAL && previous < READY {
        let shown = count_up(0, opening.blobs, (age - REVEAL) / COUNT);
        for (mut text, is_count) in &mut labels {
            if !is_count {
                continue;
            }
            let number = format!("+{shown} BLOBS");
            if text.0 != number {
                text.0 = number;
            }
        }
    }
    if previous < REVEAL && age >= REVEAL {
        play_sfx(&mut c, &mut audio, "level_up", time.elapsed_secs());
    }
    let mut done = keys.just_pressed(KeyCode::Enter)
        || keys.just_pressed(KeyCode::Space)
        || pads
            .iter()
            .any(|pad| pad.just_pressed(GamepadButton::South));
    let mut previous_page = keys.just_pressed(KeyCode::ArrowLeft)
        || pads
            .iter()
            .any(|pad| pad.just_pressed(GamepadButton::DPadLeft));
    let mut next_page = keys.just_pressed(KeyCode::ArrowRight)
        || pads
            .iter()
            .any(|pad| pad.just_pressed(GamepadButton::DPadRight));
    for touch in touches.iter_just_released() {
        let swipe = touch.position() - touch.start_position();
        if swipe.x.abs() >= 38. && swipe.x.abs() >= swipe.y.abs() * 1.4 {
            previous_page |= swipe.x > 0.;
            next_page |= swipe.x < 0.;
        }
    }
    for (part, mut visibility, mut transform, interaction) in &mut parts {
        let (visible, scale) = match part {
            LootBeat::Crate => {
                let windup = (age / REVEAL).min(1.);
                transform.translation = Val2::px(
                    (age * 74.).sin() * 9. * windup.powi(3),
                    -8. * (age * 4.).sin(),
                );
                (age < REVEAL, 0.58 + 0.56 * windup.sqrt())
            }
            LootBeat::Rewards => {
                let pop = ((age - REVEAL) / 0.42).clamp(0., 1.);
                (
                    age >= REVEAL,
                    1. - 0.34 * (1. - pop).powi(3) + 0.08 * (pop * std::f32::consts::PI).sin(),
                )
            }
            LootBeat::Card(index) => (*index == opening.page, 1.),
            LootBeat::Previous | LootBeat::Next | LootBeat::Done => {
                let visible = age >= READY
                    && match part {
                        LootBeat::Previous => opening.page > 0,
                        LootBeat::Next => opening.page + 1 < opening.pages,
                        _ => true,
                    };
                if visible
                    && interaction
                        .is_some_and(|input| input.is_changed() && *input == Interaction::Pressed)
                {
                    match part {
                        LootBeat::Previous => previous_page = true,
                        LootBeat::Next => next_page = true,
                        _ => done = true,
                    }
                }
                (visible, 1.)
            }
        };
        *visibility = if visible {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        transform.scale = Vec2::splat(scale);
    }
    let frame = if age >= REVEAL - 0.10 {
        Rect::new(951., 0., 1318., 539.)
    } else if age >= REVEAL - 0.25 {
        Rect::new(467., 0., 875., 539.)
    } else {
        Rect::new(0., 0., 407., 539.)
    };
    for mut image in &mut crate_art {
        if image.rect != Some(frame) {
            image.rect = Some(frame);
        }
    }
    for mut flash in &mut flashes {
        let alpha = if age < REVEAL {
            0.
        } else {
            (1. - (age - REVEAL) / 0.29).clamp(0., 1.) * 0.56
        };
        flash.0 = Color::srgba(1., 0.82, 0.48, alpha);
    }
    if previous >= READY {
        if done {
            c.entity(root).despawn();
            show_run_outcome(&mut c, &a, &game, &save);
            return;
        }
        opening.page = match (previous_page, next_page) {
            (true, false) => opening.page.saturating_sub(1),
            (false, true) => (opening.page + 1).min(opening.pages.saturating_sub(1)),
            _ => opening.page,
        };
    }
    if age >= REVEAL && opening.pages > 0 {
        for (mut text, is_count) in &mut labels {
            if is_count {
                continue;
            }
            let label = format!(
                "CARD {} / {}   ·   SWIPE TO BROWSE",
                opening.page + 1,
                opening.pages
            );
            if text.0 != label {
                text.0 = label;
            }
        }
    }
}

pub(super) fn show_run_outcome(c: &mut Commands, a: &AssetServer, game: &Game, save: &Save) {
    if game.victory {
        wheel::spawn(c, true);
    } else {
        spawn_results(c, a, game, save, game.result_previous_total);
    }
}

pub(super) fn spawn_results(
    commands: &mut Commands,
    assets: &AssetServer,
    game: &Game,
    save: &Save,
    previous_total: i64,
) {
    let root = commands
        .spawn((
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(24.),
                ..default()
            },
            BackgroundColor(Color::srgb(0.09, 0.09, 0.12)),
            Ui,
        ))
        .id();
    txt(
        commands,
        root,
        if game.victory {
            "RUN CLEARED"
        } else {
            "RUN OVER"
        },
        44.,
    );
    txt(
        commands,
        root,
        &format!(
            "Day {}  ·  {:.0}s survived  ·  {} kills",
            game.level, game.time, game.kills
        ),
        26.,
    );
    let gained = game.result_blobs_gained;
    let duration = (0.3 + gained as f32 * 0.012).clamp(0.5, 1.6);
    let counter = txt(
        commands,
        root,
        &format!("+0 blobs secured   ·   Total: {previous_total}"),
        26.,
    );
    commands.entity(counter).insert(ResultsCounter {
        previous: previous_total,
        gained,
        elapsed: 0.,
        duration,
    });
    button(commands, root, "PLAY AGAIN", Action::Play);

    if game.victory {
        let skin = save
            .0
            .pointer("/allans/equipped")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("player1");
        commands.entity(root).with_child((
            HubWalker { elapsed: 0. },
            ImageNode {
                rect: Some(allan_frame_rect(0)),
                ..ImageNode::new(assets.load(format!("sprites/allan/{skin}.webp")))
            },
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(8.),
                top: Val::Percent(38.),
                height: Val::Percent(36.),
                max_height: Val::Percent(34.),
                aspect_ratio: Some(879. / 1185.),
                ..default()
            },
        ));
    }
    button(
        commands,
        root,
        if game.victory {
            "RETURN TO SHOP"
        } else {
            "CONTINUE TO HUB"
        },
        if game.victory {
            Action::ResultsShop
        } else {
            Action::Continue
        },
    );
    controller_hints(commands, assets, root);
}
#[derive(Component)]
pub(super) struct DeathSpotlight {
    pub(super) elapsed: f32,
}
pub(super) fn spotlight_fade(elapsed: f32) -> f32 {
    let t = (elapsed / 0.9).clamp(0., 1.);
    t * t * t
}
pub(super) fn animate_death_spotlight(
    time: Res<Time>,
    mut spots: Query<(&mut ImageNode, &mut DeathSpotlight)>,
) {
    for (mut image, mut spot) in &mut spots {
        spot.elapsed = (spot.elapsed + time.delta_secs()).min(0.9);
        image.color = Color::srgba(1., 1., 1., spotlight_fade(spot.elapsed));
    }
}
pub(super) fn spotlight_alpha(x: u32, y: u32, width: u32, height: u32) -> u8 {
    let aspect = width as f32 / height as f32;
    let dx = (x as f32 / width as f32 - 0.5) * aspect;
    let dy = y as f32 / height as f32 - 0.5;
    let t = ((dx.hypot(dy) - 0.16) / 0.10).clamp(0., 1.);
    ((t * t * (3. - 2. * t)) * 0.94 * 255.) as u8
}

pub(super) fn horizontal_menu_direction(left: bool, right: bool) -> Option<i8> {
    if left {
        Some(-1)
    } else if right {
        Some(1)
    } else {
        None
    }
}

pub(super) fn level_up_navigation(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    time: Res<Time>,
    mut audio: ResMut<GameAudio>,
    mut game: ResMut<Game>,
    mut cards: Query<(&UpgradeCard, &mut Interaction, &mut BorderColor)>,
) {
    let card_count = cards.iter_mut().count();
    if !game.paused || card_count == 0 {
        game.card_stick_active = false;
        return;
    }
    game.card_selection = game.card_selection.min(card_count - 1);
    let previous_selection = game.card_selection;
    let mut direction = horizontal_menu_direction(
        keys.just_pressed(KeyCode::KeyA)
            || keys.just_pressed(KeyCode::ArrowLeft)
            || gamepads
                .iter()
                .any(|gamepad| gamepad.just_pressed(GamepadButton::DPadLeft)),
        keys.just_pressed(KeyCode::KeyD)
            || keys.just_pressed(KeyCode::ArrowRight)
            || gamepads
                .iter()
                .any(|gamepad| gamepad.just_pressed(GamepadButton::DPadRight)),
    );
    let stick_x = gamepads
        .iter()
        .map(|gamepad| gamepad.left_stick().x)
        .max_by(|a, b| a.abs().total_cmp(&b.abs()))
        .unwrap_or(0.);
    if stick_x.abs() <= 0.25 {
        game.card_stick_active = false;
    } else if !game.card_stick_active && stick_x.abs() >= 0.65 {
        game.card_stick_active = true;
        direction.get_or_insert(if stick_x < 0. { -1 } else { 1 });
    }
    if let Some(direction) = direction {
        game.card_selection = advance_card_selection(game.card_selection, direction, card_count);
    }
    if game.card_selection != previous_selection {
        play_sfx(&mut commands, &mut audio, "ui_focus", time.elapsed_secs());
    }
    let confirm = keys.just_pressed(KeyCode::Enter)
        || keys.just_pressed(KeyCode::Space)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::South));
    for (card, mut interaction, mut border) in &mut cards {
        let selected = card.0 == game.card_selection;
        let rarity = game
            .card_choices
            .get(card.0)
            .and_then(|card| card["rarity"].as_str())
            .unwrap_or("common");
        *border = BorderColor::all(if selected {
            rarity_style(rarity).1
        } else {
            Color::NONE
        });
        if selected && confirm {
            *interaction = Interaction::Pressed;
        }
    }
}
pub(super) fn level_up(
    mut commands: Commands,
    time: Res<Time>,
    mut game: ResMut<Game>,
    assets: Res<AssetServer>,
    panels: Query<Entity, With<CardPanel>>,
    mut audio: ResMut<GameAudio>,
) {
    if !game.pending_choices || panels.iter().next().is_some() {
        return;
    }
    let mut cards: Vec<serde_json::Value> = card::card_catalog().to_vec();
    let mut rng = StdRng::seed_from_u64(game.seed.wrapping_add(game.run_level as u64));
    game.card_choices.clear();
    while game.card_choices.len() < 3 && !cards.is_empty() {
        let sum: f32 = cards
            .iter()
            .map(|card| card["weight"].as_f64().unwrap_or(1.) as f32)
            .sum();
        let mut roll = rng.random_range(0.0..sum.max(0.001));
        let index = cards
            .iter()
            .position(|card| {
                roll -= card["weight"].as_f64().unwrap_or(1.) as f32;
                roll <= 0.
            })
            .unwrap_or(0);
        game.card_choices.push(cards.remove(index));
    }
    game.pending_choices = false;
    if game.card_choices.is_empty() {
        game.paused = false;
        return;
    }
    game.card_selection = 0;
    game.card_stick_active = false;
    play_sfx(&mut commands, &mut audio, "level_up", time.elapsed_secs());
    let panel = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(10.),
                ..default()
            },
            BackgroundColor(Color::srgba(0.01, 0.02, 0.04, 0.)),
            LevelUpEntrance(0.),
            Ui,
            CardPanel,
        ))
        .id();
    txt(&mut commands, panel, "CHOOSE AN UPGRADE", 22.);
    let row = commands
        .spawn(Node {
            width: Val::Percent(94.),
            height: Val::Percent(75.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Stretch,
            column_gap: Val::Px(12.),
            ..default()
        })
        .id();
    commands.entity(panel).add_child(row);
    for (index, card) in game.card_choices.iter().enumerate() {
        let rarity = card["rarity"].as_str().unwrap_or("common");
        let group = commands
            .spawn(Node {
                width: Val::Percent(30.),
                max_width: Val::Px(260.),
                align_items: AlignItems::Center,
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.),
                ..default()
            })
            .id();
        commands.entity(row).add_child(group);
        let entity = commands
            .spawn((
                Button,
                card_frame(&assets, rarity),
                Node {
                    width: Val::VMin(40. * 5. / 7.),
                    height: Val::VMin(40.),
                    max_width: Val::Px(170.),
                    max_height: Val::Px(238.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    flex_direction: FlexDirection::Column,
                    border: UiRect::all(Val::Px(2.)),
                    ..default()
                },
                BorderColor::all(if index == 0 {
                    rarity_style(rarity).1
                } else {
                    Color::NONE
                }),
                ButtonAction(Action::Upgrade(index)),
                UpgradeCard(index),
            ))
            .id();
        commands.entity(group).add_child(entity);
        card_face(&mut commands, &assets, entity, card, false);
        let description = txt(
            &mut commands,
            group,
            card["description"].as_str().unwrap_or(""),
            14.,
        );
        commands.entity(description).insert((
            Node {
                width: Val::Percent(100.),
                ..default()
            },
            TextLayout::new(Justify::Center, LineBreak::WordBoundary),
        ));
    }
}

pub(super) fn keyboard(
    k: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    time: Res<Time>,
    mut title_age: Local<f32>,
    mut c: Commands,
    mut next_screen: ResMut<NextState<Screen>>,
    screen: Res<State<Screen>>,
    mut s: ResMut<Save>,
    mut game: ResMut<Game>,
    mut audio: ResMut<GameAudio>,
    a: Res<AssetServer>,
    ui: Query<Entity, With<Ui>>,
    tracks: Query<(Entity, &MusicTrack)>,
    pause_panels: Query<Entity, Or<(With<PausePanel>, With<ReturnConfirmPanel>)>>,
) {
    if *screen.get() == Screen::Title {
        *title_age += time.delta_secs();
        let proceed = *title_age >= 0.75
            && (k.get_just_pressed().next().is_some()
                || gamepads
                    .iter()
                    .any(|gamepad| gamepad.get_just_pressed().next().is_some()));
        if proceed {
            play_sfx(&mut c, &mut audio, "ui_enter", time.elapsed_secs());
            next_screen.set(Screen::Hub);
            set_music(&mut c, &tracks, &a, &s, "hub");
            spawn_hub(&mut c, &a, &mut s);
        }
        return;
    }
    if *screen.get() == Screen::Credits {
        *title_age = 0.;
        let back = k.just_pressed(KeyCode::Escape)
            || k.just_pressed(KeyCode::Backspace)
            || gamepads.iter().any(|gamepad| {
                gamepad.just_pressed(GamepadButton::East)
                    || gamepad.just_pressed(GamepadButton::Start)
            });
        if back {
            play_sfx(&mut c, &mut audio, "ui_back", time.elapsed_secs());
            despawn_entities(&mut c, ui.iter());
            next_screen.set(Screen::Hub);
            set_music(&mut c, &tracks, &a, &s, "hub");
            spawn_settings(&mut c, &a, &s);
        }
        return;
    }
    *title_age = 0.;
    let pause_pressed = k.just_pressed(KeyCode::Escape)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::Start));
    if *screen.get() == Screen::Run && !game.ended && !game.pending_choices && pause_pressed {
        let sound = if game.paused { "ui_back" } else { "ui_enter" };
        play_sfx(&mut c, &mut audio, sound, time.elapsed_secs());
        game.paused = !game.paused;
        if game.paused {
            set_music(&mut c, &tracks, &a, &s, "hub");
            spawn_pause(&mut c, &s, &a);
        } else {
            set_music(
                &mut c,
                &tracks,
                &a,
                &s,
                if game.backroom.is_some() {
                    "backrooms"
                } else {
                    "gameplay"
                },
            );
            despawn_entities(&mut c, pause_panels.iter());
        }
    }
}

pub(super) fn advance_card_selection(selected: usize, direction: i8, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    (selected as isize + direction as isize).rem_euclid(count as isize) as usize
}

const SHADER_POPUP_WIDTH: f32 = 200.;

#[derive(Component)]
pub(super) struct ShaderPopup {
    world_position: Vec3,
    elapsed: f32,
    lifetime: f32,
    color: Vec3,
    scale: f32,
    offset: f32,
}

pub(super) fn spawn_shader_popup(
    commands: &mut Commands,
    text: String,
    world_position: Vec3,
    color: Vec3,
    font_size: f32,
    scale: f32,
) {
    commands.spawn((
        Text::new(text),
        TextFont {
            font_size: font_size.max(18.),
            weight: bevy::text::FontWeight::BOLD,
            ..default()
        },
        TextColor(Color::srgba(color.x, color.y, color.z, 1.)),
        TextLayout::new(Justify::Center, LineBreak::WordBoundary),
        Node {
            position_type: PositionType::Absolute,
            width: Val::Px(SHADER_POPUP_WIDTH),
            ..default()
        },
        bevy::ui::widget::TextShadow {
            offset: Vec2::new(2., 3.),
            ..default()
        },
        ShaderPopup {
            world_position,
            elapsed: 0.,
            lifetime: 0.95,
            color,
            scale,
            offset: 0.,
        },
        UiTransform::from_scale(Vec2::splat(scale)),
        Visibility::Hidden,
        DespawnOnExit(Screen::Run),
        GlobalZIndex(50),
    ));
}

fn popup_position(viewport_position: Vec2, viewport_origin: Vec2, ui_scale: f32, age: f32) -> Vec2 {
    // Bevy 0.18 world_to_viewport already returns logical, top-left coordinates.
    (viewport_position - viewport_origin) / ui_scale.max(0.1)
        - Vec2::new(SHADER_POPUP_WIDTH / 2., 24. + 48. * age)
}

pub(super) fn animate_shader_popups(
    time: Res<Time>,
    ui_scale: Res<UiScale>,
    cameras: Query<(Entity, &Camera, &GlobalTransform), With<Camera2d>>,
    mut commands: Commands,
    mut popups: Query<(
        Entity,
        &mut Node,
        &mut TextColor,
        &mut Visibility,
        &mut ShaderPopup,
        &mut UiTransform,
        &mut bevy::ui::widget::TextShadow,
        &Text,
        &TextFont,
    )>,
) {
    // Use the actual sprite/UI overlay, not an arbitrary 3D camera.
    let camera = cameras.iter().find(|(_, camera, _)| camera.is_active);
    let mut occupied: Vec<(Vec2, Vec2)> = Vec::new();
    for (
        entity,
        mut node,
        mut text_color,
        mut visibility,
        mut popup,
        mut transform,
        mut shadow,
        label,
        font,
    ) in &mut popups
    {
        popup.elapsed += time.delta_secs();
        if popup.elapsed >= popup.lifetime {
            commands.entity(entity).despawn();
            continue;
        }
        *visibility = Visibility::Hidden;
        let Some((camera_entity, camera, camera_transform)) = camera else {
            continue;
        };
        let Some(viewport) = camera.logical_viewport_rect() else {
            continue;
        };
        let Ok(position) = camera.world_to_viewport(camera_transform, popup.world_position) else {
            continue;
        };
        if !viewport.contains(position) {
            continue;
        }
        let age = popup.elapsed / popup.lifetime;
        let mut position = popup_position(position, viewport.min, ui_scale.0, age);
        let x = position.x + SHADER_POPUP_WIDTH / 2.;
        let half_width = (label.0.chars().count() as f32 * font.font_size * 0.30 + 4.).min(100.);
        let height = font.font_size * 1.1;
        let bounds = |y: f32| {
            (
                Vec2::new(x - half_width, y),
                Vec2::new(x + half_width, y + height),
            )
        };
        position.y -= popup.offset;
        // Keep the lane when neighboring text fades, and hide excess clutter instead of piling up.
        for _ in 0..4 {
            let (min, max) = bounds(position.y);
            let Some((other_min, _)) = occupied
                .iter()
                .filter(|(a, b)| min.cmplt(*b).all() && max.cmpgt(*a).all())
                .min_by(|(a, _), (b, _)| a.y.total_cmp(&b.y))
            else {
                break;
            };
            let next = other_min.y - height - 2.;
            popup.offset += position.y - next;
            position.y = next;
        }
        if popup.offset > 105. || position.y + height < 0. {
            continue;
        }
        occupied.push(bounds(position.y));
        node.left = Val::Px(position.x);
        node.top = Val::Px(position.y);
        commands
            .entity(entity)
            .insert(UiTargetCamera(camera_entity));
        *visibility = Visibility::Visible;
        let opacity = 1. - ((age - 0.38) / 0.62).clamp(0., 1.).powf(1.4);
        transform.scale =
            Vec2::splat(popup.scale * (1. + 0.42 * (age * 30.).sin() * (-8. * age).exp()));
        shadow.color = Color::srgba(0.01, 0.02, 0.08, 0.95 * opacity);
        text_color.0 = Color::srgba(popup.color.x, popup.color.y, popup.color.z, opacity);
    }
}

pub(super) fn spawn_xp_popup(commands: &mut Commands, position: Vec3, amount: f32) {
    spawn_shader_popup(
        commands,
        format!("+{} XP", super::format_quantity(amount)),
        position,
        Vec3::new(0.32, 1., 0.48),
        18.,
        1.,
    );
}

pub(super) fn spawn_blob_loss_popup(commands: &mut Commands, position: Vec3, count: u32) {
    spawn_shader_popup(
        commands,
        format!("-{count} SHAWARMA"),
        position,
        Vec3::new(1., 0.28, 0.24),
        18.,
        1.,
    );
}

#[derive(Resource, Default)]
pub(super) struct PickupSubtitles(std::collections::VecDeque<(String, Vec3)>);

#[derive(Component)]
pub(super) struct PickupSubtitle {
    elapsed: f32,
    color: Vec3,
}

pub(super) fn spawn_pickup_subtitle(commands: &mut Commands, text: String, color: Vec3) {
    commands.queue(move |world: &mut bevy::prelude::World| {
        world
            .resource_mut::<PickupSubtitles>()
            .0
            .push_back((text, color));
    });
}

pub(super) fn animate_pickup_subtitles(
    mut commands: Commands,
    time: Res<Time>,
    screen: Res<State<Screen>>,
    mut queue: ResMut<PickupSubtitles>,
    mut subtitles: Query<(
        Entity,
        &mut PickupSubtitle,
        &mut TextColor,
        &mut UiTransform,
    )>,
) {
    if *screen.get() != Screen::Run {
        queue.0.clear();
        for (entity, ..) in &subtitles {
            commands.entity(entity).despawn();
        }
        return;
    }
    if let Ok((entity, mut subtitle, mut color, mut transform)) = subtitles.single_mut() {
        subtitle.elapsed += time.delta_secs();
        let t = subtitle.elapsed;
        let alpha = (t / 0.16).min(1.) * ((2.4 - t) / 0.4).clamp(0., 1.);
        color.0 = Color::srgba(subtitle.color.x, subtitle.color.y, subtitle.color.z, alpha);
        transform.translation.y = Val::Px(-12. * (1. - (t / 0.22).min(1.)));
        if t >= 2.4 {
            commands.entity(entity).despawn();
        }
    } else if let Some((text, color)) = queue.0.pop_front() {
        commands.spawn((
            Text::new(text),
            TextFont {
                font_size: 24.,
                ..default()
            },
            TextColor(Color::NONE),
            TextLayout::new(Justify::Center, LineBreak::WordBoundary),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(20.),
                top: Val::Percent(14.),
                width: Val::Percent(60.),
                ..default()
            },
            UiTransform::default(),
            PickupSubtitle { elapsed: 0., color },
            DespawnOnExit(Screen::Run),
            GlobalZIndex(60),
        ));
    }
}

#[cfg(test)]
mod popup_candidate_tests {
    use super::*;
    #[test]
    fn logical_projection_has_no_second_dpi_division_or_y_flip() {
        let origin = Vec2::new(80., 40.);
        let event = Vec2::new(680., 340.);
        assert_eq!(popup_position(event, origin, 2., 0.), Vec2::new(200., 126.));
        assert_eq!(popup_position(event, origin, 2., 1.), Vec2::new(200., 78.));
        assert_eq!(popup_position(event, origin, 1., 0.), Vec2::new(500., 276.));
    }

    #[test]
    fn subtitle_queue_serializes_rewards_and_clears_outside_run() {
        let mut app = App::new();
        app.insert_resource(Time::<()>::default())
            .insert_resource(State::new(Screen::Run))
            .init_resource::<PickupSubtitles>()
            .add_systems(Update, animate_pickup_subtitles);
        spawn_pickup_subtitle(&mut app.world_mut().commands(), "LOOT".into(), Vec3::ONE);
        spawn_pickup_subtitle(&mut app.world_mut().commands(), "POWER".into(), Vec3::ONE);
        app.world_mut().flush();
        app.update();
        assert_eq!(app.world().resource::<PickupSubtitles>().0.len(), 1);
        let mut labels = app
            .world_mut()
            .query_filtered::<&Text, With<PickupSubtitle>>();
        assert_eq!(labels.single(app.world()).unwrap().0, "LOOT");
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_secs(3));
        app.update();
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::ZERO);
        app.update();
        assert_eq!(labels.single(app.world()).unwrap().0, "POWER");
        app.insert_resource(State::new(Screen::Hub));
        app.update();
        assert!(labels.iter(app.world()).next().is_none());
        assert!(app.world().resource::<PickupSubtitles>().0.is_empty());
    }
}

#[derive(Component)]
pub(super) struct ResultsCounter {
    previous: i64,
    gained: i64,
    elapsed: f32,
    duration: f32,
}

fn pause_gameplay_music_during_intro(sinks: Query<&AudioSink, With<MusicTrack>>) {
    for sink in &sinks {
        sink.pause();
    }
}

fn resume_gameplay_music(sinks: Query<&AudioSink, With<MusicTrack>>) {
    for sink in &sinks {
        sink.play();
    }
}

// Intro cinematic: shader, timeline, scene, playback, and transition.
pub(super) fn configure_intro(app: &mut App) {
    app.add_plugins(Material2dPlugin::<IntroShaderMaterial>::default())
        .init_resource::<IntroPlayback>()
        .add_systems(
            OnEnter(Screen::Intro),
            (hide_gameplay_hud, pause_gameplay_music_during_intro),
        )
        .add_systems(OnEnter(Screen::Intro), spawn_intro)
        .add_systems(OnEnter(Screen::Run), resume_gameplay_music)
        .add_systems(OnExit(Screen::Intro), despawn_intro)
        .add_systems(
            Update,
            isolate_intro_scene_layers.run_if(in_state(Screen::Intro)),
        )
        .add_systems(
            Update,
            (
                skip_intro_on_press,
                update_intro,
                update_intro_actors,
                finish_intro_transition,
            )
                .chain()
                .run_if(in_state(Screen::Intro)),
        );
}

pub(super) const INTRO_SHADER_ASSET: &str = "shaders/Intro/intro_bevy.wgsl";
pub(super) const INTRO_TIMELINE_JSON: &str =
    include_str!("../assets/shaders/Intro/intro_timeline.json");
pub(super) const INTRO_DURATION: f32 = 134.159;
pub(super) const INTRO_TITLE_START: f32 = 129.54;
pub(super) const INTRO_FADE_SECONDS: f32 = 0.75;

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub(super) struct IntroShaderMaterial {
    #[uniform(0)]
    uniforms: IntroUniforms,
}

#[derive(ShaderType, Clone, Debug)]
struct IntroUniforms {
    resolution: Vec2,
    time: f32,
    scene: f32,
    audio: f32,
    pad: Vec3,
}

impl Material2d for IntroShaderMaterial {
    fn fragment_shader() -> ShaderRef {
        INTRO_SHADER_ASSET.into()
    }

    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Opaque
    }
}

#[derive(serde::Deserialize)]
pub(super) struct IntroCaptionCue {
    start: f32,
    end: f32,
    text: String,
}
#[derive(serde::Deserialize)]
pub(super) struct IntroActorEvent {
    start: f32,
    end: f32,
    name: String,
    index: Option<usize>,
}
#[derive(serde::Deserialize)]
pub(super) struct IntroTimelineData {
    captions: Vec<IntroCaptionCue>,
    events: Vec<IntroActorEvent>,
}
#[derive(Resource, Default)]
pub(super) struct IntroPlayback {
    elapsed: f32,
    started: bool,
    transitioning: bool,
    fade_elapsed: f32,
    captions: Vec<IntroCaptionCue>,
    events: Vec<IntroActorEvent>,
}
#[derive(Component)]
pub(super) struct IntroRoot;
#[derive(Component)]
pub(super) struct IntroMaterialInstance(Handle<IntroShaderMaterial>);
#[derive(Component)]
pub(super) struct IntroCaption;
#[derive(Component)]
pub(super) struct IntroTitle;
#[derive(Component)]
pub(super) struct IntroChapter;
#[derive(Component)]
pub(super) struct IntroLetterbox;
#[derive(Component)]
pub(super) struct IntroProgress;
#[derive(Component)]
pub(super) struct IntroFadeOverlay;
#[derive(Component)]
pub(super) struct IntroTrack;
#[derive(Component)]
pub(super) struct IntroAllan {
    idle: Handle<Image>,
}
#[derive(Component)]
pub(super) struct IntroAllanClone {
    phase: f32,
    scared: Handle<Image>,
}
#[derive(Component)]
pub(super) struct IntroEnemy {
    index: usize,
    group_x: f32,
    phase: f32,
}
#[derive(Component)]
pub(super) struct IntroMotor;
#[derive(Component)]
struct IntroSceneLayersSet;
fn isolate_intro_scene_layers(
    mut commands: Commands,
    scenes: Query<
        (Entity, &bevy::scene::SceneInstance),
        (With<IntroMotor>, Without<IntroSceneLayersSet>),
    >,
    spawner: Res<bevy::scene::SceneSpawner>,
) {
    for (root, instance) in &scenes {
        if !spawner.instance_is_ready(**instance) {
            continue;
        }
        for entity in spawner.iter_instance_entities(**instance) {
            commands.entity(entity).insert(RenderLayers::layer(1));
        }
        commands.entity(root).insert(IntroSceneLayersSet);
    }
}
pub(super) fn spawn_intro(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<IntroShaderMaterial>>,
    mut playback: ResMut<IntroPlayback>,
    assets: Res<AssetServer>,
) {
    let timeline: IntroTimelineData =
        serde_json::from_str(INTRO_TIMELINE_JSON).expect("valid intro timeline JSON");
    *playback = IntroPlayback {
        started: true,
        captions: timeline.captions,
        events: timeline.events,
        ..default()
    };
    commands.spawn((
        IntroRoot,
        IntroTrack,
        AudioPlayer::new(assets.load("shaders/Intro/Intro-Full.wav")),
        PlaybackSettings::ONCE.with_volume(Volume::Linear(1.)),
    ));
    let material = materials.add(IntroShaderMaterial {
        uniforms: IntroUniforms {
            resolution: Vec2::new(1280., 720.),
            time: 0.,
            scene: 0.,
            audio: 0.6,
            pad: Vec3::ZERO,
        },
    });
    let root = commands
        .spawn((
            IntroRoot,
            Name::new("AL67X intro scene"),
            Camera2d,
            Camera {
                order: 2,
                clear_color: ClearColorConfig::None,
                output_mode: bevy::camera::CameraOutputMode::Write {
                    blend_state: Some(bevy::render::render_resource::BlendState::ALPHA_BLENDING),
                    clear_color: ClearColorConfig::None,
                },
                ..default()
            },
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::FixedVertical {
                    viewport_height: 16.,
                },
                scale: 1.,
                ..OrthographicProjection::default_2d()
            }),
            RenderLayers::layer(1),
            Transform::default(),
            Visibility::Visible,
            InheritedVisibility::VISIBLE,
            ViewVisibility::default(),
        ))
        .id();
    commands.entity(root).with_children(|children| {
        children.spawn((
            Mesh2d(meshes.add(Rectangle::new(32., 16.))),
            MeshMaterial2d(material.clone()),
            IntroMaterialInstance(material),
            RenderLayers::layer(1),
        ));
    });

    commands.spawn((
        IntroRoot,
        Camera3d::default(),
        RenderLayers::layer(1),
        Camera {
            order: 4,
            clear_color: ClearColorConfig::None,
            output_mode: bevy::camera::CameraOutputMode::Write {
                blend_state: Some(bevy::render::render_resource::BlendState::ALPHA_BLENDING),
                clear_color: ClearColorConfig::None,
            },
            ..default()
        },
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: 16.,
            },
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_xyz(0., 0., 10.).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        IntroRoot,
        PointLight {
            intensity: 5000.,
            range: 30.,
            ..default()
        },
        RenderLayers::layer(1),
        Transform::from_xyz(2., 5., 7.),
    ));
    commands.spawn((
        IntroRoot,
        IntroMotor,
        SceneRoot(
            assets.load(
                GltfAssetLabel::Scene(0)
                    .from_asset("models/floor_props/Electric-motor0/Electric-motor0.glb"),
            ),
        ),
        RenderLayers::layer(1),
        Visibility::Hidden,
        Transform::from_xyz(3.5, 1.25, 0.).with_scale(Vec3::splat(2.8)),
    ));

    let idle = assets.load("sprites/allan/frames/player_idle0.webp");
    let scared = assets.load("sprites/allan/frames/player_cry.webp");
    commands.spawn((
        IntroRoot,
        Sprite::from_image(idle.clone()),
        IntroAllan { idle: idle.clone() },
        RenderLayers::layer(1),
        Transform::from_xyz(-5., 0.5, 2.).with_scale(Vec3::splat(0.004)),
    ));
    for index in 0..8 {
        commands.spawn((
            IntroRoot,
            Sprite::from_image(idle.clone()),
            IntroAllanClone {
                phase: std::f32::consts::TAU * index as f32 / 8.,
                scared: scared.clone(),
            },
            RenderLayers::layer(1),
            Visibility::Hidden,
            Transform::from_xyz(0., 0., 3.5).with_scale(Vec3::ZERO),
        ));
    }

    let portraits = [
        ("sprites/enemies/yes_king/yes_king01.webp", -6.),
        ("sprites/enemies/Dreamy_Bull/dreamy_bull01.webp", -2.),
        ("sprites/enemies/LoveandLightTV/LOveLIfeTv.webp", 2.),
        ("sprites/enemies/Big_Member/Big_Member.webp", 6.),
    ];
    for (index, (path, group_x)) in portraits.into_iter().enumerate() {
        commands.spawn((
            IntroRoot,
            Sprite::from_image(assets.load(path)),
            IntroEnemy {
                index,
                group_x,
                phase: index as f32 * 0.73,
            },
            RenderLayers::layer(1),
            Visibility::Hidden,
            Transform::from_xyz(group_x, 1.2, 4.5).with_scale(Vec3::ZERO),
        ));
    }

    let overlay = commands
        .spawn((
            IntroRoot,
            UiTargetCamera(root),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.),
                right: Val::Px(0.),
                bottom: Val::Px(0.),
                height: Val::Percent(34.),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::FlexEnd,
                align_items: AlignItems::Center,
                padding: UiRect::axes(Val::Percent(5.), Val::Percent(8.)),
                row_gap: Val::Px(18.),
                ..default()
            },
        ))
        .id();
    commands.entity(overlay).with_children(|children| {
        children.spawn((
            IntroChapter,
            Text::new("Chapter I · The Winding"),
            TextFont {
                font_size: 20.,
                ..default()
            },
            TextColor(Color::srgb(0.965, 0.718, 0.36)),
            TextLayout::new(Justify::Center, LineBreak::WordBoundary),
            Node {
                width: Val::Percent(100.),
                justify_content: JustifyContent::Center,
                ..default()
            },
        ));
        children.spawn((
            IntroCaption,
            Text::new(
                playback
                    .captions
                    .first()
                    .map(|cue| cue.text.clone())
                    .unwrap_or_default(),
            ),
            TextFont {
                font_size: 30.,
                ..default()
            },
            TextColor(Color::srgb(1., 0.906, 0.69)),
            TextLayout::new(Justify::Center, LineBreak::WordBoundary),
            Node {
                width: Val::Percent(100.),
                justify_content: JustifyContent::Center,
                ..default()
            },
        ));
    });

    commands.spawn((
        IntroRoot,
        UiTargetCamera(root),
        IntroLetterbox,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.),
            right: Val::Px(0.),
            top: Val::Px(0.),
            height: Val::Percent(5.),
            ..default()
        },
        BackgroundColor(Color::BLACK),
    ));
    commands.spawn((
        IntroRoot,
        UiTargetCamera(root),
        IntroLetterbox,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.),
            right: Val::Px(0.),
            bottom: Val::Px(0.),
            height: Val::Percent(5.),
            ..default()
        },
        BackgroundColor(Color::BLACK),
    ));

    let title = commands
        .spawn((
            IntroRoot,
            UiTargetCamera(root),
            IntroTitle,
            Visibility::Hidden,
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.),
                right: Val::Px(0.),
                top: Val::Px(0.),
                bottom: Val::Px(0.),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(8.),
                ..default()
            },
        ))
        .id();
    commands.entity(title).with_children(|children| {
        children.spawn((
            Text::new("AL 67 X"),
            TextFont {
                font_size: 126.,
                ..default()
            },
            TextColor(Color::srgb(1., 0.812, 0.447)),
            TextLayout::new(Justify::Center, LineBreak::WordBoundary),
        ));
        children.spawn((
            Text::new("SIMULATOR"),
            TextFont {
                font_size: 29.,
                ..default()
            },
            TextColor(Color::srgb(1., 0.906, 0.69)),
            TextLayout::new(Justify::Center, LineBreak::WordBoundary),
        ));
        children.spawn((
            Text::new("EXPANDED AND ENHANCED EDITION"),
            TextFont {
                font_size: 18.,
                ..default()
            },
            TextColor(Color::srgb(1., 0.906, 0.69)),
            TextLayout::new(Justify::Center, LineBreak::WordBoundary),
        ));
    });

    let skip_prompt = commands
        .spawn((
            IntroRoot,
            UiTargetCamera(root),
            GlobalZIndex(5),
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(18.),
                bottom: Val::Px(18.),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: Val::Px(10.),
                padding: UiRect::axes(Val::Px(12.), Val::Px(8.)),
                ..default()
            },
            BorderColor::all(Color::srgb(0.85, 0.66, 0.39)),
            BackgroundColor(Color::srgba(0.075, 0.047, 0.133, 0.9)),
        ))
        .id();
    commands.entity(skip_prompt).with_children(|children| {
        children.spawn((
            Text::new("TAP / CLICK TO SKIP"),
            TextFont {
                font_size: 16.,
                ..default()
            },
            TextColor(Color::srgb(1., 0.941, 0.8)),
        ));
    });

    commands.spawn((
        IntroRoot,
        UiTargetCamera(root),
        GlobalZIndex(5),
        IntroProgress,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.),
            bottom: Val::Px(0.),
            width: Val::Percent(0.),
            height: Val::Px(4.),
            ..default()
        },
        BackgroundColor(Color::srgb(1., 0.73, 0.376)),
    ));
    commands.spawn((
        IntroRoot,
        UiTargetCamera(root),
        GlobalZIndex(99),
        IntroFadeOverlay,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.),
            right: Val::Px(0.),
            top: Val::Px(0.),
            bottom: Val::Px(0.),
            ..default()
        },
        BackgroundColor(Color::srgba(0., 0., 0., 0.)),
    ));
}

pub(super) fn skip_intro_on_press(
    mouse: Res<ButtonInput<MouseButton>>,
    touches: Res<Touches>,
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    mut playback: ResMut<IntroPlayback>,
    track: Query<&AudioSink, With<IntroTrack>>,
) {
    let pressed = mouse.just_pressed(MouseButton::Left)
        || touches.iter_just_pressed().next().is_some()
        || keys.just_pressed(KeyCode::KeyX)
        || gamepads.iter().any(|gamepad| {
            gamepad.just_pressed(GamepadButton::West) || gamepad.just_pressed(GamepadButton::South)
        });
    if pressed && !playback.transitioning {
        playback.transitioning = true;
        for sink in &track {
            sink.pause();
        }
    }
}

pub(super) fn update_intro(
    time: Res<Time>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut playback: ResMut<IntroPlayback>,
    mut materials: ResMut<Assets<IntroShaderMaterial>>,
    instances: Query<&IntroMaterialInstance>,
    mut captions: Query<&mut Text, With<IntroCaption>>,
    mut caption_colors: Query<&mut TextColor, With<IntroCaption>>,
    mut chapters: Query<&mut Text, (With<IntroChapter>, Without<IntroCaption>)>,
    mut titles: Query<&mut Visibility, With<IntroTitle>>,
    mut progress_bars: Query<&mut Node, With<IntroProgress>>,
    mut fade_overlays: Query<&mut BackgroundColor, With<IntroFadeOverlay>>,
    sinks: Query<&AudioSink, With<IntroTrack>>,
) {
    if playback.started && !playback.transitioning {
        if let Some(sink) = sinks.iter().next() {
            playback.elapsed = if sink.empty() {
                INTRO_DURATION
            } else {
                sink.position().as_secs_f32()
            };
        } else {
            playback.elapsed = (playback.elapsed + time.delta_secs()).min(INTRO_DURATION);
        }
    }
    if playback.elapsed >= INTRO_DURATION {
        playback.transitioning = true;
    }
    if playback.transitioning {
        playback.fade_elapsed = (playback.fade_elapsed + time.delta_secs()).min(INTRO_FADE_SECONDS);
    }
    let fade_alpha = (playback.fade_elapsed / INTRO_FADE_SECONDS).clamp(0., 1.);
    for mut background in &mut fade_overlays {
        *background = BackgroundColor(Color::srgba(0., 0., 0., fade_alpha));
    }
    let elapsed = playback.elapsed;
    let scene = if elapsed < 24.94 {
        0.
    } else if elapsed < 44.20 {
        1.
    } else if elapsed < 88.48 {
        2.
    } else if elapsed < 104.54 {
        3.
    } else {
        4.
    };
    let (width, height) = windows
        .iter()
        .next()
        .map(|window| {
            (
                window.physical_width().max(1) as f32,
                window.physical_height().max(1) as f32,
            )
        })
        .unwrap_or((1280., 720.));
    let impact = playback
        .events
        .iter()
        .map(|event| (-(elapsed - event.start).abs() * 8.).exp())
        .fold(0f32, f32::max);
    for instance in &instances {
        if let Some(material) = materials.get_mut(&instance.0) {
            material.uniforms.resolution = Vec2::new(width, height);
            material.uniforms.time = elapsed;
            material.uniforms.scene = scene;
            material.uniforms.audio = impact;
        }
    }
    let show_title = elapsed >= INTRO_TITLE_START;
    let active_caption = playback
        .captions
        .iter()
        .find(|cue| elapsed >= cue.start && elapsed < cue.end);
    let caption = active_caption.map(|cue| cue.text.as_str()).unwrap_or("");
    let caption_alpha = active_caption
        .map(|cue| {
            ((elapsed - cue.start) / 0.16)
                .min((cue.end - elapsed) / 0.18)
                .clamp(0., 1.)
        })
        .unwrap_or(0.);
    let chapter = if show_title {
        ""
    } else if elapsed < 24.94 {
        "Chapter I · The Winding"
    } else if elapsed < 44.20 {
        "Chapter II · The Rift"
    } else if elapsed < 88.48 {
        "Chapter III · The Time Gooners"
    } else if elapsed < 104.54 {
        "Chapter IV · The Ambush"
    } else {
        "Chapter V · The Last Allan"
    };
    for mut text in &mut captions {
        text.0 = caption.to_owned();
    }
    for mut color in &mut caption_colors {
        *color = TextColor(Color::srgba(1., 0.906, 0.69, caption_alpha));
    }
    for mut text in &mut chapters {
        text.0 = chapter.to_owned();
    }
    for mut visibility in &mut titles {
        *visibility = if show_title {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }
    for mut node in &mut progress_bars {
        node.width = Val::Percent((100. * (elapsed / INTRO_DURATION).min(1.)).clamp(0., 100.));
    }
}

fn intro_event_active(
    events: &[IntroActorEvent],
    elapsed: f32,
    name: &str,
    index: Option<usize>,
) -> bool {
    events.iter().any(|event| {
        event.name == name && event.index == index && elapsed >= event.start && elapsed < event.end
    })
}

fn intro_focus_slot(events: &[IntroActorEvent], elapsed: f32) -> Option<usize> {
    events
        .iter()
        .find(|event| event.name == "gooner_focus" && elapsed >= event.start && elapsed < event.end)
        .and_then(|event| event.index)
}

pub(super) fn update_intro_actors(
    playback: Res<IntroPlayback>,
    mut allan: Query<
        (&mut Sprite, &mut Transform, &mut Visibility, &IntroAllan),
        (Without<IntroEnemy>, Without<IntroAllanClone>),
    >,
    mut clones: Query<
        (
            &mut Sprite,
            &mut Transform,
            &mut Visibility,
            &IntroAllanClone,
        ),
        (Without<IntroAllan>, Without<IntroEnemy>),
    >,
    mut enemies: Query<
        (&mut Sprite, &mut Transform, &mut Visibility, &IntroEnemy),
        (Without<IntroAllan>, Without<IntroAllanClone>),
    >,
    mut motors: Query<
        (&mut Transform, &mut Visibility),
        (
            With<IntroMotor>,
            Without<IntroAllan>,
            Without<IntroAllanClone>,
            Without<IntroEnemy>,
        ),
    >,
) {
    let elapsed = playback.elapsed;
    let title = elapsed >= INTRO_TITLE_START;
    let main_allan = intro_event_active(&playback.events, elapsed, "allan_main", None)
        || intro_event_active(&playback.events, elapsed, "allan_last", None)
        || intro_event_active(&playback.events, elapsed, "allan_dive", None);
    let last_allan = intro_event_active(&playback.events, elapsed, "allan_last", None);
    let diving = intro_event_active(&playback.events, elapsed, "allan_dive", None);

    for (mut sprite, mut transform, mut visibility, allan) in &mut allan {
        *visibility = if main_allan && !title {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if !main_allan || title {
            continue;
        }
        sprite.image = allan.idle.clone();
        let approach = playback
            .events
            .iter()
            .find(|event| event.name == "allan_main")
            .map(|event| ((elapsed - event.start) / 0.9).clamp(0., 1.));
        let approach = approach.unwrap_or(1.);
        let ease = approach * approach * (3. - 2. * approach);
        let rift_hit = (-((elapsed - 24.94) / 0.16).powi(2)).exp();
        let bob = (elapsed * 2.8).sin() * 0.08;
        let mut position = if last_allan || diving {
            Vec3::new(0., 0.65, 2.)
        } else {
            Vec3::new(
                -5. + ease * 2.1
                    + (elapsed * 0.7).sin() * 0.07
                    + (elapsed * 65.).sin() * rift_hit * 0.34,
                0.5 + bob + rift_hit * 0.2,
                2.,
            )
        };
        let mut scale = if last_allan || diving {
            0.0055
        } else {
            0.004 * (1. + 0.035 * (elapsed * 2.).sin() + rift_hit * 0.16)
        };
        let mut rotation = if last_allan || diving {
            0.
        } else {
            (elapsed * 1.1).sin() * 0.025 + (elapsed * 65.).sin() * rift_hit * 0.08
        };
        if diving {
            if let Some(event) = playback
                .events
                .iter()
                .find(|event| event.name == "allan_dive")
            {
                let progress =
                    ((elapsed - event.start) / (event.end - event.start).max(0.001)).clamp(0., 1.);
                position = Vec3::new(progress * 2.2, 0.65 - progress * 0.8, 2.);
                scale *= 1. - progress * 0.68;
                rotation = progress * 2.2;
            }
        }
        transform.translation = position;
        transform.scale = Vec3::splat(scale);
        transform.rotation = Quat::from_rotation_z(rotation);
    }

    let swarm = playback
        .events
        .iter()
        .find(|event| event.name == "allan_swarm" && elapsed >= event.start && elapsed < event.end);
    for (mut sprite, mut transform, mut visibility, allan) in &mut clones {
        *visibility = if swarm.is_some() && !title {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        let Some(event) = swarm.filter(|_| !title) else {
            continue;
        };
        let progress = (elapsed - event.start) / (event.end - event.start).max(0.001);
        let entrance = ((elapsed - event.start) / 0.35).clamp(0., 1.);
        let exit = ((event.end - elapsed) / 0.4).clamp(0., 1.);
        let fade = entrance.min(exit);
        let angle = elapsed * 1.15 + allan.phase;
        sprite.image = allan.scared.clone();
        sprite.color = Color::srgba(1., 1., 1., fade);
        let radius_x = 3.6 + (elapsed * 0.35 + allan.phase).sin() * 0.18;
        let radius_y = 2.35 + (elapsed * 0.42 + allan.phase).cos() * 0.16;
        transform.translation = Vec3::new(
            angle.cos() * radius_x + progress * 0.6 * allan.phase.cos(),
            1.2 + angle.sin() * radius_y,
            3.5,
        );
        transform.scale = Vec3::splat(0.0014 * fade * (1. + 0.08 * angle.sin()));
        transform.rotation = Quat::from_rotation_z(angle.sin() * 0.14);
    }

    let group_attack = intro_event_active(&playback.events, elapsed, "gooner_group", None);
    let focus = intro_focus_slot(&playback.events, elapsed);
    for (mut sprite, mut transform, mut visibility, enemy) in &mut enemies {
        let event = playback.events.iter().find(|event| {
            let is_current = if group_attack {
                event.name == "gooner_group"
            } else {
                focus == Some(enemy.index)
                    && event.name == "gooner_focus"
                    && event.index == Some(enemy.index)
            };
            is_current && elapsed >= event.start && elapsed < event.end
        });
        let visible = !title && event.is_some();
        *visibility = if visible {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        let Some(event) = event.filter(|_| !title) else {
            continue;
        };
        let enter = ((elapsed - event.start) / 0.55).clamp(0., 1.);
        let exit = ((event.end - elapsed) / 0.35).clamp(0., 1.);
        let group_progress =
            ((elapsed - event.start) / (event.end - event.start).max(0.001)).clamp(0., 1.);
        let ease = enter * enter * (3. - 2. * enter);
        let focus_scale = if enemy.index == 3 { 0.012 } else { 0.011 };
        let (target_x, scale) = if group_attack {
            (enemy.group_x, 0.0045)
        } else {
            (0., focus_scale)
        };
        let from_side = if enemy.index % 2 == 0 { -1. } else { 1. };
        let x = target_x + from_side * (1. - ease) * 4.8;
        let shake = if group_attack {
            (elapsed * 42. + enemy.phase).sin() * 0.24 * (1. - group_progress * 0.55)
        } else {
            0.
        };
        let pop = 1. + (enter * std::f32::consts::PI).sin() * 0.2;
        let pulse = 1. + 0.06 * (elapsed * 4. + enemy.phase).sin();
        sprite.color = Color::srgba(1., 1., 1., enter.min(exit));
        transform.translation = Vec3::new(
            x + shake,
            1.25 + from_side * (1. - ease) * 1.4 + (elapsed * 2.4 + enemy.phase).sin() * 0.08,
            4.5,
        );
        transform.scale = Vec3::splat(scale * enter * pop * pulse);
        transform.rotation = Quat::from_rotation_z(shake * 0.14);
    }

    for (mut transform, mut visibility) in &mut motors {
        let active = !title && intro_event_active(&playback.events, elapsed, "motor", None);
        *visibility = if active {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if active {
            let progress = ((elapsed - 7.94) / (21.22 - 7.94)).clamp(0., 1.);
            let winding = (elapsed * 2.2).sin();
            transform.translation.y = 1.25 + winding * 0.12 + progress * 0.22;
            transform.rotation = Quat::from_rotation_y(elapsed * 1.8 + winding * 0.08)
                * Quat::from_rotation_x(-0.24 + winding * 0.035);
            transform.scale = Vec3::splat(2.8 * (1. + progress * 0.12));
        }
    }
}

pub(super) fn finish_intro_transition(
    mut commands: Commands,
    playback: Res<IntroPlayback>,
    mut next_screen: ResMut<NextState<Screen>>,
    assets: Res<AssetServer>,
    mut save: ResMut<Save>,
    mut game: ResMut<Game>,
    ui: Query<Entity, With<Ui>>,
    world: Query<Entity, (With<World>, Without<ChildOf>)>,
    tracks: Query<(Entity, &MusicTrack)>,
) {
    if playback.transitioning && playback.fade_elapsed >= INTRO_FADE_SECONDS {
        despawn_entities(&mut commands, ui.iter());
        despawn_entities(&mut commands, world.iter());
        game.paused = false;
        super::set_music(&mut commands, &tracks, &assets, &save, "hub");
        spawn_hub(&mut commands, &assets, &mut save);
        next_screen.set(Screen::Hub);
    }
}

#[cfg(test)]
mod hub_navigation_tests {
    use super::hub_grid_target;

    #[test]
    fn hub_focus_moves_between_real_columns_and_wraps_within_each() {
        let cells = [
            (0, 0, 0),
            (1, 0, 1),
            (2, 0, 2),
            (3, 0, 3),
            (4, 0, 4),
            (5, 1, 0),
            (6, 1, 1),
            (7, 1, 2),
            (8, 1, 3),
        ];

        assert_eq!(hub_grid_target(0, 1, 0, &cells), Some(5));
        assert_eq!(hub_grid_target(3, 1, 0, &cells), Some(8));
        assert_eq!(hub_grid_target(6, 0, 1, &cells), Some(7));
        assert_eq!(hub_grid_target(7, 0, -1, &cells), Some(6));
        assert_eq!(hub_grid_target(4, 1, 0, &cells), Some(8));
    }

    #[test]
    fn hub_focus_uses_nearest_available_row_in_short_column() {
        let cells = [(0, 0, 0), (1, 0, 1), (2, 0, 2), (3, 1, 1)];

        assert_eq!(hub_grid_target(0, 1, 0, &cells), Some(3));
        assert_eq!(hub_grid_target(1, 1, 0, &cells), Some(3));
        assert_eq!(hub_grid_target(2, 1, 0, &cells), Some(3));
        assert_eq!(hub_grid_target(3, -1, 0, &cells), Some(1));
    }
}

#[cfg(test)]
mod intro_timing_tests {
    use super::{
        INTRO_TIMELINE_JSON, IntroPlayback, IntroTimelineData, intro_event_active,
        intro_focus_slot, skip_intro_on_press,
    };
    use bevy::{
        input::{
            ButtonState, InputPlugin,
            mouse::MouseButtonInput,
            touch::{TouchInput, TouchPhase},
        },
        prelude::*,
    };

    #[test]
    fn one_click_or_touch_requests_intro_transition() {
        for touch in [false, true] {
            let mut app = App::new();
            app.add_plugins(InputPlugin)
                .init_resource::<IntroPlayback>()
                .add_systems(Update, skip_intro_on_press);
            let window = app.world_mut().spawn_empty().id();
            app.update();
            assert!(!app.world().resource::<IntroPlayback>().transitioning);
            if touch {
                app.world_mut().write_message(TouchInput {
                    phase: TouchPhase::Started,
                    position: Vec2::new(120., 80.),
                    window,
                    force: None,
                    id: 1,
                });
            } else {
                app.world_mut().write_message(MouseButtonInput {
                    button: MouseButton::Left,
                    state: ButtonState::Pressed,
                    window,
                });
            }
            app.update();
            assert!(app.world().resource::<IntroPlayback>().transitioning);
        }
    }

    #[test]
    fn whisper_timeline_drives_captions_and_actor_events() {
        let timeline: IntroTimelineData = serde_json::from_str(INTRO_TIMELINE_JSON).unwrap();
        assert_eq!(timeline.captions.len(), 45);
        assert!(
            timeline
                .captions
                .iter()
                .all(|cue| cue.start >= 0. && cue.start < cue.end && !cue.text.is_empty())
        );
        assert!(
            timeline
                .events
                .iter()
                .all(|event| event.start >= 0. && event.start < event.end)
        );
        assert_eq!(intro_focus_slot(&timeline.events, 45.83), Some(0));
        assert_eq!(intro_focus_slot(&timeline.events, 54.43), Some(1));
        assert_eq!(intro_focus_slot(&timeline.events, 61.59), Some(2));
        assert_eq!(intro_focus_slot(&timeline.events, 70.35), Some(3));
        assert!(intro_event_active(
            &timeline.events,
            88.48,
            "gooner_group",
            None
        ));
        assert!(!intro_event_active(
            &timeline.events,
            88.47,
            "gooner_group",
            None
        ));
    }
}

pub(super) fn despawn_intro(
    mut commands: Commands,
    roots: Query<Entity, (With<IntroRoot>, Without<ChildOf>)>,
) {
    for entity in &roots {
        commands
            .entity(entity)
            .despawn_related::<Children>()
            .try_despawn();
    }
}
