# 发票截图自动填报（规格说明）

- **工具 ID**：`com.example.invoice-autofill`
- **输入**：用户框选的电子发票截图
- **输出**：提取 `invoiceCode`、`invoiceNumber`、`amount` 并填入已打开的 `https://oa.example.com/*` 报销表单
- **边界条件**：
  - 无法识别发票号码或金额时，不执行填表，返回 `{ filled: false }` 并提示重新框选。
  - 若触发全局快捷键 `CmdOrCtrl+Alt+I`，后台无头唤醒后展示结果窗口。
