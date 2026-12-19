const OA_URL = 'https://oa.example.com/*';
export default {
  ui: { type: 'page', title: 'OA 审批状态检测', sections: [{ type: 'actions', items: [{ label: '检测当前审批状态', action: 'checkStatus', variant: 'primary' }] }] },
  actions: {
    async checkStatus() {
      await FeiyuHost.browser.waitFor({ urlPattern: OA_URL, target: { label: '审批状态' }, timeoutMs: 5000 });
      const { text } = await FeiyuHost.browser.read({ urlPattern: OA_URL, target: { label: '审批状态' } });
      const approved = String(text || '').includes('已通过');
      if (approved) {
        await FeiyuHost.sys.notify({ title: 'OA 审批通过', body: `状态：${text}` });
      }
      return { status: text, approved };
    }
  }
};
