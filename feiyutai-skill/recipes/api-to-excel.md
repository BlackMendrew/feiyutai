# Recipe：内网接口拉取（带凭证）+ 清洗汇总 + 导出 Excel

适用场景：拉取公司 OA/ERP/BI 内网接口数据，本地筛选清洗并在界面预览后，一键导出原生 `.xlsx`。

## 所需权限（`manifest.json`）

```json
"permissions": [
  "http:request:https://oa.example.com/api/*",
  "secret:use:oa_token",
  "fs:save"
]
```

## 最小标准实现（`tool.js`）

```js
const API_BASE = 'https://oa.example.com/api';

export default {
  ui: {
    type: 'page',
    title: '报销单拉取与导出',
    sections: [
      {
        type: 'form',
        id: 'filterForm',
        fields: [
          { name: 'month', label: '月份（YYYY-MM）', type: 'text', required: true, placeholder: '2026-12' },
          {
            name: 'status',
            label: '单据状态',
            type: 'select',
            defaultValue: 'ALL',
            options: [
              { label: '全部', value: 'ALL' },
              { label: '已审批', value: 'APPROVED' },
              { label: '待审批', value: 'PENDING' }
            ]
          }
        ],
        submitLabel: '拉取并导出 Excel',
        action: 'fetchAndExport'
      },
      {
        type: 'table',
        id: 'previewTable',
        title: '导出数据预览',
        columns: [
          { key: 'orderNo', label: '单号' },
          { key: 'applicant', label: '申请人' },
          { key: 'amount', label: '金额' },
          { key: 'status', label: '状态' }
        ],
        bindResult: 'rows'
      }
    ]
  },
  actions: {
    async fetchAndExport(input) {
      await FeiyuHost.ui.progress({ text: '正在拉取内网接口数据...', percent: 30 });
      const res = await FeiyuHost.http.request({
        url: `${API_BASE}/expenses`,
        method: 'GET',
        query: { month: String(input.month || '').trim() },
        headers: { Authorization: 'Bearer {{secret:oa_token}}' }
      });

      const raw = Array.isArray(res.data?.items) ? res.data.items : [];
      const wanted = input.status || 'ALL';
      const rows = raw
        .filter((item) => wanted === 'ALL' || item.status === wanted)
        .map((item) => ({
          orderNo: String(item.orderNo || ''),
          applicant: String(item.applicant || ''),
          amount: Number(item.amount || 0).toFixed(2),
          status: String(item.status || 'UNKNOWN')
        }));

      if (!rows.length) {
        await FeiyuHost.ui.progress({ text: '无匹配记录', percent: 100, done: true });
        await FeiyuHost.ui.toast({ message: '未查询到符合条件的记录', level: 'warning' });
        return { rows: [], exported: 0, saved: false };
      }

      const saveRes = await FeiyuHost.fs.saveExcel({
        defaultName: `expenses-${input.month || 'export'}.xlsx`,
        sheets: [{ name: '报销明细', columns: ['orderNo', 'applicant', 'amount', 'status'], rows }]
      });
      await FeiyuHost.ui.progress({ text: '导出完成', percent: 100, done: true });
      await FeiyuHost.ui.toast({
        message: saveRes.saved ? `已导出 ${rows.length} 条记录` : '已取消保存',
        level: saveRes.saved ? 'success' : 'info'
      });
      return { rows, exported: rows.length, saved: Boolean(saveRes.saved) };
    }
  }
};
```
