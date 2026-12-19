# 工单号全局快捷键秒查与凭证注入演示（com.example.demo-ticket-lookup）

## 功能规格
- **配套现场**：本地模拟内网服务 `http://127.0.0.1:18765/api/tickets/<id>`，在宿主「凭证保险箱」配置 `demo_intranet_token` = `demo-intranet-token-2026`（绑定 `http://127.0.0.1:18765/*`）。
- **触发方式**：
  1. 全局快捷键 `CmdOrCtrl+Alt+L`（触发 `onQuickLookup`）：后台读取系统剪贴板文本，提取 `TKT-xxxx` 单号，发起携带 `Authorization: Bearer {{secret:demo_intranet_token}}` 的请求，并调用 `FeiyuHost.ui.openWindow({ state })` 唤醒前台工单卡片。
  2. 前台手动表单查询（`lookupTicket`）。
  3. 按钮 `copyFollowup`：从本地 `storage` 读取最近查询的工单，拼装标准化跟进话术写入系统剪贴板。
- **边界用例**：
  - 剪贴板中不含合法 `TKT-` 单号；
  - 401/404 响应处理；
  - 复制话术前尚未查询任何工单。
