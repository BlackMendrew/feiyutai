# OA 报销明细清洗导出（Golden Example 2）

- ID: `com.feiyutai.oa-report-exporter`
- 覆盖能力：`http.request` + `{{secret:oa_token}}` + `fs.saveExcel` + `ui.progress` + `ui.toast` + `form/card/table` 声明式绑定
- 验收场景：
  1. 按 `APPROVED` 状态筛选并准确汇总金额、生成双 Sheet Excel；
  2. 接口返回空数组时不唤起保存对话框并提示警告。
