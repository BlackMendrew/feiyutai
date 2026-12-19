# 肥鱼台（Feiyutai）AI 一次生成率基准评测套件

本目录用于客观评测 AI 编程助手在加载 `feiyutai-skill/SKILL.md` 后，针对 15 个典型企业团队办公场景**零修改一次通过 `fyt check` + `fyt test`** 的闭环成功率（目标 ≥ 80%）。

## 目录结构

- `scenarios.json`：15 个典型办公场景的需求规格、目标能力组合与验收标准。
- `solutions/<scenario-id>/`：按 `feiyutai-skill/` 规范产出的 15 套标准参考实现（用于验证契约、Skill、CLI 与无头测试运行器本身的完整闭环）。
- `run_benchmark.mjs`：零依赖自动化评测脚本，依次对全部 `examples/*` 黄金示例与 15 个评测场景执行 `fyt check --json` + `fyt test --json` 并输出通过率报告。

## 运行方式

```bash
# 1. 先构建 fyt CLI
cargo build --bin fyt

# 2. 运行默认基准评测（校验 3 个黄金示例 + 15 个基准场景）
node benchmarks/run_benchmark.mjs

# 3. 评测任意外部 AI 模型零样本生成的工具目录并输出 JSON 报告
node benchmarks/run_benchmark.mjs \
  --solutions-dir /path/to/ai-generated-tools \
  --min-rate 80 \
  --out /tmp/feiyutai-benchmark-report.json
```
