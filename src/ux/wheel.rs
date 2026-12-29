use super::*;
use std::{
    f32::consts::{FRAC_PI_4, TAU},
    time::{SystemTime, UNIX_EPOCH},
};

const COOLDOWN: i64 = 12 * 60 * 60;
const SPIN_SECONDS: f32 = 3.2;
const PRIZES: [(&str, &str, i64, [u8; 3]); 6] = [
    ("25 Blobs", "blobs", 25, [27, 145, 160]),
    ("50 Blobs", "blobs", 50, [64, 110, 206]),
    ("Basic Housing", "basic_box", 1, [139, 72, 185]),
    ("100 Blobs", "blobs", 100, [195, 65, 108]),
    ("40 Blobs", "blobs", 40, [36, 151, 98]),
    ("Premium Housing", "premium_box", 1, [177, 107, 38]),
];
const SLICE: f32 = TAU / PRIZES.len() as f32;

#[derive(Component)]
pub(super) struct WheelCountdown;
#[derive(Component)]
struct WheelNotice(Timer);
#[derive(Component)]
struct WheelRotor;
#[derive(Component)]
struct WheelPrizeFace;
#[derive(Component)]
enum WheelFont {
    Prize,
    Panel(f32),
}
#[derive(Component)]
struct WheelPrizeIcon(&'static str);
#[derive(Component)]
enum WheelLayoutPart {
    Stage,
    Panel,
    Button,
}
#[derive(Component)]
struct WheelStatus;
#[derive(Component)]
struct WheelSpinLabel;
#[derive(Component)]
struct WheelCloseLabel;
#[derive(Component)]
enum WheelButton {
    Spin,
    Close,
}
#[derive(Component)]
struct RewardWheel {
    victory: bool,
    angle: f32,
    spin: Option<Spin>,
    prize: Option<usize>,
    prize_age: f32,
}
struct Spin {
    from: f32,
    to: f32,
    age: f32,
    prize: usize,
}

impl Spin {
    fn angle_at(&self, age: f32) -> f32 {
        if age >= SPIN_SECONDS {
            self.to.rem_euclid(TAU)
        } else {
            self.from + (self.to - self.from) * spin_ease(age / SPIN_SECONDS)
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn ready_at(save: &Save) -> i64 {
    save.num("/rewards/wheel/ready_at", 0)
}

fn bonuses(save: &Save) -> i64 {
    save.num("/rewards/wheel/victory_spins", 0).max(0)
}

pub(crate) fn grant_victory(save: &mut Save) {
    save.0["rewards"]["wheel"]["victory_spins"] =
        serde_json::json!(bonuses(save).saturating_add(1));
}

fn timer_text(seconds: i64) -> String {
    let seconds = seconds.max(0);
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        (seconds / 60) % 60,
        seconds % 60
    )
}

pub(super) fn countdown(save: &Save) -> String {
    let remaining = ready_at(save).saturating_sub(now());
    let timer = if remaining > 0 {
        timer_text(remaining)
    } else {
        "READY".into()
    };
    let bonus = bonuses(save);
    if bonus > 0 {
        format!("SPIN · {timer} +{bonus}")
    } else {
        format!("SPIN · {timer}")
    }
}

fn claim(save: &mut Save, at: i64, prefer_bonus: bool, index: usize) -> bool {
    let Some(&(_, key, amount, _)) = PRIZES.get(index) else {
        return false;
    };
    let bonus = bonuses(save);
    let timed_ready = ready_at(save) <= at;
    if bonus > 0 && (prefer_bonus || !timed_ready) {
        save.0["rewards"]["wheel"]["victory_spins"] = serde_json::json!(bonus - 1);
    } else if timed_ready && !prefer_bonus {
        save.0["rewards"]["wheel"]["ready_at"] = serde_json::json!(at.saturating_add(COOLDOWN));
    } else {
        return false;
    }
    if key == "blobs" {
        let balance = save.num("/economy/blobs", 0).max(0);
        save.0["economy"]["blobs"] = serde_json::json!(balance.saturating_add(amount));
    } else {
        let count = save.num(&format!("/economy/loot_boxes/{key}"), 0).max(0);
        save.0["economy"]["loot_boxes"][key] = serde_json::json!(count.saturating_add(amount));
    }
    true
}

fn end_angle(from: f32, index: usize) -> f32 {
    let target = -(index as f32) * SLICE;
    from + TAU * 5. + (target - from).rem_euclid(TAU)
}

fn sector_at(point: Vec2) -> f32 {
    (point.x.atan2(-point.y) + SLICE / 2.).rem_euclid(TAU) / SLICE
}

fn spin_ease(t: f32) -> f32 {
    1. - (1. - t).powi(4) * (1. + 4. * t)
}

pub(crate) fn configure(app: &mut App) {
    app.add_systems(
        Update,
        (
            update_hub,
            prepare_wheel_art,
            layout_wheel.after(apply_ui_scale).after(click),
            update_wheel.before(click).before(update_loot_cinematic),
        ),
    );
}

fn wheel_layout(width: f32, height: f32, scale: f32) -> (bool, f32) {
    let stacked = width < height * 1.25;
    let diameter = if stacked {
        (height - 176. * scale.max(1.)).min(width * 0.86)
    } else {
        (height * 0.86).min(width * 0.52)
    };
    (stacked, diameter.clamp(1., 480.))
}

fn layout_wheel(
    windows: Query<&Window, With<PrimaryWindow>>,
    scale: Res<UiScale>,
    mut roots: Query<&mut Node, With<RewardWheel>>,
    mut parts: Query<(&mut Node, &WheelLayoutPart), Without<RewardWheel>>,
    mut labels: Query<(&mut TextFont, &WheelFont)>,
) {
    let (Ok(mut root), Ok(window)) = (roots.single_mut(), windows.single()) else {
        return;
    };
    let scale = scale.0;
    let controls_scale = scale.max(0.8) / scale;
    let (stacked, diameter) = wheel_layout(window.width(), window.height(), scale);
    let stage_size = Val::Px(diameter / scale);
    let direction = if stacked {
        FlexDirection::Column
    } else {
        FlexDirection::Row
    };
    if root.flex_direction != direction {
        root.flex_direction = direction;
    }
    for (mut node, part) in &mut parts {
        match part {
            WheelLayoutPart::Stage if node.width != stage_size => {
                node.width = stage_size;
                node.height = stage_size;
            }
            WheelLayoutPart::Panel => {
                let width = Val::Px(300. * controls_scale);
                let max_width = Val::Percent(if stacked { 92. } else { 40. });
                if node.width != width {
                    node.width = width;
                }
                if node.max_width != max_width {
                    node.max_width = max_width;
                }
            }
            WheelLayoutPart::Button if node.height != Val::Px(44. / scale.min(1.)) => {
                node.height = Val::Px(44. / scale.min(1.));
            }
            _ => {}
        }
    }
    for (mut font, role) in &mut labels {
        let size = match role {
            WheelFont::Prize => (diameter * 0.049).min(22.) / scale,
            WheelFont::Panel(base) => base * controls_scale,
        };
        if font.font_size != size {
            font.font_size = size;
        }
    }
}

fn update_hub(
    mut c: Commands,
    time: Res<Time>,
    mut save: ResMut<Save>,
    mut labels: Query<&mut Text, With<WheelCountdown>>,
    mut notices: Query<(Entity, &mut WheelNotice)>,
    mut audio: ResMut<GameAudio>,
) {
    for (entity, mut notice) in &mut notices {
        if notice.0.tick(time.delta()).is_finished() || labels.is_empty() {
            c.entity(entity).try_despawn();
        }
    }
    if labels.is_empty() {
        return;
    }
    let value = countdown(&save);
    for mut label in &mut labels {
        if label.0 != value {
            label.0.clone_from(&value);
        }
    }
    let ready = ready_at(&save);
    if ready > 0 && now() >= ready && save.num("/rewards/wheel/notified_at", 0) != ready {
        save.0["rewards"]["wheel"]["notified_at"] = serde_json::json!(ready);
        save.persist();
        let toast = c
            .spawn((
                Ui,
                WheelNotice(Timer::from_seconds(5., TimerMode::Once)),
                GlobalZIndex(200),
                BackgroundColor(Color::srgb(0.15, 0.22, 0.34)),
                Node {
                    position_type: PositionType::Absolute,
                    top: Val::Percent(21.),
                    right: Val::Percent(5.),
                    padding: UiRect::axes(Val::Px(14.), Val::Px(10.)),
                    border_radius: BorderRadius::all(Val::Px(10.)),
                    ..default()
                },
            ))
            .id();
        txt(&mut c, toast, "Your free spin is ready!", 17.);
        play_sfx(&mut c, &mut audio, "ui_enter", time.elapsed_secs());
    }
}

fn prepare_wheel_art(
    assets: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    mut rotors: Query<&mut ImageNode, Added<WheelRotor>>,
    mut icons: Query<
        (&WheelPrizeIcon, &mut ImageNode),
        (Added<WheelPrizeIcon>, Without<WheelRotor>),
    >,
    mut cached: Local<Option<Handle<Image>>>,
) {
    for (icon, mut image) in &mut icons {
        image.image = assets.load(icon.0);
    }
    if rotors.is_empty() {
        return;
    }
    let wheel = cached.get_or_insert_with(|| {
        const SIZE: u32 = 512;
        let mut image = Image::new_fill(
            Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[0, 0, 0, 0],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        let data = image.data.as_mut().expect("wheel image pixels");
        let radius = SIZE as f32 / 2.;
        for y in 0..SIZE {
            for x in 0..SIZE {
                let v = (Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - Vec2::splat(radius)) / radius;
                let r = v.length();
                if r >= 1. {
                    continue;
                }
                let sector = sector_at(v);
                let [red, green, blue] = PRIZES[sector as usize % PRIZES.len()].3;
                let lamp = Vec2::new(r - 0.952, ((sector * 3.).fract() - 0.5) * SLICE / 3.);
                let rgb = if r > 0.985 {
                    [89, 51, 33]
                } else if lamp.length_squared() < 0.019_f32.powi(2) || r < 0.095 {
                    [255, 234, 164]
                } else if r > 0.921 || r < 0.118 {
                    [209, 151, 70]
                } else if r > 0.905 || r < 0.138 || (sector.fract() - 0.5).abs() > 0.482 {
                    [16, 22, 39]
                } else {
                    [red, green, blue].map(|channel| (channel as f32 * (0.74 + r * 0.29)) as u8)
                };
                let offset = ((y * SIZE + x) * 4) as usize;
                let alpha = ((1. - r) * radius).min(1.) * 255.;
                data[offset..offset + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], alpha as u8]);
            }
        }
        images.add(image)
    });
    for mut image in &mut rotors {
        image.image = wheel.clone();
    }
}

pub(super) fn spawn(c: &mut Commands, victory: bool) {
    let root = c
        .spawn((
            Ui,
            RewardWheel {
                victory,
                angle: 0.,
                spin: None,
                prize: None,
                prize_age: 0.,
            },
            BackgroundColor(Color::srgb(0.035, 0.055, 0.10)),
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                column_gap: Val::Px(20.),
                row_gap: Val::Px(20.),
                ..default()
            },
        ))
        .id();
    let stage = c
        .spawn((
            WheelLayoutPart::Stage,
            Node {
                width: Val::Px(300.),
                height: Val::Px(300.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    c.entity(root).add_child(stage);
    let rotor = c
        .spawn((
            WheelRotor,
            ImageNode::default(),
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                ..default()
            },
        ))
        .id();
    c.entity(stage).add_child(rotor);
    for (index, &(name, key, _, _)) in PRIZES.iter().enumerate() {
        let angle = index as f32 * SLICE;
        let wedge = c
            .spawn((
                WheelPrizeFace,
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Percent(32. + angle.sin() * 29.),
                    top: Val::Percent(35. - angle.cos() * 29.),
                    width: Val::Percent(36.),
                    height: Val::Percent(30.),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ))
            .id();
        c.entity(rotor).add_child(wedge);
        let art = match key {
            "basic_box" => "sprites/Motor-LootBox/Common/Motor-box0.webp",
            "premium_box" => "sprites/Motor-LootBox/Epic/Motor-box3.webp",
            _ => "UI/Currency/Blob.webp",
        };
        c.entity(wedge).with_child((
            WheelPrizeIcon(art),
            ImageNode {
                rect: (key != "blobs").then_some(Rect::new(0., 0., 407., 539.)),
                ..default()
            },
            Node {
                height: Val::Percent(34.),
                aspect_ratio: Some(0.76),
                ..default()
            },
        ));
        let label = txt(c, wedge, &name.replace(" Housing", "\nHousing"), 15.);
        c.entity(label).insert((
            WheelFont::Prize,
            Node {
                flex_shrink: 0.,
                ..default()
            },
            TextLayout::new(Justify::Center, LineBreak::NoWrap),
            bevy::ui::widget::TextShadow::default(),
        ));
    }
    // Clip the upper half of the diamond into a downward pointer independent of the rotor.
    let pointer = c
        .spawn((
            ZIndex(1),
            Node {
                position_type: PositionType::Absolute,
                top: Val::Percent(0.),
                left: Val::Percent(43.),
                width: Val::Percent(14.),
                height: Val::Percent(9.),
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id();
    c.entity(stage).add_child(pointer);
    c.entity(pointer).with_child((
        BackgroundColor(Color::srgb(1., 0.90, 0.62)),
        BorderColor::all(Color::srgb(0.44, 0.22, 0.13)),
        UiTransform::from_rotation(Rot2::radians(FRAC_PI_4)),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(-55.),
            left: Val::Percent(14.65),
            width: Val::Percent(70.7),
            aspect_ratio: Some(1.),
            border: UiRect::all(Val::Px(2.)),
            ..default()
        },
    ));
    let panel = c
        .spawn((
            WheelLayoutPart::Panel,
            Node {
                width: Val::Px(300.),
                max_width: Val::Percent(40.),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                row_gap: Val::Px(10.),
                ..default()
            },
        ))
        .id();
    c.entity(root).add_child(panel);
    let subtitle = txt(
        c,
        panel,
        if victory {
            "LEVEL CLEAR · BONUS SPIN"
        } else {
            "FREE SPIN EVERY 12H"
        },
        13.,
    );
    c.entity(subtitle).insert((
        WheelFont::Panel(13.),
        TextLayout::new_with_justify(Justify::Center),
        TextColor(Color::srgb(0.69, 0.77, 0.91)),
    ));
    let title = txt(c, panel, "REWARD WHEEL", 29.);
    c.entity(title).insert((
        WheelFont::Panel(29.),
        TextLayout::new_with_justify(Justify::Center),
    ));
    let status = txt(c, panel, " ", 17.);
    c.entity(status).insert((
        WheelStatus,
        WheelFont::Panel(17.),
        Node {
            min_height: Val::Px(24.),
            ..default()
        },
        TextLayout::new_with_justify(Justify::Center),
        TextColor(Color::srgb(1., 0.82, 0.40)),
    ));
    let footer = c
        .spawn(Node {
            width: Val::Percent(100.),
            column_gap: Val::Px(8.),
            ..default()
        })
        .id();
    c.entity(panel).add_child(footer);
    for (kind, label, tint) in [
        (WheelButton::Spin, "SPIN", Color::srgb(1., 0.76, 0.27)),
        (
            WheelButton::Close,
            if victory { "RESULTS" } else { "BACK" },
            Color::srgb(0.52, 0.68, 0.86),
        ),
    ] {
        let is_spin = matches!(kind, WheelButton::Spin);
        let button = c
            .spawn((
                kind,
                Button,
                WheelLayoutPart::Button,
                BackgroundColor(tint),
                Node {
                    flex_basis: Val::Px(0.),
                    flex_grow: 1.,
                    min_width: Val::Px(0.),
                    height: Val::Px(44.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    border_radius: BorderRadius::all(Val::Px(12.)),
                    ..default()
                },
            ))
            .id();
        let label = txt(c, button, label, 16.);
        c.entity(label).insert((
            WheelFont::Panel(16.),
            TextColor(Color::srgb(0.05, 0.09, 0.17)),
        ));
        if is_spin {
            c.entity(label).insert(WheelSpinLabel);
        } else {
            c.entity(label).insert(WheelCloseLabel);
        }
        c.entity(footer).add_child(button);
    }
}

fn update_wheel(
    mut c: Commands,
    time: Res<Time>,
    a: Res<AssetServer>,
    mut save: ResMut<Save>,
    mut game: ResMut<Game>,
    mut audio: ResMut<GameAudio>,
    keys: Res<ButtonInput<KeyCode>>,
    pads: Query<&Gamepad>,
    mut roots: Query<(Entity, &mut RewardWheel)>,
    mut rotation: Query<
        (&mut UiTransform, Has<WheelRotor>),
        Or<(With<WheelRotor>, With<WheelPrizeFace>)>,
    >,
    buttons: Query<(&WheelButton, &Interaction), Changed<Interaction>>,
    mut labels: Query<
        (&mut Text, Has<WheelSpinLabel>, Has<WheelCloseLabel>),
        Or<(
            With<WheelStatus>,
            With<WheelSpinLabel>,
            With<WheelCloseLabel>,
        )>,
    >,
) {
    let Ok((root, mut wheel)) = roots.single_mut() else {
        return;
    };
    let dt = time.delta_secs();
    let at = now();
    let mut spin_pressed = keys.just_pressed(KeyCode::Enter)
        || keys.just_pressed(KeyCode::Space)
        || pads
            .iter()
            .any(|pad| pad.just_pressed(GamepadButton::South));
    let mut close_pressed = keys.just_pressed(KeyCode::Escape)
        || pads.iter().any(|pad| pad.just_pressed(GamepadButton::East));
    for (button, interaction) in &buttons {
        if *interaction != Interaction::Pressed {
            continue;
        }
        match button {
            WheelButton::Spin => spin_pressed = true,
            WheelButton::Close => close_pressed = true,
        }
    }
    if let Some(mut spin) = wheel.spin.take() {
        spin.age += dt;
        wheel.angle = spin.angle_at(spin.age);
        // Counter-rotate prize faces around their own centers while they orbit the hub.
        let turn = Rot2::radians(wheel.angle);
        for (mut transform, is_rotor) in &mut rotation {
            transform.rotation = if is_rotor { turn } else { turn.inverse() };
        }
        if spin.age >= SPIN_SECONDS {
            wheel.prize = Some(spin.prize);
            wheel.prize_age = 0.;
            play_sfx(&mut c, &mut audio, "level_up", time.elapsed_secs());
        } else {
            wheel.spin = Some(spin);
        }
    } else if close_pressed {
        c.entity(root).despawn();
        if wheel.victory {
            spawn_results(&mut c, &a, &game, &save, game.result_previous_total);
        } else {
            spawn_hub(&mut c, &a, &mut save);
        }
        return;
    } else if spin_pressed {
        let index = rand::rng().random_range(0..PRIZES.len());
        if claim(&mut save, at, wheel.victory, index) {
            save.persist();
            if wheel.victory {
                game.result_blobs_gained = save
                    .num("/economy/blobs", game.result_previous_total)
                    .saturating_sub(game.result_previous_total);
            }
            wheel.prize = None;
            wheel.spin = Some(Spin {
                from: wheel.angle,
                to: end_angle(wheel.angle, index),
                age: 0.,
                prize: index,
            });
            play_sfx(&mut c, &mut audio, "ui_confirm", time.elapsed_secs());
        }
    }
    let available = bonuses(&save) > 0 || (!wheel.victory && ready_at(&save) <= at);
    let status = if wheel.spin.is_some() {
        "Spinning…".to_string()
    } else if let Some(index) = wheel.prize {
        wheel.prize_age += dt;
        let (name, key, value, _) = PRIZES[index];
        if key == "blobs" {
            format!(
                "YOU WON  ·  +{} BLOBS",
                count_up(0, value, wheel.prize_age / 0.72)
            )
        } else {
            format!("YOU WON  ·  {name}")
        }
    } else if bonuses(&save) > 0 {
        format!("{} bonus spin(s) ready", bonuses(&save))
    } else if available {
        "Your free spin is ready".into()
    } else if wheel.victory {
        "Bonus spin used".into()
    } else {
        format!(
            "Next free spin in {}",
            timer_text(ready_at(&save).saturating_sub(at))
        )
    };
    for (mut text, spin_label, close_label) in &mut labels {
        let next = if spin_label {
            if wheel.spin.is_some() {
                "SPINNING"
            } else if available {
                "SPIN"
            } else {
                "NO SPIN"
            }
        } else if close_label {
            if wheel.spin.is_some() {
                "WAIT"
            } else if wheel.victory {
                "RESULTS"
            } else {
                "BACK"
            }
        } else {
            &status
        };
        if text.0 != next {
            text.0 = next.to_owned();
        }
    }
}

pub(crate) fn self_check() {
    let mut save = Save(serde_json::json!({"economy":{"blobs":100}}));
    let at = 500_000;
    assert!(claim(&mut save, at, false, 0));
    let deadline = at + COOLDOWN;
    assert_eq!(ready_at(&save), deadline);
    assert!(!claim(&mut save, deadline - 1, false, 1));
    grant_victory(&mut save);
    assert!(claim(&mut save, deadline - 1, true, 2));
    assert!(!claim(&mut save, deadline - 1, true, 2));
    assert_eq!(ready_at(&save), deadline);
    assert_eq!(save.num("/economy/loot_boxes/basic_box", 0), 1);
    assert_eq!(save.num("/economy/blobs", 0), 125);
    let encoded = serde_json::to_string(&save.0).unwrap();
    let mut restored = Save(serde_json::from_str(&encoded).unwrap());
    assert!(claim(&mut restored, deadline, false, 5));
    assert_eq!(ready_at(&restored), deadline + COOLDOWN);
    assert_eq!(restored.num("/economy/loot_boxes/premium_box", 0), 1);
    grant_victory(&mut restored);
    let ready = ready_at(&restored);
    assert!(claim(&mut restored, ready, true, 3));
    assert_eq!(ready_at(&restored), ready);
    assert!(!claim(&mut restored, ready, true, 3));
    grant_victory(&mut restored);
    assert!(claim(&mut restored, ready, false, 4));
    assert_eq!(bonuses(&restored), 1);
    assert!(claim(&mut restored, ready, false, 1));
    assert_eq!(bonuses(&restored), 0);
    assert_eq!(ready_at(&restored), ready + COOLDOWN);
    assert_eq!(restored.num("/economy/blobs", 0), 315);

    for from in [0., 0.53, TAU - 0.001] {
        for index in 0..PRIZES.len() {
            let spin = Spin {
                from,
                to: end_angle(from, index),
                age: 0.,
                prize: index,
            };
            assert_eq!(spin.angle_at(0.), from);
            assert!(spin.angle_at(SPIN_SECONDS * 0.5) - from > 3. * TAU);
            let stop = Rot2::radians(spin.angle_at(SPIN_SECONDS));
            let sector = sector_at(stop.inverse() * Vec2::NEG_Y);
            assert!((sector - (index as f32 + 0.5)).abs() < 0.001);
        }
    }
    let (stacked, diameter) = wheel_layout(844., 390., 1.);
    assert!(!stacked && diameter >= 320. && diameter < 390.);
    let (stacked, diameter) = wheel_layout(390., 844., 0.46);
    assert!(stacked && diameter >= 320. && diameter < 390.);
    let (stacked, diameter) = wheel_layout(600., 600., 1.);
    assert!(stacked && diameter + 176. <= 600.);
    assert_eq!(spin_ease(0.), 0.);
    assert!(spin_ease(0.02) < 0.01, "wheel should accelerate from rest");
    assert!(spin_ease(0.99) > 0.999);
    assert_eq!(spin_ease(1.), 1.);
    assert_eq!(count_up(0, 125, 0.), 0);
    assert!((1..125).contains(&count_up(0, 125, 0.5)));
    assert_eq!(count_up(0, 125, 1.), 125);
    println!(
        "wheel check passed: 12-hour boundary and save reload, timed/bonus priority, all six animated stops, compact layouts"
    );
}
