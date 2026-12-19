export default {
  ui: { type: 'page', title: '双表对账差异检查', sections: [{ type: 'actions', items: [{ label: '选择对账 Excel', action: 'reconcile', variant: 'primary' }] }] },
  actions: {
    async reconcile() {
      const picked = await FeiyuHost.fs.pickFile({ accept: ['.xlsx'], multiple: false });
      const book = await FeiyuHost.fs.readExcel({ file: picked.files[0].handle });
      const a = book.sheets?.[0]?.rows || [];
      const bMap = new Map((book.sheets?.[1]?.rows || []).map((r) => [String(r.id), Number(r.amount)]));
      const diffs = [];
      for (const r of a) {
        const bankAmt = bMap.get(String(r.id));
        if (bankAmt !== Number(r.amount)) diffs.push({ id: r.id, ledger: r.amount, bank: bankAmt ?? 'MISSING' });
      }
      await FeiyuHost.fs.saveExcel({ defaultName: 'reconcile-diff.xlsx', sheets: [{ name: 'Diff', columns: ['id', 'ledger', 'bank'], rows: diffs }] });
      return { diffCount: diffs.length };
    }
  }
};
