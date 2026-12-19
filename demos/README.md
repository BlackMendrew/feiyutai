# 肥鱼台本地联调沙盒与示例资产（`demos/`）

本目录提供一套**零第三方依赖**的本地模拟内网服务与示例数据文件，用于在 Windows / macOS 真机上完整体验飞鱼台全部核心能力（浏览器语义化填报、WinRT/Vision 原生 OCR、系统钥匙串凭证注入、Excel 对账导出、SQLite 持久化与全局快捷键唤醒）。

## 1. 启动本地模拟内网服务

要求：Python 3.8+（无需 `pip install` 任何第三方包）

```bash
python3 demos/mock-intranet-server.py
```

服务默认监听 `http://127.0.0.1:18765`：

| 路由 | 用途 | 鉴权要求 |
| :--- | :--- | :--- |
| `GET /oa/expense-form` | 模拟内网 OA 费用报销申请单（含 `<label>` 输入框、`placeholder="请输入费用事由说明"` 与 `#receipt-no` 回执） | 无 |
| `POST /api/oa/submit` | 接收表单提交并生成递增回执单号（如 `BX-20261219-001`） | 无 |
| `GET /api/submissions` | 查询内存中已提交的报销单记录（便于自动化校验） | 无 |
| `GET /api/tickets/<id>` | 模拟工单查询接口（如 `TKT-1001` / `TKT-1002` / `TKT-2026`；带 `?echo=1` 可验证宿主响应脱敏） | `Authorization: Bearer demo-intranet-token-2026` |
| `GET /api/expenses?month=2026-12` | 模拟报销明细接口（用于 Excel 导出联调） | `Authorization: Bearer demo-intranet-token-2026` |

## 2. 生成示例测试文件

```bash
python3 demos/generate_sample_files.py
```

会在 `demos/samples/` 下生成：
- `ledger.xlsx` / `ledger.csv`：模拟内部财务台账（5 笔记录，含金额差异与台账多记记录）
- `channel.xlsx` / `channel.csv`：模拟渠道支付流水（5 笔记录，含渠道多记记录）
- `sample-invoice.html` / `sample-invoice.png`：模拟电子发票样例（`发票代码：044001900111`、`发票号码：88997766`、`开票日期：2026-12-19`、`价税合计（小写）：¥1280.50`）

## 3. 真机 4 分钟体验流程

1. **导入团队签名公钥**：在肥鱼台「团队信任」页导入由 `fyt keygen` 对应的 `team-trust.json`（允许红灯权限示例运行）。
2. **配置模拟内网凭证**：在肥鱼台「凭证保险箱」新增：
   - 别名：`demo_intranet_token`
   - 绑定域名模式：`http://127.0.0.1:18765/*`
   - 密钥值：`demo-intranet-token-2026`
3. **导入 4 套演示工具**（源码位于 `examples/`）：
   - `excel-reconciler`：选择 `demos/samples/ledger.xlsx` 与 `channel.xlsx`，一键生成双 Sheet 对账报告。
   - `worklog-collector`：3 秒记录每日工作碎片，支持表格行内删除确认与一键复制 Markdown 周报。
   - `demo-invoice-oa-filler`：在浏览器打开 `http://127.0.0.1:18765/oa/expense-form` 与 `demos/samples/sample-invoice.png`（或 `sample-invoice.html`），框选发票即可自动识别并填报提交。
   - `demo-ticket-lookup`：复制文本中的 `TKT-1001`，按下 `Cmd/Ctrl + Alt + L` 秒查工单并弹出前台详情卡。
