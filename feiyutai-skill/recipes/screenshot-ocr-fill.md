# Recipe：截图 + 系统原生 OCR + 浏览器自动填表

适用场景：从桌面端软件、PDF、微信/企微截图提取关键字段，自动填入已打开的 OA/ERP 网页表单。

## 所需权限（`manifest.json`）

```json
"permissions": [
  "screen:capture",
  "ocr:recognize",
  "browser:interact:https://oa.example.com/*",
  "storage:kv"
]
```

## 最小标准实现（`tool.js`）

```js
const OA_URL = 'https://oa.example.com/*';

function parseFields(text) {
  // 兼容 Windows WinRT OCR：全角符号（．/：）归一化、清除中文/数字间多余横向空格
  const compact = text
    .replace(/．/g, '.')
    .replace(/：/g, ':')
    .replace(/[ \t]+/g, '');
  const code =
    compact.match(/单据编号:?([A-Z0-9-]+)/)?.[1] ||
    (compact.includes('单据编号') ? compact.match(/\b([A-Z]{2,5}-\d{4,})\b/)?.[1] : '') ||
    '';
  const amount =
    compact.match(/金额(?:\(?小写\)?)?:?[¥￥]?(\d+(?:\.\d{1,2})?)/)?.[1] ||
    compact.match(/[¥￥](\d+(?:\.\d{1,2})?)/)?.[1] ||
    '';
  return { code, amount };
}

export default {
  ui: {
    type: 'page',
    title: '截图识别自动填报',
    sections: [
      {
        type: 'actions',
        items: [{ label: '框选截图并填入 OA', action: 'captureAndFill', variant: 'primary' }]
      },
      {
        type: 'card',
        id: 'resultCard',
        title: '最近一次识别结果',
        fields: [
          { key: 'code', label: '单据编号' },
          { key: 'amount', label: '金额' },
          { key: 'status', label: '填报状态' }
        ],
        bindResult: 'latest'
      }
    ]
  },
  actions: {
    async captureAndFill() {
      let shot;
      try {
        shot = await FeiyuHost.screen.captureRegion({ hint: '请框选单据区域（按 Esc 取消）' });
      } catch (err) {
        if (err?.code === 'USER_CANCELLED') {
          return { filled: false, latest: { code: '', amount: '', status: '已取消截屏' } };
        }
        throw err;
      }

      await FeiyuHost.ui.progress({ text: '正在调用系统原生 OCR 识别...', percent: 45 });
      const ocr = await FeiyuHost.ocr.recognize({ image: shot.image, lang: 'zh-Hans' });
      const { code, amount } = parseFields(ocr.text || '');

      if (!amount) {
        await FeiyuHost.ui.progress({ text: '未识别到金额', percent: 100, done: true });
        await FeiyuHost.ui.toast({ message: '未识别到有效金额，请重新框选清晰区域', level: 'warning' });
        return { filled: false, code, amount: '', latest: { code, amount: '', status: '识别不完整' } };
      }

      if (code) {
        await FeiyuHost.browser.fill({ urlPattern: OA_URL, target: { label: '单据编号' }, value: code });
      }
      await FeiyuHost.browser.fill({ urlPattern: OA_URL, target: { label: '报销金额' }, value: amount });
      await FeiyuHost.storage.set({ key: 'last_fill', value: { code, amount } });
      await FeiyuHost.ui.progress({ text: '填报完成', percent: 100, done: true });
      await FeiyuHost.ui.toast({ message: `已填入金额 ¥${amount}`, level: 'success' });

      return { filled: true, code, amount, latest: { code, amount, status: '已自动填入' } };
    }
  }
};
```
