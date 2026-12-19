---
name: feiyutai-tool-authoring
description: Author, check, headlessly test, and sign Feiyutai (.fyt) desktop tools targeting apiVersion 1.
---

# 肥鱼台（Feiyutai）工具开发官方 Skill（apiVersion: 1）

## 一、必须遵守的 7 条铁律

1. **声明式 UI 优先**：80% 的办公工具只需编写 `tool.js`（`export default { ui, actions, triggers }`），将 `manifest.json` 中 `entry.view` 设为 `null`，免写 HTML/CSS。
2. **一件事只有一种写法**：严禁使用 `fetch`、`XMLHttpRequest`、`localStorage`、`sessionStorage`、`indexedDB`、`document.cookie`、`eval`、`new Function` 或外部 CDN 脚本。所有外部能力必须通过 `FeiyuHost.*` 调用。
3. **单对象入参 + 全部 async**：所有 `FeiyuHost.<mod>.<method>({ ... })` 方法均返回 `Promise`，且**只接收单个命名参数对象**（禁止位置参数）。
4. **凭证零明文**：接口鉴权统一在 `http.request` 的 `headers`/`body` 中写 `{{secret:alias}}`，并在 `manifest.json` 声明 `secret:use:<alias>`，严禁硬编码 Token/API Key。
5. **权限前缀必须具体化**：`http:request:<urlPrefix>`、`browser:interact:<urlPattern>`、`mcp:call:<serverName>` 中的 `<...>` 占位符**必须替换为真实前缀**（如 `https://oa.example.com/api/*`），否则 `fyt check` 必拦截。
6. **网页操作先探测、语义定位优先**：操作浏览器前先运行 `fyt inspect <url> --save tests/fixtures/page.json`，优先用 `{ label, text, role, placeholder }` 定位，禁止盲猜脆弱 CSS 选择器。
7. **后台快捷键必须声明 `trigger:hotkey`**：凡在 `manifest.json` 配置 `triggers: [{ type: "hotkey", ... }]`，必须同时声明 `"trigger:hotkey"` 权限（黄灯）；若需弹窗展示结果，在触发器中调用 `await FeiyuHost.ui.openWindow({ state })`。

## 二、标准 6 步工作流

1. **固化规格**：在工具目录编写 `spec.md`（明确输入、输出、边界条件与验收用例）。
2. **模板起手**：运行 `fyt new <form-action|table-export|ocr-fill|hotkey-lookup> <id>` 初始化标准工程，禁止从空目录手搓。
3. **探测现场**：涉及网页操作或外部接口时，运行 `fyt inspect <url> --save tests/fixtures/page.json` 或保存接口脱敏样本到 `tests/fixtures/`。
4. **编写逻辑与测试**：实现 `tool.js` 与 `tests/cases.json`（覆盖正常路径与缺字段/取消等边界路径）。
5. **自动化自修闭环**：依次执行 `fyt check --fix --json` 与 `fyt test --json`，按 `diagnostics[].hint` 与 `fixCommand` 修正直至全部绿灯。
6. **签名交付**：执行 `fyt pack --key <dev.key.json>` 通过门禁并产出 `.fyt` 单文件包。

## 三、渐进式查阅导航（按需读取，勿一次全量加载）

### 高频场景最小标准范式（`recipes/`）
- 截图 + 原生 OCR + 浏览器自动填表：`recipes/screenshot-ocr-fill.md`
- 内网接口拉取（带凭证）+ 数据清洗 + 导出 Excel：`recipes/api-to-excel.md`
- 后台快捷键 + 读剪贴板 + 接口速查 + 唤起前台卡片：`recipes/clipboard-hotkey-lookup.md`
- 浏览器语义化填表 + 二次确认 + 点击提交 + 结果回读：`recipes/browser-form-fill.md`

### 常见踩坑与正反对照
- 高频错误写法 vs 正确写法速查：`anti-patterns.md`

### 契约参考文档（`reference/`，由 `spec/contract.v1.json` 自动生成）
- 完整 TypeScript API 签名：`reference/feiyu.d.ts`
- `manifest.json` Schema：`reference/manifest.schema.json`
- 权限映射与红/黄/绿风险分级：`reference/permissions.md`
- `FeiyuError` 错误码与修复指引：`reference/errors.md`
- 声明式 UI 组件规范：`reference/ui-schema.md`
