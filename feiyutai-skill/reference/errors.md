# FeiyuError 结构化错误码速查（apiVersion: 1）

> 本文档由 `spec/contract.v1.json` 自动生成。

| 错误码 | 含义 | 修复建议（hint） | 建议命令 |
| :--- | :--- | :--- | :--- |
| `PERMISSION_DENIED` | 当前工具未在 manifest.json 声明或未被用户授予该权限 | 请在 manifest.json 的 permissions 数组中补充对应权限，或运行 `fyt check --fix` 自动推导权限声明。 | `fyt check --fix` |
| `URL_NOT_ALLOWED` | 请求的目标 URL 不在已授权的白名单前缀范围内 | 请检查 manifest.json 中的 `http:request:<urlPrefix>` 或 `browser:interact:<urlPattern>` 是否覆盖当前 URL。 | `fyt check --fix` |
| `SECRET_NOT_FOUND` | 引用的凭证别名未在宿主凭证保险箱中配置 | 请在肥鱼台宿主“凭证保险箱”中创建对应别名的凭证，并绑定允许注入的域名模式。 | - |
| `SECRET_DOMAIN_MISMATCH` | 目标请求域名与凭证在宿主中绑定的允许域名不匹配 | 凭证仅允许注入到宿主配置的目标域名，请核对请求 URL 是否正确或更新宿主中的凭证域名绑定。 | - |
| `INVALID_ARGUMENT` | 调用 FeiyuHost API 时传入的参数对象不符合契约要求 | 所有 FeiyuHost 方法均只接收单个命名参数对象，请对照 feiyu.d.ts 检查字段名称与类型。 | `fyt check --json` |
| `USER_CANCELLED` | 用户主动取消了文件选择、框选截屏或二次确认操作 | 请在 tool.js 中捕获 USER_CANCELLED 并优雅提示，不要将其视为崩溃异常。 | - |
| `BROWSER_NOT_CONNECTED` | 肥鱼台浏览器扩展未安装或尚未与宿主建立 Native Messaging 连接 | 请在宿主设置页按照 3 步引导在 Edge/Chrome 中加载扩展目录并确认连接绿灯。 | - |
| `BROWSER_TAB_NOT_FOUND` | 浏览器中未找到匹配 urlPattern 的已打开标签页 | 请确认目标网页已在 Edge/Chrome 中打开，并检查 urlPattern 通配符是否正确。 | `fyt inspect <url>` |
| `BROWSER_ELEMENT_NOT_FOUND` | 在目标网页中未能定位到指定元素 | 请查看 error.context.candidates 中返回的当前页面可见表单项与按钮列表，优先使用 { label, text, role } 语义定位。 | `fyt inspect <url>` |
| `BROWSER_ELEMENT_AMBIGUOUS` | 语义定位器匹配到了多个候选元素 | 请结合 error.context.candidates 补充更精确的 role、label 或兜底 selector。 | `fyt inspect <url>` |
| `OCR_LANGUAGE_MISSING` | 当前 Windows 系统缺少简体中文（zh-Hans）原生 OCR 语言包 | 请按宿主引导安装 Windows 简体中文语言包，或在工具已获 ai:vision 权限时降级调用 FeiyuHost.ai.vision。 | - |
| `STORAGE_QUOTA_EXCEEDED` | 当前工具本地 storage 占用已超过 50 MB 上限 | 请清理历史缓存数据，避免将大体积图片或文件内容直接存入 storage。 | - |
| `EXECUTION_CANCELLED` | 任务已被用户通过全局急停热键（CmdOrCtrl+Alt+.）中止 | 急停会中断飞行中的 HTTP 与浏览器指令，属于用户主动干预。 | - |
| `TIMEOUT` | 操作超出设定的等待时间或后台无头唤醒 60 秒硬超时 | 请增大 timeoutMs（若适用）或拆分耗时逻辑，后台触发器单次执行不可超过 60 秒。 | - |
| `HOST_INTERNAL_ERROR` | 宿主底层发生未预期异常 | 请点击标题栏“复制诊断信息给 AI”导出脱敏诊断包进行排查。 | - |
