export default {
  ui: {
    type: 'page',
    title: '周报要点助手',
    sections: [
      { type: 'form', id: 'f', fields: [{ name: 'day', label: '日期', type: 'text', required: true }, { name: 'note', label: '进展', type: 'textarea', required: true }], submitLabel: '记录', action: 'addNote' },
      { type: 'actions', items: [{ label: '汇总并复制周报', action: 'exportSummary', variant: 'primary' }] }
    ]
  },
  actions: {
    async addNote(input) {
      await FeiyuHost.storage.set({ key: `day:${input.day}`, value: input.note });
      return { saved: true };
    },
    async exportSummary() {
      const { keys } = await FeiyuHost.storage.listKeys({ prefix: 'day:' });
      const lines = [];
      for (const k of keys) {
        const { value } = await FeiyuHost.storage.get({ key: k });
        lines.push(`- ${k.replace('day:', '')}: ${value}`);
      }
      const text = lines.join('\n');
      await FeiyuHost.clipboard.write({ text });
      return { count: lines.length, text };
    }
  }
};
