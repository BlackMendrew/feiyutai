# Recipe：浏览器语义化填表 + 二次确认 + 点击提交 + 结果回读

适用场景：在已登录的企业 Web 系统（OA/CRM/工单系统）中批量填入字段，经用户确认后点击提交并回读单号。

## 准备步骤（先探测，严禁盲猜选择器）

```bash
fyt inspect "https://crm.example.com/tickets/*" --save tests/fixtures/crm_page.json
```

## 所需权限（`manifest.json`）

```json
"permissions": [
  "browser:interact:https://crm.example.com/tickets/*"
]
```

## 最小标准实现（`tool.js`）

```js
const CRM_URL = 'https://crm.example.com/tickets/*';

export default {
  ui: {
    type: 'page',
    title: 'CRM 工单快捷录入',
    sections: [
      {
        type: 'form',
        id: 'ticketForm',
        fields: [
          { name: 'customer', label: '客户名称', type: 'text', required: true },
          { name: 'summary', label: '问题描述', type: 'textarea', required: true }
        ],
        submitLabel: '填入并提交工单',
        action: 'fillAndSubmit'
      },
      {
        type: 'card',
        id: 'receiptCard',
        title: '提交回执',
        fields: [
          { key: 'ticketNo', label: '工单编号' },
          { key: 'submitted', label: '提交状态' }
        ],
        bindResult: 'receipt'
      }
    ]
  },
  actions: {
    async fillAndSubmit(input) {
      await FeiyuHost.browser.waitFor({
        urlPattern: CRM_URL,
        target: { label: '客户名称' },
        timeoutMs: 8000
      });
      await FeiyuHost.browser.fill({
        urlPattern: CRM_URL,
        target: { label: '客户名称' },
        value: String(input.customer || '').trim(),
        clearFirst: true
      });
      await FeiyuHost.browser.fill({
        urlPattern: CRM_URL,
        target: { label: '问题描述' },
        value: String(input.summary || '').trim(),
        clearFirst: true
      });

      const { confirmed } = await FeiyuHost.ui.confirm({
        title: '确认提交工单',
        message: `已填入客户「${input.customer}」的工单内容，是否立即点击提交？`,
        confirmText: '确认提交',
        cancelText: '仅保留草稿'
      });

      if (!confirmed) {
        await FeiyuHost.ui.toast({ message: '已填入表单，未执行提交', level: 'info' });
        return { submitted: false, ticketNo: '', receipt: { ticketNo: '-', submitted: '未提交（已填表）' } };
      }

      await FeiyuHost.browser.click({ urlPattern: CRM_URL, target: { text: '提交工单', role: 'button' } });
      const readRes = await FeiyuHost.browser.read({ urlPattern: CRM_URL, target: { label: '工单编号' } });
      const ticketNo = (readRes.value || readRes.text || '').trim();
      await FeiyuHost.ui.toast({ message: `提交成功：${ticketNo || '已提交'}`, level: 'success' });
      return { submitted: true, ticketNo, receipt: { ticketNo: ticketNo || '已提交', submitted: '已提交' } };
    }
  }
};
```
