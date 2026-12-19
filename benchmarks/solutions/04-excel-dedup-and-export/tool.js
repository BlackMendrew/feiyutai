export default {
  ui: { type: 'page', title: 'Excel 去重工具', sections: [{ type: 'actions', items: [{ label: '选择 Excel 并去重', action: 'dedup', variant: 'primary' }] }] },
  actions: {
    async dedup() {
      const picked = await FeiyuHost.fs.pickFile({ accept: ['.xlsx', '.csv'], multiple: false });
      if (!picked.files?.length) return { deduped: 0, removed: 0 };
      const book = await FeiyuHost.fs.readExcel({ file: picked.files[0].handle });
      const rows = book.sheets?.[0]?.rows || [];
      const seen = new Set();
      const unique = [];
      for (const r of rows) {
        const key = String(r.phone || '').trim();
        if (key && !seen.has(key)) { seen.add(key); unique.push(r); }
      }
      await FeiyuHost.fs.saveExcel({ defaultName: 'deduped.xlsx', sheets: [{ name: 'Unique', columns: ['name', 'phone'], rows: unique }] });
      await FeiyuHost.ui.toast({ message: `去重完成，保留 ${unique.length} 条`, level: 'success' });
      return { deduped: unique.length, removed: rows.length - unique.length };
    }
  }
};
