const API_BASE = 'https://oa.example.com/api';
export default {
  ui: {
    type: 'page',
    title: '待审批快捷处理',
    sections: [
      { type: 'actions', items: [{ label: '刷新待审批列表', action: 'loadPending', variant: 'primary' }] },
      {
        type: 'table', id: 'pendingTable', title: '待审批单据',
        columns: [{ key: 'id', label: '单号' }, { key: 'applicant', label: '申请人' }, { key: 'amount', label: '金额' }],
        bindResult: 'rows',
        actions: [{ label: '批准', action: 'approveRow' }]
      }
    ]
  },
  actions: {
    async loadPending() {
      const res = await FeiyuHost.http.request({ url: `${API_BASE}/pending`, method: 'GET', headers: { Authorization: 'Bearer {{secret:oa_token}}' } });
      return { rows: Array.isArray(res.data?.items) ? res.data.items : [] };
    },
    async approveRow(input) {
      const id = String(input?.id || '');
      const { confirmed } = await FeiyuHost.ui.confirm({ title: '确认批准', message: `批准单据 ${id}？` });
      if (!confirmed) return { approved: false, id };
      const res = await FeiyuHost.http.request({ url: `${API_BASE}/approve/${encodeURIComponent(id)}`, method: 'POST', headers: { Authorization: 'Bearer {{secret:oa_token}}' } });
      await FeiyuHost.ui.toast({ message: `已批准 ${id}`, level: 'success' });
      return { approved: Boolean(res.ok), id };
    }
  }
};
