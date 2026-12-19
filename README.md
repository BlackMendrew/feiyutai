# 肥鱼台（Feiyutai）

面向团队私域的 **AI 原生桌面小工具宿主平台** —— **AI 在开发期快速生成并自测确定性工具，同事在运行期零环境拖入即用。**

- **双平台原生桌面宿主**：基于 Tauri 2 + Rust 构建，提供 Windows（x64 / ARM64 `currentUser` 免管理员 NSIS 安装包）与 macOS（Universal `.dmg`）。
- **零环境分发**：每个工具都是经过 SHA-256 清单与 Ed25519 签名的 `.fyt` 单文件包；同事无需安装 Node.js、Python 或浏览器驱动。
- **确定性运行**：AI 只在开发期写代码，运行期 100% 确定性执行（按需显式调用宿主托管的 `ai.chat` / `ai.vision`）。

> 非技术同事首次安装、放行 SmartScreen/Gatekeeper 与 3 步加载浏览器扩展，请直接阅读：[同事安装与上手指南（docs/INSTALL_GUIDE.md）](./docs/INSTALL_GUIDE.md)

---

## 3 分钟让 AI 写出你的第一个 `.fyt` 工具（免装 Rust 环境）

1. **获取预编译 `fyt` CLI 与官方 Skill**：
   - 从 GitHub Releases 下载对应平台的预编译 `fyt`（Windows `fyt-x86_64-pc-windows-msvc.exe` / macOS `fyt-universal-apple-darwin`）与 `feiyutai-skill-v1.zip`；
   - 或直接打开肥鱼台桌面端 → **「系统与 AI 设置」** → 点击 **「一键导出官方 AI Skill」** 导出完整的 `feiyutai-skill/` 目录。
2. **让 AI 编程助手加载官方 Skill**：将 `feiyutai-skill/SKILL.md` 提供给 Claude Code、Codex、Cursor 或 Gemini CLI，用自然语言描述办公需求（例如“框选发票截图识别金额并填入 OA 报销页面”）。
3. **AI 自动完成模板起手、自检与无头测试闭环**：
   ```bash
   # 1. 生成开发签名密钥（仅首次，切勿提交到 Git）
   fyt keygen --author your-name --out ./keys/dev.key.json

   # 2. 基于黄金模板创建工具
   fyt new ocr-fill com.team.invoice-helper

   # 3. 静态契约校验 + 权限自动推导 + 无头回放测试
   fyt check --fix --json ./invoice-helper
   fyt test --json ./invoice-helper

   # 4. 通过门禁并签名打包为 .fyt 单文件
   fyt pack ./invoice-helper --key ./keys/dev.key.json
   ```
4. **交付同事**：把产出的 `.fyt` 文件发给同事，拖入/导入肥鱼台即可直接运行。

---

## 核心能力与架构亮点

- **单一事实源（Single Source of Truth）**：所有 `apiVersion: 1` 接口定义、权限分级与错误码由 [`spec/contract.v1.json`](./spec/contract.v1.json) 统一驱动，经 `scripts/gen_contract.py` 自动生成 `feiyu.d.ts`、`manifest.schema.json`、`permissions.md`、`errors.md` 与 `ui-schema.md`。
- **声明式 UI 免写前端**：80% 的办公工具只需在 `tool.js` 导出 `{ ui, actions, triggers }`（`entry.view: null`），即可自动获得标准表单、数据表格、结果卡片、进度条、二次确认与一键诊断复制能力。
- **双平台系统原生 OCR**：Windows 调用 `Windows.Media.Ocr`（WinRT），macOS 调用原生 `Vision` 框架（Objective-C FFI），无需打包臃肿模型文件即可高精度离线识别中英文与坐标。
- **浏览器 MV3 语义化桥接**：配套 Edge / Chrome 通用扩展（固定扩展 ID + 独立 `feiyutai-nm-host` 原生消息进程），支持 `fyt inspect` / `fyt record` 探测真实页面控件，使用 `{ label, text, role, placeholder }` 语义定位器操作已登录内网页面。
- **后台快捷键无头唤醒**：支持系统级全局快捷键后台触发，执行期间按需通过 `FeiyuHost.ui.openWindow({ state })` 转为前台展示，内置防抖、并发上限与 60 秒强杀保护。
- **宿主统一 AI 代理与自动更新**：工具通过 `FeiyuHost.ai.chat` / `ai.vision` 调用团队 OpenAI 兼容接口（密钥由系统钥匙串托管）；支持 `team-config.fytcfg` 一键导入团队信任公钥与内网 HTTPS 更新源。

---

## 安全模型

- **三色权限红绿灯**：
  - **绿灯（基础）**：`storage:kv`、`fs:pick`、`fs:save`、`clipboard:write`、`sys:notify` 等，自动生效。
  - **黄灯（可选）**：`clipboard:read`、`screen:capture`、`ocr:recognize`、`trigger:hotkey`，导入时默认展示并允许用户按需关闭。
  - **红灯（高敏）**：`http:request:<prefix>`、`browser:interact:<pattern>`、`secret:use:<alias>`、`ai:chat`、`ai:vision`，**仅允许团队信任库中的签名作者申请**，未受信任来源直接拦截。
- **凭证零明文**：凭证保存在系统钥匙串（OS Keyring）并绑定允许注入的 URL 前缀；工具代码仅写 `{{secret:alias}}`，宿主在发送 HTTP 请求时动态注入并对响应与诊断日志自动脱敏。
- **全局急停（Kill Switch）**：任意自动化操作期间按 `Ctrl+Alt+.`（Windows）或 `Cmd+Opt+.`（macOS）或点击置顶红色悬浮条，立即中止全部在途任务与扩展脚本。

---

## 仓库结构

```text
feiyutai/
├── spec/contract.v1.json         # apiVersion: 1 唯一事实源
├── scripts/gen_contract.py       # 契约代码与参考文档生成器
├── crates/
│   ├── feiyu-contract/           # 契约类型、硬编码红黄绿分级与 FeiyuError
│   ├── feiyu-bundle/             # .fyt 防 Zip Slip 解压、SHA-256 与 Ed25519 验签
│   ├── feiyutai-nm-host/         # 轻量控制台 Native Messaging 桥接进程
│   └── fyt-cli/                  # 面向 AI Agent 的非交互 CLI（keygen/new/inspect/record/check/test/pack）
├── apps/host/                    # Tauri 2 跨平台桌面宿主与声明式 UI 容器
├── extensions/feiyutai-bridge/   # Edge / Chrome 通用 MV3 浏览器桥接扩展
├── feiyutai-skill/               # 官方渐进式披露 Agent Skill（SKILL.md / recipes / anti-patterns / reference）
├── examples/                     # 7 套覆盖全能力组合的黄金示例工具（含可本机联调演示）
├── demos/                        # 零依赖本地模拟内网服务与示例测试文件（4 分钟开箱体验）
├── benchmarks/                   # 15 个典型办公场景 AI 一次生成率基准评测套件
├── docs/INSTALL_GUIDE.md         # 面向非技术同事的双平台安装与扩展加载说明
└── .github/workflows/            # CI 门禁与多平台自动构建发布（含独立 fyt CLI 与 Skill 包）
```

---

## 开箱即用的 7 套示例工具与 4 分钟本地联调沙盒

无需配置公司内网或任何第三方服务，仓库自带零依赖模拟内网服务（`python3 demos/mock-intranet-server.py`）与示例测试文件，可直接真机体验全部核心能力，详见 **[本地联调沙盒指南（demos/README.md）](./demos/README.md)**。

| 示例目录 | 工具 ID | 典型场景与覆盖能力 |
| :--- | :--- | :--- |
| [`examples/excel-reconciler`](./examples/excel-reconciler) | `com.example.excel-reconciler` | 双表智能对账器：`fs.pickFile` + `fs.readExcel`（Excel/CSV）+ 双 Sheet `fs.saveExcel` 导出 |
| [`examples/worklog-collector`](./examples/worklog-collector) | `com.example.worklog-collector` | 周报碎片随手记：`storage` 本地持久化 + 表格行内 `ui.confirm` 删除 + 一键生成 Markdown 复制剪贴板 |
| [`examples/demo-invoice-oa-filler`](./examples/demo-invoice-oa-filler) | `com.example.demo-invoice-oa-filler` | **本地联调**：`screen.captureRegion` + 原生 OCR + 语义填报 `http://127.0.0.1:18765/oa/expense-form` 并回读回执 |
| [`examples/demo-ticket-lookup`](./examples/demo-ticket-lookup) | `com.example.demo-ticket-lookup` | **本地联调**：`CmdOrCtrl+Alt+L` 全局快捷键 + 剪贴板读取 + 钥匙串凭证注入查询 `/api/tickets/*` |
| [`examples/invoice-autofill`](./examples/invoice-autofill) | `com.example.invoice-autofill` | 通用发票截图识别并自动填报企业 OA 表单（标准模板参考） |
| [`examples/oa-report-exporter`](./examples/oa-report-exporter) | `com.feiyutai.oa-report-exporter` | 内网接口拉取（`{{secret:oa_token}}`）+ 清洗汇总 + 多 Sheet 原生 Excel 导出 |
| [`examples/order-hotkey-lookup`](./examples/order-hotkey-lookup) | `com.feiyutai.order-hotkey-lookup` | 后台快捷键读取剪贴板单号、接口速查、前台弹出结果卡片与话术复制 |

---

## 开发者本地构建与基准评测

```bash
# 校验契约生成一致性
python3 scripts/gen_contract.py

# 全量构建与单元测试
cargo build --workspace
cargo test --workspace

# 运行 3 套黄金示例 + 15 套基准场景自动化评测（CI 同款门禁）
node benchmarks/run_benchmark.mjs
```

## 安全策略与开源协议

- 漏洞报告与安全边界：[SECURITY.md](./SECURITY.md)
- 开源代码签名与隐私声明：[CODE_SIGNING_POLICY.md](./CODE_SIGNING_POLICY.md)
- 开源协议：[MIT License](./LICENSE)
