const OA_URL = 'https://oa.example.com/*';
export default {
  ui: { type: 'page', title: '页面控件审计快照', sections: [{ type: 'actions', items: [{ label: '采集并导出快照', action: 'captureAudit', variant: 'primary' }] }] },
  actions: {
    async captureAudit() {
      const snap = await FeiyuHost.browser.snapshot({ urlPattern: OA_URL });
      const payload = { title: snap.title, url: snap.url, elementCount: (snap.elements || []).length };
      const saveRes = await FeiyuHost.fs.saveFile({ defaultName: 'audit-snapshot.json', data: JSON.stringify(payload, null, 2), encoding: 'utf8' });
      return { saved: Boolean(saveRes.saved), elementCount: payload.elementCount };
    }
  }
};
