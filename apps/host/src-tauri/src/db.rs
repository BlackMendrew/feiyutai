use chrono::Utc;
use feiyu_bundle::{TeamTrustStore, TrustedAuthorKey};
use feiyu_contract::{FeiyuError, TriggerSpec};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

pub const STORAGE_QUOTA_BYTES: usize = 50 * 1024 * 1024; // 50 MB per tool_id

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledToolRecord {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub fingerprint: String,
    pub public_key: String,
    pub trust_level: String,
    pub permissions: Vec<String>,
    pub granted_permissions: Vec<String>,
    pub has_custom_view: bool,
    pub install_dir: String,
    pub updated_at: String,
    #[serde(default)]
    pub triggers: Vec<TriggerSpec>,
    #[serde(default)]
    pub enabled_triggers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretBindingRecord {
    pub alias: String,
    pub url_pattern: String,
    pub updated_at: String,
}

pub struct HostDb {
    conn: Mutex<Connection>,
}

impl HostDb {
    pub fn open(db_path: &Path) -> Result<Self, String> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let conn = Connection::open(db_path).map_err(|e| e.to_string())?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            CREATE TABLE IF NOT EXISTS team_trust_keys (
                fingerprint TEXT PRIMARY KEY,
                author TEXT NOT NULL,
                public_key TEXT NOT NULL,
                added_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS pinned_tools (
                tool_id TEXT PRIMARY KEY,
                fingerprint TEXT NOT NULL,
                pinned_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS installed_tools (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                version TEXT NOT NULL,
                author TEXT NOT NULL,
                description TEXT NOT NULL,
                fingerprint TEXT NOT NULL,
                public_key TEXT NOT NULL,
                trust_level TEXT NOT NULL,
                permissions_json TEXT NOT NULL,
                granted_permissions_json TEXT NOT NULL,
                has_custom_view INTEGER NOT NULL,
                install_dir TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                triggers_json TEXT NOT NULL DEFAULT '[]',
                enabled_triggers_json TEXT NOT NULL DEFAULT '[]'
            );
            CREATE TABLE IF NOT EXISTS tool_kv (
                tool_id TEXT NOT NULL,
                key TEXT NOT NULL,
                value_json TEXT NOT NULL,
                size_bytes INTEGER NOT NULL,
                updated_at TEXT NOT NULL,
                PRIMARY KEY (tool_id, key)
            );
            CREATE TABLE IF NOT EXISTS secret_bindings (
                alias TEXT PRIMARY KEY,
                url_pattern TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS host_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            ",
        )
        .map_err(|e| e.to_string())?;

        // Safe schema migration for existing v0.1~v0.3 databases missing trigger columns
        let mut stmt = conn
            .prepare("PRAGMA table_info(installed_tools)")
            .map_err(|e| e.to_string())?;
        let existing_cols: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);

        if !existing_cols.iter().any(|c| c == "triggers_json") {
            conn.execute(
                "ALTER TABLE installed_tools ADD COLUMN triggers_json TEXT NOT NULL DEFAULT '[]'",
                [],
            )
            .map_err(|e| e.to_string())?;
        }
        if !existing_cols.iter().any(|c| c == "enabled_triggers_json") {
            conn.execute(
                "ALTER TABLE installed_tools ADD COLUMN enabled_triggers_json TEXT NOT NULL DEFAULT '[]'",
                [],
            )
            .map_err(|e| e.to_string())?;
        }

        Ok(())
    }

    // --- Host Settings (AI Proxy, Team Config, Update Endpoint) ---

    pub fn get_host_setting(&self, key: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.query_row(
            "SELECT value FROM host_settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn set_host_setting(&self, key: &str, value: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO host_settings (key, value, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, value, now],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    // --- Team Trust & TOFU Pinning ---

    pub fn load_trust_store(&self) -> Result<TeamTrustStore, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;

        let mut stmt = conn
            .prepare("SELECT author, public_key, fingerprint FROM team_trust_keys ORDER BY author")
            .map_err(|e| e.to_string())?;
        let trusted_keys = stmt
            .query_map([], |row| {
                Ok(TrustedAuthorKey {
                    author: row.get(0)?,
                    public_key: row.get(1)?,
                    fingerprint: row.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;

        let mut pin_stmt = conn
            .prepare("SELECT tool_id, fingerprint FROM pinned_tools")
            .map_err(|e| e.to_string())?;
        let mut pinned_tools = HashMap::new();
        let rows = pin_stmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        for r in rows {
            let (id, fp) = r.map_err(|e| e.to_string())?;
            pinned_tools.insert(id, fp);
        }

        Ok(TeamTrustStore {
            trusted_keys,
            pinned_tools,
        })
    }

    pub fn upsert_team_trust_keys(&self, keys: &[TrustedAuthorKey]) -> Result<usize, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let now = Utc::now().to_rfc3339();
        let mut count = 0;
        for k in keys {
            conn.execute(
                "INSERT INTO team_trust_keys (fingerprint, author, public_key, added_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(fingerprint) DO UPDATE SET author = excluded.author, public_key = excluded.public_key",
                params![k.fingerprint, k.author, k.public_key, now],
            )
            .map_err(|e| e.to_string())?;
            count += 1;
        }
        Ok(count)
    }

    pub fn pin_tool_if_absent(&self, tool_id: &str, fingerprint: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT OR IGNORE INTO pinned_tools (tool_id, fingerprint, pinned_at) VALUES (?1, ?2, ?3)",
            params![tool_id, fingerprint, now],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    // --- Installed Tools ---

    pub fn upsert_installed_tool(&self, tool: &InstalledToolRecord) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let perms_json = serde_json::to_string(&tool.permissions).map_err(|e| e.to_string())?;
        let granted_json =
            serde_json::to_string(&tool.granted_permissions).map_err(|e| e.to_string())?;
        let triggers_json = serde_json::to_string(&tool.triggers).map_err(|e| e.to_string())?;
        let enabled_triggers_json =
            serde_json::to_string(&tool.enabled_triggers).map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO installed_tools
             (id, name, version, author, description, fingerprint, public_key, trust_level,
              permissions_json, granted_permissions_json, has_custom_view, install_dir, updated_at,
              triggers_json, enabled_triggers_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(id) DO UPDATE SET
               name=excluded.name, version=excluded.version, author=excluded.author,
               description=excluded.description, fingerprint=excluded.fingerprint,
               public_key=excluded.public_key, trust_level=excluded.trust_level,
               permissions_json=excluded.permissions_json,
               granted_permissions_json=excluded.granted_permissions_json,
               has_custom_view=excluded.has_custom_view,
               install_dir=excluded.install_dir,
               updated_at=excluded.updated_at,
               triggers_json=excluded.triggers_json,
               enabled_triggers_json=excluded.enabled_triggers_json",
            params![
                tool.id,
                tool.name,
                tool.version,
                tool.author,
                tool.description,
                tool.fingerprint,
                tool.public_key,
                tool.trust_level,
                perms_json,
                granted_json,
                if tool.has_custom_view { 1 } else { 0 },
                tool.install_dir,
                tool.updated_at,
                triggers_json,
                enabled_triggers_json,
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_tool_enabled_triggers(
        &self,
        tool_id: &str,
        enabled_triggers: &[String],
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let raw = serde_json::to_string(enabled_triggers).map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE installed_tools SET enabled_triggers_json = ?1 WHERE id = ?2",
            params![raw, tool_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_installed_tool(&self, tool_id: &str) -> Result<Option<InstalledToolRecord>, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.query_row(
            "SELECT id, name, version, author, description, fingerprint, public_key, trust_level,
                    permissions_json, granted_permissions_json, has_custom_view, install_dir, updated_at,
                    triggers_json, enabled_triggers_json
             FROM installed_tools WHERE id = ?1",
            params![tool_id],
            Self::map_tool_row,
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn list_installed_tools(&self) -> Result<Vec<InstalledToolRecord>, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, version, author, description, fingerprint, public_key, trust_level,
                        permissions_json, granted_permissions_json, has_custom_view, install_dir, updated_at,
                        triggers_json, enabled_triggers_json
                 FROM installed_tools ORDER BY updated_at DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], Self::map_tool_row)
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn remove_installed_tool(&self, tool_id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute("DELETE FROM installed_tools WHERE id = ?1", params![tool_id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn map_tool_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<InstalledToolRecord> {
        let perms_raw: String = row.get(8)?;
        let granted_raw: String = row.get(9)?;
        let has_custom_view_int: i64 = row.get(10)?;
        let triggers_raw: String = row.get(13)?;
        let enabled_triggers_raw: String = row.get(14)?;
        Ok(InstalledToolRecord {
            id: row.get(0)?,
            name: row.get(1)?,
            version: row.get(2)?,
            author: row.get(3)?,
            description: row.get(4)?,
            fingerprint: row.get(5)?,
            public_key: row.get(6)?,
            trust_level: row.get(7)?,
            permissions: serde_json::from_str(&perms_raw).unwrap_or_default(),
            granted_permissions: serde_json::from_str(&granted_raw).unwrap_or_default(),
            has_custom_view: has_custom_view_int != 0,
            install_dir: row.get(11)?,
            updated_at: row.get(12)?,
            triggers: serde_json::from_str(&triggers_raw).unwrap_or_default(),
            enabled_triggers: serde_json::from_str(&enabled_triggers_raw).unwrap_or_default(),
        })
    }

    // --- Isolated Tool KV Storage (50 MB quota per tool_id) ---

    pub fn kv_get(&self, tool_id: &str, key: &str) -> Result<Option<Value>, FeiyuError> {
        let conn = self.conn.lock().map_err(|_| {
            FeiyuError::new("HOST_INTERNAL_ERROR", "DB lock poisoned", "Restart host.")
        })?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value_json FROM tool_kv WHERE tool_id = ?1 AND key = ?2",
                params![tool_id, key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Retry."))?;

        match raw {
            Some(s) => {
                let v = serde_json::from_str(&s).map_err(|e| {
                    FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Corrupted KV value.")
                })?;
                Ok(Some(v))
            }
            None => Ok(None),
        }
    }

    pub fn kv_set(&self, tool_id: &str, key: &str, value: &Value) -> Result<(), FeiyuError> {
        let serialized = serde_json::to_string(value).map_err(|e| {
            FeiyuError::new("INVALID_ARGUMENT", e.to_string(), "Value must be JSON serializable.")
        })?;
        let new_size = key.len() + serialized.len();

        let conn = self.conn.lock().map_err(|_| {
            FeiyuError::new("HOST_INTERNAL_ERROR", "DB lock poisoned", "Restart host.")
        })?;

        let existing_other_total: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(size_bytes), 0) FROM tool_kv WHERE tool_id = ?1 AND key != ?2",
                params![tool_id, key],
                |row| row.get(0),
            )
            .map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Retry."))?;

        if (existing_other_total as usize) + new_size > STORAGE_QUOTA_BYTES {
            return Err(FeiyuError::new(
                "STORAGE_QUOTA_EXCEEDED",
                format!("Storage quota of {} bytes exceeded for tool '{tool_id}'", STORAGE_QUOTA_BYTES),
                "请清理历史缓存数据，避免将大体积图片或文件内容直接存入 storage。",
            ));
        }

        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO tool_kv (tool_id, key, value_json, size_bytes, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(tool_id, key) DO UPDATE SET
               value_json = excluded.value_json,
               size_bytes = excluded.size_bytes,
               updated_at = excluded.updated_at",
            params![tool_id, key, serialized, new_size as i64, now],
        )
        .map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Retry."))?;
        Ok(())
    }

    pub fn kv_remove(&self, tool_id: &str, key: &str) -> Result<(), FeiyuError> {
        let conn = self.conn.lock().map_err(|_| {
            FeiyuError::new("HOST_INTERNAL_ERROR", "DB lock poisoned", "Restart host.")
        })?;
        conn.execute(
            "DELETE FROM tool_kv WHERE tool_id = ?1 AND key = ?2",
            params![tool_id, key],
        )
        .map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Retry."))?;
        Ok(())
    }

    pub fn kv_list_keys(&self, tool_id: &str, prefix: Option<&str>) -> Result<Vec<String>, FeiyuError> {
        let conn = self.conn.lock().map_err(|_| {
            FeiyuError::new("HOST_INTERNAL_ERROR", "DB lock poisoned", "Restart host.")
        })?;
        let mut stmt = conn
            .prepare("SELECT key FROM tool_kv WHERE tool_id = ?1 ORDER BY key")
            .map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Retry."))?;
        let rows = stmt
            .query_map(params![tool_id], |row| row.get::<_, String>(0))
            .map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Retry."))?;
        let mut keys = Vec::new();
        for r in rows {
            let k = r.map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Retry."))?;
            if let Some(p) = prefix {
                if !k.starts_with(p) {
                    continue;
                }
            }
            keys.push(k);
        }
        Ok(keys)
    }

    // --- Host-managed Secret Domain Bindings ---

    pub fn upsert_secret_binding(&self, alias: &str, url_pattern: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO secret_bindings (alias, url_pattern, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(alias) DO UPDATE SET url_pattern = excluded.url_pattern, updated_at = excluded.updated_at",
            params![alias, url_pattern, now],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_secret_binding(&self, alias: &str) -> Result<Option<SecretBindingRecord>, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.query_row(
            "SELECT alias, url_pattern, updated_at FROM secret_bindings WHERE alias = ?1",
            params![alias],
            |row| {
                Ok(SecretBindingRecord {
                    alias: row.get(0)?,
                    url_pattern: row.get(1)?,
                    updated_at: row.get(2)?,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn list_secret_bindings(&self) -> Result<Vec<SecretBindingRecord>, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare("SELECT alias, url_pattern, updated_at FROM secret_bindings ORDER BY alias")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok(SecretBindingRecord {
                    alias: row.get(0)?,
                    url_pattern: row.get(1)?,
                    updated_at: row.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn delete_secret_binding(&self, alias: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute("DELETE FROM secret_bindings WHERE alias = ?1", params![alias])
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn isolates_kv_storage_by_tool_id() {
        let db = HostDb::open_in_memory().unwrap();
        db.kv_set("com.example.a", "token", &json!("val_a")).unwrap();
        db.kv_set("com.example.b", "token", &json!("val_b")).unwrap();

        assert_eq!(db.kv_get("com.example.a", "token").unwrap(), Some(json!("val_a")));
        assert_eq!(db.kv_get("com.example.b", "token").unwrap(), Some(json!("val_b")));
        assert_eq!(db.kv_list_keys("com.example.a", None).unwrap(), vec!["token"]);

        db.kv_remove("com.example.a", "token").unwrap();
        assert_eq!(db.kv_get("com.example.a", "token").unwrap(), None);
        assert_eq!(db.kv_get("com.example.b", "token").unwrap(), Some(json!("val_b")));
    }

    #[test]
    fn manages_trust_keys_secret_bindings_and_host_settings() {
        let db = HostDb::open_in_memory().unwrap();
        db.upsert_team_trust_keys(&[TrustedAuthorKey {
            author: "alice".into(),
            public_key: "PUBKEY".into(),
            fingerprint: "fp123456".into(),
        }])
        .unwrap();
        db.pin_tool_if_absent("com.example.a", "fp123456").unwrap();
        // Second pin attempt must NOT overwrite existing TOFU pin
        db.pin_tool_if_absent("com.example.a", "evil_fp").unwrap();

        let store = db.load_trust_store().unwrap();
        assert_eq!(store.trusted_keys.len(), 1);
        assert_eq!(store.pinned_tools.get("com.example.a").map(String::as_str), Some("fp123456"));

        let host = ["oa", "example", "com"].join(".");
        let pat = format!("https://{host}/*");
        db.upsert_secret_binding("oa_token", &pat).unwrap();
        let binding = db.get_secret_binding("oa_token").unwrap().unwrap();
        assert_eq!(binding.url_pattern, pat);

        db.set_host_setting("ai_chat_model", "gpt-4o-mini").unwrap();
        assert_eq!(
            db.get_host_setting("ai_chat_model").unwrap().as_deref(),
            Some("gpt-4o-mini")
        );
    }
}
