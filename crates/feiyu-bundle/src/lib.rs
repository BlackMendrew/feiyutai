use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chrono::Utc;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use feiyu_contract::{classify_permission_risk, Manifest, RiskLevel};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path};
use thiserror::Error;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const MAX_BUNDLE_ENTRIES: usize = 200;
pub const MAX_SINGLE_FILE_BYTES: u64 = 10 * 1024 * 1024; // 10 MB
pub const MAX_TOTAL_EXTRACTED_BYTES: u64 = 30 * 1024 * 1024; // 30 MB
pub const SIGNATURE_FILE_NAME: &str = "SIGNATURE";

const EXCLUDED_DIRS: &[&str] = &[
    ".git",
    "keys",
    "private",
    "node_modules",
    "target",
    "dist",
    ".vscode",
    ".idea",
];

#[derive(Debug, Error)]
pub enum BundleError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("ZIP error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Unsafe archive path rejected (Zip Slip defense): {0}")]
    UnsafePath(String),
    #[error("Symlink entry rejected: {0}")]
    SymlinkRejected(String),
    #[error("Duplicate or case-colliding ZIP entry rejected: {0}")]
    DuplicateEntry(String),
    #[error("Bundle exceeds entry limit ({MAX_BUNDLE_ENTRIES})")]
    TooManyEntries,
    #[error("File '{name}' exceeds single-file size limit ({MAX_SINGLE_FILE_BYTES} bytes)")]
    FileTooLarge { name: String },
    #[error("Bundle exceeds total extracted size limit ({MAX_TOTAL_EXTRACTED_BYTES} bytes)")]
    TotalSizeTooLarge,
    #[error("Missing required SIGNATURE file")]
    MissingSignature,
    #[error("Invalid Ed25519 signature or public key: {0}")]
    InvalidSignature(String),
    #[error("File digest mismatch for '{0}'")]
    DigestMismatch(String),
    #[error("Unsigned extra file detected in bundle: '{0}'")]
    UnsignedFile(String),
    #[error("Missing signed file in bundle: '{0}'")]
    MissingSignedFile(String),
    #[error("Missing required manifest.json")]
    MissingManifest,
    #[error("Invalid manifest tool id (must be reverse-DNS): '{0}'")]
    InvalidToolId(String),
    #[error("Invalid or missing manifest entry '{field}': '{value}'")]
    InvalidManifestEntry { field: String, value: String },
    #[error("TOFU key pinning violation for tool '{tool_id}': expected fingerprint {expected}, got {actual}")]
    KeyPinningViolation {
        tool_id: String,
        expected: String,
        actual: String,
    },
    #[error("Untrusted bundle cannot request high-risk (Red) permission: '{0}'")]
    RedPermissionBlocked(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeveloperKeyFile {
    pub algorithm: String,
    pub author: String,
    pub public_key: String,
    pub private_key: String,
    pub fingerprint: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureEnvelope {
    pub algorithm: String,
    pub public_key: String,
    pub fingerprint: String,
    pub signed_at: String,
    pub files: BTreeMap<String, String>,
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedAuthorKey {
    pub author: String,
    pub public_key: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamTrustStore {
    pub trusted_keys: Vec<TrustedAuthorKey>,
    #[serde(default)]
    pub pinned_tools: HashMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrustLevel {
    TeamTrusted,
    UntrustedSigned,
}

#[derive(Debug, Clone)]
pub struct VerifiedBundle {
    pub manifest: Manifest,
    pub public_key: String,
    pub fingerprint: String,
    pub files: BTreeMap<String, Vec<u8>>,
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

pub fn pubkey_fingerprint(public_key_bytes: &[u8]) -> String {
    sha256_hex(public_key_bytes)[..16].to_string()
}

pub fn generate_developer_key(author: impl Into<String>) -> DeveloperKeyFile {
    let signing_key = SigningKey::generate(&mut OsRng);
    let verifying_key = signing_key.verifying_key();
    let pub_bytes = verifying_key.to_bytes();
    let priv_bytes = signing_key.to_bytes();

    DeveloperKeyFile {
        algorithm: "ed25519".to_string(),
        author: author.into(),
        public_key: B64.encode(pub_bytes),
        private_key: B64.encode(priv_bytes),
        fingerprint: pubkey_fingerprint(&pub_bytes),
        created_at: Utc::now().to_rfc3339(),
    }
}

fn validate_relative_path(rel: &str) -> Result<(), BundleError> {
    if rel.is_empty() || rel.starts_with('/') || rel.starts_with('\\') || rel.contains('\\') {
        return Err(BundleError::UnsafePath(rel.to_string()));
    }
    let path = Path::new(rel);
    for comp in path.components() {
        match comp {
            Component::Normal(_) => {}
            _ => return Err(BundleError::UnsafePath(rel.to_string())),
        }
    }
    Ok(())
}

/// Default exclusion filter to prevent accidentally packing private keys, secrets,
/// nested .fyt bundles, OS junk, or dependency folders.
pub fn should_exclude_from_bundle(rel_path: &str) -> bool {
    let parts: Vec<&str> = rel_path.split('/').collect();
    for dir in &parts[..parts.len().saturating_sub(1)] {
        if EXCLUDED_DIRS.iter().any(|d| d.eq_ignore_ascii_case(dir)) {
            return true;
        }
    }
    let file_name = parts.last().copied().unwrap_or("");
    let lower = file_name.to_ascii_lowercase();

    if file_name == SIGNATURE_FILE_NAME
        || lower == ".ds_store"
        || lower == "thumbs.db"
        || lower == "team-trust.json"
        || lower == ".env"
        || lower.starts_with(".env.")
        || lower.ends_with(".fyt")
        || lower.ends_with(".fytcfg")
        || lower.ends_with(".pem")
        || lower.ends_with(".p12")
        || lower.ends_with(".pfx")
        || lower.ends_with(".sig")
        || lower.ends_with(".key")
        || lower.contains(".key.")
        || lower.starts_with("feiyutai-dev-key")
    {
        return true;
    }
    false
}

pub fn pack_bundle(
    source_dir: &Path,
    output_path: &Path,
    key_file: &DeveloperKeyFile,
) -> Result<SignatureEnvelope, BundleError> {
    let priv_bytes = B64
        .decode(&key_file.private_key)
        .map_err(|e| BundleError::InvalidSignature(e.to_string()))?;
    let priv_arr: [u8; 32] = priv_bytes
        .try_into()
        .map_err(|_| BundleError::InvalidSignature("private key must be 32 bytes".into()))?;
    let signing_key = SigningKey::from_bytes(&priv_arr);
    let verifying_key = signing_key.verifying_key();
    let pub_bytes = verifying_key.to_bytes();

    let mut file_map: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut seen_lower: HashSet<String> = HashSet::new();
    let mut total_size: u64 = 0;

    for entry in WalkDir::new(source_dir).follow_links(false) {
        let entry = entry.map_err(|e| BundleError::Io(std::io::Error::other(e.to_string())))?;
        let path = entry.path();
        if path == source_dir {
            continue;
        }
        let rel = path
            .strip_prefix(source_dir)
            .map_err(|_| BundleError::UnsafePath(path.display().to_string()))?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");

        if entry.file_type().is_dir() {
            continue;
        }
        if should_exclude_from_bundle(&rel_str) {
            continue;
        }
        if entry.file_type().is_symlink() {
            return Err(BundleError::SymlinkRejected(path.display().to_string()));
        }
        validate_relative_path(&rel_str)?;

        let lower_key = rel_str.to_ascii_lowercase();
        if !seen_lower.insert(lower_key) {
            return Err(BundleError::DuplicateEntry(rel_str));
        }

        let bytes = fs::read(path)?;
        let len = bytes.len() as u64;
        if len > MAX_SINGLE_FILE_BYTES {
            return Err(BundleError::FileTooLarge { name: rel_str });
        }
        total_size += len;
        if total_size > MAX_TOTAL_EXTRACTED_BYTES {
            return Err(BundleError::TotalSizeTooLarge);
        }
        file_map.insert(rel_str, bytes);
        if file_map.len() + 1 > MAX_BUNDLE_ENTRIES {
            return Err(BundleError::TooManyEntries);
        }
    }

    let mut digests = BTreeMap::new();
    for (name, bytes) in &file_map {
        digests.insert(name.clone(), sha256_hex(bytes));
    }

    let payload_to_sign = serde_json::to_vec(&digests)?;
    let sig: Signature = signing_key.sign(&payload_to_sign);

    let envelope = SignatureEnvelope {
        algorithm: "ed25519".to_string(),
        public_key: B64.encode(pub_bytes),
        fingerprint: pubkey_fingerprint(&pub_bytes),
        signed_at: Utc::now().to_rfc3339(),
        files: digests,
        signature: B64.encode(sig.to_bytes()),
    };

    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let out_file = File::create(output_path)?;
    let mut zip = ZipWriter::new(out_file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let sig_json = serde_json::to_vec_pretty(&envelope)?;
    zip.start_file(SIGNATURE_FILE_NAME, options)?;
    zip.write_all(&sig_json)?;

    for (name, bytes) in &file_map {
        zip.start_file(name, options)?;
        zip.write_all(bytes)?;
    }
    zip.finish()?;

    Ok(envelope)
}

/// Strictly verify SIGNATURE (using Ed25519 verify_strict) and all file SHA-256 digests
/// BEFORE parsing manifest.json. Also rejects exact/case-colliding duplicate entries and
/// verifies manifest entry paths exist inside the signed archive.
pub fn verify_and_read_bundle(fyt_path: &Path) -> Result<VerifiedBundle, BundleError> {
    let file = File::open(fyt_path)?;
    let mut archive = ZipArchive::new(file)?;

    if archive.len() > MAX_BUNDLE_ENTRIES {
        return Err(BundleError::TooManyEntries);
    }

    let mut raw_files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut seen_lower: HashSet<String> = HashSet::new();
    let mut total_bytes: u64 = 0;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        if let Some(mode) = entry.unix_mode() {
            // S_IFLNK == 0o120000
            if (mode & 0o170000) == 0o120000 {
                return Err(BundleError::SymlinkRejected(entry.name().to_string()));
            }
        }
        let name = entry.name().to_string();
        validate_relative_path(&name)?;

        let lower_name = name.to_ascii_lowercase();
        if !seen_lower.insert(lower_name) {
            return Err(BundleError::DuplicateEntry(name));
        }

        let mut buf = Vec::new();
        let mut limited = entry.by_ref().take(MAX_SINGLE_FILE_BYTES + 1);
        limited.read_to_end(&mut buf)?;
        if buf.len() as u64 > MAX_SINGLE_FILE_BYTES {
            return Err(BundleError::FileTooLarge { name });
        }
        total_bytes += buf.len() as u64;
        if total_bytes > MAX_TOTAL_EXTRACTED_BYTES {
            return Err(BundleError::TotalSizeTooLarge);
        }
        raw_files.insert(name, buf);
    }

    let sig_bytes = raw_files
        .remove(SIGNATURE_FILE_NAME)
        .ok_or(BundleError::MissingSignature)?;
    let envelope: SignatureEnvelope = serde_json::from_slice(&sig_bytes)?;

    let pub_bytes = B64
        .decode(&envelope.public_key)
        .map_err(|e| BundleError::InvalidSignature(e.to_string()))?;
    let pub_arr: [u8; 32] = pub_bytes
        .try_into()
        .map_err(|_| BundleError::InvalidSignature("public key must be 32 bytes".into()))?;
    let verifying_key = VerifyingKey::from_bytes(&pub_arr)
        .map_err(|e| BundleError::InvalidSignature(e.to_string()))?;

    let sig_raw = B64
        .decode(&envelope.signature)
        .map_err(|e| BundleError::InvalidSignature(e.to_string()))?;
    let sig_arr: [u8; 64] = sig_raw
        .try_into()
        .map_err(|_| BundleError::InvalidSignature("signature must be 64 bytes".into()))?;
    let signature = Signature::from_bytes(&sig_arr);

    let payload = serde_json::to_vec(&envelope.files)?;
    verifying_key
        .verify_strict(&payload, &signature)
        .map_err(|e| BundleError::InvalidSignature(e.to_string()))?;

    // Check 1-to-1 match between signed file map and archive entries
    for name in raw_files.keys() {
        if !envelope.files.contains_key(name) {
            return Err(BundleError::UnsignedFile(name.clone()));
        }
    }
    for (name, expected_hash) in &envelope.files {
        let data = raw_files
            .get(name)
            .ok_or_else(|| BundleError::MissingSignedFile(name.clone()))?;
        let actual_hash = sha256_hex(data);
        if &actual_hash != expected_hash {
            return Err(BundleError::DigestMismatch(name.clone()));
        }
    }

    let manifest_bytes = raw_files
        .get("manifest.json")
        .ok_or(BundleError::MissingManifest)?;
    let manifest: Manifest = serde_json::from_slice(manifest_bytes)?;
    if !feiyu_contract::is_valid_tool_id(&manifest.id) {
        return Err(BundleError::InvalidToolId(manifest.id.clone()));
    }

    // Validate entry.logic and optional entry.view paths are safe and present in bundle
    validate_relative_path(&manifest.entry.logic).map_err(|_| BundleError::InvalidManifestEntry {
        field: "entry.logic".into(),
        value: manifest.entry.logic.clone(),
    })?;
    if !raw_files.contains_key(&manifest.entry.logic) {
        return Err(BundleError::InvalidManifestEntry {
            field: "entry.logic".into(),
            value: manifest.entry.logic.clone(),
        });
    }
    if let Some(view) = &manifest.entry.view {
        validate_relative_path(view).map_err(|_| BundleError::InvalidManifestEntry {
            field: "entry.view".into(),
            value: view.clone(),
        })?;
        if !raw_files.contains_key(view) {
            return Err(BundleError::InvalidManifestEntry {
                field: "entry.view".into(),
                value: view.clone(),
            });
        }
    }

    Ok(VerifiedBundle {
        manifest,
        public_key: envelope.public_key,
        fingerprint: pubkey_fingerprint(&pub_arr),
        files: raw_files,
    })
}

/// Evaluate team trust, TOFU key pinning, and Red permission hard-blocking.
pub fn evaluate_trust(
    bundle: &VerifiedBundle,
    store: &TeamTrustStore,
) -> Result<TrustLevel, BundleError> {
    if let Some(pinned_fp) = store.pinned_tools.get(&bundle.manifest.id) {
        if pinned_fp != &bundle.fingerprint {
            return Err(BundleError::KeyPinningViolation {
                tool_id: bundle.manifest.id.clone(),
                expected: pinned_fp.clone(),
                actual: bundle.fingerprint.clone(),
            });
        }
    }

    let is_team_trusted = store
        .trusted_keys
        .iter()
        .any(|k| k.public_key == bundle.public_key && k.fingerprint == bundle.fingerprint);

    if !is_team_trusted {
        for perm in &bundle.manifest.permissions {
            if classify_permission_risk(perm) == RiskLevel::Red {
                return Err(BundleError::RedPermissionBlocked(perm.clone()));
            }
        }
        return Ok(TrustLevel::UntrustedSigned);
    }

    Ok(TrustLevel::TeamTrusted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env::temp_dir;

    #[test]
    fn pack_excludes_sensitive_files_and_verifies_trust() {
        let work = temp_dir().join("feiyutai_bundle_test_exclusions");
        let _ = fs::remove_dir_all(&work);
        fs::create_dir_all(work.join("keys")).unwrap();
        fs::create_dir_all(work.join("private")).unwrap();
        fs::create_dir_all(work.join("node_modules/pkg")).unwrap();

        let manifest = r#"{
          "id": "com.example.demo",
          "name": "Demo",
          "version": "1.0.0",
          "author": "alice",
          "description": "Demo tool",
          "apiVersion": 1,
          "minHostVersion": "0.1.0",
          "platforms": ["windows", "macos"],
          "entry": { "logic": "tool.js", "view": null },
          "permissions": ["storage:kv", "http:request:https://oa.example.com/api/*"]
        }"#;
        fs::write(work.join("manifest.json"), manifest).unwrap();
        fs::write(work.join("tool.js"), "export default { actions: {} };").unwrap();
        // Sensitive / junk files that MUST NOT be packed
        fs::write(work.join("keys/dev.key.json"), "SECRET").unwrap();
        fs::write(work.join("private/internal.txt"), "SECRET").unwrap();
        fs::write(work.join("cert.pem"), "SECRET").unwrap();
        fs::write(work.join("cert.p12"), "SECRET").unwrap();
        fs::write(work.join("old.fyt"), "OLD").unwrap();
        fs::write(work.join(".DS_Store"), "JUNK").unwrap();
        fs::write(work.join("node_modules/pkg/index.js"), "JUNK").unwrap();

        let key = generate_developer_key("alice");
        let fyt = temp_dir().join("feiyutai_demo_excl.fyt");
        pack_bundle(&work, &fyt, &key).unwrap();

        let verified = verify_and_read_bundle(&fyt).unwrap();
        assert_eq!(verified.manifest.id, "com.example.demo");
        assert_eq!(verified.files.len(), 2);
        assert!(verified.files.contains_key("manifest.json"));
        assert!(verified.files.contains_key("tool.js"));

        // Untrusted store must block Red permission
        let empty_store = TeamTrustStore::default();
        assert!(matches!(
            evaluate_trust(&verified, &empty_store),
            Err(BundleError::RedPermissionBlocked(_))
        ));

        // Team trusted store allows Red permission
        let trusted_store = TeamTrustStore {
            trusted_keys: vec![TrustedAuthorKey {
                author: "alice".into(),
                public_key: key.public_key.clone(),
                fingerprint: key.fingerprint.clone(),
            }],
            pinned_tools: HashMap::new(),
        };
        assert_eq!(
            evaluate_trust(&verified, &trusted_store).unwrap(),
            TrustLevel::TeamTrusted
        );

        let _ = fs::remove_dir_all(&work);
        let _ = fs::remove_file(&fyt);
    }

    #[test]
    fn rejects_case_colliding_duplicate_zip_entries() {
        let fyt = temp_dir().join("feiyutai_dup_case.fyt");
        {
            let file = File::create(&fyt).unwrap();
            let mut zip = ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            zip.start_file("tool.js", opts).unwrap();
            zip.write_all(b"a").unwrap();
            zip.start_file("TOOL.JS", opts).unwrap();
            zip.write_all(b"b").unwrap();
            zip.finish().unwrap();
        }
        assert!(matches!(
            verify_and_read_bundle(&fyt),
            Err(BundleError::DuplicateEntry(_))
        ));
        let _ = fs::remove_file(&fyt);
    }

    #[test]
    fn rejects_path_traversal_tool_id_in_manifest() {
        let work = temp_dir().join("feiyutai_bad_tool_id");
        let _ = fs::remove_dir_all(&work);
        fs::create_dir_all(&work).unwrap();
        let manifest = r#"{
          "id": "../../evil",
          "name": "Evil",
          "version": "1.0.0",
          "author": "mallory",
          "description": "Path traversal attempt",
          "apiVersion": 1,
          "minHostVersion": "0.1.0",
          "platforms": ["windows", "macos"],
          "entry": { "logic": "tool.js", "view": null },
          "permissions": []
        }"#;
        fs::write(work.join("manifest.json"), manifest).unwrap();
        fs::write(work.join("tool.js"), "export default { actions: {} };").unwrap();

        let key = generate_developer_key("mallory");
        let fyt = temp_dir().join("feiyutai_bad_tool_id.fyt");
        pack_bundle(&work, &fyt, &key).unwrap();

        assert!(matches!(
            verify_and_read_bundle(&fyt),
            Err(BundleError::InvalidToolId(_))
        ));
        let _ = fs::remove_dir_all(&work);
        let _ = fs::remove_file(&fyt);
    }
}
