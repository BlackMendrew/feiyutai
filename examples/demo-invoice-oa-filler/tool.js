const OA_URL = 'http://127.0.0.1:18765/oa/*';

function parseInvoiceText(rawText) {
  // Normalize fullwidth punctuation and strip horizontal spaces introduced by Windows WinRT CJK OCR
  const normalized = String(rawText || '')
    .replace(/．/g, '.')
    .replace(/，/g, ',')
    .replace(/：/g, ':')
    .replace(/（/g, '(')
    .replace(/）/g, ')');
  const compact = normalized.replace(/[ \t]+/g, '');

  const codeMatch = compact.match(/发票代码:?(\d{10,12})/);
  const numberMatch = compact.match(/发票号码:?(\d{8,20})/);
  const dateMatch = compact.match(/开票日期:?(\d{4})[一\-./年](\d{1,2})[一\-./月](\d{1,2})日?/);
  const amountMatch = compact.match(
    /(?:价税合计|报销金额|金额)(?:\(?小写\)?)?:?[¥￥]?([0-9,]+(?:\.[0-9]{1,2})?)/
  );

  // Fallback for multi-column Windows WinRT OCR where labels and values are split into separate lines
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

  let invoiceDate = '';
  const effectiveDateMatch =
    dateMatch ||
    (compact.includes('开票日期')
      ? compact.match(/(\d{4})[一\-./年](\d{1,2})[一\-./月](\d{1,2})日?/)
      : null);
  if (effectiveDateMatch) {
    invoiceDate = `${effectiveDateMatch[1]}-${effectiveDateMatch[2].padStart(2, '0')}-${effectiveDateMatch[3].padStart(2, '0')}`;
  }

  const effectiveAmountMatch = amountMatch || compact.match(/[¥￥]([0-9,]+(?:\.[0-9]{1,2})?)/);

  return {
    invoiceCode,
    invoiceNumber,
    invoiceDate,
    amount: effectiveAmountMatch ? effectiveAmountMatch[1].replace(/,/g, '') : '',
  };
}

async function runCaptureAndFill(options = {}) {
  const reason = String(options.reason || '').trim() || '差旅及办公电子发票报销';

  let imageRef = typeof options.image === 'string' && options.image.trim() ? options.image.trim() : '';
  if (!imageRef) {
    await FeiyuHost.ui.progress({ text: '请框选电子发票区域（按 Esc 取消）...', percent: 15 });
    try {
      const shot = await FeiyuHost.screen.captureRegion({ hint: '框选电子发票信息区域' });
      imageRef = shot.image;
    } catch (err) {
      if (err?.code === 'USER_CANCELLED') {
        await FeiyuHost.ui.progress({ text: '已取消截屏', percent: 100, done: true });
        await FeiyuHost.ui.toast({ message: '已取消发票截屏', level: 'info' });
        return {
          filled: false,
          submitted: false,
          cancelled: true,
          receipt: {
            receiptNo: '—',
            invoiceCode: '-',
            invoiceNumber: '-',
            invoiceDate: '-',
            amount: '-',
            status: '已取消截屏',
          },
        };
      }
      throw err;
    }
  }

  await FeiyuHost.ui.progress({ text: '正在调用系统原生 OCR 识别发票...', percent: 40 });
  const ocr = await FeiyuHost.ocr.recognize({ image: imageRef, lang: 'zh-Hans' });
  const parsed = parseInvoiceText(ocr.text || '');

  if (!parsed.invoiceNumber || !parsed.amount) {
    await FeiyuHost.ui.progress({ text: '识别不完整', percent: 100, done: true });
    await FeiyuHost.ui.toast({
      message: '未能完整识别发票号码或价税合计，请框选更清晰的发票区域',
      level: 'warning',
    });
    return {
      filled: false,
      submitted: false,
      ...parsed,
      rawText: ocr.text || '',
      receipt: {
        receiptNo: '—',
        invoiceCode: parsed.invoiceCode || '-',
        invoiceNumber: parsed.invoiceNumber || '-',
        invoiceDate: parsed.invoiceDate || '-',
        amount: parsed.amount || '-',
        status: 'OCR 识别不完整',
      },
    };
  }

  await FeiyuHost.ui.progress({ text: '正在等待 OA 报销单页面就绪...', percent: 60 });
  const waitRes = await FeiyuHost.browser.waitFor({
    urlPattern: OA_URL,
    target: { label: '发票号码' },
    timeoutMs: 6000,
  });
  if (!waitRes?.found) {
    await FeiyuHost.ui.progress({ text: '未检测到 OA 表单', percent: 100, done: true });
    await FeiyuHost.ui.toast({
      message: '未找到「发票号码」输入框，请确认浏览器已打开 http://127.0.0.1:18765/oa/expense-form',
      level: 'warning',
    });
    return { filled: false, submitted: false, ...parsed };
  }

  await FeiyuHost.ui.progress({ text: '正在语义化填入 OA 报销表单...', percent: 75 });
  if (parsed.invoiceCode) {
    await FeiyuHost.browser.fill({
      urlPattern: OA_URL,
      target: { label: '发票代码' },
      value: parsed.invoiceCode,
      clearFirst: true,
    });
  }
  await FeiyuHost.browser.fill({
    urlPattern: OA_URL,
    target: { label: '发票号码' },
    value: parsed.invoiceNumber,
    clearFirst: true,
  });
  if (parsed.invoiceDate) {
    await FeiyuHost.browser.fill({
      urlPattern: OA_URL,
      target: { label: '开票日期' },
      value: parsed.invoiceDate,
      clearFirst: true,
    });
  }
  await FeiyuHost.browser.fill({
    urlPattern: OA_URL,
    target: { label: '报销金额' },
    value: parsed.amount,
    clearFirst: true,
  });
  await FeiyuHost.browser.fill({
    urlPattern: OA_URL,
    target: { placeholder: '请输入费用事由说明' },
    value: reason,
    clearFirst: true,
  });

  const { confirmed } = await FeiyuHost.ui.confirm({
    title: '确认提交 OA 报销单',
    message: `已识别并填入：\n发票号码：${parsed.invoiceNumber}\n开票日期：${parsed.invoiceDate || '未识别'}\n报销金额：¥${parsed.amount}\n事由：${reason}\n\n是否立即点击「提交报销单」？`,
    confirmText: '确认提交',
    cancelText: '仅填表暂不提交',
  });

  if (!confirmed) {
    await FeiyuHost.storage.set({ key: 'last_invoice', value: { ...parsed, reason, submitted: false } });
    await FeiyuHost.ui.progress({ text: '已保留草稿', percent: 100, done: true });
    await FeiyuHost.ui.toast({ message: '已填入表单，未提交报销单', level: 'info' });
    return {
      filled: true,
      submitted: false,
      receiptNo: '',
      ...parsed,
      receipt: {
        receiptNo: '未提交',
        invoiceCode: parsed.invoiceCode || '-',
        invoiceNumber: parsed.invoiceNumber,
        invoiceDate: parsed.invoiceDate || '-',
        amount: `¥${parsed.amount}`,
        status: '已填表（待人工提交）',
      },
    };
  }

  await FeiyuHost.ui.progress({ text: '正在提交并回读回执单号...', percent: 90 });
  await FeiyuHost.browser.click({
    urlPattern: OA_URL,
    target: { text: '提交报销单', role: 'button' },
  });

  await FeiyuHost.browser.waitFor({
    urlPattern: OA_URL,
    target: { selector: '#receipt-no' },
    timeoutMs: 5000,
  });
  const receiptRead = await FeiyuHost.browser.read({
    urlPattern: OA_URL,
    target: { selector: '#receipt-no' },
  });
  const receiptNo = String(receiptRead?.text || receiptRead?.value || '').trim();

  const record = { ...parsed, reason, receiptNo, submitted: true };
  await FeiyuHost.storage.set({ key: 'last_invoice', value: record });
  await FeiyuHost.ui.progress({ text: '提交完成', percent: 100, done: true });
  await FeiyuHost.ui.toast({
    message: receiptNo ? `报销提交成功，回执单号：${receiptNo}` : '已点击提交报销单',
    level: 'success',
  });

  return {
    filled: true,
    submitted: true,
    receiptNo,
    ...parsed,
    receipt: {
      receiptNo: receiptNo || '已提交',
      invoiceCode: parsed.invoiceCode || '-',
      invoiceNumber: parsed.invoiceNumber,
      invoiceDate: parsed.invoiceDate || '-',
      amount: `¥${parsed.amount}`,
      status: '已提交至财务审批流',
    },
  };
}

export default {
  ui: {
    type: 'page',
    title: '电子发票识别填报内网 OA',
    subtitle: '配合 http://127.0.0.1:18765/oa/expense-form 体验截图识别、语义填表与回执回读',
    sections: [
      {
        type: 'actions',
        items: [
          { label: '框选发票截图识别填报', action: 'captureAndFill', variant: 'primary' },
        ],
      },
      {
        type: 'form',
        id: 'reasonForm',
        title: '带自定义事由框选填报',
        fields: [
          {
            name: 'reason',
            label: '费用事由说明',
            type: 'text',
            required: true,
            defaultValue: '部门云服务与差旅报销',
            placeholder: '将填入 OA 页面 placeholder="请输入费用事由说明"',
          },
        ],
        submitLabel: '输入事由并框选发票填报',
        action: 'fillWithReason',
      },
      {
        type: 'card',
        id: 'receiptCard',
        title: '识别与提交回执',
        fields: [
          { key: 'receiptNo', label: 'OA 回执单号' },
          { key: 'invoiceCode', label: '发票代码' },
          { key: 'invoiceNumber', label: '发票号码' },
          { key: 'invoiceDate', label: '开票日期' },
          { key: 'amount', label: '报销金额' },
          { key: 'status', label: '流程状态' },
        ],
        bindResult: 'receipt',
      },
    ],
  },

  actions: {
    async captureAndFill(input) {
      return await runCaptureAndFill({ reason: input?.reason, image: input?.image });
    },
    async fillWithReason(input) {
      return await runCaptureAndFill({ reason: input?.reason, image: input?.image });
    },
  },
};
