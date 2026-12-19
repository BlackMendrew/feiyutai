function resolveHandle(fileInput) {
  if (typeof fileInput === 'string') return fileInput.trim();
  if (fileInput && typeof fileInput === 'object' && typeof fileInput.handle === 'string') {
    return fileInput.handle.trim();
  }
  return '';
}

function getFieldValue(row, targetKey) {
  if (!row || typeof row !== 'object') return undefined;
  if (Object.prototype.hasOwnProperty.call(row, targetKey)) return row[targetKey];
  const normalizedTarget = String(targetKey || '').replace(/^\uFEFF/, '').trim();
  for (const [k, v] of Object.entries(row)) {
    if (String(k).replace(/^\uFEFF/, '').trim() === normalizedTarget) {
      return v;
    }
  }
  return undefined;
}

function toCents(raw) {
  if (raw == null || raw === '') return 0;
  const cleaned = String(raw).replace(/[¥￥,\s]/g, '');
  const n = Number(cleaned);
  return Number.isFinite(n) ? Math.round(n * 100) : 0;
}

function formatCents(cents) {
  return (cents / 100).toFixed(2);
}

function aggregateByKey(rows, keyField, amountField) {
  const map = new Map();
  for (const row of rows || []) {
    const rawKey = getFieldValue(row, keyField);
    const key = rawKey == null ? '' : String(rawKey).trim();
    if (!key) continue;
    const cents = toCents(getFieldValue(row, amountField));
    const prev = map.get(key) || { cents: 0, count: 0 };
    prev.cents += cents;
    prev.count += 1;
    map.set(key, prev);
  }
  return map;
}

export default {
  ui: {
    type: 'page',
    title: '财务 / 电商双表智能对账器',
    subtitle: '选择内部台账与渠道流水（.xlsx / .csv），自动比对金额差异与单边账目并导出双 Sheet 对账报告',
    sections: [
      {
        type: 'form',
        id: 'reconcileForm',
        title: '对账数据源与字段配置',
        fields: [
          {
            name: 'ledgerFile',
            label: '内部台账（Excel / CSV）',
            type: 'file',
            required: true,
            accept: ['.xlsx', '.xls', '.csv'],
          },
          {
            name: 'channelFile',
            label: '渠道流水（Excel / CSV）',
            type: 'file',
            required: true,
            accept: ['.xlsx', '.xls', '.csv'],
          },
          {
            name: 'keyField',
            label: '对账单号列名',
            type: 'text',
            required: true,
            defaultValue: 'orderNo',
            placeholder: '例如 orderNo 或 单号',
          },
          {
            name: 'amountField',
            label: '金额列名',
            type: 'text',
            required: true,
            defaultValue: 'amount',
            placeholder: '例如 amount 或 金额',
          },
        ],
        submitLabel: '开始智能对账并导出报告',
        action: 'reconcile',
      },
      {
        type: 'card',
        id: 'summaryCard',
        title: '对账汇总',
        fields: [
          { key: 'totalChecked', label: '核对总单数' },
          { key: 'matchedCount', label: '金额一致笔数' },
          { key: 'mismatchCount', label: '金额差异笔数' },
          { key: 'onlyLedgerCount', label: '仅台账有笔数' },
          { key: 'onlyChannelCount', label: '仅渠道有笔数' },
          { key: 'netDiffAmount', label: '净差额（台账 - 渠道）' },
          { key: 'reportFile', label: '导出报告' },
        ],
        bindResult: 'summary',
      },
      {
        type: 'table',
        id: 'diffTable',
        title: '异常差异明细',
        columns: [
          { key: 'orderNo', label: '单号' },
          { key: 'status', label: '差异类型' },
          { key: 'ledgerAmount', label: '台账金额' },
          { key: 'channelAmount', label: '渠道金额' },
          { key: 'diffAmount', label: '差额（台账-渠道）' },
          { key: 'remark', label: '说明' },
        ],
        bindResult: 'diffs',
      },
    ],
  },

  actions: {
    async reconcile(input) {
      const ledgerHandle = resolveHandle(input?.ledgerFile);
      const channelHandle = resolveHandle(input?.channelFile);
      const keyField = String(input?.keyField || 'orderNo').trim() || 'orderNo';
      const amountField = String(input?.amountField || 'amount').trim() || 'amount';

      if (!ledgerHandle || !channelHandle) {
        await FeiyuHost.ui.toast({ message: '请先选择内部台账与渠道流水文件', level: 'warning' });
        return { reconciled: false, diffCount: 0, matchedCount: 0, diffs: [] };
      }

      await FeiyuHost.ui.progress({ text: '正在解析内部台账...', percent: 25 });
      const ledgerBook = await FeiyuHost.fs.readExcel({ file: ledgerHandle });
      await FeiyuHost.ui.progress({ text: '正在解析渠道流水...', percent: 50 });
      const channelBook = await FeiyuHost.fs.readExcel({ file: channelHandle });

      const ledgerRows = ledgerBook.sheets?.[0]?.rows || [];
      const channelRows = channelBook.sheets?.[0]?.rows || [];

      const ledgerMap = aggregateByKey(ledgerRows, keyField, amountField);
      const channelMap = aggregateByKey(channelRows, keyField, amountField);

      const allKeys = [...new Set([...ledgerMap.keys(), ...channelMap.keys()])].sort();

      let matchedCount = 0;
      let mismatchCount = 0;
      let onlyLedgerCount = 0;
      let onlyChannelCount = 0;
      let netDiffCents = 0;
      const diffs = [];

      for (const orderNo of allKeys) {
        const lEntry = ledgerMap.get(orderNo);
        const cEntry = channelMap.get(orderNo);
        const lCents = lEntry ? lEntry.cents : 0;
        const cCents = cEntry ? cEntry.cents : 0;
        const diffCents = lCents - cCents;
        netDiffCents += diffCents;

        if (lEntry && cEntry && lCents === cCents) {
          matchedCount += 1;
          continue;
        }

        let status = '金额差异';
        let remark = `台账与渠道相差 ¥${formatCents(Math.abs(diffCents))}`;
        if (lEntry && !cEntry) {
          status = '仅台账有';
          onlyLedgerCount += 1;
          remark = '渠道流水缺失该单号，请核查是否掉单或未入账';
        } else if (!lEntry && cEntry) {
          status = '仅渠道有';
          onlyChannelCount += 1;
          remark = '内部台账缺失该单号，请核查是否漏记';
        } else {
          mismatchCount += 1;
        }

        diffs.push({
          orderNo,
          status,
          ledgerAmount: lEntry ? formatCents(lCents) : '—',
          channelAmount: cEntry ? formatCents(cCents) : '—',
          diffAmount: formatCents(diffCents),
          remark,
        });
      }

      const summaryRow = {
        totalChecked: allKeys.length,
        matchedCount,
        mismatchCount,
        onlyLedgerCount,
        onlyChannelCount,
        netDiffAmount: formatCents(netDiffCents),
        reportFile: '待保存',
      };

      await FeiyuHost.ui.progress({ text: '正在生成双 Sheet 对账报告...', percent: 80 });
      const exportRows = diffs.length
        ? diffs
        : [
            {
              orderNo: '-',
              status: '全部一致',
              ledgerAmount: '-',
              channelAmount: '-',
              diffAmount: '0.00',
              remark: `共核对 ${allKeys.length} 笔，无异常差异`,
            },
          ];

      const saveRes = await FeiyuHost.fs.saveExcel({
        defaultName: 'reconcile-report.xlsx',
        sheets: [
          {
            name: '差异明细',
            columns: ['orderNo', 'status', 'ledgerAmount', 'channelAmount', 'diffAmount', 'remark'],
            rows: exportRows,
          },
          {
            name: '对账汇总',
            columns: [
              'totalChecked',
              'matchedCount',
              'mismatchCount',
              'onlyLedgerCount',
              'onlyChannelCount',
              'netDiffAmount',
            ],
            rows: [summaryRow],
          },
        ],
      });

      summaryRow.reportFile = saveRes.saved ? saveRes.fileName || 'reconcile-report.xlsx' : '已取消保存';
      await FeiyuHost.ui.progress({ text: '对账完成', percent: 100, done: true });
      await FeiyuHost.ui.toast({
        message: diffs.length
          ? `核对 ${allKeys.length} 单：一致 ${matchedCount} 单，异常 ${diffs.length} 单`
          : `核对 ${allKeys.length} 单全部一致！`,
        level: diffs.length ? 'warning' : 'success',
      });

      return {
        reconciled: true,
        totalChecked: allKeys.length,
        matchedCount,
        diffCount: diffs.length,
        mismatchCount,
        onlyLedgerCount,
        onlyChannelCount,
        netDiffAmount: summaryRow.netDiffAmount,
        saved: Boolean(saveRes.saved),
        summary: summaryRow,
        diffs,
      };
    },
  },
};
