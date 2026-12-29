use super::*;

#[derive(Component)]
pub(crate) struct CardFlip(pub(crate) f32);
#[derive(Component)]
pub(crate) struct CardSide(pub(crate) bool);

pub(crate) fn animate_card_flip(
    time: Res<Time>,
    deck: Res<DeckUi>,
    mut pivot: Query<(&mut CardFlip, &mut UiTransform)>,
    mut sides: Query<(&CardSide, &mut Visibility)>,
) {
    let Ok((mut flip, mut transform)) = pivot.single_mut() else {
        return;
    };
    let target = if deck.details { 1. } else { 0. };
    if flip.0 == target {
        return;
    }
    let speed = time.delta_secs() * 4.5;
    flip.0 += (target - flip.0).clamp(-speed, speed);
    transform.scale.x = (flip.0 * std::f32::consts::PI).cos().abs().max(0.035);
    for (side, mut visible) in &mut sides {
        let visibility = if side.0 == (flip.0 >= 0.5) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visible != visibility {
            *visible = visibility;
        }
    }
}

// Values are the card's authored effects, not hypothetical equipped totals.
pub(super) fn stat_line(effect: &serde_json::Value) -> Option<String> {
    let kind = effect["type"].as_str()?;
    let value = effect["value"].as_f64()?;
    let (label, amount, unit) = match kind {
        "projectile_add" => ("Projectiles", value, ""),
        "projectile_bounce_add" => ("Bounces", value, ""),
        "projectile_split_add" => ("Split shots", value, ""),
        "projectile_crit_chance_add" => ("Critical chance", value * 100., "%"),
        "projectile_stun_chance_add" => ("Stun chance", value * 100., "%"),
        "projectile_stun_duration_add" => ("Stun duration", value, " s"),
        "projectile_crit_damage_mult" => ("Critical damage", (value - 1.) * 100., "%"),
        "projectile_damage_mult" => ("Projectile damage", (value - 1.) * 100., "%"),
        "projectile_range_mult" => ("Projectile travel", (value - 1.) * 100., "%"),
        "projectile_speed_mult" => ("Projectile speed", (value - 1.) * 100., "%"),
        "stunned_damage_mult" => ("Damage vs stunned", (value - 1.) * 100., "%"),
        "shawarma_pickup_range_mult" => ("Pickup radius", (value - 1.) * 100., "%"),
        "shawarma_pickup_speed_mult" => ("Pickup speed", (value - 1.) * 100., "%"),
        "shawarma_spawn_rate_mult" => ("Shawarma spawn rate", (value - 1.) * 100., "%"),
        "speed_mult" => ("Move speed", (value - 1.) * 100., "%"),
        "blob_spit_chance_add" => ("Blob spit chance", value * 100., "%"),
        "orbital_add" => ("Orbitals", value, ""),
        "buritto_blast_add" => ("Burrito projectiles", value, ""),
        "return_shots_enable" => return Some("Rounds return to Allan".into()),
        "induction_enable" => return Some("Unlocks Induction Burst".into()),
        "arc_coil_enable" => return Some("Chains lightning between enemies".into()),
        "flywheel_mine_enable" => return Some("Drops proximity mines while moving".into()),
        "slick_speed_add" => ("Speed on goo", value * 100., "%"),
        "running_damage_add" => ("Damage while moving", value * 100., "%"),
        "projectile_scale_mult" => ("Shot size", (value - 1.) * 100., "%"),
        "goon_blast_add" => return Some("Unlocks Goon Blast".into()),
        "swag_trail_add" => return Some("Unlocks Swag Trail".into()),
        "stun_spread_enable" => return Some("Enables stun spread".into()),
        _ => return None,
    };
    let number = if (amount - amount.round()).abs() < 0.001 {
        format!("{amount:+.0}")
    } else {
        format!("{amount:+.1}")
    };
    Some(format!("{number}{unit} {label}"))
}

pub(super) fn detail_face(c: &mut Commands, pivot: Entity, def: &serde_json::Value, back: bool) {
    let (_, tint) = rarity_style(def["rarity"].as_str().unwrap_or("common"));
    let root = c
        .spawn((
            CardSide(true),
            if back {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            },
            BackgroundColor(hex("#171D3B")),
            BorderColor::all(tint),
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                border: UiRect::all(Val::Px(2.)),
                border_radius: BorderRadius::all(Val::Px(12.)),
                padding: UiRect::axes(Val::Px(10.), Val::Px(6.)),
                row_gap: Val::Px(4.),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id();
    c.entity(pivot).add_child(root);
    let name = txt(c, root, def["name"].as_str().unwrap_or("CARD"), 16.);
    c.entity(name).insert(TextColor(tint));
    txt(c, root, def["description"].as_str().unwrap_or(""), 12.);
    for line in std::iter::once(&def["effect"])
        .chain(def["additional_effects"].as_array().into_iter().flatten())
        .filter_map(stat_line)
    {
        let stat = txt(c, root, &line, 12.);
        c.entity(stat).insert((
            TextColor(if line.starts_with('-') {
                hex("#FF827A")
            } else {
                hex("#ABF5CE")
            }),
            BackgroundColor(hex("#202D49")),
            Node {
                padding: UiRect::axes(Val::Px(6.), Val::Px(1.)),
                border_radius: BorderRadius::all(Val::Px(5.)),
                ..default()
            },
        ));
    }
}

pub(super) fn xp_bar(c: &mut Commands, parent: Entity, def: &serde_json::Value, save: &Save) {
    let xp = card::card_experience(save, def["id"].as_str().unwrap_or(""));
    let step = card::CARD_LEVEL_XP;
    let level = 1 + xp / step;
    let progress = xp % step;
    let label = if card::card_is_unlocked(save, def) {
        format!("CARD LV {level}   ·   {progress} / {step} XP")
    } else {
        "LOCKED · FIND IN A LOOT BOX".to_owned()
    };
    let text = txt(c, parent, &label, 11.);
    c.entity(text).insert(TextColor(hex("#B2D7FF")));
    let track = c
        .spawn((
            BackgroundColor(hex("#222C48")),
            Node {
                width: Val::Percent(100.),
                height: Val::Px(5.),
                flex_shrink: 0.,
                border_radius: BorderRadius::MAX,
                ..default()
            },
        ))
        .id();
    c.entity(parent).add_child(track);
    c.entity(track).with_child((
        BackgroundColor(hex("#61CEF1")),
        Node {
            width: Val::Percent(100. * progress as f32 / step as f32),
            height: Val::Percent(100.),
            border_radius: BorderRadius::MAX,
            ..default()
        },
    ));
}
