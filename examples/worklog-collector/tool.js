const STORAGE_KEY = 'worklog_entries';
const CATEGORIES = ['项目推进', '线上排障', '团队协作'];

function normalizeHours(raw) {
  const n = Number(raw);
  if (!Number.isFinite(n) || n < 0) return 0;
  return Math.round(n * 10) / 10;
}

function buildStats(entries) {
  const totalHours = entries.reduce((sum, e) => sum + normalizeHours(e.hours), 0);
  const rounded = Math.round(totalHours * 10) / 10;
  return {
    count: entries.length,
    totalHours: `${rounded} h`,
    latest: entries.length ? `[${entries[0].category}] ${entries[0].content}` : '暂无记录',
  };
}

function buildMarkdownReport(entries) {
  const totalHours = Math.round(
    entries.reduce((sum, e) => sum + normalizeHours(e.hours), 0) * 10
  ) / 10;

  const grouped = new Map();
  for (const cat of CATEGORIES) grouped.set(cat, []);
  for (const entry of entries) {
    const cat = entry.category || '其他';
    if (!grouped.has(cat)) grouped.set(cat, []);
    grouped.get(cat).push(entry);
  }

  const lines = [`# 本周工作周报（共 ${entries.length} 项 · ${totalHours} 小时）`, ''];
  for (const [cat, items] of grouped.entries()) {
    if (!items.length) continue;
    const catHours = Math.round(
      items.reduce((sum, e) => sum + normalizeHours(e.hours), 0) * 10
    ) / 10;
    lines.push(`## ${cat}（${catHours} h）`);
    for (const item of items) {
      lines.push(`- [${item.date || '-'}] ${item.content}（${normalizeHours(item.hours)} h）`);
    }
    lines.push('');
  }
  return lines.join('\n').trim();
}

async function loadEntries() {
  const res = await FeiyuHost.storage.get({ key: STORAGE_KEY });
  return Array.isArray(res.value) ? res.value : [];
}

export default {
  ui: {
    type: 'page',
    title: '周报碎片随手记与一键成稿',
    subtitle: '平时 3 秒随手记，周五一键汇总为分门别类的 Markdown 周报',
    sections: [
      {
        type: 'actions',
        items: [
          { label: '一键汇总 Markdown 周报并复制', action: 'exportMarkdown', variant: 'primary' },
          { label: '刷新列表', action: 'listEntries', variant: 'secondary' },
        ],
      },
      {
        type: 'form',
        id: 'entryForm',
        title: '新增工作碎片',
        fields: [
          {
            name: 'category',
            label: '工作分类',
            type: 'select',
            required: true,
            defaultValue: '项目推进',
            options: [
              { label: '项目推进', value: '项目推进' },
              { label: '线上排障', value: '线上排障' },
              { label: '团队协作', value: '团队协作' },
            ],
          },
          {
            name: 'hours',
            label: '耗时（小时）',
            type: 'number',
            required: true,
            defaultValue: 1,
            placeholder: '例如 1.5',
          },
          {
            name: 'content',
            label: '工作事项',
            type: 'textarea',
            required: true,
            placeholder: '例如：完成肥鱼台 Windows 端 Chrome 插件联调与验收',
          },
        ],
        submitLabel: '记录碎片',
        action: 'addEntry',
      },
      {
        type: 'card',
        id: 'statsCard',
        title: '本周累计统计',
        fields: [
          { key: 'count', label: '记录条数' },
          { key: 'totalHours', label: '累计工时' },
          { key: 'latest', label: '最新一条' },
        ],
        bindResult: 'stats',
      },
      {
        type: 'table',
        id: 'entriesTable',
        title: '本周工作记录',
        columns: [
          { key: 'id', label: '编号' },
          { key: 'date', label: '日期' },
          { key: 'category', label: '分类' },
          { key: 'hours', label: '耗时(h)' },
          { key: 'content', label: '工作事项' },
        ],
        bindResult: 'entries',
        actions: [{ label: '删除', action: 'deleteEntry' }],
      },
    ],
  },

  actions: {
    async addEntry(input) {
      const content = String(input?.content || '').trim();
      const category = String(input?.category || '项目推进').trim() || '项目推进';
      const hours = normalizeHours(input?.hours ?? 1);

      if (!content) {
        await FeiyuHost.ui.toast({ message: '请填写工作事项内容', level: 'warning' });
        const entries = await loadEntries();
        return { added: false, entries, stats: buildStats(entries) };
      }

      const entries = await loadEntries();
      const today = String(input?.date || new Date().toISOString().slice(0, 10));
      const newItem = {
        id: `WL-${entries.length + 1}-${Date.now().toString(36).slice(-4)}`,
        date: today,
        category,
        hours,
        content,
      };
      const updated = [newItem, ...entries];
      await FeiyuHost.storage.set({ key: STORAGE_KEY, value: updated });
      await FeiyuHost.ui.toast({ message: `已记录「${category}」${hours}h`, level: 'success' });

      return {
        added: true,
        entry: newItem,
        entries: updated,
        stats: buildStats(updated),
      };
    },

    async listEntries() {
      const entries = await loadEntries();
      return {
        count: entries.length,
        entries,
        stats: buildStats(entries),
      };
    },

    async deleteEntry(row) {
      const targetId = String(row?.id || '').trim();
      const entries = await loadEntries();
      if (!targetId) {
        await FeiyuHost.ui.toast({ message: '未指定要删除的记录编号', level: 'warning' });
        return { deleted: false, cancelled: false, entries, stats: buildStats(entries) };
      }

      const { confirmed } = await FeiyuHost.ui.confirm({
        title: '确认删除工作记录',
        message: `确定删除「${row?.content || targetId}」吗？删除后无法恢复。`,
        confirmText: '确认删除',
        cancelText: '保留',
      });

      if (!confirmed) {
        await FeiyuHost.ui.toast({ message: '已取消删除', level: 'info' });
        return { deleted: false, cancelled: true, entries, stats: buildStats(entries) };
      }

      const updated = entries.filter((item) => item.id !== targetId);
      await FeiyuHost.storage.set({ key: STORAGE_KEY, value: updated });
      await FeiyuHost.ui.toast({ message: '已删除该条工作记录', level: 'success' });

      return {
        deleted: true,
        cancelled: false,
        count: updated.length,
        entries: updated,
        stats: buildStats(updated),
      };
    },

    async exportMarkdown() {
      const entries = await loadEntries();
      if (!entries.length) {
        await FeiyuHost.ui.toast({ message: '本周暂无工作记录，请先添加', level: 'warning' });
        return { exported: false, count: 0, markdown: '', entries: [], stats: buildStats([]) };
      }

      const markdown = buildMarkdownReport(entries);
      await FeiyuHost.clipboard.write({ text: markdown });
      await FeiyuHost.ui.toast({
        message: `已汇总 ${entries.length} 条记录并复制 Markdown 周报到剪贴板`,
        level: 'success',
      });

      return {
        exported: true,
        count: entries.length,
        markdown,
        entries,
        stats: buildStats(entries),
      };
    },
  },
};
