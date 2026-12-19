const API_BASE = 'https://oa.example.com/api';
export default {
  ui: { type: 'page', title: '报销单导出', sections: [{ type: 'form', id: 'f', fields: [{ name: 'month', label: '月份', type: 'text', required: true }], submitLabel: '导出', action: 'exportData' }] },
  actions: {
    async exportData(input) {
      const res = await FeiyuHost.http.request({ url: `${API_BASE}/expenses`, method: 'GET', query: { month: input.month }, headers: { Authorization: 'Bearer {{secret:oa_token}}' } });
      const rows = (res.data?.items || []).filter((x) => x.status === 'APPROVED');
      await FeiyuHost.fs.saveExcel({ defaultName: 'approved.xlsx', sheets: [{ name: 'Approved', columns: ['id', 'amount'], rows }] });
      return { count: rows.length };
    }
  }
};
