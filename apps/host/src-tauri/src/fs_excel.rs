use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use calamine::{open_workbook_auto, Data, Reader};
use feiyu_contract::FeiyuError;
use rust_xlsxwriter::Workbook;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use uuid::Uuid;

/// Maps `(tool_id, opaque_handle)` -> `PathBuf` so tools NEVER see raw OS paths
/// and cannot access files picked by another tool.
#[derive(Default)]
pub struct FileHandleRegistry {
    handles: Mutex<HashMap<(String, String), PathBuf>>,
}

impl FileHandleRegistry {
    pub fn register(&self, tool_id: &str, path: PathBuf) -> String {
        let handle = format!("fh_{}", Uuid::new_v4().simple());
        if let Ok(mut guard) = self.handles.lock() {
            guard.insert((tool_id.to_string(), handle.clone()), path);
        }
        handle
    }

    pub fn resolve(&self, tool_id: &str, handle: &str) -> Result<PathBuf, FeiyuError> {
        let guard = self.handles.lock().map_err(|_| {
            FeiyuError::new("HOST_INTERNAL_ERROR", "File handle lock poisoned", "Restart host.")
        })?;
        guard
            .get(&(tool_id.to_string(), handle.to_string()))
            .cloned()
            .ok_or_else(|| {
                FeiyuError::new(
                    "INVALID_ARGUMENT",
                    format!("Unknown or unauthorized file handle '{handle}'"),
                    "Use a file handle returned by FeiyuHost.fs.pickFile in the current session.",
                )
            })
    }

    pub fn clear_tool(&self, tool_id: &str) {
        if let Ok(mut guard) = self.handles.lock() {
            guard.retain(|(tid, _), _| tid != tool_id);
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedFileInfo {
    pub handle: String,
    pub name: String,
    pub size: u64,
    pub ext: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExcelSheetOut {
    pub name: String,
    pub headers: Vec<String>,
    pub rows: Vec<Map<String, Value>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExcelSheetIn {
    pub name: String,
    pub columns: Vec<String>,
    pub rows: Vec<Map<String, Value>>,
}

pub fn pick_files_dialog(
    tool_id: &str,
    accept: &[String],
    multiple: bool,
    title: Option<&str>,
    registry: &FileHandleRegistry,
) -> Result<Vec<PickedFileInfo>, FeiyuError> {
    let mut dialog = rfd::FileDialog::new();
    if let Some(t) = title {
        dialog = dialog.set_title(t);
    }
    if !accept.is_empty() {
        let exts: Vec<String> = accept
            .iter()
            .map(|e| e.trim_start_matches('.').to_string())
            .collect();
        let ext_refs: Vec<&str> = exts.iter().map(String::as_str).collect();
        dialog = dialog.add_filter("Allowed Files", &ext_refs);
    }

    let picked: Vec<PathBuf> = if multiple {
        dialog.pick_files().ok_or_else(|| {
            FeiyuError::new(
                "USER_CANCELLED",
                "User cancelled file picker",
                "Handle USER_CANCELLED gracefully in tool.js.",
            )
        })?
    } else {
        vec![dialog.pick_file().ok_or_else(|| {
            FeiyuError::new(
                "USER_CANCELLED",
                "User cancelled file picker",
                "Handle USER_CANCELLED gracefully in tool.js.",
            )
        })?]
    };

    let mut result = Vec::new();
    for path in picked {
        let meta = fs::metadata(&path).map_err(|e| {
            FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Unable to read selected file.")
        })?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let handle = registry.register(tool_id, path);
        result.push(PickedFileInfo {
            handle,
            name,
            size: meta.len(),
            ext,
        });
    }
    Ok(result)
}

pub fn save_file_dialog(
    default_name: &str,
    data: &str,
    encoding: &str,
) -> Result<Option<String>, FeiyuError> {
    let Some(path) = rfd::FileDialog::new().set_file_name(default_name).save_file() else {
        return Ok(None);
    };

    let bytes = if encoding == "base64" {
        B64.decode(data).map_err(|e| {
            FeiyuError::new("INVALID_ARGUMENT", format!("Invalid base64 data: {e}"), "Check encoding parameter.")
        })?
    } else {
        data.as_bytes().to_vec()
    };

    fs::write(&path, bytes).map_err(|e| {
        FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Failed to write file.")
    })?;
    Ok(Some(
        path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| default_name.to_string()),
    ))
}

pub fn save_excel_dialog(
    default_name: &str,
    sheets: &[ExcelSheetIn],
) -> Result<Option<String>, FeiyuError> {
    let Some(path) = rfd::FileDialog::new()
        .set_file_name(default_name)
        .add_filter("Excel Workbook", &["xlsx"])
        .save_file()
    else {
        return Ok(None);
    };

    write_excel_to_path(&path, sheets)?;
    Ok(Some(
        path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| default_name.to_string()),
    ))
}

fn cell_to_json(cell: &Data) -> Value {
    match cell {
        Data::Empty => Value::Null,
        Data::String(s) => Value::String(s.clone()),
        Data::Float(f) => serde_json::Number::from_f64(*f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        Data::Int(i) => Value::Number((*i).into()),
        Data::Bool(b) => Value::Bool(*b),
        Data::DateTime(dt) => Value::String(dt.to_string()),
        Data::DateTimeIso(s) | Data::DurationIso(s) => Value::String(s.clone()),
        Data::Error(e) => Value::String(format!("#ERR:{e:?}")),
    }
}

pub fn read_excel_or_csv(path: &Path, sheet_filter: Option<&str>) -> Result<Vec<ExcelSheetOut>, FeiyuError> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "csv" {
        let mut rdr = csv::Reader::from_path(path).map_err(|e| {
            FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Ensure CSV file is valid UTF-8.")
        })?;
        let headers: Vec<String> = rdr
            .headers()
            .map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Failed to read CSV headers."))?
            .iter()
            .enumerate()
            .map(|(i, h)| {
                if i == 0 {
                    h.trim_start_matches('\u{feff}').to_string()
                } else {
                    h.to_string()
                }
            })
            .collect();

        let mut rows = Vec::new();
        for rec in rdr.records() {
            let rec = rec.map_err(|e| {
                FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Malformed CSV row.")
            })?;
            let mut obj = Map::new();
            for (idx, h) in headers.iter().enumerate() {
                obj.insert(h.clone(), Value::String(rec.get(idx).unwrap_or("").to_string()));
            }
            rows.push(obj);
        }
        return Ok(vec![ExcelSheetOut {
            name: "CSV".to_string(),
            headers,
            rows,
        }]);
    }

    let mut wb = open_workbook_auto(path).map_err(|e| {
        FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Ensure file is a valid .xlsx/.xls/.ods workbook.")
    })?;

    let sheet_names: Vec<String> = wb.sheet_names().to_vec();
    let mut out = Vec::new();

    for name in sheet_names {
        if let Some(target) = sheet_filter {
            if name != target {
                continue;
            }
        }
        let range = wb.worksheet_range(&name).map_err(|e| {
            FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Failed to read worksheet.")
        })?;

        let mut iter = range.rows();
        let headers: Vec<String> = match iter.next() {
            Some(first) => first
                .iter()
                .enumerate()
                .map(|(i, c)| match cell_to_json(c) {
                    Value::String(s) if !s.trim().is_empty() => s,
                    Value::Number(n) => n.to_string(),
                    _ => format!("col_{}", i + 1),
                })
                .collect(),
            None => vec![],
        };

        let mut rows = Vec::new();
        for row in iter {
            let mut obj = Map::new();
            for (idx, h) in headers.iter().enumerate() {
                let val = row.get(idx).map(cell_to_json).unwrap_or(Value::Null);
                obj.insert(h.clone(), val);
            }
            rows.push(obj);
        }
        out.push(ExcelSheetOut { name, headers, rows });
    }
    Ok(out)
}

pub fn write_excel_to_path(path: &Path, sheets: &[ExcelSheetIn]) -> Result<(), FeiyuError> {
    let mut workbook = Workbook::new();
    for sheet in sheets {
        let ws = workbook.add_worksheet();
        ws.set_name(&sheet.name).map_err(|e| {
            FeiyuError::new("INVALID_ARGUMENT", e.to_string(), "Sheet name must be valid Excel sheet name.")
        })?;

        for (col_idx, col_name) in sheet.columns.iter().enumerate() {
            ws.write_string(0, col_idx as u16, col_name).map_err(|e| {
                FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Failed to write Excel header.")
            })?;
        }

        for (row_idx, row_map) in sheet.rows.iter().enumerate() {
            let r = (row_idx + 1) as u32;
            for (col_idx, col_name) in sheet.columns.iter().enumerate() {
                let c = col_idx as u16;
                match row_map.get(col_name) {
                    Some(Value::String(s)) => {
                        ws.write_string(r, c, s)
                            .map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Write failed."))?;
                    }
                    Some(Value::Number(n)) => {
                        if let Some(f) = n.as_f64() {
                            ws.write_number(r, c, f)
                                .map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Write failed."))?;
                        }
                    }
                    Some(Value::Bool(b)) => {
                        ws.write_boolean(r, c, *b)
                            .map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Write failed."))?;
                    }
                    Some(Value::Null) | None => {}
                    Some(other) => {
                        ws.write_string(r, c, other.to_string())
                            .map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Write failed."))?;
                    }
                }
            }
        }
    }

    workbook.save(path).map_err(|e| {
        FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Failed to save Excel workbook.")
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn roundtrips_native_xlsx_and_csv() {
        let tmp = std::env::temp_dir();
        let xlsx_path = tmp.join("feiyutai_test_roundtrip.xlsx");

        let mut row1 = Map::new();
        row1.insert("id".into(), json!("ORD-001"));
        row1.insert("amount".into(), json!(128.5));
        let sheets = vec![ExcelSheetIn {
            name: "Orders".into(),
            columns: vec!["id".into(), "amount".into()],
            rows: vec![row1],
        }];

        write_excel_to_path(&xlsx_path, &sheets).unwrap();
        let parsed = read_excel_or_csv(&xlsx_path, None).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "Orders");
        assert_eq!(parsed[0].headers, vec!["id", "amount"]);
        assert_eq!(parsed[0].rows[0].get("id"), Some(&json!("ORD-001")));
        assert_eq!(parsed[0].rows[0].get("amount"), Some(&json!(128.5)));

        let _ = fs::remove_file(&xlsx_path);
    }

    #[test]
    fn strips_utf8_bom_from_csv_first_header() {
        let tmp = std::env::temp_dir();
        let csv_path = tmp.join("feiyutai_test_bom.csv");
        fs::write(&csv_path, "\u{feff}orderNo,amount\nORD-1,99.5\n").unwrap();

        let parsed = read_excel_or_csv(&csv_path, None).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].headers, vec!["orderNo", "amount"]);
        assert_eq!(parsed[0].rows[0].get("orderNo"), Some(&json!("ORD-1")));
        assert_eq!(parsed[0].rows[0].get("amount"), Some(&json!("99.5")));

        let _ = fs::remove_file(&csv_path);
    }
}
