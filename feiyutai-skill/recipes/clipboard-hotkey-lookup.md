# Recipe：后台快捷键 + 读剪贴板 + 接口速查 + 唤起前台卡片

适用场景：在任意软件中复制单号/工单号/客户编号后，按全局快捷键瞬间查出详情并弹出结果卡片。

## 所需权限与触发器（`manifest.json`）

```json
"permissions": [
  "trigger:hotkey",
  "clipboard:read",
  "http:request:https://oa.example.com/api/*",
  "storage:kv"
],
"triggers": [
  { "type": "hotkey", "keys": "CmdOrCtrl+Alt+L", "handler": "onQuickLookup" }
]
```

## 最小标准实现（`tool.js`）

```js
const API_BASE = 'https://oa.example.com/api';

export default {
  ui: {
    type: 'page',
    title: '单号快捷键速查',
    sections: [
      {
        type: 'form',
        id: 'lookupForm',
        fields: [{ name: 'orderId', label: '单号', type: 'text', required: true, placeholder: '例如 ORD-20261218' }],
        submitLabel: '立即查询',
        action: 'lookupOrder'
      },
      {
        type: 'card',
        id: 'detailCard',
        title: '查询详情',
        fields: [
          { key: 'orderId', label: '单号' },
          { key: 'status', label: '状态' },
          { key: 'owner', label: '当前处理人' }
        ],
        bindResult: 'detail'
      }
    ]
  },
  actions: {
    async lookupOrder(input) {
      const orderId = String(input.orderId || '').trim();
      if (!orderId) {
        await FeiyuHost.ui.toast({ message: '请输入或复制有效单号', level: 'warning' });
        return { found: false, detail: { orderId: '', status: 'EMPTY', owner: '-' } };
      }

      const res = await FeiyuHost.http.request({
        url: `${API_BASE}/orders/${encodeURIComponent(orderId)}`,
        method: 'GET'
      });
      const detail = {
        orderId,
        status: res.data?.status || 'NOT_FOUND',
        owner: res.data?.owner || '-'
      };
      await FeiyuHost.storage.set({ key: 'last_order', value: detail });
      return { found: Boolean(res.ok && res.data), detail };
    }
  },
  triggers: {
    async onQuickLookup() {
      const clip = await FeiyuHost.clipboard.read();
      const orderId = String(clip.text || '').trim().split(/\s+/)[0] || '';
      const result = await this.actions.lookupOrder({ orderId });
      await FeiyuHost.ui.openWindow({ state: result });
      return result;
    }
  }
};
```
