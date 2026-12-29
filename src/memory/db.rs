//! Local SQLite persistence (`<data_dir>/buddy.db`) with FTS5 search,
//! SHA-256 deduplication, CJK substring fallback, and 7-day automatic cleanup.

use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::memory::media::{
    fit_within, image_bgra_sha256, resize_bgra, save_jpeg, save_png, BgraImage,
};

const SEVEN_DAYS_MS: i64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryFilter {
    All,
    Text,
    Image,
    Starred,
}

impl MemoryFilter {
    pub fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Text,
            2 => Self::Image,
            3 => Self::Starred,
            _ => Self::All,
        }
    }

    pub fn code(self) -> u8 {
        match self {
            Self::All => 0,
            Self::Text => 1,
            Self::Image => 2,
            Self::Starred => 3,
        }
    }
}

#[derive(Clone, Debug)]
pub struct MemoryItem {
    pub id: i64,
    pub kind: String, // "screenshot" | "clipboard_text" | "clipboard_image"
    pub content_text: Option<String>,
    pub file_path: Option<String>,
    pub thumb_path: Option<String>,
    #[allow(dead_code)]
    pub sha256: String,
    pub app_name: String,
    pub is_starred: bool,
    #[allow(dead_code)]
    pub created_at: i64,
    pub updated_at: i64,
}

pub struct MemoryDb {
    conn: Mutex<Connection>,
    #[allow(dead_code)]
    pub data_dir: PathBuf,
    pub screenshots_dir: PathBuf,
    pub thumbnails_dir: PathBuf,
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl MemoryDb {
    pub fn open_at(data_dir: &Path) -> Result<Self, String> {
        let screenshots_dir = data_dir.join("screenshots");
        let thumbnails_dir = data_dir.join("thumbnails");
        std::fs::create_dir_all(&screenshots_dir)
            .map_err(|e| format!("create screenshots dir failed: {e}"))?;
        std::fs::create_dir_all(&thumbnails_dir)
            .map_err(|e| format!("create thumbnails dir failed: {e}"))?;

        let db_path = data_dir.join("buddy.db");
        let conn = Connection::open(&db_path).map_err(|e| format!("open db failed: {e}"))?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;

            CREATE TABLE IF NOT EXISTS memories (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                kind TEXT NOT NULL,
                content_text TEXT,
                file_path TEXT,
                thumb_path TEXT,
                sha256 TEXT NOT NULL,
                app_name TEXT NOT NULL,
                is_starred INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_memories_updated ON memories(updated_at DESC);
            CREATE INDEX IF NOT EXISTS idx_memories_sha ON memories(sha256);
            CREATE INDEX IF NOT EXISTS idx_memories_cleanup ON memories(kind, is_starred, updated_at);

            CREATE VIRTUAL TABLE IF NOT EXISTS memories_fts USING fts5(
                content_text,
                app_name,
                content='memories',
                content_rowid='id'
            );

            CREATE TRIGGER IF NOT EXISTS memories_ai AFTER INSERT ON memories BEGIN
                INSERT INTO memories_fts(rowid, content_text, app_name)
                VALUES (new.id, COALESCE(new.content_text, ''), new.app_name);
            END;

            CREATE TRIGGER IF NOT EXISTS memories_ad AFTER DELETE ON memories BEGIN
                INSERT INTO memories_fts(memories_fts, rowid, content_text, app_name)
                VALUES ('delete', old.id, COALESCE(old.content_text, ''), old.app_name);
            END;

            CREATE TRIGGER IF NOT EXISTS memories_au AFTER UPDATE ON memories BEGIN
                INSERT INTO memories_fts(memories_fts, rowid, content_text, app_name)
                VALUES ('delete', old.id, COALESCE(old.content_text, ''), old.app_name);
                INSERT INTO memories_fts(rowid, content_text, app_name)
                VALUES (new.id, COALESCE(new.content_text, ''), new.app_name);
            END;
            ",
        )
        .map_err(|e| format!("init schema failed: {e}"))?;

        Ok(Self {
            conn: Mutex::new(conn),
            data_dir: data_dir.to_path_buf(),
            screenshots_dir,
            thumbnails_dir,
        })
    }

    fn row_to_item(row: &rusqlite::Row<'_>) -> rusqlite::Result<MemoryItem> {
        let starred: i64 = row.get(7)?;
        Ok(MemoryItem {
            id: row.get(0)?,
            kind: row.get(1)?,
            content_text: row.get(2)?,
            file_path: row.get(3)?,
            thumb_path: row.get(4)?,
            sha256: row.get(5)?,
            app_name: row.get(6)?,
            is_starred: starred != 0,
            created_at: row.get(8)?,
            updated_at: row.get(9)?,
        })
    }

    fn get_by_id_locked(conn: &Connection, id: i64) -> Result<MemoryItem, String> {
        conn.query_row(
            "SELECT id, kind, content_text, file_path, thumb_path, sha256, app_name, is_starred, created_at, updated_at
             FROM memories WHERE id = ?1",
            params![id],
            Self::row_to_item,
        )
        .map_err(|e| e.to_string())
    }

    pub fn get_by_id(&self, id: i64) -> Result<MemoryItem, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        Self::get_by_id_locked(&conn, id)
    }

    pub fn has_recent_sha(&self, sha256: &str, window_ms: i64) -> bool {
        let Ok(conn) = self.conn.lock() else {
            return false;
        };
        let cutoff = now_ms() - window_ms;
        conn.query_row(
            "SELECT 1 FROM memories WHERE sha256 = ?1 AND updated_at >= ?2 LIMIT 1",
            params![sha256, cutoff],
            |_| Ok(1i32),
        )
        .unwrap_or(0)
            == 1
    }

    /// Inserts or merges by SHA-256. Returns `(item, was_merged)`.
    pub fn upsert_memory(
        &self,
        kind: &str,
        content_text: Option<&str>,
        file_path: Option<&str>,
        thumb_path: Option<&str>,
        sha256: &str,
        app_name: &str,
    ) -> Result<(MemoryItem, bool), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let ts = now_ms();

        let existing_id: Option<i64> = conn
            .query_row(
                "SELECT id FROM memories WHERE sha256 = ?1 ORDER BY updated_at DESC LIMIT 1",
                params![sha256],
                |row| row.get(0),
            )
            .ok();

        if let Some(id) = existing_id {
            conn.execute(
                "UPDATE memories SET updated_at = ?1, app_name = ?2 WHERE id = ?3",
                params![ts, app_name, id],
            )
            .map_err(|e| e.to_string())?;
            return Ok((Self::get_by_id_locked(&conn, id)?, true));
        }

        conn.execute(
            "INSERT INTO memories (kind, content_text, file_path, thumb_path, sha256, app_name, is_starred, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?7)",
            params![kind, content_text, file_path, thumb_path, sha256, app_name, ts],
        )
        .map_err(|e| e.to_string())?;
        let id = conn.last_insert_rowid();
        Ok((Self::get_by_id_locked(&conn, id)?, false))
    }

    pub fn save_image_memory(
        &self,
        img: &BgraImage,
        kind: &str,
        app_name: &str,
    ) -> Result<(MemoryItem, bool), String> {
        let sha = image_bgra_sha256(img);
        if self.has_recent_sha(&sha, 12_000) {
            return self.upsert_memory(kind, None, None, None, &sha, app_name);
        }
        let ts = now_ms();
        let short_sha = &sha[..12];
        let full_path = self.screenshots_dir.join(format!("{ts}_{short_sha}.png"));
        let thumb_path = self.thumbnails_dir.join(format!("{ts}_{short_sha}.jpg"));

        save_png(img, &full_path)?;
        let (tw, th) = fit_within(img.width, img.height, 240, 160);
        let thumb = resize_bgra(img, tw, th);
        let _ = save_jpeg(&thumb, &thumb_path);

        let full_str = full_path.to_string_lossy().to_string();
        let thumb_str = if thumb_path.exists() {
            Some(thumb_path.to_string_lossy().to_string())
        } else {
            None
        };
        let label = format!("{}×{} px", img.width, img.height);
        self.upsert_memory(
            kind,
            Some(&label),
            Some(&full_str),
            thumb_str.as_deref(),
            &sha,
            app_name,
        )
    }

    pub fn update_content_text(&self, id: i64, text: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let ts = now_ms();
        conn.execute(
            "UPDATE memories SET content_text = ?1, updated_at = ?2 WHERE id = ?3",
            params![text, ts, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_memories(
        &self,
        query: Option<&str>,
        filter: MemoryFilter,
        limit: usize,
    ) -> Result<Vec<MemoryItem>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let trimmed = query.unwrap_or("").trim();
        let filter_sql = match filter {
            MemoryFilter::All => "",
            MemoryFilter::Text => "AND m.kind = 'clipboard_text'",
            MemoryFilter::Image => "AND m.kind IN ('clipboard_image', 'screenshot')",
            MemoryFilter::Starred => "AND m.is_starred = 1",
        };

        if trimmed.is_empty() {
            let sql = format!(
                "SELECT m.id, m.kind, m.content_text, m.file_path, m.thumb_path, m.sha256, m.app_name, m.is_starred, m.created_at, m.updated_at
                 FROM memories m
                 WHERE 1=1 {filter_sql}
                 ORDER BY m.updated_at DESC
                 LIMIT ?1"
            );
            let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![limit as i64], Self::row_to_item)
                .map_err(|e| e.to_string())?;
            return Ok(rows.filter_map(Result::ok).collect());
        }

        // First try FTS5 prefix search (fast for ASCII/word queries).
        let fts_terms: Vec<String> = trimmed
            .split_whitespace()
            .filter(|t| !t.is_empty())
            .map(|t| format!("\"{}\"*", t.replace('"', "\"\"")))
            .collect();
        if !fts_terms.is_empty() {
            let fts_query = fts_terms.join(" ");
            let sql = format!(
                "SELECT m.id, m.kind, m.content_text, m.file_path, m.thumb_path, m.sha256, m.app_name, m.is_starred, m.created_at, m.updated_at
                 FROM memories_fts f
                 JOIN memories m ON m.id = f.rowid
                 WHERE memories_fts MATCH ?1 {filter_sql}
                 ORDER BY m.updated_at DESC
                 LIMIT ?2"
            );
            if let Ok(mut stmt) = conn.prepare(&sql) {
                if let Ok(rows) = stmt.query_map(params![fts_query, limit as i64], Self::row_to_item)
                {
                    let found: Vec<MemoryItem> = rows.filter_map(Result::ok).collect();
                    if !found.is_empty() {
                        return Ok(found);
                    }
                }
            }
        }

        // Fallback LIKE search so CJK substrings match reliably.
        let like = format!("%{trimmed}%");
        let sql = format!(
            "SELECT m.id, m.kind, m.content_text, m.file_path, m.thumb_path, m.sha256, m.app_name, m.is_starred, m.created_at, m.updated_at
             FROM memories m
             WHERE (COALESCE(m.content_text, '') LIKE ?1 OR m.app_name LIKE ?1) {filter_sql}
             ORDER BY m.updated_at DESC
             LIMIT ?2"
        );
        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![like, limit as i64], Self::row_to_item)
            .map_err(|e| e.to_string())?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn toggle_star(&self, id: i64) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE memories SET is_starred = CASE WHEN is_starred = 0 THEN 1 ELSE 0 END WHERE id = ?1",
            params![id],
        )
        .map_err(|e| e.to_string())?;
        let starred: i64 = conn
            .query_row(
                "SELECT is_starred FROM memories WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        Ok(starred != 0)
    }

    pub fn delete_memory(&self, id: i64) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        if let Ok(item) = Self::get_by_id_locked(&conn, id) {
            remove_files_if_present(item.file_path.as_deref(), item.thumb_path.as_deref());
        }
        conn.execute("DELETE FROM memories WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn cleanup_expired(&self) -> usize {
        let mut removed = 0usize;
        if let Ok(conn) = self.conn.lock() {
            let cutoff = now_ms() - SEVEN_DAYS_MS;
            if let Ok(mut stmt) = conn.prepare(
                "SELECT id, file_path, thumb_path FROM memories WHERE is_starred = 0 AND updated_at < ?1",
            ) {
                let rows: Vec<(i64, Option<String>, Option<String>)> = stmt
                    .query_map(params![cutoff], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                    .ok()
                    .map(|it| it.filter_map(Result::ok).collect())
                    .unwrap_or_default();
                removed = rows.len();
                for (id, fp, tp) in rows {
                    remove_files_if_present(fp.as_deref(), tp.as_deref());
                    let _ = conn.execute("DELETE FROM memories WHERE id = ?1", params![id]);
                }
            }
        }
        removed
    }
}

fn remove_files_if_present(file_path: Option<&str>, thumb_path: Option<&str>) {
    for p in [file_path, thumb_path].into_iter().flatten() {
        let path = Path::new(p);
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("buddy_v2_db_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn dedup_search_filters_and_cjk_fallback() {
        let dir = temp_dir("search");
        let db = MemoryDb::open_at(&dir).unwrap();

        let (a, m1) = db
            .upsert_memory("clipboard_text", Some("cargo build release"), None, None, "sha1", "code.exe")
            .unwrap();
        assert!(!m1);
        let (a2, m2) = db
            .upsert_memory("clipboard_text", Some("cargo build release"), None, None, "sha1", "wt.exe")
            .unwrap();
        assert!(m2);
        assert_eq!(a.id, a2.id);

        let (b, _) = db
            .upsert_memory("clipboard_text", Some("这是一段中文剪贴板测试"), None, None, "sha2", "wechat.exe")
            .unwrap();
        let (c, _) = db
            .upsert_memory("screenshot", Some("1280×720 px"), None, None, "sha3", "snip.exe")
            .unwrap();
        db.toggle_star(b.id).unwrap();

        assert_eq!(db.list_memories(None, MemoryFilter::All, 20).unwrap().len(), 3);
        assert_eq!(db.list_memories(None, MemoryFilter::Text, 20).unwrap().len(), 2);
        assert_eq!(db.list_memories(None, MemoryFilter::Image, 20).unwrap().len(), 1);
        assert_eq!(db.list_memories(None, MemoryFilter::Starred, 20).unwrap().len(), 1);

        // FTS5 prefix match
        let ascii = db.list_memories(Some("carb"), MemoryFilter::All, 20).unwrap();
        assert!(ascii.is_empty());
        let ascii_hit = db.list_memories(Some("rele"), MemoryFilter::All, 20).unwrap();
        assert_eq!(ascii_hit.len(), 1);
        assert_eq!(ascii_hit[0].id, a.id);

        // CJK substring fallback
        let cjk_hit = db.list_memories(Some("中文剪贴"), MemoryFilter::All, 20).unwrap();
        assert_eq!(cjk_hit.len(), 1);
        assert_eq!(cjk_hit[0].id, b.id);

        // Updating OCR text makes image searchable
        db.update_content_text(c.id, "Invoice Total 4299").unwrap();
        let ocr_hit = db.list_memories(Some("Invoice"), MemoryFilter::Image, 20).unwrap();
        assert_eq!(ocr_hit.len(), 1);
        assert_eq!(ocr_hit[0].id, c.id);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_protects_starred_and_delete_removes_files() {
        let dir = temp_dir("cleanup");
        let db = MemoryDb::open_at(&dir).unwrap();
        let fp = db.screenshots_dir.join("old.png");
        let tp = db.thumbnails_dir.join("old.jpg");
        std::fs::write(&fp, b"png").unwrap();
        std::fs::write(&tp, b"jpg").unwrap();

        let (old_item, _) = db
            .upsert_memory(
                "screenshot",
                Some("old"),
                Some(&fp.to_string_lossy()),
                Some(&tp.to_string_lossy()),
                "old_sha",
                "app",
            )
            .unwrap();
        let (star_item, _) = db
            .upsert_memory("clipboard_text", Some("keep me"), None, None, "keep_sha", "app")
            .unwrap();
        db.toggle_star(star_item.id).unwrap();

        let eight_days_ago = now_ms() - 8 * 24 * 60 * 60 * 1000;
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "UPDATE memories SET updated_at = ?1 WHERE id IN (?2, ?3)",
                params![eight_days_ago, old_item.id, star_item.id],
            )
            .unwrap();
        }

        let removed = db.cleanup_expired();
        assert_eq!(removed, 1);
        assert!(!fp.exists());
        assert!(!tp.exists());
        assert!(db.get_by_id(star_item.id).is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
