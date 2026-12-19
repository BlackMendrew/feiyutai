use serde::Serialize;
use std::fs;
use std::path::Path;

const OFFICIAL_SKILL_FILES: &[(&str, &str)] = &[
    ("SKILL.md", include_str!("../../../../feiyutai-skill/SKILL.md")),
    (
        "anti-patterns.md",
        include_str!("../../../../feiyutai-skill/anti-patterns.md"),
    ),
    (
        "recipes/screenshot-ocr-fill.md",
        include_str!("../../../../feiyutai-skill/recipes/screenshot-ocr-fill.md"),
    ),
    (
        "recipes/api-to-excel.md",
        include_str!("../../../../feiyutai-skill/recipes/api-to-excel.md"),
    ),
    (
        "recipes/clipboard-hotkey-lookup.md",
        include_str!("../../../../feiyutai-skill/recipes/clipboard-hotkey-lookup.md"),
    ),
    (
        "recipes/browser-form-fill.md",
        include_str!("../../../../feiyutai-skill/recipes/browser-form-fill.md"),
    ),
    (
        "reference/feiyu.d.ts",
        include_str!("../../../../feiyutai-skill/reference/feiyu.d.ts"),
    ),
    (
        "reference/manifest.schema.json",
        include_str!("../../../../feiyutai-skill/reference/manifest.schema.json"),
    ),
    (
        "reference/permissions.md",
        include_str!("../../../../feiyutai-skill/reference/permissions.md"),
    ),
    (
        "reference/errors.md",
        include_str!("../../../../feiyutai-skill/reference/errors.md"),
    ),
    (
        "reference/ui-schema.md",
        include_str!("../../../../feiyutai-skill/reference/ui-schema.md"),
    ),
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillExportResult {
    pub exported_dir: String,
    pub file_count: usize,
}

/// Export the host-embedded official `feiyutai-skill/` directory into `<parent_dir>/feiyutai-skill`.
pub fn export_official_skill(parent_dir: &Path) -> Result<SkillExportResult, String> {
    let target_root = if parent_dir
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s == "feiyutai-skill")
        .unwrap_or(false)
    {
        parent_dir.to_path_buf()
    } else {
        parent_dir.join("feiyutai-skill")
    };

    fs::create_dir_all(&target_root).map_err(|e| format!("无法创建目标目录: {e}"))?;

    for (rel_path, content) in OFFICIAL_SKILL_FILES {
        let dest = target_root.join(rel_path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("无法创建子目录: {e}"))?;
        }
        fs::write(&dest, content).map_err(|e| format!("写入 {rel_path} 失败: {e}"))?;
    }

    Ok(SkillExportResult {
        exported_dir: target_root.display().to_string(),
        file_count: OFFICIAL_SKILL_FILES.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_complete_official_skill_tree() {
        let tmp = std::env::temp_dir().join(format!("feiyutai_skill_export_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let res = export_official_skill(&tmp).unwrap();
        assert_eq!(res.file_count, 11);
        let root = Path::new(&res.exported_dir);
        assert!(root.join("SKILL.md").exists());
        assert!(root.join("anti-patterns.md").exists());
        assert!(root.join("recipes/screenshot-ocr-fill.md").exists());
        assert!(root.join("reference/feiyu.d.ts").exists());

        let _ = fs::remove_dir_all(&tmp);
    }
}
