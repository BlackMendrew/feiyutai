# 电子发票识别自动填报内网 OA（com.example.demo-invoice-oa-filler）

## 功能规格
- **配套现场**：本地模拟内网服务 `http://127.0.0.1:18765/oa/expense-form`（通过 `fyt inspect` 探测真实页面语义元素并保存至 `tests/fixtures/oa_page.json`）。
- **触发动作**：
  1. `captureAndFill`（一键框选发票截图识别填报）：调用 `screen.captureRegion` + `ocr.recognize`。
  2. `fillWithReason`（输入费用事由后框选发票识别填报）：先读取表单填写的事由，再框选识别。
- **提取字段与填表定位**：
  - 提取 `发票代码`、`发票号码`、`开票日期`、`价税合计`（兼容 Windows WinRT OCR 产生的字间空格与中文年月日格式）。
  - 使用 `browser.waitFor` 等待页面就绪，使用 `browser.fill` 填入 `{ label: '发票代码' }`、`{ label: '发票号码' }`、`{ label: '开票日期' }`、`{ label: '报销金额' }`，并使用 `{ placeholder: '请输入费用事由说明' }` 填入事由。
  - 经 `ui.confirm` 二次确认后，调用 `browser.click` 点击 `{ text: '提交报销单', role: 'button' }`，等待并通过 `browser.read({ target: { selector: '#receipt-no' } })` 回读报销回执单号展示在 `card` 中。
- **边界用例**：
  - 用户取消框选截屏（`USER_CANCELLED`）；
  - OCR 未识别出发票号码或金额；
  - 用户在二次确认时选择「仅填表暂不提交」（`confirmed: false`）。
