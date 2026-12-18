# FeiyuHost API 权限映射与风险分级（apiVersion: 1）

> 本文档由 `spec/contract.v1.json` 自动生成。风险等级由宿主硬编码决定，工具不可自定。

| API 方法 | 所需权限声明 | 风险等级 | 说明 |
| :--- | :--- | :--- | :--- |
| `FeiyuHost.ui.toast` | 无需额外声明 | 🟢 绿色（本地受控交互） | 展示轻提示消息 |
| `FeiyuHost.ui.confirm` | 无需额外声明 | 🟢 绿色（本地受控交互） | 弹出二次确认框 |
| `FeiyuHost.ui.progress` | 无需额外声明 | 🟢 绿色（本地受控交互） | 更新当前任务进度条提示 |
| `FeiyuHost.ui.openWindow` | 无需额外声明 | 🟢 绿色（本地受控交互） | 在后台无头触发态下将工具转为前台可见窗口并传入初始状态 |
| `FeiyuHost.fs.pickFile` | `fs:pick` | 🟢 绿色（本地受控交互） | 唤起系统文件选择框，由用户显式点选本地文件 |
| `FeiyuHost.fs.saveFile` | `fs:save` | 🟢 绿色（本地受控交互） | 唤起系统保存对话框写入文本或 Base64 二进制内容 |
| `FeiyuHost.fs.readExcel` | `fs:pick` | 🟢 绿色（本地受控交互） | 由宿主 Rust 原生解析已选中的 .xlsx / .csv 文件为 JSON 表格数组 |
| `FeiyuHost.fs.saveExcel` | `fs:save` | 🟢 绿色（本地受控交互） | 由宿主 Rust 原生生成 .xlsx 文件并唤起系统保存对话框 |
| `FeiyuHost.storage.get` | `storage:kv` | 🟢 绿色（本地受控交互） | 读取指定 key 的值 |
| `FeiyuHost.storage.set` | `storage:kv` | 🟢 绿色（本地受控交互） | 写入或更新指定 key 的 JSON 值 |
| `FeiyuHost.storage.remove` | `storage:kv` | 🟢 绿色（本地受控交互） | 删除指定 key |
| `FeiyuHost.storage.listKeys` | `storage:kv` | 🟢 绿色（本地受控交互） | 列出当前工具存储的全部 key |
| `FeiyuHost.clipboard.write` | `clipboard:write` | 🟢 绿色（本地受控交互） | 写入纯文本到系统剪贴板 |
| `FeiyuHost.clipboard.read` | `clipboard:read` | 🟡 黄色（本机感知与后台触发） | 读取当前系统剪贴板纯文本 |
| `FeiyuHost.sys.notify` | `sys:notify` | 🟢 绿色（本地受控交互） | 发送系统桌面通知 |
| `FeiyuHost.sys.openExternal` | `sys:openExternal` | 🟢 绿色（本地受控交互） | 经确认后在默认浏览器打开 https:// 或 mailto: 链接 |
| `FeiyuHost.screen.captureRegion` | `screen:capture` | 🟡 黄色（本机感知与后台触发） | 进入交互框选截屏态，返回图片句柄与尺寸信息 |
| `FeiyuHost.ocr.recognize` | `ocr:recognize` | 🟡 黄色（本机感知与后台触发） | 识别图片中的文字，返回全文与带坐标文本块 |
| `FeiyuHost.http.request` | `http:request:<urlPrefix>` | 🔴 红色（网络外发/跨应用/凭证，仅限团队受信签名） | 发送受控 HTTP 请求，自动绕过 CORS 并在命中白名单时注入凭证 |
| `FeiyuHost.browser.fill` | `browser:interact:<urlPattern>` | 🔴 红色（网络外发/跨应用/凭证，仅限团队受信签名） | 在匹配页面中找到目标输入框并填入值 |
| `FeiyuHost.browser.click` | `browser:interact:<urlPattern>` | 🔴 红色（网络外发/跨应用/凭证，仅限团队受信签名） | 在匹配页面中点击目标按钮或链接 |
| `FeiyuHost.browser.read` | `browser:interact:<urlPattern>` | 🔴 红色（网络外发/跨应用/凭证，仅限团队受信签名） | 读取匹配页面中目标元素的文本或值 |
| `FeiyuHost.browser.snapshot` | `browser:interact:<urlPattern>` | 🔴 红色（网络外发/跨应用/凭证，仅限团队受信签名） | 获取匹配页面的精简无障碍元素树摘要 |
| `FeiyuHost.browser.waitFor` | `browser:interact:<urlPattern>` | 🔴 红色（网络外发/跨应用/凭证，仅限团队受信签名） | 等待匹配页面中目标元素出现 |
| `FeiyuHost.mcp.call` | `mcp:call:<serverName>` | 🔴 红色（网络外发/跨应用/凭证，仅限团队受信签名） | 调用指定 MCP Server 上的 Tool |
| `FeiyuHost.ai.chat` | `ai:chat` | 🔴 红色（网络外发/跨应用/凭证，仅限团队受信签名） | 调用宿主配置的大模型进行文本推理或结构化提取 |
| `FeiyuHost.ai.vision` | `ai:vision` | 🔴 红色（网络外发/跨应用/凭证，仅限团队受信签名） | 调用多模态视觉模型解析复杂版面图片并返回结构化 JSON |

## 凭证注入权限（`secret:use:<alias>`）

- 风险等级：🔴 红色（仅限团队受信签名工具申请）
- 使用方式：在 `FeiyuHost.http.request` 的 `headers` 或 `body` 中使用 `{{secret:<alias>}}` 模板占位符，无直接读取明文的 JS API。
