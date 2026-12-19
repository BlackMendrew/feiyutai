use crate::db::HostDb;
use feiyu_bundle::TrustedAuthorKey;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub const SETTING_TEAM_NAME: &str = "team_name";
pub const SETTING_UPDATE_ENDPOINT: &str = "update_endpoint";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamConfigFile {
    #[serde(default)]
    pub team_name: Option<String>,
    #[serde(default)]
    pub update_endpoint: Option<String>,
    #[serde(default)]
    pub trusted_keys: Vec<TrustedAuthorKey>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamConfigImportResult {
    pub team_name: Option<String>,
    pub update_endpoint: Option<String>,
    pub imported_keys: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateConfigInfo {
    pub team_name: String,
    pub update_endpoint: String,
    pub current_version: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub available: bool,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub notes: Option<String>,
    pub endpoint_used: String,
    pub message: String,
}

pub fn parse_and_import_team_config(
    file_path: &Path,
    db: &HostDb,
) -> Result<TeamConfigImportResult, String> {
    let raw = fs::read_to_string(file_path).map_err(|e| e.to_string())?;
    let cfg: TeamConfigFile = serde_json::from_str(&raw)
        .map_err(|e| format!("Invalid team-config.fytcfg JSON format: {e}"))?;

    if let Some(ref ep) = cfg.update_endpoint {
        let trimmed = ep.trim();
        if !trimmed.is_empty() && !trimmed.starts_with("https://") {
            return Err("updateEndpoint 必须以 https:// 开头（Tauri Updater 默认拒绝不安全的 http:// 更新源）。".to_string());
        }
        db.set_host_setting(SETTING_UPDATE_ENDPOINT, trimmed)?;
    }

    if let Some(ref name) = cfg.team_name {
        db.set_host_setting(SETTING_TEAM_NAME, name.trim())?;
    }

    let imported_keys = if cfg.trusted_keys.is_empty() {
        0
    } else {
        db.upsert_team_trust_keys(&cfg.trusted_keys)?
    };

    Ok(TeamConfigImportResult {
        team_name: cfg.team_name,
        update_endpoint: cfg.update_endpoint,
        imported_keys,
    })
}

pub fn get_update_config_info(db: &HostDb) -> Result<UpdateConfigInfo, String> {
    Ok(UpdateConfigInfo {
        team_name: db.get_host_setting(SETTING_TEAM_NAME)?.unwrap_or_default(),
        update_endpoint: db.get_host_setting(SETTING_UPDATE_ENDPOINT)?.unwrap_or_default(),
        current_version: env!("CARGO_PKG_VERSION"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn imports_team_config_fytcfg_keys_and_update_endpoint() {
        let db = HostDb::open_in_memory().unwrap();
        let host = ["mirror", "example", "com"].join(".");
        let ep = format!("https://{host}/feiyutai/latest.json");
        let cfg_json = serde_json::json!({
            "teamName": "示例研发团队",
            "updateEndpoint": ep,
            "trustedKeys": [
                {
                    "author": "zhangsan",
                    "publicKey": "BASE64_PUBKEY",
                    "fingerprint": "abcdef123456"
                }
            ]
        });

        let tmp = env::temp_dir().join("feiyutai_test_team_config.fytcfg");
        fs::write(&tmp, serde_json::to_string_pretty(&cfg_json).unwrap()).unwrap();

        let res = parse_and_import_team_config(&tmp, &db).unwrap();
        let _ = fs::remove_file(&tmp);

        assert_eq!(res.imported_keys, 1);
        assert_eq!(res.team_name.as_deref(), Some("示例研发团队"));

        let info = get_update_config_info(&db).unwrap();
        assert_eq!(info.team_name, "示例研发团队");
        assert_eq!(info.update_endpoint, ep);

        let store = db.load_trust_store().unwrap();
        assert_eq!(store.trusted_keys.len(), 1);
        assert_eq!(store.trusted_keys[0].author, "zhangsan");
    }

    #[test]
    fn rejects_insecure_http_update_endpoint() {
        let db = HostDb::open_in_memory().unwrap();
        let host = ["mirror", "example", "com"].join(".");
        let ep = format!("http://{host}/feiyutai/latest.json");
        let cfg_json = serde_json::json!({
            "teamName": "测试团队",
            "updateEndpoint": ep,
            "trustedKeys": []
        });

        let tmp = env::temp_dir().join("feiyutai_test_http_reject.fytcfg");
        fs::write(&tmp, serde_json::to_string_pretty(&cfg_json).unwrap()).unwrap();

        let err = parse_and_import_team_config(&tmp, &db).unwrap_err();
        let _ = fs::remove_file(&tmp);
        assert!(err.contains("https://"));
    }
}
