export default {
  ui: { type: 'page', title: '剪贴板 AI 润色', sections: [{ type: 'actions', items: [{ label: '润色当前剪贴板', action: 'polishNow', variant: 'primary' }] }] },
  actions: {
    async polishNow() {
      const clip = await FeiyuHost.clipboard.read();
      if (!String(clip.text || '').trim()) return { polished: false };
      const res = await FeiyuHost.ai.chat({ system: '润色为礼貌简洁的职场沟通文本', prompt: clip.text });
      await FeiyuHost.clipboard.write({ text: res.text || '' });
      await FeiyuHost.ui.toast({ message: '润色完成，已写回剪贴板', level: 'success' });
      return { polished: true, text: res.text || '' };
    }
  },
  triggers: {
    async onPolish() {
      return this.actions.polishNow();
    }
  }
};
