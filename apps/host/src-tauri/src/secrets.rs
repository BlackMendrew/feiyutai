use crate::db::HostDb;
use feiyu_contract::{url_matches_pattern, FeiyuError};
use regex::Regex;
use std::collections::HashSet;

const KEYRING_SERVICE: &str = "com.feiyutai.host.secrets";

pub trait SecretBackend: Send + Sync {
    fn set_secret(&self, alias: &str, value: &str) -> Result<(), String>;
    fn get_secret(&self, alias: &str) -> Result<Option<String>, String>;
    fn delete_secret(&self, alias: &str) -> Result<(), String>;
}

pub struct OsKeyringBackend;

impl SecretBackend for OsKeyringBackend {
    fn set_secret(&self, alias: &str, value: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, alias).map_err(|e| e.to_string())?;
        entry.set_password(value).map_err(|e| e.to_string())
    }

    fn get_secret(&self, alias: &str) -> Result<Option<String>, String> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, alias).map_err(|e| e.to_string())?;
        match entry.get_password() {
            Ok(pw) => Ok(Some(pw)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn delete_secret(&self, alias: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, alias).map_err(|e| e.to_string())?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// Resolve all `{{secret:alias}}` placeholders in `raw` ONLY IF:
/// 1. The calling tool has been granted `secret:use:<alias>`,
/// 2. The alias exists in the host secret vault & SQLite domain binding table,
/// 3. `target_url` strictly matches the host-configured domain binding pattern.
/// Returns `(resolved_string, injected_plaintext_values)`.
pub fn resolve_secret_templates(
    raw: &str,
    target_url: &str,
    granted_permissions: &HashSet<String>,
    db: &HostDb,
    backend: &dyn SecretBackend,
) -> Result<(String, Vec<String>), FeiyuError> {
    let re = Regex::new(r"\{\{secret:([a-zA-Z0-9_-]+)\}\}").unwrap();
    let mut output = String::with_capacity(raw.len());
    let mut injected = Vec::new();
    let mut last_end = 0;

    for cap in re.captures_iter(raw) {
        let m = cap.get(0).unwrap();
        let alias = &cap[1];
        output.push_str(&raw[last_end..m.start()]);

        let required_perm = format!("secret:use:{alias}");
        if !granted_permissions.contains(&required_perm) {
            return Err(FeiyuError::new(
                "PERMISSION_DENIED",
                format!("Tool is not authorized to use secret '{alias}'"),
                format!("Declare '{required_perm}' in manifest.json and approve it during import."),
            ));
        }

        let binding = db
            .get_secret_binding(alias)
            .map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e, "Check host database."))?
            .ok_or_else(|| {
                FeiyuError::new(
                    "SECRET_NOT_FOUND",
                    format!("Secret alias '{alias}' is not configured in Feiyutai vault"),
                    "请在肥鱼台宿主“凭证保险箱”中创建对应别名的凭证，并绑定允许注入的域名模式。",
                )
            })?;

        if !url_matches_pattern(target_url, &binding.url_pattern) {
            return Err(FeiyuError::new(
                "SECRET_DOMAIN_MISMATCH",
                format!(
                    "Target URL '{target_url}' does not match bound domain pattern '{}' for secret '{alias}'",
                    binding.url_pattern
                ),
                "凭证仅允许注入到宿主配置的目标域名，请核对请求 URL 或在宿主凭证保险箱更新域名绑定。",
            ));
        }

        let plaintext = backend
            .get_secret(alias)
            .map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e, "Failed to read OS keychain."))?
            .ok_or_else(|| {
                FeiyuError::new(
                    "SECRET_NOT_FOUND",
                    format!("Secret value for '{alias}' not found in OS keychain"),
                    "请在宿主“凭证保险箱”中重新保存该凭证。",
                )
            })?;

        if !plaintext.is_empty() {
            injected.push(plaintext.clone());
        }
        output.push_str(&plaintext);
        last_end = m.end();
    }

    output.push_str(&raw[last_end..]);
    Ok((output, injected))
}

/// Scrub any injected secret plaintext from HTTP responses or diagnostic logs.
pub fn redact_secrets(text: &str, secrets: &[String]) -> String {
    let mut scrubbed = text.to_string();
    for s in secrets {
        if !s.is_empty() {
            scrubbed = scrubbed.replace(s, "***");
        }
    }
    scrubbed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    struct MemorySecretBackend(Mutex<HashMap<String, String>>);

    impl SecretBackend for MemorySecretBackend {
        fn set_secret(&self, alias: &str, value: &str) -> Result<(), String> {
            self.0.lock().unwrap().insert(alias.into(), value.into());
            Ok(())
        }
        fn get_secret(&self, alias: &str) -> Result<Option<String>, String> {
            Ok(self.0.lock().unwrap().get(alias).cloned())
        }
        fn delete_secret(&self, alias: &str) -> Result<(), String> {
            self.0.lock().unwrap().remove(alias);
            Ok(())
        }
    }

    #[test]
    fn injects_secret_only_on_bound_domain_and_redacts_echo() {
        let db = HostDb::open_in_memory().unwrap();
        let backend = MemorySecretBackend(Mutex::new(HashMap::new()));

        db.upsert_secret_binding("oa_token", "https://oa.example.com/api/*")
            .unwrap();
        backend.set_secret("oa_token", "SUPER_SECRET_123").unwrap();

        let mut granted = HashSet::new();
        granted.insert("secret:use:oa_token".to_string());

        let allowed_url = ["https://oa.example.com", "/api/orders"].concat();
        let (resolved, injected) = resolve_secret_templates(
            "Bearer {{secret:oa_token}}",
            &allowed_url,
            &granted,
            &db,
            &backend,
        )
        .unwrap();
        assert_eq!(resolved, "Bearer SUPER_SECRET_123");
        assert_eq!(injected, vec!["SUPER_SECRET_123"]);

        // Echo redaction
        let response = "echoed: Bearer SUPER_SECRET_123 ok";
        assert_eq!(redact_secrets(response, &injected), "echoed: Bearer *** ok");

        // Domain mismatch MUST be rejected
        let wrong_url = ["https://oa.example.com", "/public/leak"].concat();
        let err = resolve_secret_templates(
            "Bearer {{secret:oa_token}}",
            &wrong_url,
            &granted,
            &db,
            &backend,
        )
        .unwrap_err();
        assert_eq!(err.code, "SECRET_DOMAIN_MISMATCH");
    }

    #[test]
    fn os_keyring_backend_persists_across_entries() {
        let alias = format!("__feiyutai_test_{}__", uuid::Uuid::new_v4());
        let backend = OsKeyringBackend;
        backend.set_secret(&alias, "persisted-value-123").unwrap();
        let fetched = backend.get_secret(&alias).unwrap();
        assert_eq!(fetched.as_deref(), Some("persisted-value-123"));
        backend.delete_secret(&alias).unwrap();
        assert_eq!(backend.get_secret(&alias).unwrap(), None);
    }
}
