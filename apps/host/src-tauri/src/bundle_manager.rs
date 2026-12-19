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

    let mut permissions = Vec::new();
    let mut has_new_perm = false;
    for p in &verified.manifest.permissions {
        let risk = classify_permission_risk(p);
        let is_new = existing.is_some() && !existing_perms.contains(p);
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

    // Only allow subset of declared permissions; enforce Red block again at install time
    let declared: HashSet<&String> = verified.manifest.permissions.iter().collect();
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
        permissions: verified.manifest.permissions,
        granted_permissions: granted,
        has_custom_view: verified.manifest.entry.view.is_some(),
        install_dir: install_dir.display().to_string(),
        updated_at: Utc::now().to_rfc3339(),
    };

    db.upsert_installed_tool(&record)?;
    Ok(record)
}
