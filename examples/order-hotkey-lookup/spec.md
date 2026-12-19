# 剪贴板单号快捷键速查（Golden Example 3）

- ID: `com.feiyutai.order-hotkey-lookup`
- 覆盖能力：`trigger:hotkey` + `clipboard.read` + `clipboard.write` + `http.request` + `storage.get/set` + `ui.openWindow` + `card` 绑定
- 验收场景：
  1. 快捷键读取剪贴板中的杂乱文本并提取标准单号 `ORD-20261218`，查询成功并唤起前台窗口；
  2. 复制客服回复话术功能从 `storage.get` 读取上次查询记录并写入剪贴板。
