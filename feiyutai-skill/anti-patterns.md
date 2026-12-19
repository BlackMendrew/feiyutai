# 肥鱼台工具开发常见反模式（Anti-Patterns）

> 编写或自修工具时若 `fyt check` / `fyt test` 报错，优先对照以下正反例排查。

## 1. 误用被禁用的浏览器原生 API

- **错误**：直接调用 `fetch(...)`、`XMLHttpRequest`、`localStorage.setItem('k', 'v')`、`eval(...)`
- **正确**：统一通过 `FeiyuHost` 托管 API 调用：
  ```js
  await FeiyuHost.http.request({ url: `${API_BASE}/orders`, method: 'GET' });
  await FeiyuHost.storage.set({ key: 'k', value: 'v' });
  ```

## 2. 传入位置参数而非单命名参数对象

- **错误**：`await FeiyuHost.storage.set('last_id', '123')`、`await FeiyuHost.ui.toast('完成', 'success')`
- **正确**：
  ```js
  await FeiyuHost.storage.set({ key: 'last_id', value: '123' });
  await FeiyuHost.ui.toast({ message: '完成', level: 'success' });
  ```

## 3. 漏替换 `manifest.json` 中的 `<...>` 权限占位符

- **错误**：运行 `fyt check --fix` 后保留 `"http:request:<urlPrefix>"` 或 `"browser:interact:<urlPattern>"`。
- **正确**：替换为真实精确前缀，例如 `"http:request:https://oa.example.com/api/*"`、`"browser:interact:https://oa.example.com/*"`。

## 4. 盲猜脆弱 CSS 选择器而不使用语义定位器

- **错误**：`target: { selector: '#app > div.main > form > div:nth-child(4) > input' }`
- **正确**：先执行 `fyt inspect <url> --save tests/fixtures/page.json`，优先用语义定位：
  ```js
  target: { label: '报销金额' }
  target: { text: '提交审批', role: 'button' }
  ```

## 5. `ui.confirm` 忘记解构 `{ confirmed }`

- **错误**：`if (await FeiyuHost.ui.confirm({ title: '确认', message: '继续？' })) { ... }`（返回对象恒为真值！）
- **正确**：
  ```js
  const { confirmed } = await FeiyuHost.ui.confirm({ title: '确认', message: '继续？' });
  if (!confirmed) return { cancelled: true };
  ```

## 6. 声明式 UI 字段名写错

- **错误**：`form` 里写 `onSubmit: 'run'`，`table` 里写 `rowActions: [...]`，`page` 里写 `children: [...]`。
- **正确**：严格遵循 `reference/ui-schema.md`：`page.sections`、`form.action`、`table.actions`、`table.bindResult`、`card.bindResult`。

## 7. 后台 `hotkey` 触发器漏声明 `trigger:hotkey` 或忘记切前台

- **错误**：`manifest.json` 写了 `triggers: [{ type: 'hotkey', keys: 'CmdOrCtrl+Alt+K', handler: 'onRun' }]`，却没写 `"trigger:hotkey"` 权限，或触发器执行完想展示结果却没调用 `ui.openWindow`。
- **正确**：
  - 在 `manifest.json` 的 `permissions` 加入 `"trigger:hotkey"`；
  - 需要向用户展示卡片/表格时，在触发器中调用 `await FeiyuHost.ui.openWindow({ state: result })`。

## 8. 在 `tool.js` 硬编码密钥或把密钥拼入 URL Query

- **错误**：`headers: { Authorization: 'Bearer sk-real-secret-123' }`
- **正确**：在 `manifest.json` 声明 `"secret:use:oa_token"`，在代码中使用占位符由宿主安全注入：
  ```js
  headers: { Authorization: 'Bearer {{secret:oa_token}}' }
  ```

## 9. 忽略 `USER_CANCELLED` 或空 OCR 文本导致未捕获异常

- **错误**：假设 `screen.captureRegion` 一定成功且 `ocr.text.match(...)` 一定非空，直接 `[1]` 导致 `TypeError`。
- **正确**：捕获 `err?.code === 'USER_CANCELLED'` 优雅返回，对正则匹配结果使用可选链 `?.` 并给出 `ui.toast` 提示。

## 10. OCR 正则未兼容 Windows WinRT 全角符号、空格与跨行分栏

- **错误**：直接写 `/发票代码：\s*(\d+)/`，一旦遇到 Windows `Windows.Media.Ocr` 输出的字间空格（`发 票 代 码`）、全角小数点（`1280．50`）、日期短横误识（`2026 一 12 一 19`）或多列换行拆分即匹配失败。
- **正确**：先归一化全角 `．`/`：` 并压缩横向空格，支持 `[一\-./年]` 日期分隔符，并为分栏换行场景提供独立数字/金额正则兜底。
