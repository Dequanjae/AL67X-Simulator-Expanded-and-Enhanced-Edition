use crate::{Game, Save, json};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    path::{Component, Path},
    sync::OnceLock,
};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CardDefinition {
    pub id: String,
    pub name: String,
    pub description: String,
    pub rarity: Rarity,
    #[serde(default)]
    pub base: bool,
    pub weight: f64,
    pub icon: String,
    pub effect: CardEffect,
    #[serde(default)]
    pub additional_effects: Vec<CardEffect>,
    #[serde(default)]
    pub upgrades: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Rarity {
    Common,
    Uncommon,
    Rare,
    Epic,
    Legendary,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CardEffect {
    #[serde(rename = "type")]
    pub kind: EffectKind,
    pub value: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EffectKind {
    DamageMult,
    DamageMultAdd,
    RangeAdd,
    ProjectileScaleAdd,
    FireRateMult,
    SpeedMult,
    ProjectileAdd,
    ProjectileDamageMult,
    ProjectileSpeedMult,
    ProjectileRangeMult,
    ProjectileSplitAdd,
    ProjectileStunChanceAdd,
    ProjectileStunDurationAdd,
    ProjectileCritChanceAdd,
    ProjectileCritDamageMult,
    StunnedDamageMult,
    StunSpreadEnable,
    HeartAdd,
    ShieldAdd,
    PowerupRateMult,
    ProjectileBounceAdd,
    PierceAdd,
    OrbitalAdd,
    ProjectileScaleMult,
    ShawarmaMaxAdd,
    ShawarmaXpMult,
    ShawarmaSpawnRateMult,
    ShawarmaPickupRangeMult,
    ShawarmaPickupSpeedMult,
    PowerupCountAdd,
    NovaAdd,
    BurittoBlastAdd,
    BurittoDelayAdd,
    GoonBlastAdd,
    GoonRangeAdd,
    GoonDelayAdd,
    GoonLuckAdd,
    GoonStaggerAdd,
    SwagTrailAdd,
    InductionEnable,
    ArcCoilEnable,
    FlywheelMineEnable,
    ReturnShotsEnable,
    SlickSpeedAdd,
    RunningDamageAdd,
    SwagDurationAdd,
    SwagWidthAdd,
    SwagDpsAdd,
    SwagSlowAdd,
    SwagFrequencyAdd,
    BlobSpitChanceAdd,
    BlobSpitRangeAdd,
}

pub fn load_catalog(root: &Path) -> Result<Vec<CardDefinition>, String> {
    let mut cards = Vec::new();
    let mut ids = HashSet::new();
    for entry in fs::read_dir(root).map_err(|e| format!("{}: {e}", root.display()))? {
        let dir = entry.map_err(|e| e.to_string())?;
        if !dir.file_type().map_err(|e| e.to_string())?.is_dir() {
            continue;
        }
        let json_files: Vec<_> = fs::read_dir(dir.path())
            .map_err(|e| e.to_string())?
            .map(|entry| entry.map_err(|e| e.to_string()).map(|entry| entry.path()))
            .collect::<Result<_, _>>()?;
        let json_files: Vec<_> = json_files
            .into_iter()
            .filter(|path| path.extension().and_then(|x| x.to_str()) == Some("json"))
            .collect();
        if json_files.is_empty() {
            continue;
        }
        let folder = dir.file_name().to_string_lossy().to_lowercase();
        let rarity = match folder.as_str() {
            "common" => Rarity::Common,
            "uncommon" => Rarity::Uncommon,
            "rare" => Rarity::Rare,
            "epic" => Rarity::Epic,
            "legendary" => Rarity::Legendary,
            _ => {
                return Err(format!(
                    "{}: unsupported rarity folder",
                    dir.path().display()
                ));
            }
        };
        for path in json_files {
            let raw: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
            let mut raw = raw;
            raw["rarity"] = serde_json::to_value(&rarity).unwrap();
            let card: CardDefinition =
                serde_json::from_value(raw).map_err(|e| format!("{}: {e}", path.display()))?;
            if card.id.trim().is_empty() || !ids.insert(card.id.clone()) {
                return Err(format!(
                    "{}: blank or duplicate card id {}",
                    path.display(),
                    card.id
                ));
            }
            if !card.weight.is_finite() || card.weight <= 0.0 {
                return Err(format!("{}: weight must be positive", path.display()));
            }
            if card.name.trim().is_empty() || card.description.trim().is_empty() {
                return Err(format!(
                    "{}: name and description are required",
                    path.display()
                ));
            }
            let icon = Path::new(&card.icon);
            if icon.is_absolute()
                || icon
                    .components()
                    .any(|part| matches!(part, Component::ParentDir))
                || !Path::new("assets").join(icon).is_file()
            {
                return Err(format!(
                    "{}: missing or unsafe asset path {}",
                    path.display(),
                    card.icon
                ));
            }
            if !card.effect.value.is_finite()
                || card
                    .additional_effects
                    .iter()
                    .any(|effect| !effect.value.is_finite())
            {
                return Err(format!("{}: effect value must be finite", path.display()));
            }
            cards.push(card);
        }
    }
    cards.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(cards)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp_catalog(cards: &[(&str, &str)]) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "card-catalog-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&root);
        for (dir, json) in cards {
            let folder = root.join(dir);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("entry.json"), json).unwrap();
        }
        root
    }
    const CARD: &str = r#"{"id":"sample","name":"Sample","description":"Add one shot","base":true,"weight":1.0,"icon":"UI/Cards/sharpened_brushes.webp","effect":{"type":"projectile_add","value":1}}"#;
    #[test]
    fn accepts_additions_and_changes_through_json() {
        let root = temp_catalog(&[("common", CARD)]);
        let catalog = load_catalog(&root).unwrap();
        assert_eq!(catalog[0].effect.kind, EffectKind::ProjectileAdd);
        let changed = CARD
            .replace("sample", "new-card")
            .replace("\"value\":1", "\"value\":2");
        fs::write(root.join("common/entry.json"), changed).unwrap();
        assert_eq!(load_catalog(&root).unwrap()[0].effect.value, 2.0);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn rejects_duplicate_ids_unsupported_effect_rarity_and_asset_path() {
        let duplicate = temp_catalog(&[("common", CARD), ("rare", CARD)]);
        assert!(load_catalog(&duplicate).unwrap_err().contains("duplicate"));
        fs::remove_dir_all(duplicate).unwrap();
        for (folder, text, expected) in [
            (
                "common",
                CARD.replace("projectile_add", "unknown"),
                "unknown variant",
            ),
            ("mythic", CARD.to_string(), "rarity"),
            (
                "common",
                CARD.replace("UI/Cards/sharpened_brushes.webp", "missing.webp"),
                "asset path",
            ),
        ] {
            let root = temp_catalog(&[(folder, &text)]);
            assert!(
                load_catalog(&root)
                    .unwrap_err()
                    .to_lowercase()
                    .contains(expected),
                "{expected}"
            );
            fs::remove_dir_all(root).unwrap();
        }
    }
    #[test]
    fn buritto_card_unlocks_five_projectiles_and_upgrade_adds_one() {
        let mut game = Game::default();
        assert_eq!(game.buritto_count, 0);
        let card = card_catalog()
            .iter()
            .find(|card| card["id"] == "buritto_blast")
            .expect("Buritto Blast JSON card");
        apply_card(&mut game, card);
        assert_eq!(game.buritto_count, 5);
        apply_card(
            &mut game,
            &serde_json::json!({"effect": {"type": "buritto_blast_add", "value": 1}}),
        );
        assert_eq!(game.buritto_count, 6);
    }

    #[test]
    fn loads_project_cards_and_rarity() {
        let cards = load_catalog(Path::new("data/cards")).unwrap();
        assert!(!cards.is_empty());
        assert!(cards.iter().any(|card| card.rarity == Rarity::Legendary));
    }
}

pub(crate) fn card_catalog() -> &'static [serde_json::Value] {
    static CARDS: OnceLock<Vec<serde_json::Value>> = OnceLock::new();
    CARDS.get_or_init(|| {
        load_catalog(std::path::Path::new("data/cards"))
            .unwrap_or_else(|error| panic!("invalid card catalog: {error}"))
            .into_iter()
            .map(|card| serde_json::to_value(card).expect("serialize card definition"))
            .collect()
    })
}
pub(crate) const DUPLICATE_XP: i64 = 25;
pub(crate) const CARD_LEVEL_XP: i64 = 100;

pub(crate) fn card_experience(save: &Save, id: &str) -> i64 {
    save.num(&format!("/cards/owned/{id}/xp"), 0).max(0)
}

pub(crate) fn record_card_drop(save: &mut Save, id: &str, duplicate: bool) {
    if duplicate {
        let xp = card_experience(save, id).saturating_add(DUPLICATE_XP);
        let count = save.num(&format!("/cards/owned/{id}/count"), 1).max(1);
        save.0["cards"]["owned"][id]["xp"] = serde_json::json!(xp);
        save.0["cards"]["owned"][id]["count"] = serde_json::json!(count.saturating_add(1));
    } else {
        save.0["cards"]["owned"][id] = serde_json::json!({ "count": 1, "xp": 0 });
    }
}

pub(crate) fn card_is_unlocked(save: &Save, card: &serde_json::Value) -> bool {
    card["base"] == true
        || card["id"].as_str().is_some_and(|id| {
            save.0
                .pointer("/cards/owned")
                .and_then(serde_json::Value::as_object)
                .is_some_and(|owned| owned.contains_key(id))
        })
}
pub(crate) fn card_upgrade_types(
    card: &serde_json::Value,
    config: &serde_json::Value,
) -> Vec<String> {
    let all: Vec<String> = config["upgrade_types"]
        .as_object()
        .map(|map| map.keys().cloned().collect())
        .unwrap_or_default();
    card["upgrades"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|value| value.as_str())
                .filter_map(|kind| {
                    let key = match (card["id"].as_str(), kind.to_lowercase().as_str()) {
                        (Some("uncommon_bearing_barrier"), "damage") => "orbital_damage".to_owned(),
                        (Some("buritto_blast"), "projectiles") => "buritto_projectiles".to_owned(),
                        (Some("buritto_blast"), "delay") => "buritto_delay".to_owned(),
                        (Some("uncommon_bearing_barrier"), "scale") => "orbital_scale".to_owned(),
                        (Some("unrelenting_goon"), "delay") => "goon_delay".to_owned(),
                        _ => kind.to_lowercase().replace(' ', "_"),
                    };
                    all.iter().any(|known| known == &key).then_some(key)
                })
                .collect()
        })
        .unwrap_or(all)
}
pub(crate) fn card_upgrade_cost(config: &serde_json::Value, level: i64) -> i64 {
    let base = config["cost_base"].as_f64().unwrap_or(50.);
    let growth = config["cost_growth"].as_f64().unwrap_or(1.25);
    let amount = (base * growth.powf(level.max(0) as f64)).ceil();
    if !amount.is_finite() || amount >= i64::MAX as f64 {
        i64::MAX
    } else {
        amount.max(0.) as i64
    }
}

pub(crate) fn purchase_card_upgrade(
    save: &mut Save,
    card: &serde_json::Value,
    kind: &str,
    config: &serde_json::Value,
) -> Option<(i64, String)> {
    let id = card["id"].as_str()?;
    let owned = save
        .0
        .pointer("/cards/owned")
        .and_then(|value| value.as_object());
    if card["base"] != true && !owned.is_some_and(|cards| cards.contains_key(id)) {
        return None;
    }
    if !card_upgrade_types(card, config)
        .iter()
        .any(|item| item == kind)
    {
        return None;
    }
    let type_config = &config["upgrade_types"][kind];
    if type_config["currency"].as_str().unwrap_or("blobs") != "blobs" {
        return None;
    }
    let level = save
        .num(&format!("/cards/owned/{id}/upgrades/{kind}"), 0)
        .max(0);
    let cost = card_upgrade_cost(type_config, level);
    let balance = save.num("/economy/blobs", 0);
    if cost < 0 || balance < cost {
        return None;
    }
    save.0["economy"]["blobs"] = serde_json::json!(balance - cost);
    save.0["cards"]["owned"][id]["upgrades"][kind] = serde_json::json!(level + 1);
    Some((level + 1, "blobs".into()))
}
pub(crate) fn apply_loadout(game: &mut Game, save: &Save) {
    let config = json("data/balance/card_upgrades.json");
    let equipped = save
        .0
        .pointer("/cards/equipped")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    for card in card_catalog() {
        let id = card["id"].as_str().unwrap_or("");
        if !equipped.iter().any(|value| value.as_str() == Some(id)) {
            continue;
        }
        apply_card(game, &card);
        for kind in card_upgrade_types(&card, &config) {
            let level = save
                .num(&format!("/cards/owned/{id}/upgrades/{kind}"), 0)
                .max(0);
            if level == 0 {
                continue;
            }
            let effect = config["upgrade_types"][&kind]["per_level"].clone();
            let effect_type = effect["type"].as_str().unwrap_or("");
            if matches!(
                effect_type,
                "damage_mult"
                    | "fire_rate_mult"
                    | "speed_mult"
                    | "projectile_scale_mult"
                    | "projectile_damage_mult"
                    | "projectile_speed_mult"
                    | "projectile_range_mult"
                    | "projectile_crit_damage_mult"
                    | "stunned_damage_mult"
                    | "shawarma_xp_mult"
                    | "shawarma_spawn_rate_mult"
                    | "shawarma_pickup_range_mult"
                    | "shawarma_pickup_speed_mult"
            ) {
                for _ in 0..level {
                    apply_card(game, &serde_json::json!({ "effect": effect.clone() }));
                }
            } else {
                let mut effect = effect;
                effect["value"] =
                    serde_json::json!(effect["value"].as_f64().unwrap_or(0.) * level as f64);
                apply_card(game, &serde_json::json!({ "effect": effect }));
            }
        }
    }
}

pub(crate) fn apply_card(game: &mut Game, card: &serde_json::Value) {
    for effect in std::iter::once(&card["effect"])
        .chain(card["additional_effects"].as_array().into_iter().flatten())
    {
        let value = effect["value"].as_f64().unwrap_or(1.) as f32;
        match effect["type"].as_str().unwrap_or("") {
            "damage_mult" => game.damage_mult *= value,
            "damage_mult_add" => game.damage_mult += value,
            "range_add" => game.attack_range += value,
            "projectile_scale_add" => game.projectile_scale += value,
            "fire_rate_mult" => {
                game.fire_interval = (game.fire_interval / value.max(0.01)).max(0.12)
            }
            "speed_mult" => game.speed_mult *= value,
            "projectile_add" => game.projectile_count += value as u32,
            "projectile_damage_mult" => game.projectile_damage_mult *= value,
            "projectile_speed_mult" => game.projectile_speed_mult *= value,
            "projectile_range_mult" => game.projectile_range_mult *= value,
            "projectile_split_add" => game.projectile_split_count += value.max(0.) as u32,
            "projectile_stun_chance_add" => game.projectile_stun_chance += value,
            "projectile_stun_duration_add" => game.projectile_stun_duration += value,
            "projectile_crit_chance_add" => game.projectile_crit_chance += value,
            "projectile_crit_damage_mult" => game.projectile_crit_damage_mult *= value,
            "stunned_damage_mult" => game.stunned_damage_mult *= value,
            "stun_spread_enable" => game.stun_spread_enabled = value > 0.,
            "heart_add" => {
                game.max_hearts += value as i32;
                game.hearts = (game.hearts + value as i32).min(game.max_hearts);
            }
            "shield_add" => game.shield += value as i32,
            "powerup_rate_mult" => game.powerup_rate_mult *= value,
            "projectile_bounce_add" => game.projectile_bounces += value as u32,
            "pierce_add" => game.projectile_pierce += value as u32,
            "orbital_add" => game.orbital_count = (game.orbital_count + value as u32).min(12),
            "orbital_damage_mult_add" => game.orbital_damage += value,
            "orbital_scale_add" => game.orbital_scale += value,
            "orbital_speed_mult_add" => game.orbital_speed += value,
            "orbital_knockback_add" => game.orbital_knockback += value,
            "projectile_scale_mult" => game.projectile_scale *= value,
            "shawarma_max_add" => game.shawarma_max_add += value.max(0.) as usize,
            "shawarma_xp_mult" => game.shawarma_xp_mult *= value,
            "shawarma_spawn_rate_mult" => game.shawarma_spawn_rate_mult *= value,
            "shawarma_pickup_range_mult" => game.shawarma_pickup_range_mult *= value,
            "shawarma_pickup_speed_mult" => game.shawarma_pickup_speed_mult *= value,
            "powerup_count_add" => game.powerup_count_add += value.max(0.) as u32,
            "buritto_blast_add" => {
                game.buritto_count = (game.buritto_count + value as u32).min(128)
            }
            "buritto_delay_add" => game.buritto_delay = (game.buritto_delay + value).max(1.5),
            "goon_blast_add" => {
                game.goon_blast_count = (game.goon_blast_count + value as u32).min(1)
            }
            "goon_range_add" => {
                game.goon_blast_range = (game.goon_blast_range + value).clamp(1.0, 12.0)
            }
            "goon_delay_add" => game.goon_blast_delay = (game.goon_blast_delay + value).max(2.0),
            "goon_luck_add" => game.goon_luck = (game.goon_luck + value).clamp(0.0, 1.0),
            "return_shots_enable" => game.return_shots = value > 0.,
            "induction_enable" => game.induction = value > 0.,
            "arc_coil_enable" => game.arc_coil = value > 0.,
            "flywheel_mine_enable" => game.flywheel_mine = value > 0.,
            "slick_speed_add" => game.slick_speed += value,
            "running_damage_add" => game.running_damage += value,
            "swag_trail_add" => {
                game.swag_trail_count = (game.swag_trail_count + value as u32).min(1)
            }
            "swag_duration_add" => {
                game.swag_trail_duration = (game.swag_trail_duration + value).clamp(1.0, 30.0)
            }
            "swag_width_add" => {
                game.swag_trail_width = (game.swag_trail_width + value).clamp(0.25, 2.5)
            }
            "swag_dps_add" => game.swag_trail_dps = (game.swag_trail_dps + value).clamp(1.0, 40.0),
            "swag_slow_add" => {
                game.swag_trail_slow = (game.swag_trail_slow + value).clamp(0.0, 0.8)
            }
            "swag_frequency_add" => {
                game.swag_trail_interval = (game.swag_trail_interval + value).clamp(0.1, 2.0)
            }
            "blob_spit_chance_add" => {
                game.blob_spit_chance = (game.blob_spit_chance + value).clamp(0.0, 0.4)
            }
            "blob_spit_range_add" => {
                game.blob_spit_range = (game.blob_spit_range + value).clamp(1.0, 20.0)
            }
            "blob_spit_speed_add" => {
                game.blob_spit_speed = (game.blob_spit_speed + value).clamp(1.0, 40.0)
            }
            "goon_stagger_add" => {
                game.goon_stagger_duration = (game.goon_stagger_duration + value).clamp(0.1, 5.0)
            }
            "nova_add" => {
                game.nova_interval = if game.nova_interval <= 0. {
                    value
                } else {
                    (game.nova_interval * 0.8).max(1.5)
                };
                game.nova_timer = game.nova_interval;
            }
            _ => {}
        }
    }
}
