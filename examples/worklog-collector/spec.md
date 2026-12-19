# 周报碎片随手记与一键成稿（com.example.worklog-collector）

## 功能规格
- **输入**：
  - 工作分类（`项目推进` / `线上排障` / `团队协作`）
  - 耗时小时数（`number`）
  - 工作事项内容（`textarea`）
- **核心操作**：
  1. `addEntry`：3 秒记录碎片事项并追加存入 `FeiyuHost.storage`（键 `worklog_entries`），同时刷新统计卡片与记录表格。
  2. `listEntries`：读取本地存储并刷新展示。
  3. `deleteEntry`：表格行内「删除」按钮触发，弹出 `FeiyuHost.ui.confirm` 二次确认；取消则保留数据，确认后删除并更新存储。
  4. `exportMarkdown`：按分类汇总所有工作记录与工时，生成结构化 Markdown 周报，调用 `FeiyuHost.clipboard.write` 复制到剪贴板。
- **边界用例**：
  - 删除时用户取消确认（`confirmed: false`）不删除记录；
  - 空列表时提示先记录工作碎片，不写空剪贴板。
