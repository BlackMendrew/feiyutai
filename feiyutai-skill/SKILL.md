---
name: feiyutai-tool-authoring
description: Author, check, headlessly test, and sign Feiyutai (.fyt) desktop tools targeting apiVersion 1.
---

# 肥鱼台（Feiyutai）工具开发官方 Skill（apiVersion: 1）

## 核心原则

1. **逻辑与视图分离**：80% 的工具只需编写 `tool.js`（导出 `ui`、`actions`、`triggers`），将 `manifest.json` 的 `entry.view` 设为 `null`，免写 HTML/CSS。
2. **一件事只有一种写法**：严禁使用 `fetch`、`XMLHttpRequest`、`localStorage`、`sessionStorage`、`indexedDB`、`document.cookie`、`eval`、`new Function` 或任何外部 CDN 脚本。
3. **统一显式签名**：所有 `FeiyuHost` 方法均为 `async`，且仅接收单个命名参数对象。
4. **凭证零明文**：需要认证接口时，在 `FeiyuHost.http.request` 的 `headers`/`body` 中写 `{{secret:alias}}`，并在 `manifest.json` 声明 `secret:use:<alias>`。

## 标准 6 步工作流

1. **固化规格**：在工具目录编写 `spec.md`（输入、输出、边界条件、验收用例）。
2. **模板起手**：运行 `fyt new <form-action|table-export|ocr-fill|hotkey-lookup> <id>` 生成标准目录，禁止从空目录手搓。
3. **探测现场**：涉及网页操作或外部接口时，先采集真实页面元素摘要或响应样本存入 `tests/fixtures/`，严禁凭空猜测选择器或字段名。
4. **编写逻辑与测试**：实现 `tool.js` 及 `tests/cases.json`（优先使用 `{ label, text, role }` 语义定位器操作网页）。
5. **自动化自修闭环**：依次执行 `fyt check --fix --json` 与 `fyt test --json`，根据结构化诊断与 `hint` 循环修正直至全部通过。
6. **签名交付**：执行 `fyt pack --key <key.json>` 通过门禁并输出签名的 `.fyt` 单文件包。

## 参考文档（按需读取，由唯一事实源自动生成）

- 完整 TypeScript API 定义：`reference/feiyu.d.ts`
- `manifest.json` 校验 Schema：`reference/manifest.schema.json`
- API 权限映射与红/黄/绿风险分级：`reference/permissions.md`
- `FeiyuError` 错误码速查与修复指引：`reference/errors.md`
- 声明式 UI 组件规范：`reference/ui-schema.md`
