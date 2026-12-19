const CRM_API = 'https://crm.example.com/api';
export default {
  ui: {
    type: 'page',
    title: 'CRM 快捷建单',
    sections: [{
      type: 'form', id: 'leadForm',
      fields: [{ name: 'company', label: '客户公司', type: 'text', required: true }, { name: 'budget', label: '预算（万）', type: 'number', required: true }],
      submitLabel: '创建商机', action: 'createLead'
    }]
  },
  actions: {
    async createLead(input) {
      const { confirmed } = await FeiyuHost.ui.confirm({ title: '确认创建商机', message: `为 ${input.company} 创建商机？` });
      if (!confirmed) return { created: false };
      const res = await FeiyuHost.http.request({
        url: `${CRM_API}/leads`, method: 'POST',
        headers: { 'X-Api-Key': '{{secret:crm_key}}' },
        body: { company: input.company, budget: Number(input.budget || 0) }
      });
      await FeiyuHost.ui.toast({ message: `建单成功：${res.data?.leadId || ''}`, level: 'success' });
      return { created: Boolean(res.ok), leadId: res.data?.leadId || '' };
    }
  }
};
