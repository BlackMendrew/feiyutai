export default {
  ui: { type: 'page', title: '行程单视觉提取', sections: [{ type: 'actions', items: [{ label: '框选行程单', action: 'extract', variant: 'primary' }] }] },
  actions: {
    async extract() {
      const shot = await FeiyuHost.screen.captureRegion({ hint: '框选机票行程单' });
      const res = await FeiyuHost.ai.vision({
        image: shot.image,
        prompt: '提取乘机人、航班号和总金额',
        schema: { type: 'object', properties: { passenger: { type: 'string' }, total: { type: 'number' } } }
      });
      await FeiyuHost.storage.set({ key: 'last_receipt', value: res.data || {} });
      return { passenger: res.data?.passenger || '', total: res.data?.total || 0 };
    }
  }
};
