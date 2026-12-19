const API_BASE = 'http://127.0.0.1:18765/api';
const LAST_TICKET_KEY = 'last_ticket_lookup';

function extractTicketId(raw) {
  const match = String(raw || '').match(/\bTKT-[A-Z0-9-]{2,16}\b/i);
  if (match) return match[0].toUpperCase();
  const trimmed = String(raw || '').trim();
  return /^TKT-/i.test(trimmed) ? trimmed.toUpperCase() : '';
}

export default {
  ui: {
    type: 'page',
    title: '工单号全局快捷键秒查',
    subtitle: '任意处复制 TKT-1001 后按 Cmd/Ctrl + Alt + L 自动带凭证查询本地模拟内网并弹窗',
    sections: [
      {
        type: 'form',
        id: 'ticketForm',
        title: '手动查询工单',
        fields: [
          {
            name: 'ticketId',
            label: '工单号',
            type: 'text',
            required: true,
            defaultValue: 'TKT-1001',
            placeholder: '例如 TKT-1001、TKT-1002 或 TKT-2026',
          },
        ],
        submitLabel: '立即带凭证查询',
        action: 'lookupTicket',
      },
      {
        type: 'card',
        id: 'ticketCard',
        title: '工单详情',
        fields: [
          { key: 'ticketId', label: '工单编号' },
          { key: 'title', label: '工单标题' },
          { key: 'customer', label: '归属客户/部门' },
          { key: 'priority', label: '优先级' },
          { key: 'status', label: '当前状态' },
          { key: 'assignee', label: '处理人' },
          { key: 'slaDeadline', label: 'SLA 截止时间' },
        ],
        bindResult: 'detail',
      },
      {
        type: 'actions',
        items: [
          { label: '一键复制跟进话术', action: 'copyFollowup', variant: 'primary' },
        ],
      },
    ],
  },

  actions: {
    async lookupTicket(input) {
      const ticketId = extractTicketId(input?.ticketId);
      if (!ticketId) {
        await FeiyuHost.ui.toast({
          message: '未识别到有效工单号（示例格式：TKT-1001）',
          level: 'warning',
        });
        return {
          found: false,
          detail: {
            ticketId: '-',
            title: '未检测到 TKT-xxxx 单号',
            customer: '-',
            priority: '-',
            status: 'INVALID_INPUT',
            assignee: '-',
            slaDeadline: '-',
          },
        };
      }

      const res = await FeiyuHost.http.request({
        url: `${API_BASE}/tickets/${encodeURIComponent(ticketId)}`,
        method: 'GET',
        headers: {
          Authorization: 'Bearer {{secret:demo_intranet_token}}',
        },
      });

      if (!res.ok || !res.data || !res.data.ticketId) {
        const errMsg = res.status === 401 ? '凭证校验失败（401）' : `未查到工单 ${ticketId}`;
        await FeiyuHost.ui.toast({ message: errMsg, level: 'warning' });
        return {
          found: false,
          statusCode: res.status,
          detail: {
            ticketId,
            title: errMsg,
            customer: '-',
            priority: '-',
            status: res.status === 401 ? 'UNAUTHORIZED' : 'NOT_FOUND',
            assignee: '-',
            slaDeadline: '-',
          },
        };
      }

      const detail = {
        ticketId: String(res.data.ticketId),
        title: String(res.data.title || '-'),
        customer: String(res.data.customer || '-'),
        priority: String(res.data.priority || '-'),
        status: String(res.data.status || '-'),
        assignee: String(res.data.assignee || '-'),
        slaDeadline: String(res.data.slaDeadline || '-'),
      };

      await FeiyuHost.storage.set({ key: LAST_TICKET_KEY, value: detail });
      await FeiyuHost.ui.toast({
        message: `${detail.ticketId}：${detail.status}`,
        level: 'success',
      });

      return { found: true, statusCode: res.status, detail };
    },

    async copyFollowup() {
      const cached = await FeiyuHost.storage.get({ key: LAST_TICKET_KEY });
      const d = cached?.value;
      if (!d || !d.ticketId) {
        await FeiyuHost.ui.toast({ message: '请先查询一条工单后再复制话术', level: 'warning' });
        return { copied: false };
      }

      const followup = `【工单同步】${d.ticketId}（${d.title}）当前状态：${d.status}，跟进人：${d.assignee}，预计 SLA：${d.slaDeadline}。`;
      await FeiyuHost.clipboard.write({ text: followup });
      await FeiyuHost.ui.toast({ message: '已复制工单跟进话术到剪贴板', level: 'success' });
      return { copied: true, followup };
    },
  },

  triggers: {
    async onQuickLookup() {
      const clip = await FeiyuHost.clipboard.read();
      const result = await this.actions.lookupTicket({ ticketId: clip?.text || '' });
      await FeiyuHost.ui.openWindow({ state: result });
      return result;
    },
  },
};
