// AUTO-GENERATED FROM spec/contract.v1.json (apiVersion: 1)
// DO NOT EDIT MANUALLY. Run `python3 scripts/gen_contract.py` to regenerate.

export type RiskLevel = 'green' | 'yellow' | 'red';

export interface FeiyuErrorShape {
  code: FeiyuErrorCode;
  message: string;
  hint: string;
  fixCommand?: string | null;
  context?: Record<string, unknown>;
}

export type FeiyuErrorCode =
  | 'PERMISSION_DENIED'
  | 'URL_NOT_ALLOWED'
  | 'SECRET_NOT_FOUND'
  | 'SECRET_DOMAIN_MISMATCH'
  | 'INVALID_ARGUMENT'
  | 'USER_CANCELLED'
  | 'BROWSER_NOT_CONNECTED'
  | 'BROWSER_TAB_NOT_FOUND'
  | 'BROWSER_ELEMENT_NOT_FOUND'
  | 'BROWSER_ELEMENT_AMBIGUOUS'
  | 'OCR_LANGUAGE_MISSING'
  | 'STORAGE_QUOTA_EXCEEDED'
  | 'EXECUTION_CANCELLED'
  | 'TIMEOUT'
  | 'HOST_INTERNAL_ERROR';

export interface SemanticTarget {
  label?: string;
  text?: string;
  role?: string;
  placeholder?: string;
  selector?: string;
}

export interface UiField {
  name: string;
  label: string;
  type: 'text' | 'textarea' | 'number' | 'select' | 'checkbox' | 'date' | 'file';
  required?: boolean;
  placeholder?: string;
  defaultValue?: unknown;
  options?: Array<{ label: string; value: string }>;
}

export type UiSection =
  | { type: 'form'; id: string; title?: string; fields: UiField[]; submitLabel: string; action: string }
  | { type: 'table'; id: string; title?: string; columns: Array<{ key: string; label: string }>; bindResult?: string; actions?: Array<{ label: string; action: string }> }
  | { type: 'card'; id: string; title: string; fields: Array<{ key: string; label: string }>; bindResult?: string }
  | { type: 'actions'; items: Array<{ label: string; action: string; variant?: 'primary' | 'secondary' | 'danger' }> };

export interface DeclarativeUiPage {
  type: 'page';
  title: string;
  subtitle?: string;
  sections: UiSection[];
}

export interface FeiyuToolModule {
  ui?: DeclarativeUiPage;
  actions: Record<string, (input: Record<string, unknown>) => Promise<unknown>>;
  triggers?: Record<string, (ctx: Record<string, unknown>) => Promise<unknown>>;
  onMigrate?: (params: { fromVersion: string; toVersion: string }) => Promise<void>;
}

export interface FeiyuHostApi {
  /** 宿主内置声明式反馈与窗口控制能力 */
  ui: {
    /** 展示轻提示消息 (risk: green, permission: 无额外权限) */
    toast(params: { message: string; level?: 'info' | 'success' | 'warning' | 'error'; durationMs?: number }): Promise<void>;
    /** 弹出二次确认框 (risk: green, permission: 无额外权限) */
    confirm(params: { title: string; message: string; confirmText?: string; cancelText?: string }): Promise<{ confirmed: boolean }>;
    /** 更新当前任务进度条提示 (risk: green, permission: 无额外权限) */
    progress(params: { text: string; percent?: number; done?: boolean }): Promise<void>;
    /** 在后台无头触发态下将工具转为前台可见窗口并传入初始状态 (risk: green, permission: 无额外权限) */
    openWindow(params: { state?: Record<string, unknown> }): Promise<void>;
  };
  /** 经系统原生文件选择器受控读写本地文件与 Excel/CSV */
  fs: {
    /** 唤起系统文件选择框，由用户显式点选本地文件 (risk: green, permission: fs:pick) */
    pickFile(params: { accept?: string[]; multiple?: boolean; title?: string }): Promise<{ files: Array<{ handle: string; name: string; size: number; ext: string }> }>;
    /** 唤起系统保存对话框写入文本或 Base64 二进制内容 (risk: green, permission: fs:save) */
    saveFile(params: { defaultName: string; data: string; encoding?: 'utf8' | 'base64' }): Promise<{ saved: boolean; fileName?: string }>;
    /** 由宿主 Rust 原生解析已选中的 .xlsx / .csv 文件为 JSON 表格数组 (risk: green, permission: fs:pick) */
    readExcel(params: { file: string; sheet?: string }): Promise<{ sheets: Array<{ name: string; headers: string[]; rows: Array<Record<string, unknown>> }> }>;
    /** 由宿主 Rust 原生生成 .xlsx 文件并唤起系统保存对话框 (risk: green, permission: fs:save) */
    saveExcel(params: { defaultName: string; sheets: Array<{ name: string; columns: string[]; rows: Array<Record<string, unknown>> }> }): Promise<{ saved: boolean; fileName?: string }>;
  };
  /** 按 tool_id 严格隔离的本地持久化 KV 存储（单工具配额 50 MB） */
  storage: {
    /** 读取指定 key 的值 (risk: green, permission: storage:kv) */
    get(params: { key: string }): Promise<{ value: unknown | null }>;
    /** 写入或更新指定 key 的 JSON 值 (risk: green, permission: storage:kv) */
    set(params: { key: string; value: unknown }): Promise<void>;
    /** 删除指定 key (risk: green, permission: storage:kv) */
    remove(params: { key: string }): Promise<void>;
    /** 列出当前工具存储的全部 key (risk: green, permission: storage:kv) */
    listKeys(params: { prefix?: string }): Promise<{ keys: string[] }>;
  };
  /** 系统剪贴板文本读写 */
  clipboard: {
    /** 写入纯文本到系统剪贴板 (risk: green, permission: clipboard:write) */
    write(params: { text: string }): Promise<void>;
    /** 读取当前系统剪贴板纯文本 (risk: yellow, permission: clipboard:read) */
    read(params?: Record<string, never>): Promise<{ text: string }>;
  };
  /** 系统通知与受控外部链接打开 */
  sys: {
    /** 发送系统桌面通知 (risk: green, permission: sys:notify) */
    notify(params: { title: string; body: string }): Promise<void>;
    /** 经确认后在默认浏览器打开 https:// 或 mailto: 链接 (risk: green, permission: sys:openExternal) */
    openExternal(params: { url: string }): Promise<{ opened: boolean }>;
  };
  /** 用户交互式框选截屏（禁止静默全屏截图） */
  screen: {
    /** 进入交互框选截屏态，返回图片句柄与尺寸信息 (risk: yellow, permission: screen:capture) */
    captureRegion(params: { hint?: string }): Promise<{ image: string; width: number; height: number; mimeType: 'image/png' }>;
  };
  /** 调用系统原生 OCR（Windows WinRT / macOS Vision） */
  ocr: {
    /** 识别图片中的文字，返回全文与带坐标文本块 (risk: yellow, permission: ocr:recognize) */
    recognize(params: { image: string; lang?: 'zh-Hans' | 'en' | 'auto' }): Promise<{ text: string; blocks: Array<{ text: string; confidence: number; box: { x: number; y: number; width: number; height: number } }> }>;
  };
  /** 宿主 Rust 代理网络请求，支持 URL 前缀白名单与 {{secret:alias}} 凭证注入 */
  http: {
    /** 发送受控 HTTP 请求，自动绕过 CORS 并在命中白名单时注入凭证 (risk: red, permission: http:request:<urlPrefix>) */
    request(params: { url: string; method?: 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE'; headers?: Record<string, string>; query?: Record<string, string>; body?: unknown; timeoutMs?: number }): Promise<{ status: number; ok: boolean; headers: Record<string, string>; data: unknown; text: string }>;
  };
  /** 经配套 MV3 浏览器插件以人类语义定位操作已登录标签页 */
  browser: {
    /** 在匹配页面中找到目标输入框并填入值 (risk: red, permission: browser:interact:<urlPattern>) */
    fill(params: { urlPattern: string; target: SemanticTarget; value: string; clearFirst?: boolean }): Promise<{ matched: string; value: string }>;
    /** 在匹配页面中点击目标按钮或链接 (risk: red, permission: browser:interact:<urlPattern>) */
    click(params: { urlPattern: string; target: SemanticTarget }): Promise<{ matched: string }>;
    /** 读取匹配页面中目标元素的文本或值 (risk: red, permission: browser:interact:<urlPattern>) */
    read(params: { urlPattern: string; target: SemanticTarget }): Promise<{ text: string; value?: string }>;
    /** 获取匹配页面的精简无障碍元素树摘要 (risk: red, permission: browser:interact:<urlPattern>) */
    snapshot(params: { urlPattern: string }): Promise<{ url: string; title: string; elements: Array<{ tag: string; role?: string; label?: string; text?: string; name?: string; selector: string }> }>;
    /** 等待匹配页面中目标元素出现 (risk: red, permission: browser:interact:<urlPattern>) */
    waitFor(params: { urlPattern: string; target: SemanticTarget; timeoutMs?: number }): Promise<{ found: boolean; matched: string }>;
  };
  /** 调用宿主已配置并授权的 MCP Server Tool */
  mcp: {
    /** 调用指定 MCP Server 上的 Tool (risk: red, permission: mcp:call:<serverName>) */
    call(params: { server: string; tool: string; arguments?: Record<string, unknown> }): Promise<{ content: unknown; isError?: boolean }>;
  };
  /** 宿主统一代理大模型接口，支持 JSON Schema 结构化输出 */
  ai: {
    /** 调用宿主配置的大模型进行文本推理或结构化提取 (risk: red, permission: ai:chat) */
    chat(params: { prompt: string; system?: string; schema?: Record<string, unknown> }): Promise<{ text: string; data?: unknown }>;
    /** 调用多模态视觉模型解析复杂版面图片并返回结构化 JSON (risk: red, permission: ai:vision) */
    vision(params: { image: string; prompt: string; schema?: Record<string, unknown> }): Promise<{ text: string; data?: unknown }>;
  };
}

declare global {
  interface Window {
    readonly FeiyuHost: FeiyuHostApi;
  }
  const FeiyuHost: FeiyuHostApi;
}

export {};
