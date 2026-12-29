# Phase 1 audit and implementation gate

## Architecture and scope

Active project: `/home/CosmicDE_Test/Documents/Bevy_Projects/AL67X_Bevy` only.
Cargo.lock resolves Bevy **0.18.1**, bevy_ecs **0.18.1**, glam **0.30.10**. No engine upgrade.
`main.rs` composes App and owns `Screen::{Intro,Title,Run,Hub,Credits}`, Game, Enemy, Obstacle, save, spawn/world setup. `worldgen.rs` returns generated 2m floor tiles and props; `build_world` converts perimeter walls and props to world-XZ AABB `Obstacle`s. `movement.rs::move_enemies` owns enemy movement, collision, charge and ranged branches. At the audit baseline, `navigation.rs` was a 0.75m, four-neighbor BFS flow grid (despite its NavMesh name), rebuilt inside movement. It is now the runtime `NavigationPlugin` described in the exit evidence below. `ux.rs`, `shopkeeper.rs`, `card.rs`, `effect.rs` and WGSL are separate concerns. Balance is JSON under `data/balance`, currently read into Game/config; the navigation addition will use a typed Bevy asset at that same data location through a named asset source.

Baseline: `cargo check --bin al67x_bevy` passes with 8 existing warnings. `cargo test --bin al67x_bevy navigation --no-default-features` fails before running tests: 35 pre-existing E0425 errors in main.rs tests referencing retired lootbox functions and unimported card helpers. These will not be silently repaired in this phase.

## Compatibility (navigation source verified; sibling owns other crates)

| Crate | Decision | Primary evidence |
|---|---|---|
| vleue_navigator | Pin 0.15.0; its Bevy ^0.18.0 accepts locked 0.18.1; Polyanya 0.16.0. Do not use 0.16.0, which requires Bevy 0.19.1. No Avian dependency needed. | https://raw.githubusercontent.com/vleue/vleue_navigator/v0.15.0/Cargo.toml ; https://github.com/vleue/vleue_navigator#bevy-supported-versions |

| bevy_mod_outline | 0.12.0 declares Bevy ^0.18; compatible candidate for Phase 6. Latest 0.13.0 is incompatible (^0.19). Not added in Phase 1. | https://docs.rs/crate/bevy_mod_outline/0.12.0/source/Cargo.toml |
| bevy_input_prompts | Published latest 0.2.2 declares bevy_input ^0.16.0; reject that release for this engine. Reuse bundled glyphs natively in Phase 8 unless parent research finds a newer compatible release. | https://docs.rs/crate/bevy_input_prompts/0.2.2/source/Cargo.toml |
| bevy_tiling_background | Published latest 0.12.0 declares Bevy ^0.15; reject that release. Native WGSL for the 3D scene in Phase 5. | https://docs.rs/crate/bevy_tiling_background/0.12.0/source/Cargo.toml |
| firefly (bevy_firefly) | 0.18.0 declares Bevy ^0.18, but is 2D lighting, inappropriate for the gameplay's 3D ground/billboard layer. Skip; use native 3D lighting in Phase 5. | https://docs.rs/crate/bevy_firefly/0.18.0/source/Cargo.toml |

These manifests were downloaded using `cargo info` and parsed locally before dependency edits. Parent sibling research may refine later-phase choices. Runtime updater and AABB usage verified against https://github.com/vleue/vleue_navigator/blob/v0.15.0/examples/auto_navmesh_aabb.rs .

## Competing movement hypotheses and causal trace

1. Missing world blockers: perimeter walls *are* inserted as Obstacle (main.rs build_world), including concave floor outlines. This is not a universal missing-collider bug. Endpoint-only slide collision can still tunnel at large steps; reproduce before fixing the enemy branch.
2. Navigation clearance / unreachable fallback: fixed 0.55 clearance disagrees with variable enemy radius; unrouteable positions fall back to straight player direction. Spawn jitter and inside-obstacle positions are not validated against the field. This can push into blockers instead of recovering. Grid wall test must be supplemented with an actual isolated movement reproduction.
3. Steering overrides route: random Flanker/Zigzag/Interceptor/Orbit path variants perturb or ignore flow; obstacle_avoid adds another independent turn. Charge dash overwrites normal route with player-facing direction; ranged retreat directly negates player vector. These consumers can undo a correct path. Dreamy Bullet skips collision but still receives the nav route, contrary to intentional phasing.
4. Horde cost: spatial grid already exists and must be reused; its separation cap counts accepted close neighbors, not examined neighbors, so dense far-in-radius buckets can still be scanned without the intended cap. No need for all-pairs separation or a second crowd abstraction.

## Plan before changes

- Back up touched source, manifests, lock and goal tracker; preserve live saves and all Intro/WGSL, Day 1 rescue and cards.
- Reproduce navigation/step failures in an isolated executable harness (main test target is already broken), then replace only the navigation owner with NavigationPlugin and integrate its output into existing movement.
- Use vleue runtime updater with existing authoritative Obstacle geometry and generated floor coverage. Track obstacle add/change/remove and floor changes; invalidate old paths while geometry rebuilds. Secret-room lifecycle belongs to Phase 3, but ordinary added/removed walls/floors must work now.
- Store radius, path scheduling, waypoint arrival, repath interval, ranged stand-off and separation knobs in typed `data/balance/navigation.json`. Budget path requests round-robin; use cached waypoints and bounded spatial separation. Chase/tank/charge route through mesh; ranged selects reachable clear firing positions; phases deliberately ignores mesh.
- Add dev-only saved navmesh/path gizmo toggle through existing settings, no UI redesign.
- Run fmt/check/clippy/build and focused headless runtime checks using real crate/plugin. Leave original stale tests explicitly blocked.

## Exit evidence / acceptance limitations

Required executable checks: wall detour without crossing, thin-wall step, disconnected floor, wall add/remove rebuild, phase bypass, ranged reachable stand-off, route invalidation, bounded requests and 200+ agent CPU timing. These are headless simulation/path cost measurements, **not rendered FPS**. Rendered gameplay may be observed or launched only without any keyboard/mouse/controller injection, and never by stopping an existing user game. Use isolated working directory with symlinked assets/data and an isolated save if launching a smoke process. Do not claim full Phase 1 acceptance until rendered 200+ enemy stable frame rate and gameplay behavior are actually observed. Parent review is required before Phase 2; phases 2–9 remain untouched by this navigation work.

## Resumed implementation and observed verification

Resumed the existing implementation rather than replacing it. Resume snapshot: `backups/phase1-navigation-resume-20261025-210202/`. The additional resume edits are in `src/navigation.rs`, `src/main.rs`, and this report; generated command output is in `docs/phase1-navigation-verification.log`. The complete Phase 1 footprint also includes the already-present `Cargo.toml`, `Cargo.lock`, `src/movement.rs`, `src/ux.rs`, `data/balance/navigation.json`, and historical `examples/navigation_legacy_repro.rs`. The example intentionally asserts the **old** stale-route bug using the baseline backup; it is not the new implementation's passing check.

- Runtime updater consumes generated floor coverage and authoritative world-XZ `Obstacle` AABBs. Add/change/remove invalidates cached routes immediately; agents stop until the new managed mesh is built. Walls opened by a future secret-room feature use the same mechanism; actual secret-room gameplay is not implemented in this phase.
- Chase/tank/charge consume cached mesh waypoints. Ranged enemies choose reachable firing positions; `phases` deliberately bypasses navigation. Separation reuses the existing spatial hash with an examined-neighbor cap.
- Fixed the interrupted planning-budget change: `attempts` was never incremented. Regression reproduced **256** failed-goal route plans in one frame with a budget of **8**, then passed after the one-line correction.
- Extended the executable check to call real `worldgen::generate_seeded`, `build_world`, and the wave spawn sampler. This exposed a second real defect: old jittered spawning put **5/256** agents in isolated/invalid clearance pockets. Wave spawn sampling now rejects points without a route to the player's approachable position. Validation shares the per-frame request budget, runs before ordinary route planning, and leaves intentional phasers exempt. If the mesh is unavailable or the budget is exhausted, that wave slot is skipped rather than spawning an immobilized actor.
- Final fixture: theme_shop_aisles, day 1, seed 67; **912 floor tiles**, **356 colliders**, **878/884** original walkable sample centers connected on the conservative agent mesh. Unusable samples are excluded by navigation-aware spawning. **256/256** validated jittered-spawn agents made progress and stayed in the mesh over 600 simulated updates.
- Existing objective-related edits were already in the resumed files and were preserved; this report does not certify them as Phase 2 implementation.

### Commands actually observed

| Command | Result |
|---|---|
| `cargo fmt --all` and `cargo fmt --all -- --check` | exit 0 |
| `cargo check` | exit 0; 8 existing compiler warnings |
| `cargo clippy --message-format=json` | exit 0; 102 warnings, none attributed to navigation.rs |
| `cargo build` | exit 0; 8 existing compiler warnings |
| `target/debug/al67x_bevy --check-navigation` | exit 0; assertions passed |
| `cargo test --bin al67x_bevy navigation --no-default-features` | exit 101 before tests; same 35 existing E0425 errors in retired lootbox/card tests |

The self-check verifies chase/charge/tank wall detours, player-at-boundary approach, thin-wall rejection, changed/removed walls and stale-route invalidation, disconnected floor and added passage, intentional Dreamy Bullet phasing, a non-phasing ranged firing position, failed-goal planning budget, generated arena/spawn integration, and in-memory debug gizmo attachment/removal. It runs the real plugin and movement system without renderer, game UI input, save loading, or save persistence.

Final measured **headless ECS update CPU timings**, not rendered FPS:

| Fixture | p50 | p95 | maximum |
|---|---:|---:|---:|
| 256 agents, synthetic wall | 0.308 ms | 0.459 ms | 0.905 ms |
| 256 agents, actual generated arena/colliders | 5.123 ms | 7.023 ms | 8.248 ms |

Measured request maximum was 8 per frame. Existing compiler warnings concern unused OnceLock/PathBuf/rng, dead title/menu functions/variants, and unread worldgen result fields. Clippy also reports existing broad system argument/type complexity and style debt. No new navigation warning remains.

### Navigation JSON schema

`balance://navigation.json` is a typed `NavigationSettings` Bevy asset backed by `data/balance/navigation.json`, with unknown keys rejected. All fields are required:

| Field | Type | Current value / units |
|---|---|---|
| agent_radius | finite positive f32 | 0.7 world metres, shared maximum ordinary-agent hull |
| boss_radius | finite positive f32 | 0.55 metres, <= agent_radius |
| clearance_skin | finite positive f32 | 0.04 metres |
| repath_seconds | finite positive f32 | 0.4 seconds |
| target_repath_distance | finite positive f32 | 0.75 metres |
| requests_per_frame | usize, 1..=128 | 8, shared spawn-validation/path budget |
| waypoint_radius | finite positive f32 | 0.06 metres; < twice clearance_skin |
| separation_radius | finite positive f32 | 0.95 metres, also hash cell width |
| separation_strength | f32, 0..=1 | 0.65 |
| separation_neighbors | u32, 1..=128 | 12 examined neighbors |
| ranged_distance_ratio | finite positive f32 | 0.75 of weapon range |
| ranged_tolerance | finite positive f32 | 0.12 of range; ratio + tolerance < 1 |
| ranged_samples | usize, 4..=64 | 12 candidate firing positions |
| recovery_distance | finite positive f32 | 1.0 metre |
| mesh_build_timeout | finite positive f32 | 10.0 seconds |

The additive dev-only saved setting is `meta.settings.navmesh_debug` (boolean, default false); no save migration or real save edit is required. The shared maximum-radius mesh is deliberately conservative; narrower small-agent-only routes would require radius-specific meshes rather than reducing clearance for tanks.

### Remaining phase gates

**Not full Phase 1 acceptance yet:** no rendered 200+ enemy FPS measurement, visual gizmo/settings exercise, or interactive gameplay playtest was performed. No game process was running at the initial check; no window was started, controlled, killed, or restarted. The generated-world harness covers one deterministic seed/theme, not every arena/day or boss/splitter spawn edge case. The normal binary test target remains blocked by the pre-existing test errors above. Parent owns tracker transitions and approval before any Phase 2 work.
