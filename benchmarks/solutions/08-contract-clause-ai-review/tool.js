export default {
  ui: { type: 'page', title: '合同条款初审', sections: [{ type: 'form', id: 'f', fields: [{ name: 'clause', label: '条款内容', type: 'textarea', required: true }], submitLabel: 'AI 审查并导出', action: 'review' }] },
  actions: {
    async review(input) {
      const res = await FeiyuHost.ai.chat({ system: '你是企业法务助手，输出简洁风险点列表', prompt: String(input.clause || '') });
      const saveRes = await FeiyuHost.fs.saveFile({ defaultName: 'contract-review.md', data: res.text || '', encoding: 'utf8' });
      return { saved: Boolean(saveRes.saved), length: (res.text || '').length };
    }
  }
};
