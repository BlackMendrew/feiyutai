const OA_URL = 'https://oa.example.com/*';
export default {
  ui: { type: 'page', title: 'CSV 批量录入 OA', sections: [{ type: 'actions', items: [{ label: '选择 CSV 开始录入', action: 'batchFill', variant: 'primary' }] }] },
  actions: {
    async batchFill() {
      const picked = await FeiyuHost.fs.pickFile({ accept: ['.csv'], multiple: false });
      const rows = (await FeiyuHost.fs.readExcel({ file: picked.files[0].handle })).sheets?.[0]?.rows || [];
      const { confirmed } = await FeiyuHost.ui.confirm({ title: '确认批量录入', message: `将录入 ${rows.length} 条记录，是否继续？` });
      if (!confirmed) return { entered: 0, cancelled: true };
      for (const r of rows) {
        await FeiyuHost.browser.fill({ urlPattern: OA_URL, target: { label: '事项名称' }, value: String(r.title || '') });
        await FeiyuHost.browser.click({ urlPattern: OA_URL, target: { text: '保存', role: 'button' } });
      }
      return { entered: rows.length, cancelled: false };
    }
  }
};
