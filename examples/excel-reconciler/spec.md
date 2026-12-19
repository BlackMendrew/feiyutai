# 财务/电商双表智能对账器（com.example.excel-reconciler）

## 功能规格
- **输入**：
  - 内部台账文件（`.xlsx` / `.xls` / `.csv`）
  - 渠道流水文件（`.xlsx` / `.xls` / `.csv`）
  - 对账单号列名（默认 `orderNo`）
  - 金额列名（默认 `amount`）
- **处理逻辑**：
  1. 调用 `FeiyuHost.fs.readExcel` 读取两份表格的首个工作表（自动兼容带 UTF-8 BOM 的 CSV 表头）。
  2. 按单号归集双方金额（以“分”为整数单位计算，避免浮点误差），比对划分为：
     - `金额一致`（MATCHED）
     - `金额差异`（AMOUNT_MISMATCH）
     - `仅台账有`（ONLY_LEDGER）
     - `仅渠道有`（ONLY_CHANNEL）
  3. 统计总单数、一致笔数、各类异常笔数与净差额（台账 - 渠道）。
  4. 调用 `FeiyuHost.fs.saveExcel` 导出双 Sheet `.xlsx` 报告：《差异明细》与《对账汇总》。
- **输出**：
  - `card` 展示汇总指标；`table` 展示全部异常差异明细。
- **边界用例**：
  - 存在金额差异、单边漏记；
  - 双方完全一致（0 差异）；
  - 取消保存导出文件（`saved: false`）或缺少文件句柄。
