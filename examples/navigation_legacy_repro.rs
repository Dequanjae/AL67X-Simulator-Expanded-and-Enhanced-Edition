//! Baseline regression: a newly closed passage must invalidate its route immediately.
#[path = "../backups/phase1-navigation-20261025-063352/src/navigation.rs"]
mod navigation;
use bevy::prelude::*;
fn main() {
    let mut nav = navigation::NavMesh::default();
    let from = Vec2::new(-3., 0.);
    let goal = Vec2::new(3., 0.);
    nav.update(1., Vec2::splat(12.), goal, &[], &[]);
    assert!(nav.direction(from).is_some());
    nav.update(
        0.016,
        Vec2::splat(12.),
        goal,
        &[(Vec2::ZERO, Vec2::new(0.2, 6.))],
        &[],
    );
    assert!(
        nav.direction(from).is_none(),
        "new wall leaves stale traversable route in existing navigation"
    );
}
