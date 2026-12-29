use bevy::{log::warn, prelude::Resource};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Resource, Default)]
pub(super) struct SpawnCatalogs {
    pub(super) enemies: Vec<serde_json::Value>,
    pub(super) bosses: Vec<serde_json::Value>,
    pub(super) powerups: Vec<serde_json::Value>,
}

impl SpawnCatalogs {
    pub(super) fn load() -> Self {
        Self {
            enemies: read_json_tree("data/enemies"),
            bosses: read_json_tree("data/bosses"),
            powerups: read_json_tree("data/powerups/effects"),
        }
    }
}

fn read_json_tree(dir: impl AsRef<Path>) -> Vec<serde_json::Value> {
    let mut pending = vec![dir.as_ref().to_path_buf()];
    let mut files = Vec::new();

    while let Some(directory) = pending.pop() {
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(e) => {
                warn!("cannot read directory {}: {e}", directory.display());
                continue;
            }
        };

        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            {
                files.push(path);
            }
        }
    }

    files.sort();

    files
        .into_iter()
        .filter_map(|path| {
            let bytes = fs::read(&path)
                .inspect_err(|e| warn!("failed to read {}: {e}", path.display()))
                .ok()?;
            serde_json::from_slice(&bytes)
                .inspect_err(|e| warn!("invalid JSON in {}: {e}", path.display()))
                .ok()
        })
        .collect()
}
