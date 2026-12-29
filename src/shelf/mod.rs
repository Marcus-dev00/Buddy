//! File staging shelf: stores paths only (never copies/moves/deletes originals itself).

pub mod dragout;
pub mod drop;

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_ITEMS: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfItem {
    pub path: PathBuf,
    pub name: String,
    pub parent_hint: String,
    pub is_dir: bool,
    pub size_bytes: u64,
}

impl ShelfItem {
    pub fn from_path(path: PathBuf) -> Option<Self> {
        let meta = fs::metadata(&path).ok()?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| path.to_string_lossy().to_string());
        let parent_hint = path
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        Some(Self {
            is_dir: meta.is_dir(),
            size_bytes: if meta.is_file() { meta.len() } else { 0 },
            path,
            name,
            parent_hint,
        })
    }
}

pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub struct ShelfStore {
    file_path: PathBuf,
    pub items: Vec<ShelfItem>,
}

impl ShelfStore {
    pub fn load(data_dir: &Path) -> Self {
        let file_path = data_dir.join("shelf.json");
        let paths: Vec<PathBuf> = fs::read_to_string(&file_path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let mut items = Vec::new();
        for p in paths {
            if let Some(it) = ShelfItem::from_path(p) {
                items.push(it);
                if items.len() >= MAX_ITEMS {
                    break;
                }
            }
        }
        Self { file_path, items }
    }

    pub fn save(&self) {
        let paths: Vec<&PathBuf> = self.items.iter().map(|i| &i.path).collect();
        if let Ok(json) = serde_json::to_string_pretty(&paths) {
            let tmp = self.file_path.with_extension("json.tmp");
            if fs::write(&tmp, json).is_ok() {
                if self.file_path.exists() {
                    let _ = fs::remove_file(&self.file_path);
                }
                let _ = fs::rename(&tmp, &self.file_path);
            }
        }
    }

    /// Adds paths with case-insensitive deduplication; returns how many new items were added.
    pub fn add_paths(&mut self, incoming: &[PathBuf]) -> usize {
        let mut added = 0;
        for p in incoming {
            let key = p.to_string_lossy().to_ascii_lowercase();
            if self
                .items
                .iter()
                .any(|existing| existing.path.to_string_lossy().to_ascii_lowercase() == key)
            {
                continue;
            }
            if let Some(item) = ShelfItem::from_path(p.clone()) {
                self.items.insert(0, item);
                added += 1;
            }
        }
        if self.items.len() > MAX_ITEMS {
            self.items.truncate(MAX_ITEMS);
        }
        if added > 0 {
            self.save();
        }
        added
    }

    pub fn remove_at(&mut self, idx: usize) {
        if idx < self.items.len() {
            self.items.remove(idx);
            self.save();
        }
    }

    pub fn clear(&mut self) {
        if !self.items.is_empty() {
            self.items.clear();
            self.save();
        }
    }

    /// Removes entries whose files no longer exist on disk (e.g., after a Move drag-out).
    pub fn prune_missing(&mut self) -> bool {
        let before = self.items.len();
        self.items.retain(|i| i.path.exists());
        let changed = self.items.len() != before;
        if changed {
            self.save();
        }
        changed
    }

    pub fn all_paths(&self) -> Vec<PathBuf> {
        self.items.iter().map(|i| i.path.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_deduplicates_persists_and_prunes_missing() {
        let dir = std::env::temp_dir().join(format!("buddy_v2_shelf_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let f1 = dir.join("alpha.txt");
        let f2 = dir.join("beta.txt");
        fs::write(&f1, "hello").unwrap();
        fs::write(&f2, "world!").unwrap();

        let mut store = ShelfStore::load(&dir);
        assert_eq!(store.add_paths(&[f1.clone(), f1.clone(), f2.clone()]), 2);
        assert_eq!(store.items.len(), 2);

        let reloaded = ShelfStore::load(&dir);
        assert_eq!(reloaded.items.len(), 2);

        fs::remove_file(&f1).unwrap();
        assert!(store.prune_missing());
        assert_eq!(store.items.len(), 1);
        assert_eq!(store.items[0].name, "beta.txt");

        store.clear();
        assert!(store.items.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
