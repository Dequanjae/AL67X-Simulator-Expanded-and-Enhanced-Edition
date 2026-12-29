# Power-up data

Each effect lives in `effects/<id>/effect.json`. Runtime discovers JSON files recursively under `effects/`. Keep each effect's existing `id`, `type`, and tuning fields intact. Store each effect's image and audio beside its JSON and reference them with `powerups://<id>/<filename>`; this asset source reads from `data/powerups/effects/`.

## Current effects

- `heart`: restore 1 heart, capped at max hearts.
- `damage`: deal 1.5× damage for 10 seconds.
- `speed`: move at 1.3× speed for 8 seconds.
- `succ`: pull shawarma pickups toward player for 10 seconds.
- `invuln`: prevent damage for 5 seconds.
- `freeze`: stop regular hostile shots and slow boss shots to 25% speed for 4 seconds; does not freeze enemy movement.
- `goon`: fire 28 projectiles outward from player.

`popup` values are old labels only; pickup popups and voice lines are not wired yet. Replace those after user assigns approved text/audio. Current voiceover clips remain unassigned in `assets/audio/Voiceover/Powerup/`.
