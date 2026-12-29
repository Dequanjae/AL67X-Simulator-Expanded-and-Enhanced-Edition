# Card authoring

Add one `.json` file under `data/cards/{common|uncommon|rare|epic|legendary}/`. Folder name sets rarity. Keep `id` unique across all folders. `weight` controls relative level-up selection chance. `base` defaults to `false`; `upgrades` defaults to `[]`.

Required fields: `id`, `name`, `description`, `weight`, `icon`, and `effect`. `additional_effects` optionally adds more effects to one card. `icon` is a path relative to `assets/`; it must exist and cannot contain `..`. Effect `value` must be finite. Supported effect types are variants in `EffectKind` in `src/card.rs`. Adding a new effect type also requires implementing its gameplay behavior in `card.rs` and/or the relevant gameplay system.

Current example: `data/cards/uncommon/uncommon_bearing_barrier.json`.

```json
{
  "id": "uncommon_bearing_barrier",
  "name": "Bearing Barrier",
  "description": "+1 orbital bearing circling Allan at all times (the rotor stays home, the bearing never leaves)",
  "base": false,
  "weight": 6,
  "icon": "UI/Cards/stator_satellites.webp",
  "upgrades": ["damage", "range", "projectiles", "scale", "bounces"],
  "effect": { "type": "orbital_add", "value": 1 }
}
```
