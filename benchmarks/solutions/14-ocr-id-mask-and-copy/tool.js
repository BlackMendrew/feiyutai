export default {
  ui: { type: 'page', title: '截图手机号脱敏复制', sections: [{ type: 'actions', items: [{ label: '框选截图并脱敏复制', action: 'maskAndCopy', variant: 'primary' }] }] },
  actions: {
    async maskAndCopy() {
      const shot = await FeiyuHost.screen.captureRegion({ hint: '框选含手机号区域' });
      const ocr = await FeiyuHost.ocr.recognize({ image: shot.image, lang: 'zh-Hans' });
      const masked = String(ocr.text || '').replace(/(1[3-9]\d)\d{4}(\d{4})/g, '$1****$2');
      await FeiyuHost.clipboard.write({ text: masked });
      await FeiyuHost.ui.toast({ message: '已脱敏并复制到剪贴板', level: 'success' });
      return { masked };
    }
  }
};
