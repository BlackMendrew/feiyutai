const API_BASE = 'https://oa.example.com/api';

function normalizeRow(item) {
  const amountNum = Number(item?.amount || 0);
  return {
    orderNo: String(item?.orderNo || '').trim(),
    applicant: String(item?.applicant || '未知').trim(),
    department: String(item?.department || '-').trim(),
    amount: Number.isFinite(amountNum) ? amountNum.toFixed(2) : '0.00',
    status: String(item?.status || 'UNKNOWN').trim()
  };
}

export default {
  ui: {
    type: 'page',
    title: 'OA 报销明细清洗导出',
    subtitle: '内网接口拉取（自动注入凭证）→ 状态筛选与金额汇总 → 导出多 Sheet 原生 Excel',
    sections: [
      {
        type: 'form',
        id: 'queryForm',
        title: '查询条件',
        fields: [
          { name: 'month', label: '报销月份（YYYY-MM）', type: 'text', required: true, placeholder: '2026-12' },
          {
            name: 'status',
            label: '单据状态',
            type: 'select',
            defaultValue: 'ALL',
            options: [
              { label: '全部状态', value: 'ALL' },
              { label: '已审批', value: 'APPROVED' },
              { label: '待审批', value: 'PENDING' }
            ]
          }
        ],
        submitLabel: '拉取并导出 Excel',
        action: 'fetchAndExport'
      },
      {
        type: 'card',
        id: 'summaryCard',
        title: '汇总统计',
        fields: [
          { key: 'month', label: '月份' },
          { key: 'exported', label: '导出笔数' },
          { key: 'totalAmount', label: '合计金额（元）' }
        ],
        bindResult: 'summary'
      },
      {
        type: 'table',
        id: 'previewTable',
        title: '清洗后明细预览',
        columns: [
          { key: 'orderNo', label: '单号' },
          { key: 'applicant', label: '申请人' },
          { key: 'department', label: '部门' },
          { key: 'amount', label: '金额' },
          { key: 'status', label: '状态' }
        ],
        bindResult: 'rows'
      }
    ]
  },
  actions: {
    async fetchAndExport(input) {
      const month = String(input?.month || '').trim();
      const status = String(input?.status || 'ALL').trim();

      await FeiyuHost.ui.progress({ text: '正在拉取 OA 报销明细...', percent: 25 });
      const res = await FeiyuHost.http.request({
        url: `${API_BASE}/expenses`,
        method: 'GET',
        query: { month },
        headers: { Authorization: 'Bearer {{secret:oa_token}}' }
      });

      const rawItems = Array.isArray(res.data?.items) ? res.data.items : [];
      const rows = rawItems
        .filter((item) => status === 'ALL' || String(item?.status || '') === status)
        .map(normalizeRow);

      const total = rows.reduce((acc, r) => acc + Number(r.amount), 0);
      const totalAmount = total.toFixed(2);
      const summary = { month, exported: rows.length, totalAmount };

      if (!rows.length) {
        await FeiyuHost.ui.progress({ text: '无匹配记录', percent: 100, done: true });
        await FeiyuHost.ui.toast({ message: '未查询到符合条件的报销单', level: 'warning' });
        return { rows: [], exported: 0, totalAmount: '0.00', saved: false, summary };
      }

      await FeiyuHost.ui.progress({ text: '正在生成 Excel 文件...', percent: 75 });
      const saveRes = await FeiyuHost.fs.saveExcel({
        defaultName: `oa-expenses-${month || 'export'}.xlsx`,
        sheets: [
          {
            name: '报销明细',
            columns: ['orderNo', 'applicant', 'department', 'amount', 'status'],
            rows
          },
          {
            name: '汇总统计',
            columns: ['month', 'exported', 'totalAmount'],
            rows: [summary]
          }
        ]
      });

      await FeiyuHost.ui.progress({ text: '导出完成', percent: 100, done: true });
      await FeiyuHost.ui.toast({
        message: saveRes.saved ? `已导出 ${rows.length} 笔报销单（合计 ¥${totalAmount}）` : '已取消保存文件',
        level: saveRes.saved ? 'success' : 'info'
      });

      return {
        rows,
        exported: rows.length,
        totalAmount,
        saved: Boolean(saveRes.saved),
        summary
      };
    }
  }
};
