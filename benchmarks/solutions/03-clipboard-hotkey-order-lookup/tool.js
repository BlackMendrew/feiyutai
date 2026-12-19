const API_BASE = 'https://oa.example.com/api';
export default {
  ui: { type: 'page', title: '单号速查', sections: [{ type: 'card', id: 'c', title: '状态', fields: [{ key: 'status', label: '状态' }], bindResult: 'detail' }] },
  actions: {
    async lookup(input) {
      const id = String(input.orderId || '').trim();
      const res = await FeiyuHost.http.request({ url: `${API_BASE}/orders/${encodeURIComponent(id)}`, method: 'GET' });
      return { orderId: id, status: res.data?.status || 'UNKNOWN', detail: { status: res.data?.status || 'UNKNOWN' } };
    }
  },
  triggers: {
    async onLookup() {
      const clip = await FeiyuHost.clipboard.read();
      const result = await this.actions.lookup({ orderId: clip.text });
      await FeiyuHost.ui.openWindow({ state: result });
      return result;
    }
  }
};
