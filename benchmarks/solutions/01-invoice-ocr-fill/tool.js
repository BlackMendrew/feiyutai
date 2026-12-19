const OA_URL = 'https://oa.example.com/*';
export default {
  ui: { type: 'page', title: '发票 OCR 填报', sections: [{ type: 'actions', items: [{ label: '截图并填表', action: 'run', variant: 'primary' }] }] },
  actions: {
    async run() {
      const shot = await FeiyuHost.screen.captureRegion({ hint: '框选发票' });
      const ocr = await FeiyuHost.ocr.recognize({ image: shot.image, lang: 'zh-Hans' });
      const amount = (ocr.text || '').match(/价税合计(?:[（(]?\s*小写\s*[)）]?)?[:：]?\s*[¥￥]?\s*(\d+(?:\.\d{1,2})?)/)?.[1] || '';
      if (!amount) return { filled: false, amount: '' };
      await FeiyuHost.browser.fill({ urlPattern: OA_URL, target: { label: '报销金额' }, value: amount });
      return { filled: true, amount };
    }
  }
};
