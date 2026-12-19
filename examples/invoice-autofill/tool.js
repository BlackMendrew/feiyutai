function parseInvoiceText(text) {
  const normalized = String(text || '')
    .replace(/．/g, '.')
    .replace(/，/g, ',')
    .replace(/：/g, ':')
    .replace(/（/g, '(')
    .replace(/）/g, ')');
  const compact = normalized.replace(/[ \t]+/g, '');

  const codeMatch = compact.match(/发票代码:?(\d{10,12})/);
  const numberMatch = compact.match(/发票号码:?(\d{8,20})/);
  const amountMatch = compact.match(
    /(?:价税合计|金额)(?:\(?小写\)?)?:?[¥￥]?([0-9,]+(?:\.[0-9]{1,2})?)/
  );

  let invoiceCode = codeMatch ? codeMatch[1] : '';
  if (!invoiceCode && compact.includes('发票代码')) {
    const standaloneCode = compact.match(/(?:^|\n)(\d{10,12})(?=\n|$)/);
    if (standaloneCode) invoiceCode = standaloneCode[1];
  }

  let invoiceNumber = numberMatch ? numberMatch[1] : '';
  if (!invoiceNumber && compact.includes('发票号码')) {
    const candidates = [...compact.matchAll(/(?:^|\n)(\d{8}|\d{20})(?=\n|$)/g)].map((m) => m[1]);
    invoiceNumber = candidates.find((c) => c !== invoiceCode) || '';
  }

  const effectiveAmountMatch = amountMatch || compact.match(/[¥￥]([0-9,]+(?:\.[0-9]{1,2})?)/);

  return {
    invoiceCode,
    invoiceNumber,
    amount: effectiveAmountMatch ? effectiveAmountMatch[1].replace(/,/g, '') : '',
  };
}

export default {
  ui: {
    type: 'page',
    title: '发票截图自动填报',
    subtitle: '框选发票区域识别代码、号码与金额，一键填入已打开的 OA 报销单',
    sections: [
      {
        type: 'actions',
        items: [
          { label: '框选截图并自动填报', action: 'captureAndFill', variant: 'primary' },
        ],
      },
      {
        type: 'card',
        id: 'invoiceSummary',
        title: '最近一次识别结果',
        fields: [
          { key: 'invoiceCode', label: '发票代码' },
          { key: 'invoiceNumber', label: '发票号码' },
          { key: 'amount', label: '价税合计（元）' },
        ],
      },
    ],
  },

  actions: {
    async captureAndFill() {
      await FeiyuHost.ui.progress({ text: '请框选发票区域...', percent: 20 });
      const shot = await FeiyuHost.screen.captureRegion({ hint: '框选电子发票信息区域' });

      await FeiyuHost.ui.progress({ text: '正在识别文字...', percent: 50 });
      const ocr = await FeiyuHost.ocr.recognize({ image: shot.image, lang: 'zh-Hans' });
      const parsed = parseInvoiceText(ocr.text || '');

      if (!parsed.invoiceNumber || !parsed.amount) {
        await FeiyuHost.ui.toast({
          message: '未能完整识别发票号码或金额，请重新框选更清晰的区域',
          level: 'warning',
        });
        return { filled: false, ...parsed };
      }

      await FeiyuHost.ui.progress({ text: '正在填入 OA 报销单...', percent: 80 });
      if (parsed.invoiceCode) {
        await FeiyuHost.browser.fill({
          urlPattern: 'https://oa.example.com/*',
          target: { label: '发票代码' },
          value: parsed.invoiceCode,
        });
      }
      await FeiyuHost.browser.fill({
        urlPattern: 'https://oa.example.com/*',
        target: { label: '发票号码' },
        value: parsed.invoiceNumber,
      });
      await FeiyuHost.browser.fill({
        urlPattern: 'https://oa.example.com/*',
        target: { label: '报销金额' },
        value: parsed.amount,
      });

      await FeiyuHost.storage.set({ key: 'last_invoice', value: parsed });
      await FeiyuHost.ui.progress({ text: '填报完成', percent: 100, done: true });
      await FeiyuHost.ui.toast({ message: `已自动填入发票 ${parsed.invoiceNumber}`, level: 'success' });

      return { filled: true, ...parsed };
    },
  },

  triggers: {
    async onQuickCapture() {
      const result = await this.actions.captureAndFill({});
      await FeiyuHost.ui.openWindow({ state: result });
      return result;
    },
  },
};
