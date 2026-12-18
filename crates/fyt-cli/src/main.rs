use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use feiyu_bundle::{generate_developer_key, pack_bundle, DeveloperKeyFile};
use feiyu_contract::{
    is_valid_tool_id, load_contract_v1, Manifest, API_VERSION_V1, CONTRACT_V1_JSON,
};
use regex::Regex;
use serde::Serialize;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

const HEADLESS_RUNNER_JS: &str = include_str!("../runtime/headless_runner.mjs");

#[derive(Parser)]
#[command(
    name = "fyt",
    version,
    about = "Feiyutai AI-native CLI for authoring, checking, testing, and signing .fyt tools"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Generate an Ed25519 developer signing keypair
    Keygen {
        #[arg(long, default_value = "developer")]
        author: String,
        #[arg(long, default_value = "./keys/dev.key.json")]
        out: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Initialize a new tool project from a golden template
    New {
        /// Template: form-action | table-export | ocr-fill | hotkey-lookup
        template: String,
        /// Reverse-DNS tool ID, e.g. com.example.my-tool
        id: String,
        #[arg(long)]
        dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Statically validate manifest.json, forbid unsafe Web APIs, and infer permissions
    Check {
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(long)]
        fix: bool,
        #[arg(long)]
        json: bool,
    },
    /// Run headless fixture-based tests against tool.js
    Test {
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Run check + test gate and pack a signed .fyt bundle
    Pack {
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        skip_test: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Diagnostic {
    severity: String,
    code: String,
    file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<usize>,
    message: String,
    hint: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CheckReport {
    ok: bool,
    fixed: bool,
    inferred_permissions: Vec<String>,
    diagnostics: Vec<Diagnostic>,
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::from(1)
        }
    }
}

fn run() -> Result<ExitCode> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Keygen { author, out, json } => cmd_keygen(&author, &out, json),
        Commands::New {
            template,
            id,
            dir,
            json,
        } => cmd_new(&template, &id, dir.as_deref(), json),
        Commands::Check { path, fix, json } => cmd_check(&path, fix, json),
        Commands::Test { path, json } => cmd_test(&path, json),
        Commands::Pack {
            path,
            key,
            out,
            skip_test,
            json,
        } => cmd_pack(&path, &key, out.as_deref(), skip_test, json),
    }
}

fn cmd_keygen(author: &str, out: &Path, json: bool) -> Result<ExitCode> {
    let key = generate_developer_key(author);
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(out, serde_json::to_string_pretty(&key)?)?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "ok": true,
                "path": out,
                "author": key.author,
                "publicKey": key.public_key,
                "fingerprint": key.fingerprint
            }))?
        );
    } else {
        println!(
            "Generated Ed25519 keypair for '{}' -> {}\nFingerprint: {}\nPublicKey: {}",
            key.author,
            out.display(),
            key.fingerprint,
            key.public_key
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn cmd_new(template: &str, id: &str, dir: Option<&Path>, json: bool) -> Result<ExitCode> {
    if !is_valid_tool_id(id) {
        bail!("Invalid tool id '{id}'. Expected reverse-DNS format like 'com.example.my-tool'.");
    }
    let valid_templates = ["form-action", "table-export", "ocr-fill", "hotkey-lookup"];
    if !valid_templates.contains(&template) {
        bail!(
            "Unknown template '{template}'. Supported templates: {}",
            valid_templates.join(", ")
        );
    }

    let folder_name = id.rsplit('.').next().unwrap_or(id);
    let target_dir = dir
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(folder_name));
    fs::create_dir_all(target_dir.join("tests/fixtures"))?;

    let (permissions, tool_js, cases_json) = match template {
        "table-export" => (
            vec![
                "http:request:https://oa.example.com/api/*".to_string(),
                "fs:save".to_string(),
            ],
            r#"const API_BASE = 'https://oa.example.com/api';

export default {
  ui: {
    type: 'page',
    title: '数据拉取与导出',
    sections: [
      {
        type: 'form',
        id: 'queryForm',
        fields: [{ name: 'keyword', label: '关键词', type: 'text', required: true }],
        submitLabel: '查询并导出',
        action: 'fetchAndExport'
      },
      {
        type: 'table',
        id: 'previewTable',
        columns: [
          { key: 'id', label: '编号' },
          { key: 'name', label: '名称' }
        ],
        bindResult: 'rows'
      }
    ]
  },
  actions: {
    async fetchAndExport(input) {
      const res = await FeiyuHost.http.request({
        url: `${API_BASE}/items?q=${encodeURIComponent(input.keyword || '')}`,
        method: 'GET'
      });
      const rows = Array.isArray(res.data?.items) ? res.data.items : [];
      await FeiyuHost.fs.saveExcel({
        defaultName: 'export.xlsx',
        sheets: [{ name: 'Sheet1', columns: ['id', 'name'], rows }]
      });
      await FeiyuHost.ui.toast({ message: `已导出 ${rows.length} 条记录`, level: 'success' });
      return { rows, exported: rows.length };
    }
  }
};
"#,
            r#"{
  "cases": [
    {
      "name": "exports rows returned from api",
      "action": "fetchAndExport",
      "input": { "keyword": "demo" },
      "fixtures": {
        "http.request": { "status": 200, "ok": true, "headers": {}, "data": { "items": [{ "id": "1", "name": "示例" }] }, "text": "" },
        "fs.saveExcel": { "saved": true, "fileName": "export.xlsx" }
      },
      "expect": { "exported": 1 }
    }
  ]
}
"#,
        ),
        "ocr-fill" => (
            vec![
                "screen:capture".to_string(),
                "ocr:recognize".to_string(),
                "browser:interact:https://oa.example.com/*".to_string(),
            ],
            r#"export default {
  ui: {
    type: 'page',
    title: '截图识别自动填表',
    sections: [
      {
        type: 'actions',
        items: [{ label: '框选截图并填入 OA', action: 'captureAndFill', variant: 'primary' }]
      }
    ]
  },
  actions: {
    async captureAndFill() {
      const shot = await FeiyuHost.screen.captureRegion({ hint: '请框选单据区域' });
      const ocr = await FeiyuHost.ocr.recognize({ image: shot.image, lang: 'zh-Hans' });
      const amountMatch = ocr.text.match(/金额[:：]\s*([0-9.]+)/);
      const amount = amountMatch ? amountMatch[1] : '';
      await FeiyuHost.browser.fill({
        urlPattern: 'https://oa.example.com/*',
        target: { label: '报销金额' },
        value: amount
      });
      return { amount, rawText: ocr.text };
    }
  }
};
"#,
            r#"{
  "cases": [
    {
      "name": "extracts amount from ocr and fills oa form",
      "action": "captureAndFill",
      "input": {},
      "fixtures": {
        "screen.captureRegion": { "image": "mock://shot.png", "width": 800, "height": 400, "mimeType": "image/png" },
        "ocr.recognize": { "text": "报销单 金额：128.50", "blocks": [] },
        "browser.fill": { "matched": "input[aria-label='报销金额']", "value": "128.50" }
      },
      "expect": { "amount": "128.50" }
    }
  ]
}
"#,
        ),
        "hotkey-lookup" => (
            vec![
                "clipboard:read".to_string(),
                "http:request:https://oa.example.com/api/*".to_string(),
            ],
            r#"const API_BASE = 'https://oa.example.com/api';

export default {
  ui: {
    type: 'page',
    title: '快捷键剪贴板速查',
    sections: [
      {
        type: 'card',
        id: 'detailCard',
        title: '查询结果',
        fields: [
          { key: 'orderId', label: '单号' },
          { key: 'status', label: '状态' }
        ]
      }
    ]
  },
  actions: {
    async lookupOrder(input) {
      const orderId = (input.orderId || '').trim();
      const res = await FeiyuHost.http.request({
        url: `${API_BASE}/orders/${encodeURIComponent(orderId)}`,
        method: 'GET'
      });
      return { orderId, status: res.data?.status || 'UNKNOWN' };
    }
  },
  triggers: {
    async onQuickLookup() {
      const clip = await FeiyuHost.clipboard.read();
      const result = await this.actions.lookupOrder({ orderId: clip.text });
      await FeiyuHost.ui.openWindow({ state: result });
      return result;
    }
  }
};
"#,
            r#"{
  "cases": [
    {
      "name": "looks up order from clipboard trigger",
      "trigger": "onQuickLookup",
      "input": {},
      "fixtures": {
        "clipboard.read": { "text": "ORD-20261218" },
        "http.request": { "status": 200, "ok": true, "headers": {}, "data": { "status": "PAID" }, "text": "" }
      },
      "expect": { "orderId": "ORD-20261218", "status": "PAID" }
    }
  ]
}
"#,
        ),
        _ => (
            vec!["storage:kv".to_string()],
            r#"export default {
  ui: {
    type: 'page',
    title: '标准表单工具',
    sections: [
      {
        type: 'form',
        id: 'mainForm',
        fields: [{ name: 'note', label: '备忘内容', type: 'text', required: true }],
        submitLabel: '保存',
        action: 'saveNote'
      }
    ]
  },
  actions: {
    async saveNote(input) {
      await FeiyuHost.storage.set({ key: 'last_note', value: input.note });
      await FeiyuHost.ui.toast({ message: '已保存', level: 'success' });
      return { saved: true, note: input.note };
    }
  }
};
"#,
            r#"{
  "cases": [
    {
      "name": "saves note to isolated storage",
      "action": "saveNote",
      "input": { "note": "hello" },
      "fixtures": {},
      "expect": { "saved": true, "note": "hello" }
    }
  ]
}
"#,
        ),
    };

    let triggers = if template == "hotkey-lookup" {
        serde_json::json!([{ "type": "hotkey", "keys": "CmdOrCtrl+Alt+L", "handler": "onQuickLookup" }])
    } else {
        serde_json::json!([])
    };

    let manifest = serde_json::json!({
        "id": id,
        "name": folder_name,
        "version": "0.1.0",
        "author": "developer",
        "description": format!("Generated from template {template}"),
        "apiVersion": API_VERSION_V1,
        "minHostVersion": "0.1.0",
        "platforms": ["windows", "macos"],
        "entry": { "logic": "tool.js", "view": null },
        "permissions": permissions,
        "triggers": triggers,
        "requires": []
    });

    fs::write(
        target_dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest)? + "\n",
    )?;
    fs::write(target_dir.join("tool.js"), tool_js)?;
    fs::write(target_dir.join("tests/cases.json"), cases_json)?;
    fs::write(
        target_dir.join("spec.md"),
        format!("# {folder_name}\n\n- ID: `{id}`\n- Template: `{template}`\n- Goal: Describe inputs, outputs, and edge cases here.\n"),
    )?;

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "ok": true,
                "id": id,
                "template": template,
                "dir": target_dir
            }))?
        );
    } else {
        println!(
            "Created Feiyutai tool '{}' from template '{}' at {}",
            id,
            template,
            target_dir.display()
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn handler_exists_in_js(js_code: &str, handler_name: &str) -> bool {
    let escaped = regex::escape(handler_name);
    let pat = format!(
        r"(?:\basync\s+{escaped}\s*\(|\b{escaped}\s*:\s*(?:async\s*)?(?:function|\()|\b{escaped}\s*\()"
    );
    Regex::new(&pat)
        .map(|re| re.is_match(js_code))
        .unwrap_or(false)
}

fn run_static_check(tool_dir: &Path, fix: bool) -> Result<CheckReport> {
    let contract = load_contract_v1();
    let mut diagnostics = Vec::new();
    let mut fixed = false;

    let manifest_path = tool_dir.join("manifest.json");
    if !manifest_path.exists() {
        diagnostics.push(Diagnostic {
            severity: "error".into(),
            code: "MANIFEST_MISSING".into(),
            file: "manifest.json".into(),
            line: None,
            message: "manifest.json not found".into(),
            hint: "Run `fyt new <template> <id>` to initialize a valid tool directory.".into(),
        });
        return Ok(CheckReport {
            ok: false,
            fixed: false,
            inferred_permissions: vec![],
            diagnostics,
        });
    }

    let manifest_text = fs::read_to_string(&manifest_path)?;
    let mut manifest: Manifest = match serde_json::from_str(&manifest_text) {
        Ok(m) => m,
        Err(e) => {
            diagnostics.push(Diagnostic {
                severity: "error".into(),
                code: "MANIFEST_INVALID_JSON".into(),
                file: "manifest.json".into(),
                line: None,
                message: format!("Failed to parse manifest.json: {e}"),
                hint: "Validate against feiyutai-skill/reference/manifest.schema.json.".into(),
            });
            return Ok(CheckReport {
                ok: false,
                fixed: false,
                inferred_permissions: vec![],
                diagnostics,
            });
        }
    };

    if !is_valid_tool_id(&manifest.id) {
        diagnostics.push(Diagnostic {
            severity: "error".into(),
            code: "MANIFEST_INVALID_ID".into(),
            file: "manifest.json".into(),
            line: None,
            message: format!("Invalid tool id '{}'", manifest.id),
            hint: "Use reverse-DNS lowercase format, e.g. com.example.my-tool.".into(),
        });
    }
    if manifest.api_version != API_VERSION_V1 {
        diagnostics.push(Diagnostic {
            severity: "error".into(),
            code: "UNSUPPORTED_API_VERSION".into(),
            file: "manifest.json".into(),
            line: None,
            message: format!(
                "Unsupported apiVersion {}, expected {}",
                manifest.api_version, API_VERSION_V1
            ),
            hint: "Set apiVersion to 1.".into(),
        });
    }
    if semver::Version::parse(&manifest.version).is_err() {
        diagnostics.push(Diagnostic {
            severity: "error".into(),
            code: "MANIFEST_INVALID_VERSION".into(),
            file: "manifest.json".into(),
            line: None,
            message: format!("Invalid SemVer version '{}'", manifest.version),
            hint: "Use MAJOR.MINOR.PATCH, e.g. 1.0.0.".into(),
        });
    }

    let tool_js_path = tool_dir.join(&manifest.entry.logic);
    let mut inferred = BTreeSet::new();

    if !tool_js_path.exists() {
        diagnostics.push(Diagnostic {
            severity: "error".into(),
            code: "LOGIC_ENTRY_MISSING".into(),
            file: manifest.entry.logic.clone(),
            line: None,
            message: format!("Logic entry '{}' does not exist", manifest.entry.logic),
            hint: "Create tool.js exporting default { ui, actions, triggers }.".into(),
        });
    } else {
        let js_code = fs::read_to_string(&tool_js_path)?;
        // 1. Forbidden Web API scan
        for rule in &contract.forbidden_web_apis {
            let re = Regex::new(&rule.pattern)?;
            for (idx, line) in js_code.lines().enumerate() {
                let trimmed = line.trim_start();
                if trimmed.starts_with("//") || trimmed.starts_with('*') {
                    continue;
                }
                if re.is_match(line) {
                    diagnostics.push(Diagnostic {
                        severity: "error".into(),
                        code: rule.code.clone(),
                        file: manifest.entry.logic.clone(),
                        line: Some(idx + 1),
                        message: format!("Forbidden Web API '{}' detected", rule.name),
                        hint: format!("Replace '{}' with {}.", rule.name, rule.replacement),
                    });
                }
            }
        }

        // 2. Static inference of FeiyuHost.<mod>.<method> permissions
        let call_re = Regex::new(r"FeiyuHost\.([a-zA-Z]+)\.([a-zA-Z]+)\s*\(")?;
        for cap in call_re.captures_iter(&js_code) {
            let mod_name = &cap[1];
            let method_name = &cap[2];
            if let Some(m_spec) = contract
                .modules
                .iter()
                .find(|m| m.name == mod_name)
                .and_then(|m| m.methods.iter().find(|f| f.name == method_name))
            {
                if let Some(perm) = &m_spec.permission {
                    inferred.insert(perm.clone());
                }
            } else {
                diagnostics.push(Diagnostic {
                    severity: "error".into(),
                    code: "UNKNOWN_HOST_API".into(),
                    file: manifest.entry.logic.clone(),
                    line: None,
                    message: format!("Unknown API FeiyuHost.{mod_name}.{method_name}"),
                    hint: "Check feiyutai-skill/reference/feiyu.d.ts for valid apiVersion 1 methods."
                        .into(),
                });
            }
        }

        // 3. Infer secret:use:<alias> from {{secret:alias}} placeholders
        let secret_re = Regex::new(r"\{\{secret:([a-zA-Z0-9_-]+)\}\}")?;
        for cap in secret_re.captures_iter(&js_code) {
            inferred.insert(format!("secret:use:{}", &cap[1]));
        }

        // 4. Verify declared trigger handlers exist in tool.js
        for trig in &manifest.triggers {
            if !handler_exists_in_js(&js_code, &trig.handler) {
                diagnostics.push(Diagnostic {
                    severity: "error".into(),
                    code: "TRIGGER_HANDLER_MISSING".into(),
                    file: manifest.entry.logic.clone(),
                    line: None,
                    message: format!(
                        "Trigger handler '{}' declared in manifest.json was not found in {}",
                        trig.handler, manifest.entry.logic
                    ),
                    hint: format!(
                        "Export `triggers: {{ async {}(ctx) {{ ... }} }}` in {}.",
                        trig.handler, manifest.entry.logic
                    ),
                });
            }
        }
    }

    // Check optional index.html for external CDN scripts
    if let Some(view_file) = &manifest.entry.view {
        let view_path = tool_dir.join(view_file);
        if !view_path.exists() {
            diagnostics.push(Diagnostic {
                severity: "error".into(),
                code: "VIEW_ENTRY_MISSING".into(),
                file: view_file.clone(),
                line: None,
                message: format!("View entry '{view_file}' does not exist"),
                hint: "Set entry.view to null to use declarative UI, or create index.html.".into(),
            });
        } else {
            let html = fs::read_to_string(&view_path)?;
            let cdn_re = Regex::new(r#"<script[^>]+src\s*=\s*["']https?://"#)?;
            if cdn_re.is_match(&html) {
                diagnostics.push(Diagnostic {
                    severity: "error".into(),
                    code: "FORBIDDEN_EXTERNAL_SCRIPT".into(),
                    file: view_file.clone(),
                    line: None,
                    message: "External CDN <script> is forbidden by Feiyutai CSP".into(),
                    hint: "Remove external script tags and use local tool.js + feiyu://kit/feiyu.css.".into(),
                });
            }
        }
    }

    // Compare inferred permissions against manifest.permissions
    let mut missing_perms = Vec::new();
    for perm in &inferred {
        let prefix_base = if perm.contains('<') {
            perm.split('<').next().unwrap_or(perm)
        } else {
            perm.as_str()
        };
        let covered = manifest.permissions.iter().any(|p| {
            !p.contains('<')
                && !p.contains('>')
                && (p == perm || (perm.contains('<') && p.starts_with(prefix_base)))
        });
        if !covered {
            missing_perms.push(perm.clone());
        }
    }

    if !missing_perms.is_empty() {
        if fix {
            for p in &missing_perms {
                manifest.permissions.push(p.clone());
            }
            manifest.permissions.sort();
            manifest.permissions.dedup();
            fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)? + "\n")?;
            fixed = true;
        } else {
            for p in &missing_perms {
                diagnostics.push(Diagnostic {
                    severity: "error".into(),
                    code: "PERMISSION_UNDECLARED".into(),
                    file: "manifest.json".into(),
                    line: None,
                    message: format!("Used capability requires permission '{p}'"),
                    hint: "Run `fyt check --fix` to auto-populate missing permissions.".into(),
                });
            }
        }
    }

    // ALWAYS fail if any unreplaced `<...>` permission placeholder remains in manifest.permissions
    for perm in &manifest.permissions {
        if perm.contains('<') || perm.contains('>') {
            diagnostics.push(Diagnostic {
                severity: "error".into(),
                code: "PERMISSION_PLACEHOLDER_UNRESOLVED".into(),
                file: "manifest.json".into(),
                line: None,
                message: format!("Unresolved permission placeholder '{perm}' in manifest.json"),
                hint: "Replace the <...> placeholder with an exact URL prefix (e.g. https://oa.example.com/api/*) or MCP server name.".into(),
            });
        }
    }

    let ok = diagnostics.iter().all(|d| d.severity != "error");
    Ok(CheckReport {
        ok,
        fixed,
        inferred_permissions: inferred.into_iter().collect(),
        diagnostics,
    })
}

fn cmd_check(path: &Path, fix: bool, json: bool) -> Result<ExitCode> {
    let report = run_static_check(path, fix)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else if report.ok {
        println!("fyt check PASSED ({} warnings)", report.diagnostics.len());
    } else {
        for d in &report.diagnostics {
            let loc = d
                .line
                .map(|l| format!("{}:{}", d.file, l))
                .unwrap_or_else(|| d.file.clone());
            println!(
                "[{}] {} ({}) - {}\n  hint: {}",
                d.severity, d.code, loc, d.message, d.hint
            );
        }
    }
    Ok(if report.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    })
}

fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

fn run_headless_tests(path: &Path) -> Result<(bool, String)> {
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = std::env::temp_dir();
    let runner_path = tmp.join(format!("feiyutai_runner_{pid}_{nanos}.mjs"));
    let contract_path = tmp.join(format!("feiyutai_contract_{pid}_{nanos}.json"));

    fs::write(&runner_path, HEADLESS_RUNNER_JS)?;
    fs::write(&contract_path, CONTRACT_V1_JSON)?;

    let abs_tool_dir = strip_windows_verbatim_prefix(
        &fs::canonicalize(path)
            .with_context(|| format!("Tool directory not found: {}", path.display()))?,
    );

    let result = Command::new("node")
        .env("FEIYUTAI_CONTRACT_PATH", &contract_path)
        .arg(&runner_path)
        .arg(&abs_tool_dir)
        .output()
        .context("Failed to execute `node` for headless tests. Ensure Node.js 18+ is installed.");

    let _ = fs::remove_file(&runner_path);
    let _ = fs::remove_file(&contract_path);

    let output = result?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    if !stderr.trim().is_empty() && stdout.trim().is_empty() {
        return Ok((false, stderr));
    }
    Ok((output.status.success(), stdout))
}

fn cmd_test(path: &Path, json: bool) -> Result<ExitCode> {
    let (ok, output) = run_headless_tests(path)?;
    if json {
        println!("{output}");
    } else if let Ok(val) = serde_json::from_str::<serde_json::Value>(&output) {
        let passed = val["passed"].as_u64().unwrap_or(0);
        let failed = val["failed"].as_u64().unwrap_or(0);
        println!("fyt test: {passed} passed, {failed} failed");
        if let Some(results) = val["results"].as_array() {
            for r in results {
                let mark = if r["ok"].as_bool().unwrap_or(false) {
                    "PASS"
                } else {
                    "FAIL"
                };
                println!("  [{mark}] {}", r["name"].as_str().unwrap_or("unnamed"));
                if let Some(err) = r["error"].as_str() {
                    println!("         {err}");
                }
            }
        }
    } else {
        println!("{output}");
    }
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(3)
    })
}

fn cmd_pack(
    path: &Path,
    key_path: &Path,
    out: Option<&Path>,
    skip_test: bool,
    json: bool,
) -> Result<ExitCode> {
    let check_report = run_static_check(path, false)?;
    if !check_report.ok {
        if json {
            println!("{}", serde_json::to_string_pretty(&check_report)?);
        } else {
            eprintln!("fyt pack blocked: `fyt check` failed.");
        }
        return Ok(ExitCode::from(2));
    }

    if !skip_test && path.join("tests/cases.json").exists() {
        let (test_ok, test_out) = run_headless_tests(path)?;
        if !test_ok {
            if json {
                println!("{test_out}");
            } else {
                eprintln!("fyt pack blocked: `fyt test` failed.\n{test_out}");
            }
            return Ok(ExitCode::from(3));
        }
    }

    let manifest: Manifest =
        serde_json::from_str(&fs::read_to_string(path.join("manifest.json"))?)?;
    let key_file: DeveloperKeyFile = serde_json::from_str(&fs::read_to_string(key_path)?)?;
    let out_path = out
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("{}-{}.fyt", manifest.id, manifest.version)));

    let envelope = pack_bundle(path, &out_path, &key_file)?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "ok": true,
                "output": out_path,
                "id": manifest.id,
                "version": manifest.version,
                "fingerprint": envelope.fingerprint,
                "fileCount": envelope.files.len()
            }))?
        );
    } else {
        println!(
            "Packed signed bundle -> {} ({} files, signer fingerprint {})",
            out_path.display(),
            envelope.files.len(),
            envelope.fingerprint
        );
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unresolved_permission_placeholder_even_after_fix() {
        let dir = std::env::temp_dir().join("feiyutai_cli_placeholder_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        fs::write(
            dir.join("manifest.json"),
            r#"{
              "id": "com.example.placeholder",
              "name": "Placeholder Test",
              "version": "0.1.0",
              "author": "dev",
              "description": "test",
              "apiVersion": 1,
              "minHostVersion": "0.1.0",
              "platforms": ["windows", "macos"],
              "entry": { "logic": "tool.js", "view": null },
              "permissions": [],
              "triggers": [{ "type": "hotkey", "keys": "CmdOrCtrl+Alt+P", "handler": "missingFn" }]
            }"#,
        )
        .unwrap();
        fs::write(
            dir.join("tool.js"),
            r#"export default {
              actions: {
                async run() {
                  return FeiyuHost.http.request({ url: "https://oa.example.com/api/" + "ping" });
                }
              }
            };"#,
        )
        .unwrap();

        let report_fix = run_static_check(&dir, true).unwrap();
        assert!(!report_fix.ok);
        assert!(report_fix
            .diagnostics
            .iter()
            .any(|d| d.code == "PERMISSION_PLACEHOLDER_UNRESOLVED"));
        assert!(report_fix
            .diagnostics
            .iter()
            .any(|d| d.code == "TRIGGER_HANDLER_MISSING"));

        // Second check without --fix MUST still fail!
        let report_second = run_static_check(&dir, false).unwrap();
        assert!(!report_second.ok);
        assert!(report_second
            .diagnostics
            .iter()
            .any(|d| d.code == "PERMISSION_PLACEHOLDER_UNRESOLVED"));

        let _ = fs::remove_dir_all(&dir);
    }
}
