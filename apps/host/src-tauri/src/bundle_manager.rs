use crate::db::{HostDb, InstalledToolRecord};
use chrono::Utc;
use feiyu_bundle::{evaluate_trust, verify_and_read_bundle, TrustLevel};
use feiyu_contract::{classify_permission_risk, RiskLevel};
use semver::Version;
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionItem {
    pub permission: String,
    pub risk: RiskLevel,
    pub is_new: bool,
    pub toggleable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleImportPreview {
    pub fyt_path: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub fingerprint: String,
    pub trust_level: String,
    pub existing_version: Option<String>,
    pub upgrade_kind: String, // "fresh" | "upgrade" | "same" | "downgrade"
    pub can_silent_upgrade: bool,
    pub permissions: Vec<PermissionItem>,
}

pub fn inspect_bundle_for_import(
    fyt_path: &Path,
    db: &HostDb,
) -> Result<BundleImportPreview, String> {
    let verified = verify_and_read_bundle(fyt_path).map_err(|e| e.to_string())?;
    let trust_store = db.load_trust_store()?;
    let trust_level = evaluate_trust(&verified, &trust_store).map_err(|e| e.to_string())?;

    let existing = db.get_installed_tool(&verified.manifest.id)?;
    let existing_perms: HashSet<String> = existing
        .as_ref()
        .map(|t| t.permissions.iter().cloned().collect())
        .unwrap_or_default();

    let (existing_version, upgrade_kind) = match &existing {
        None => (None, "fresh".to_string()),
        Some(prev) => {
            let prev_v = Version::parse(&prev.version).ok();
            let next_v = Version::parse(&verified.manifest.version).ok();
            let kind = match (prev_v, next_v) {
                (Some(p), Some(n)) if n > p => "upgrade",
                (Some(p), Some(n)) if n == p => "same",
                (Some(p), Some(n)) if n < p => "downgrade",
                _ => "upgrade",
            };
            (Some(prev.version.clone()), kind.to_string())
        }
    };

    let has_hotkey_trigger = verified
        .manifest
        .triggers
        .iter()
        .any(|t| t.trigger_type == "hotkey");
    let mut effective_declared = verified.manifest.permissions.clone();
    if has_hotkey_trigger
        && !effective_declared
            .iter()
            .any(|p| p == "trigger:hotkey" || p == "hotkey")
    {
        effective_declared.push("trigger:hotkey".to_string());
    }

    let mut permissions = Vec::new();
    let mut has_new_perm = false;
    for p in &effective_declared {
        let risk = classify_permission_risk(p);
        let is_new = existing.is_some()
            && !existing_perms.contains(p)
            && !(p == "trigger:hotkey" && existing_perms.contains("hotkey"));
        if is_new {
            has_new_perm = true;
        }
        permissions.push(PermissionItem {
            permission: p.clone(),
            risk,
            is_new,
            toggleable: risk == RiskLevel::Yellow,
        });
    }

    let can_silent_upgrade = upgrade_kind == "upgrade" && !has_new_perm;

    Ok(BundleImportPreview {
        fyt_path: fyt_path.display().to_string(),
        id: verified.manifest.id,
        name: verified.manifest.name,
        version: verified.manifest.version,
        author: verified.manifest.author,
        description: verified.manifest.description,
        fingerprint: verified.fingerprint,
        trust_level: match trust_level {
            TrustLevel::TeamTrusted => "teamTrusted".to_string(),
            TrustLevel::UntrustedSigned => "untrustedSigned".to_string(),
        },
        existing_version,
        upgrade_kind,
        can_silent_upgrade,
        permissions,
    })
}

pub fn install_verified_bundle(
    fyt_path: &Path,
    approved_permissions: &[String],
    tools_root: &Path,
    db: &HostDb,
) -> Result<InstalledToolRecord, String> {
    let verified = verify_and_read_bundle(fyt_path).map_err(|e| e.to_string())?;
    if !feiyu_contract::is_valid_tool_id(&verified.manifest.id) {
        return Err(format!(
            "Invalid tool id '{}': must match reverse-DNS format.",
            verified.manifest.id
        ));
    }
    let trust_store = db.load_trust_store()?;
    let trust_level = evaluate_trust(&verified, &trust_store).map_err(|e| e.to_string())?;

    let has_hotkey_trigger = verified
        .manifest
        .triggers
        .iter()
        .any(|t| t.trigger_type == "hotkey");
    let mut effective_permissions = verified.manifest.permissions.clone();
    if has_hotkey_trigger
        && !effective_permissions
            .iter()
            .any(|p| p == "trigger:hotkey" || p == "hotkey")
    {
        effective_permissions.push("trigger:hotkey".to_string());
    }

    // Only allow subset of declared (or synthesized trigger:hotkey) permissions; enforce Red block again at install time
    let declared: HashSet<&String> = effective_permissions.iter().collect();
    let mut granted = Vec::new();
    for p in approved_permissions {
        if !declared.contains(p) {
            continue;
        }
        if trust_level != TrustLevel::TeamTrusted && classify_permission_risk(p) == RiskLevel::Red {
            return Err(format!("Untrusted bundle cannot be granted Red permission '{p}'"));
        }
        granted.push(p.clone());
    }

    let install_dir = tools_root.join(&verified.manifest.id);
    if install_dir.exists() {
        fs::remove_dir_all(&install_dir).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&install_dir).map_err(|e| e.to_string())?;

    for (rel_path, bytes) in &verified.files {
        let dest = install_dir.join(rel_path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&dest, bytes).map_err(|e| e.to_string())?;
    }

    db.pin_tool_if_absent(&verified.manifest.id, &verified.fingerprint)?;

    let existing = db.get_installed_tool(&verified.manifest.id)?;
    let hotkey_perm_granted = granted
        .iter()
        .any(|p| p == "hotkey" || p == "trigger:hotkey");

    let enabled_triggers: Vec<String> = if !hotkey_perm_granted {
        Vec::new()
    } else if let Some(prev) = existing {
        let valid_handlers: HashSet<&str> = verified
            .manifest
            .triggers
            .iter()
            .filter(|t| t.trigger_type == "hotkey")
            .map(|t| t.handler.as_str())
            .collect();
        prev.enabled_triggers
            .into_iter()
            .filter(|h| valid_handlers.contains(h.as_str()))
            .collect()
    } else {
        verified
            .manifest
            .triggers
            .iter()
            .filter(|t| t.trigger_type == "hotkey")
            .map(|t| t.handler.clone())
            .collect()
    };

    let record = InstalledToolRecord {
        id: verified.manifest.id,
        name: verified.manifest.name,
        version: verified.manifest.version,
        author: verified.manifest.author,
        description: verified.manifest.description,
        fingerprint: verified.fingerprint,
        public_key: verified.public_key,
        trust_level: match trust_level {
            TrustLevel::TeamTrusted => "teamTrusted".to_string(),
            TrustLevel::UntrustedSigned => "untrustedSigned".to_string(),
        },
        permissions: effective_permissions,
        granted_permissions: granted,
        has_custom_view: verified.manifest.entry.view.is_some(),
        install_dir: install_dir.display().to_string(),
        updated_at: Utc::now().to_rfc3339(),
        triggers: verified.manifest.triggers,
        enabled_triggers,
    };

    db.upsert_installed_tool(&record)?;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use feiyu_bundle::{generate_developer_key, pack_bundle};

    #[test]
    fn hotkey_trigger_requires_yellow_permission_approval_even_if_omitted_in_manifest() {
        let tmp = std::env::temp_dir().join(format!("feiyutai_hotkey_gate_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let src_dir = tmp.join("tool_src");
        let tools_root = tmp.join("installed");
        fs::create_dir_all(&src_dir).unwrap();

        fs::write(
            src_dir.join("manifest.json"),
            r#"{
              "id": "com.example.hotkey-gate",
              "name": "Hotkey Gate Test",
              "version": "1.0.0",
              "author": "tester",
              "description": "test",
              "apiVersion": 1,
              "minHostVersion": "0.1.0",
              "platforms": ["windows", "macos"],
              "entry": { "logic": "tool.js", "view": null },
              "permissions": ["storage:kv"],
              "triggers": [{ "type": "hotkey", "keys": "CmdOrCtrl+Alt+K", "handler": "onKey" }]
            }"#,
        )
        .unwrap();
        fs::write(
            src_dir.join("tool.js"),
            "export default { triggers: { async onKey() { return { ok: true }; } } };",
        )
        .unwrap();

        let key = generate_developer_key("tester");
        let fyt_path = tmp.join("hotkey-gate.fyt");
        pack_bundle(&src_dir, &fyt_path, &key).unwrap();

        let db = HostDb::open_in_memory().unwrap();
        let preview = inspect_bundle_for_import(&fyt_path, &db).unwrap();
        let hk_perm = preview
            .permissions
            .iter()
            .find(|p| p.permission == "trigger:hotkey")
            .expect("inspect_bundle_for_import must surface trigger:hotkey");
        assert_eq!(hk_perm.risk, RiskLevel::Yellow);
        assert!(hk_perm.toggleable);

        // Installing without trigger:hotkey approved must keep enabled_triggers empty
        let rec_denied = install_verified_bundle(
            &fyt_path,
            &["storage:kv".to_string()],
            &tools_root,
            &db,
        )
        .unwrap();
        assert!(rec_denied.enabled_triggers.is_empty());

        // Fresh install with trigger:hotkey approved enables the hotkey trigger
        let db2 = HostDb::open_in_memory().unwrap();
        let rec_approved = install_verified_bundle(
            &fyt_path,
            &["storage:kv".to_string(), "trigger:hotkey".to_string()],
            &tools_root,
            &db2,
        )
        .unwrap();
        assert_eq!(rec_approved.enabled_triggers, vec!["onKey".to_string()]);

        let _ = fs::remove_dir_all(&tmp);
    }
}
