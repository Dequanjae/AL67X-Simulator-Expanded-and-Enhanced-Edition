use super::*;
use bevy::{
    input::touch::Touches,
    ui::{ComputedNode, UiGlobalTransform},
};

#[derive(Component)]
pub(crate) struct CoverViewport;
#[derive(Component)]
pub(crate) struct CoverStrip(f32);
#[derive(Component)]
pub(crate) struct DeckStep(bool);

fn panel(c: &mut Commands, parent: Entity, node: Node) -> Entity {
    let e = c
        .spawn((
            node,
            BackgroundColor(Color::srgba(0.025, 0.055, 0.14, 0.95)),
        ))
        .id();
    c.entity(parent).add_child(e);
    e
}

fn stat_row(c: &mut Commands, p: Entity, name: &str, base: f32, total: f32, precision: usize) {
    let row = c
        .spawn(Node {
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            column_gap: Val::Px(5.),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    c.entity(p).add_child(row);
    txt(c, row, name, 14.);
    let delta = total - base;
    let changed = delta.abs() >= 0.00001;
    let text = if changed {
        format!("{total:.precision$} ({delta:+.precision$})")
    } else {
        format!("{total:.precision$}")
    };
    let color = if delta < 0. {
        hex("#FFB0A0")
    } else if changed {
        hex("#A6F8C6")
    } else {
        Color::WHITE
    };
    let label = txt(c, row, &text, 14.);
    c.entity(label)
        .insert((TextColor(color), TextLayout::new_with_no_wrap()));
}

pub(super) fn spawn_deck(c: &mut Commands, a: &AssetServer, save: &Save, deck: &mut DeckUi) {
    let cards = card::card_catalog();
    let equipped = save
        .0
        .pointer("/cards/equipped")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let selected = cards
        .iter()
        .position(|c| c["id"].as_str() == deck.selected.as_deref())
        .or_else(|| cards.iter().position(|c| card::card_is_unlocked(save, c)))
        .unwrap_or(0);
    deck.selected = cards
        .get(selected)
        .and_then(|c| c["id"].as_str())
        .map(str::to_owned);
    let root = c
        .spawn((
            Ui,
            Name::new("CoverFlow Loadout"),
            ImageNode::new(a.load("UI/Hub/arena.webp")),
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                flex_direction: FlexDirection::Column,
                padding: UiRect::axes(Val::Px(20.), Val::Px(12.)),
                row_gap: Val::Px(7.),
                ..default()
            },
        ))
        .id();
    let label = txt(c, root, "LOADOUT", 23.);
    c.entity(label).insert(TextFont {
        font_size: 23.,
        weight: bevy::text::FontWeight::BOLD,
        ..default()
    });
    let body = c
        .spawn(Node {
            flex_grow: 1.,
            min_height: Val::Px(0.),
            column_gap: Val::Px(10.),
            ..default()
        })
        .id();
    c.entity(root).add_child(body);
    let collection = panel(
        c,
        body,
        Node {
            width: Val::Percent(37.),
            min_width: Val::Px(0.),
            padding: UiRect::all(Val::Px(8.)),
            flex_direction: FlexDirection::Column,
            border_radius: BorderRadius::all(Val::Px(11.)),
            ..default()
        },
    );
    let viewport = c
        .spawn((
            CoverViewport,
            Node {
                width: Val::Percent(100.),
                height: Val::Px(151.),
                overflow: Overflow::clip(),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    c.entity(collection).add_child(viewport);
    let pivot = c
        .spawn((
            rpg_card::CardFlip(if deck.details { 1. } else { 0. }),
            UiTransform::default(),
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                ..default()
            },
        ))
        .id();
    c.entity(viewport).add_child(pivot);
    let slide = std::mem::take(&mut deck.slide);
    let strip = c
        .spawn((
            CoverStrip(slide),
            rpg_card::CardSide(false),
            if deck.details {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            },
            UiTransform::from_translation(Val2::px(slide, 0.)),
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                ..default()
            },
        ))
        .id();
    c.entity(pivot).add_child(strip);
    for offset in [-2_i32, 2, -1, 1, 0] {
        let Some(index) = selected
            .checked_add_signed(offset as isize)
            .filter(|i| *i < cards.len())
        else {
            continue;
        };
        let def = &cards[index];
        let center = offset == 0;
        let distance = offset.abs() as f32;
        let x = offset.signum() as f32
            * match offset.abs() {
                2 => 126.,
                1 => 78.,
                _ => 0.,
            };
        let mut image = card_frame(a, def["rarity"].as_str().unwrap_or("common"));
        image.color = if center {
            Color::WHITE
        } else if distance == 1. {
            hex("#8B9CBE")
        } else {
            hex("#53678D")
        };
        let cover = c
            .spawn((
                image,
                UiTransform {
                    translation: Val2::px(x - 51., 0.),
                    rotation: Rot2::radians(offset.signum() as f32 * -0.10),
                    scale: Vec2::new(1. - distance * 0.24, 1. - distance * 0.13),
                },
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Percent(50.),
                    top: Val::Px(4.),
                    width: Val::Px(102.),
                    height: Val::Px(143.),
                    align_items: AlignItems::Center,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ))
            .id();
        c.entity(strip).add_child(cover);
        card_face(c, a, cover, def, true);
    }
    if let Some(def) = cards.get(selected) {
        rpg_card::detail_face(c, pivot, def, deck.details);
    }

    let toolbar = c
        .spawn(Node {
            width: Val::Percent(100.),
            height: Val::Px(42.),
            flex_shrink: 0.,
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            column_gap: Val::Px(5.),
            ..default()
        })
        .id();
    c.entity(collection).add_child(toolbar);
    for (forward, label, index) in [
        (false, "<", selected.checked_sub(1)),
        (true, ">", Some(selected + 1).filter(|i| *i < cards.len())),
    ] {
        if forward {
            if let Some(def) = cards.get(selected) {
                let unlocked = card::card_is_unlocked(save, def);
                let active = equipped.iter().any(|id| id == &def["id"]);
                if unlocked && (active || equipped.len() < 6) {
                    deck_button(
                        c,
                        toolbar,
                        if active { "UNEQUIP" } else { "EQUIP" },
                        Action::ToggleDeckCard(selected),
                        88.,
                        39.,
                        15.,
                    );
                } else {
                    txt(
                        c,
                        toolbar,
                        if unlocked { "DECK FULL" } else { "LOCKED" },
                        15.,
                    );
                }
                deck_button(c, toolbar, "FLIP", Action::FlipDeckCard, 59., 39., 13.);
            }
        }
        if let Some(index) = index {
            let button = deck_button(
                c,
                toolbar,
                label,
                Action::SelectDeckCard(index),
                46.,
                39.,
                19.,
            );
            c.entity(button).insert(DeckStep(forward));
        } else {
            c.entity(toolbar).with_child(Node {
                width: Val::Px(46.),
                ..default()
            });
        }
    }
    if let Some(def) = cards.get(selected) {
        let info = c
            .spawn((
                CardCollectionScroll::default(),
                Node {
                    flex_grow: 1.,
                    min_height: Val::Px(0.),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    row_gap: Val::Px(3.),
                    ..default()
                },
            ))
            .id();
        c.entity(collection).add_child(info);
        let indicator = format!("{} / {}   ·   SWIPE TO BROWSE", selected + 1, cards.len());
        let label = txt(c, info, &indicator, 11.);
        c.entity(label).insert(TextColor(hex("#9DC4FF")));
        rpg_card::xp_bar(c, info, def, save);
        if card::card_is_unlocked(save, def) {
            let config = json("data/balance/card_upgrades.json");
            for (i, kind) in card::card_upgrade_types(def, &config).iter().enumerate() {
                let level = save
                    .num(
                        &format!(
                            "/cards/owned/{}/upgrades/{kind}",
                            def["id"].as_str().unwrap_or("")
                        ),
                        0,
                    )
                    .max(0);
                let cfg = &config["upgrade_types"][kind];
                let label = format!(
                    "{} LV {} · {} BLOBS",
                    cfg["name"].as_str().unwrap_or(kind),
                    level,
                    card::card_upgrade_cost(cfg, level)
                );
                deck_button(
                    c,
                    info,
                    &label,
                    Action::BuyCardUpgrade(selected, i),
                    245.,
                    31.,
                    11.,
                );
            }
        }
    }
    let hero = c
        .spawn(Node {
            flex_grow: 1.,
            min_width: Val::Px(0.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::End,
            padding: UiRect::bottom(Val::Px(26.)),
            ..default()
        })
        .id();
    c.entity(body).add_child(hero);
    c.entity(hero).with_child((
        ImageNode::new(a.load("UI/Hub/ground-shadow.webp")),
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(18.),
            width: Val::Percent(91.),
            height: Val::Px(24.),
            ..default()
        },
    ));
    let skin = save
        .0
        .pointer("/allans/equipped")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("player1");
    c.entity(hero).with_child((
        HubWalker { elapsed: 0. },
        ImageNode {
            rect: Some(allan_frame_rect(0)),
            ..ImageNode::new(a.load(format!("sprites/allan/{skin}.webp")))
        },
        Node {
            height: Val::Percent(74.),
            max_height: Val::Percent(81.),
            max_width: Val::Px(160.),
            aspect_ratio: Some(879. / 1185.),
            ..default()
        },
    ));

    let stats = panel(
        c,
        body,
        Node {
            width: Val::Percent(37.),
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(Val::Px(10.)),
            row_gap: Val::Px(3.),
            border_radius: BorderRadius::all(Val::Px(11.)),
            overflow: Overflow::scroll_y(),
            ..default()
        },
    );
    c.entity(stats).insert(CardCollectionScroll::default());
    txt(c, stats, "ALLAN'S STATS", 18.);
    let subtitle = if equipped.is_empty() {
        "BASE · NO CARDS".to_owned()
    } else {
        format!("{} / 6 EQUIPPED · CHANGE VS BASE", equipped.len())
    };
    let label = txt(c, stats, &subtitle, 11.);
    c.entity(label).insert(TextColor(hex("#9DC4FF")));
    let mut base = Game::default();
    let mut total = Game::default();
    let config = json("data/balance/run_curves.json");
    apply_base_player_stats(&mut base, &config);
    apply_base_player_stats(&mut total, &config);
    card::apply_loadout(&mut total, save);
    for (name, before, after, precision) in [
        (
            "Damage",
            base.damage,
            total.damage * total.damage_mult * total.projectile_damage_mult,
            1,
        ),
        (
            "Move speed",
            base.move_speed,
            total.move_speed * total.speed_mult,
            1,
        ),
        ("Hearts", base.max_hearts as f32, total.max_hearts as f32, 0),
        (
            "Shots/sec",
            1. / base.fire_interval,
            1. / total.fire_interval,
            2,
        ),
        (
            "Projectiles",
            base.projectile_count as f32,
            total.projectile_count as f32,
            0,
        ),
        ("Target range", base.attack_range, total.attack_range, 1),
        (
            "Shot speed",
            base.projectile_speed,
            total.projectile_speed * total.projectile_speed_mult,
            1,
        ),
        ("Shield", base.shield as f32, total.shield as f32, 0),
    ] {
        stat_row(c, stats, name, before, after, precision);
    }
    if !equipped.is_empty() {
        let names = cards
            .iter()
            .filter(|def| equipped.contains(&def["id"]))
            .filter_map(|def| def["name"].as_str())
            .collect::<Vec<_>>()
            .join(" / ");
        let label = txt(c, stats, &names, 11.);
        c.entity(label).insert(TextColor(hex("#A6F8C6")));
    }
    let footer = c
        .spawn(Node {
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            height: Val::Px(40.),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    c.entity(root).add_child(footer);
    deck_button(c, footer, "BACK", Action::BackHub, 110., 39., 14.);
    txt(c, footer, &deck.message, 13.);
    let day = save.num("/progress/highest_level_unlocked", 1).max(1);
    deck_button(
        c,
        footer,
        &format!("PLAY DAY {day}"),
        Action::Play,
        145.,
        40.,
        16.,
    );
}

pub(crate) fn coverflow_input(
    time: Res<Time>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mouse: Res<ButtonInput<MouseButton>>,
    touches: Res<Touches>,
    viewport: Query<(&ComputedNode, &UiGlobalTransform), With<CoverViewport>>,
    mut strip: Query<(&mut CoverStrip, &mut UiTransform)>,
    mut arrows: Query<(&DeckStep, &mut Interaction)>,
    mut drag: Local<Option<(Option<u64>, Vec2)>>,
) {
    let (Ok(window), Ok((node, world)), Ok((mut strip, mut transform))) =
        (windows.single(), viewport.single(), strip.single_mut())
    else {
        *drag = None;
        return;
    };
    let inside = |pos: Vec2| node.contains_point(*world, pos * window.scale_factor());
    if drag.is_none() {
        if let Some(touch) = touches.iter_just_pressed().find(|t| inside(t.position())) {
            *drag = Some((Some(touch.id()), touch.position()));
        } else if mouse.just_pressed(MouseButton::Left) {
            if let Some(pos) = window.cursor_position().filter(|pos| inside(*pos)) {
                *drag = Some((None, pos));
            }
        }
    }
    let mut target = 0.;
    if let Some((id, start)) = *drag {
        let (end, released, active) = if let Some(id) = id {
            let released = touches.get_released(id);
            let active = touches.get_pressed(id);
            (
                released.or(active).map(|touch| touch.position()),
                released.is_some(),
                active.is_some(),
            )
        } else {
            (
                window.cursor_position(),
                mouse.just_released(MouseButton::Left),
                mouse.pressed(MouseButton::Left),
            )
        };
        if let Some(end) = end {
            let delta = end - start;
            if released && delta.x.abs() > 26. && delta.x.abs() > delta.y.abs() {
                if let Some((_, mut interaction)) =
                    arrows.iter_mut().find(|(step, _)| step.0 == (delta.x < 0.))
                {
                    *interaction = Interaction::Pressed;
                }
            } else if active {
                target = (delta.x * 0.55).clamp(-65., 65.);
            }
        }
        if released || !active {
            *drag = None;
        }
    }
    strip.0 += (target - strip.0) * (1. - (-time.delta_secs() * 18.).exp());
    transform.translation = Val2::px(strip.0, 0.);
}
