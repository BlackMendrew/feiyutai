const API_BASE = 'https://oa.example.com/api';

function extractOrderId(raw) {
  const match = String(raw || '').match(/[A-Z]{2,5}-\d{4,12}/i);
  return match ? match[0].toUpperCase() : String(raw || '').trim();
}

export default {
  ui: {
    type: 'page',
    title: '剪贴板单号快捷键速查',
    subtitle: '任意位置复制单号后按 Cmd/Ctrl + Alt + L 瞬间弹出订单状态卡片',
    sections: [
      {
        type: 'form',
        id: 'lookupForm',
        title: '手动查询',
        fields: [
          { name: 'orderId', label: '订单号', type: 'text', required: true, placeholder: '例如 ORD-20261218' }
        ],
        submitLabel: '立即查询',
        action: 'lookupOrder'
      },
      {
        type: 'card',
        id: 'detailCard',
        title: '订单详情',
        fields: [
          { key: 'orderId', label: '订单号' },
          { key: 'status', label: '当前状态' },
          { key: 'owner', label: '跟进人' },
          { key: 'updatedAt', label: '更新时间' }
        ],
        bindResult: 'detail'
      },
      {
        type: 'actions',
        items: [{ label: '复制客服回复话术', action: 'copyReply', variant: 'secondary' }]
      }
    ]
  },
  actions: {
    async lookupOrder(input) {
      const orderId = extractOrderId(input?.orderId);
      if (!orderId) {
        await FeiyuHost.ui.toast({ message: '未检测到有效订单号', level: 'warning' });
        return {
          found: false,
          detail: { orderId: '', status: 'EMPTY', owner: '-', updatedAt: '-' }
        };
      }

      const res = await FeiyuHost.http.request({
        url: `${API_BASE}/orders/${encodeURIComponent(orderId)}`,
        method: 'GET'
      });

      const found = Boolean(res.ok && res.data && res.data.status);
      const detail = {
        orderId,
        status: found ? String(res.data.status) : 'NOT_FOUND',
        owner: found ? String(res.data.owner || '-') : '-',
        updatedAt: found ? String(res.data.updatedAt || '-') : '-'
      };

      await FeiyuHost.storage.set({ key: 'last_lookup', value: detail });
      await FeiyuHost.ui.toast({
        message: found ? `订单 ${orderId}：${detail.status}` : `未查到订单 ${orderId}`,
        level: found ? 'success' : 'warning'
      });

      return { found, detail };
    },

    async copyReply() {
      const cached = await FeiyuHost.storage.get({ key: 'last_lookup' });
      const d = cached.value;
      if (!d || !d.orderId) {
        await FeiyuHost.ui.toast({ message: '请先查询一个订单', level: 'warning' });
        return { copied: false };
      }
      const reply = `您好，订单 ${d.orderId} 当前状态为「${d.status}」，跟进人：${d.owner}。`;
      await FeiyuHost.clipboard.write({ text: reply });
      await FeiyuHost.ui.toast({ message: '已复制客服回复话术', level: 'success' });
      return { copied: true, reply };
    }
  },
  triggers: {
    async onQuickLookup() {
      const clip = await FeiyuHost.clipboard.read();
      const result = await this.actions.lookupOrder({ orderId: clip.text });
      await FeiyuHost.ui.openWindow({ state: result });
      return result;
    }
  }
};
