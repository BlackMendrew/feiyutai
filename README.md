# 肥鱼台（Feiyutai）

面向团队私域的 **AI 原生桌面小工具宿主平台** —— AI 在开发期快速生成并自测确定性工具，同事在运行期零环境拖入即用。

## 仓库结构

```text
feiyutai/
├── spec/
│   └── contract.v1.json          # apiVersion: 1 唯一事实源（Single Source of Truth）
├── scripts/
│   └── gen_contract.py           # 从 contract.v1.json 自动生成全部契约文档与类型定义
├── crates/
│   ├── feiyu-contract/           # Rust 契约类型、硬编码风险分级、权限校验与 FeiyuError
│   ├── feiyu-bundle/             # .fyt 安全解压、SHA-256 清单与 Ed25519 验签/信任链
│   └── fyt-cli/                  # 面向 AI Agent 的非交互 CLI（keygen/new/check/test/pack）
├── apps/
│   └── host/                     # Tauri 2 跨平台桌面宿主（Windows x64/ARM64 + macOS Universal）
├── feiyutai-skill/               # 官方 Agent Skill（reference/ 由单一事实源自动生成）
├── examples/
│   └── invoice-autofill/         # 黄金示例工具（含声明式 UI、actions 与无头测试用例）
└── .github/workflows/            # CI 与三端自动构建发布工作流
```

## 快速开始

### 1. 从单一事实源生成契约与 Skill 参考文档
```bash
python3 scripts/gen_contract.py
```

### 2. 编译与运行 `fyt` CLI（需安装 Rust 1.80+）
```bash
cargo build --workspace
cargo test --workspace

# 生成开发签名密钥对
cargo run -p fyt-cli -- keygen --out ./keys/dev.key.json

# 检查并自动补全示例工具权限
cargo run -p fyt-cli -- check ./examples/invoice-autofill --json

# 无头回放测试
cargo run -p fyt-cli -- test ./examples/invoice-autofill --json

# 打包签名输出 .fyt
cargo run -p fyt-cli -- pack ./examples/invoice-autofill --key ./keys/dev.key.json
```

### 3. 本地开发 Tauri 2 宿主（需安装 Rust + Tauri CLI v2）
```bash
cargo install tauri-cli --version "^2"
cd apps/host
cargo tauri dev
```

## 开源协议

本项目采用 [MIT License](./LICENSE) 开源。
