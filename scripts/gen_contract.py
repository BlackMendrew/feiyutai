#!/usr/bin/env python3
"""
Generate all machine-readable contracts and official skill reference docs
from the single source of truth: spec/contract.v1.json.
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CONTRACT_PATH = ROOT / "spec" / "contract.v1.json"
OUT_DIR = ROOT / "feiyutai-skill" / "reference"

RISK_BADGE = {
    "green": "🟢 绿色（本地受控交互）",
    "yellow": "🟡 黄色（本机感知与后台触发）",
    "red": "🔴 红色（网络外发/跨应用/凭证，仅限团队受信签名）",
}


def gen_dts(contract: dict) -> str:
    lines = [
        f"// AUTO-GENERATED FROM spec/contract.v1.json (apiVersion: {contract['apiVersion']})",
        "// DO NOT EDIT MANUALLY. Run `python3 scripts/gen_contract.py` to regenerate.",
        "",
        "export type RiskLevel = 'green' | 'yellow' | 'red';",
        "",
        "export interface FeiyuErrorShape {",
        "  code: FeiyuErrorCode;",
        "  message: string;",
        "  hint: string;",
        "  fixCommand?: string | null;",
        "  context?: Record<string, unknown>;",
        "}",
        "",
        "export type FeiyuErrorCode =",
    ]
    for i, err in enumerate(contract["errors"]):
        sep = ";" if i == len(contract["errors"]) - 1 else ""
        lines.append(f"  | '{err['code']}'{sep}")

    lines.extend([
        "",
        "export interface SemanticTarget {",
        "  label?: string;",
        "  text?: string;",
        "  role?: string;",
        "  placeholder?: string;",
        "  selector?: string;",
        "}",
        "",
        "export interface UiField {",
        "  name: string;",
        "  label: string;",
        "  type: 'text' | 'textarea' | 'number' | 'select' | 'checkbox' | 'date' | 'file';",
        "  required?: boolean;",
        "  placeholder?: string;",
        "  defaultValue?: unknown;",
        "  options?: Array<{ label: string; value: string }>;",
        "}",
        "",
        "export type UiSection =",
        "  | { type: 'form'; id: string; title?: string; fields: UiField[]; submitLabel: string; action: string }",
        "  | { type: 'table'; id: string; title?: string; columns: Array<{ key: string; label: string }>; bindResult?: string; actions?: Array<{ label: string; action: string }> }",
        "  | { type: 'card'; id: string; title: string; fields: Array<{ key: string; label: string }>; bindResult?: string }",
        "  | { type: 'actions'; items: Array<{ label: string; action: string; variant?: 'primary' | 'secondary' | 'danger' }> };",
        "",
        "export interface DeclarativeUiPage {",
        "  type: 'page';",
        "  title: string;",
        "  subtitle?: string;",
        "  sections: UiSection[];",
        "}",
        "",
        "export interface FeiyuToolModule {",
        "  ui?: DeclarativeUiPage;",
        "  actions: Record<string, (input: Record<string, unknown>) => Promise<unknown>>;",
        "  triggers?: Record<string, (ctx: Record<string, unknown>) => Promise<unknown>>;",
        "  onMigrate?: (params: { fromVersion: string; toVersion: string }) => Promise<void>;",
        "}",
        "",
        "export interface FeiyuHostApi {",
    ])

    for mod in contract["modules"]:
        lines.append(f"  /** {mod['description']} */")
        lines.append(f"  {mod['name']}: {{")
        for m in mod["methods"]:
            perm = m["permission"] or "无额外权限"
            lines.append(f"    /** {m['description']} (risk: {m['risk']}, permission: {perm}) */")
            if m["paramsType"] == "Record<string, never>":
                lines.append(f"    {m['name']}(params?: Record<string, never>): Promise<{m['returnType']}>;")
            else:
                lines.append(f"    {m['name']}(params: {m['paramsType']}): Promise<{m['returnType']}>;")
        lines.append("  };")

    lines.extend([
        "}",
        "",
        "declare global {",
        "  interface Window {",
        "    readonly FeiyuHost: FeiyuHostApi;",
        "  }",
        "  const FeiyuHost: FeiyuHostApi;",
        "}",
        "",
        "export {};",
        "",
    ])
    return "\n".join(lines)


def gen_manifest_schema(contract: dict) -> str:
    schema = {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Feiyutai Tool Manifest (apiVersion 1)",
        "type": "object",
        "additionalProperties": False,
        "required": [
            "id",
            "name",
            "version",
            "author",
            "description",
            "apiVersion",
            "minHostVersion",
            "platforms",
            "entry",
            "permissions",
        ],
        "properties": {
            "id": {
                "type": "string",
                "pattern": "^[a-z][a-z0-9-]*(\\.[a-z0-9-]+)+$",
                "description": "Reverse-DNS unique tool identifier, e.g. com.example.invoice-autofill",
            },
            "name": {"type": "string", "minLength": 1, "maxLength": 64},
            "version": {
                "type": "string",
                "pattern": "^\\d+\\.\\d+\\.\\d+(-[0-9A-Za-z.-]+)?$",
            },
            "author": {"type": "string", "minLength": 1, "maxLength": 64},
            "description": {"type": "string", "minLength": 1, "maxLength": 300},
            "apiVersion": {"type": "integer", "const": contract["apiVersion"]},
            "minHostVersion": {
                "type": "string",
                "pattern": "^\\d+\\.\\d+\\.\\d+$",
            },
            "platforms": {
                "type": "array",
                "minItems": 1,
                "uniqueItems": True,
                "items": {"type": "string", "enum": ["windows", "macos"]},
            },
            "entry": {
                "type": "object",
                "additionalProperties": False,
                "required": ["logic"],
                "properties": {
                    "logic": {"type": "string", "const": "tool.js"},
                    "view": {"type": ["string", "null"], "enum": ["index.html", None]},
                },
            },
            "permissions": {
                "type": "array",
                "uniqueItems": True,
                "items": {"type": "string", "minLength": 3},
            },
            "triggers": {
                "type": "array",
                "default": [],
                "items": {
                    "type": "object",
                    "required": ["type", "handler"],
                    "properties": {
                        "type": {
                            "type": "string",
                            "enum": ["hotkey", "clipboard", "watchDir", "cron"],
                        },
                        "keys": {"type": "string"},
                        "pattern": {"type": "string"},
                        "dir": {"type": "string"},
                        "glob": {"type": "string"},
                        "expr": {"type": "string"},
                        "handler": {"type": "string", "minLength": 1},
                    },
                },
            },
            "requires": {
                "type": "array",
                "default": [],
                "items": {"type": "string"},
            },
        },
    }
    return json.dumps(schema, indent=2, ensure_ascii=False) + "\n"


def gen_permissions_md(contract: dict) -> str:
    lines = [
        f"# FeiyuHost API 权限映射与风险分级（apiVersion: {contract['apiVersion']}）",
        "",
        "> 本文档由 `spec/contract.v1.json` 自动生成。风险等级由宿主硬编码决定，工具不可自定。",
        "",
        "| API 方法 | 所需权限声明 | 风险等级 | 说明 |",
        "| :--- | :--- | :--- | :--- |",
    ]
    for mod in contract["modules"]:
        for m in mod["methods"]:
            perm = f"`{m['permission']}`" if m["permission"] else "无需额外声明"
            lines.append(
                f"| `FeiyuHost.{mod['name']}.{m['name']}` | {perm} | {RISK_BADGE[m['risk']]} | {m['description']} |"
            )
    lines.extend([
        "",
        "## 凭证注入权限（`secret:use:<alias>`）",
        "",
        "- 风险等级：🔴 红色（仅限团队受信签名工具申请）",
        "- 使用方式：在 `FeiyuHost.http.request` 的 `headers` 或 `body` 中使用 `{{secret:<alias>}}` 模板占位符，无直接读取明文的 JS API。",
        "",
    ])
    return "\n".join(lines)


def gen_errors_md(contract: dict) -> str:
    lines = [
        f"# FeiyuError 结构化错误码速查（apiVersion: {contract['apiVersion']}）",
        "",
        "> 本文档由 `spec/contract.v1.json` 自动生成。",
        "",
        "| 错误码 | 含义 | 修复建议（hint） | 建议命令 |",
        "| :--- | :--- | :--- | :--- |",
    ]
    for err in contract["errors"]:
        cmd = f"`{err['fixCommand']}`" if err["fixCommand"] else "-"
        lines.append(f"| `{err['code']}` | {err['summary']} | {err['hint']} | {cmd} |")
    lines.append("")
    return "\n".join(lines)


def gen_ui_schema_md(contract: dict) -> str:
    ui = contract["uiSchema"]
    lines = [
        f"# 声明式 UI 组件规范（apiVersion: {contract['apiVersion']}）",
        "",
        f"> {ui['description']}。由 `spec/contract.v1.json` 自动生成。",
        "",
        "## 支持的组件类型",
        "",
        "| 组件 `type` | 属性定义 |",
        "| :--- | :--- |",
    ]
    for comp in ui["components"]:
        lines.append(f"| `{comp['type']}` | `{comp['props']}` |")
    lines.extend([
        "",
        "## 支持的表单字段 `type`",
        "",
        ", ".join(f"`{t}`" for t in ui["fieldTypes"]),
        "",
        "## 标准导出形态（`tool.js`）",
        "",
        "```js",
        "export default {",
        "  ui: {",
        "    type: 'page',",
        "    title: '示例工具',",
        "    sections: [",
        "      { type: 'form', id: 'mainForm', fields: [{ name: 'keyword', label: '关键词', type: 'text', required: true }], submitLabel: '执行', action: 'run' },",
        "      { type: 'table', id: 'resultTable', columns: [{ key: 'id', label: '编号' }], bindResult: 'rows' }",
        "    ]",
        "  },",
        "  actions: {",
        "    async run(input) {",
        "      return { rows: [{ id: input.keyword }] };",
        "    }",
        "  }",
        "};",
        "```",
        "",
    ])
    return "\n".join(lines)


def main() -> None:
    contract = json.loads(CONTRACT_PATH.read_text(encoding="utf-8"))
    OUT_DIR.mkdir(parents=True, exist_ok=True)

    outputs = {
        "feiyu.d.ts": gen_dts(contract),
        "manifest.schema.json": gen_manifest_schema(contract),
        "permissions.md": gen_permissions_md(contract),
        "errors.md": gen_errors_md(contract),
        "ui-schema.md": gen_ui_schema_md(contract),
    }
    for name, content in outputs.items():
        (OUT_DIR / name).write_text(content, encoding="utf-8")
        print(f"Generated {OUT_DIR.relative_to(ROOT) / name}")


if __name__ == "__main__":
    main()
