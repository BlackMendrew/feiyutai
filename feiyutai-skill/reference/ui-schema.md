# 声明式 UI 组件规范（apiVersion: 1）

> 声明式 UI 规范（tool.js 默认导出 ui 字段，免写 HTML/CSS）。由 `spec/contract.v1.json` 自动生成。

## 支持的组件类型

| 组件 `type` | 属性定义 |
| :--- | :--- |
| `page` | `title: string; subtitle?: string; sections: UiSection[]` |
| `form` | `id: string; title?: string; fields: UiField[]; submitLabel: string; action: string` |
| `table` | `id: string; title?: string; columns: Array<{ key: string; label: string }>; bindResult?: string; actions?: Array<{ label: string; action: string }>` |
| `card` | `id: string; title: string; fields: Array<{ key: string; label: string }>; bindResult?: string` |
| `actions` | `items: Array<{ label: string; action: string; variant?: 'primary' | 'secondary' | 'danger' }>` |

## 支持的表单字段 `type`

`text`, `textarea`, `number`, `select`, `checkbox`, `date`, `file`

## 标准导出形态（`tool.js`）

```js
export default {
  ui: {
    type: 'page',
    title: '示例工具',
    sections: [
      { type: 'form', id: 'mainForm', fields: [{ name: 'keyword', label: '关键词', type: 'text', required: true }], submitLabel: '执行', action: 'run' },
      { type: 'table', id: 'resultTable', columns: [{ key: 'id', label: '编号' }], bindResult: 'rows' }
    ]
  },
  actions: {
    async run(input) {
      return { rows: [{ id: input.keyword }] };
    }
  }
};
```
