(() => {
  const invoke = window.__TAURI__?.core?.invoke;
  const toastContainer = document.getElementById('toast-container');
  const errorBanner = document.getElementById('error-banner');
  const progressBox = document.getElementById('progress-box');
  const progressMsg = document.getElementById('progress-msg');
  const progressPct = document.getElementById('progress-pct');
  const progressFill = document.getElementById('progress-fill');
  const toolRoot = document.getElementById('tool-root');
  const confirmRoot = document.getElementById('confirm-root');

  let lastError = null;
  let actionsMap = {};
  let triggersMap = {};
  let promotedFromHeadless = false;
  const cardBindings = [];
  const tableBindings = [];

  function clearEl(el) {
    while (el.firstChild) el.removeChild(el.firstChild);
  }

  function showToast(level, message, durationMs = 3200) {
    const el = document.createElement('div');
    el.className = `fy-toast fy-toast-${level || 'info'}`;
    el.textContent = String(message || '');
    toastContainer.appendChild(el);
    setTimeout(() => el.remove(), typeof durationMs === 'number' && durationMs > 0 ? durationMs : 3200);
  }

  function normalizeError(err) {
    if (err && typeof err === 'object' && typeof err.code === 'string') {
      const normalized = {
        code: err.code,
        message: String(err.message || ''),
        hint: String(err.hint || ''),
      };
      if (err.fixCommand != null) normalized.fixCommand = String(err.fixCommand);
      if (err.context !== undefined) normalized.context = err.context;
      return normalized;
    }
    return {
      code: 'HOST_INTERNAL_ERROR',
      message: err instanceof Error ? err.message : String(err),
      hint: '点击“复制诊断信息给 AI”并粘贴到 AI 对话中快速定位修复。',
    };
  }

  function showErrorBoundary(err) {
    lastError = normalizeError(err);
    errorBanner.style.display = 'block';
    clearEl(errorBanner);

    const head = document.createElement('div');
    head.className = 'fy-space-between';
    const title = document.createElement('strong');
    title.textContent = `运行异常 [${lastError.code}]`;
    const copyBtn = document.createElement('button');
    copyBtn.className = 'fy-btn fy-btn-sm';
    copyBtn.type = 'button';
    copyBtn.textContent = '复制诊断信息给 AI';
    copyBtn.addEventListener('click', copyDiagnostics);
    head.append(title, copyBtn);

    const msg = document.createElement('p');
    msg.style.margin = '6px 0 4px';
    msg.textContent = lastError.message;

    const hint = document.createElement('p');
    hint.className = 'fy-muted';
    hint.style.margin = '0';
    hint.textContent = lastError.hint || '';

    errorBanner.append(head, msg, hint);

    if (lastError.fixCommand) {
      const cmd = document.createElement('p');
      cmd.className = 'fy-mono';
      cmd.style.margin = '6px 0 0';
      cmd.textContent = `建议修复命令：${lastError.fixCommand}`;
      errorBanner.appendChild(cmd);
    }
  }

  function clearErrorBoundary() {
    errorBanner.style.display = 'none';
  }

  async function copyDiagnostics() {
    try {
      if (!invoke) throw new Error('Tauri IPC unavailable');
      await invoke('get_tool_diagnostics', {
        lastError,
        copyToClipboard: true,
      });
      showToast('success', '已复制脱敏诊断信息到剪贴板，可直接粘贴给 AI');
    } catch (e) {
      showToast('error', `复制诊断信息失败: ${e}`);
    }
  }

  document.getElementById('btn-copy-diag').addEventListener('click', copyDiagnostics);

  function showConfirm({ title, message, confirmText = '确认', cancelText = '取消' } = {}) {
    return new Promise((resolve) => {
      const backdrop = document.createElement('div');
      backdrop.className = 'fy-modal-backdrop';
      const modal = document.createElement('div');
      modal.className = 'fy-modal';

      const h = document.createElement('h3');
      h.className = 'fy-card-title';
      h.textContent = title || '请确认';

      const p = document.createElement('p');
      p.style.whiteSpace = 'pre-wrap';
      p.textContent = message || '';

      const row = document.createElement('div');
      row.className = 'fy-row';
      row.style.justifyContent = 'flex-end';

      const btnCancel = document.createElement('button');
      btnCancel.className = 'fy-btn';
      btnCancel.type = 'button';
      btnCancel.textContent = cancelText;
      btnCancel.onclick = () => { backdrop.remove(); resolve({ confirmed: false }); };

      const btnOk = document.createElement('button');
      btnOk.className = 'fy-btn fy-btn-primary';
      btnOk.type = 'button';
      btnOk.textContent = confirmText;
      btnOk.onclick = () => { backdrop.remove(); resolve({ confirmed: true }); };

      row.append(btnCancel, btnOk);
      modal.append(h, p, row);
      backdrop.appendChild(modal);
      confirmRoot.appendChild(backdrop);
    });
  }

  async function callGateway(module, method, params) {
    if (!invoke) {
      throw {
        code: 'HOST_INTERNAL_ERROR',
        message: 'Tauri bridge missing',
        hint: 'Launch inside Feiyutai host.',
      };
    }
    return await invoke('feiyu_invoke', {
      request: { module, method, params: params ?? {} },
    });
  }

  function updateBoundViews(actionName, result) {
    if (result == null) return;

    // Update bound tables
    tableBindings.forEach((binding) => {
      const key = binding.bindResult;
      let rows = null;
      if (key) {
        if (actionName === key && Array.isArray(result)) {
          rows = result;
        } else if (result && typeof result === 'object' && Array.isArray(result[key])) {
          rows = result[key];
        } else if (actionName === key && result && typeof result === 'object' && Array.isArray(result.rows)) {
          rows = result.rows;
        }
      } else if (Array.isArray(result)) {
        rows = result;
      } else if (result && typeof result === 'object' && Array.isArray(result.rows)) {
        rows = result.rows;
      }
      if (rows !== null) {
        renderTableRows(binding, rows);
      }
    });

    // Update bound cards
    cardBindings.forEach((binding) => {
      let dataObj = null;
      const key = binding.bindResult;
      if (key) {
        if (actionName === key && result && typeof result === 'object' && !Array.isArray(result)) {
          dataObj = result;
        } else if (result && typeof result === 'object' && result[key] && typeof result[key] === 'object' && !Array.isArray(result[key])) {
          dataObj = result[key];
        }
      } else if (result && typeof result === 'object' && !Array.isArray(result)) {
        const hasMatchingKey = binding.fields.some((f) => Object.prototype.hasOwnProperty.call(result, f.key));
        if (hasMatchingKey) {
          dataObj = result;
        }
      }
      if (dataObj) {
        renderCardFields(binding, dataObj);
      }
    });
  }

  // Single-gateway FeiyuHost API strictly aligned with contract.v1.json & feiyu.d.ts
  const FeiyuHost = {
    apiVersion: 1,
    fs: {
      pickFile: (p) => callGateway('fs', 'pickFile', p),
      saveFile: (p) => callGateway('fs', 'saveFile', p),
      readExcel: (p) => callGateway('fs', 'readExcel', p),
      saveExcel: (p) => callGateway('fs', 'saveExcel', p),
    },
    storage: {
      get: (p) => callGateway('storage', 'get', p),
      set: (p) => callGateway('storage', 'set', p),
      remove: (p) => callGateway('storage', 'remove', p),
      listKeys: (p) => callGateway('storage', 'listKeys', p),
    },
    clipboard: {
      read: () => callGateway('clipboard', 'read', {}),
      write: (p) => callGateway('clipboard', 'write', p),
    },
    http: {
      request: (p) => callGateway('http', 'request', p),
    },
    screen: {
      captureRegion: (p) => callGateway('screen', 'captureRegion', p),
    },
    ocr: {
      recognize: (p) => callGateway('ocr', 'recognize', p),
    },
    browser: {
      fill: (p) => callGateway('browser', 'fill', p),
      click: (p) => callGateway('browser', 'click', p),
      read: (p) => callGateway('browser', 'read', p),
      snapshot: (p) => callGateway('browser', 'snapshot', p),
      waitFor: (p) => callGateway('browser', 'waitFor', p),
    },
    mcp: {
      call: (p) => callGateway('mcp', 'call', p),
    },
    ai: {
      chat: (p) => callGateway('ai', 'chat', p),
      vision: (p) => callGateway('ai', 'vision', p),
    },
    sys: {
      notify: (p) => {
        showToast('info', `${p?.title || ''}${p?.body ? '：' + p.body : ''}`);
        return callGateway('sys', 'notify', p);
      },
      openExternal: async (p) => {
        const url = typeof p?.url === 'string' ? p.url.trim() : '';
        if (!(url.startsWith('https://') || url.startsWith('mailto:'))) {
          throw {
            code: 'INVALID_ARGUMENT',
            message: 'sys.openExternal only permits https:// or mailto: URLs.',
            hint: 'Pass { url } starting with https:// or mailto:.',
          };
        }
        const { confirmed } = await showConfirm({
          title: '打开外部链接',
          message: `当前工具请求在系统默认应用中打开：\n${url}`,
          confirmText: '允许打开',
          cancelText: '取消',
        });
        if (!confirmed) {
          return { opened: false };
        }
        return await callGateway('sys', 'openExternal', { url });
      },
    },
    ui: {
      toast: async ({ level = 'info', message, durationMs } = {}) => {
        showToast(level, message, durationMs);
      },
      confirm: (opts) => showConfirm(opts || {}),
      progress: async ({ text, percent, done } = {}) => {
        if (done === true) {
          progressBox.style.display = 'none';
          return;
        }
        progressBox.style.display = 'block';
        progressMsg.textContent = text || '处理中...';
        if (typeof percent === 'number' && !Number.isNaN(percent)) {
          const clamped = Math.max(0, Math.min(100, Math.round(percent)));
          progressPct.textContent = `${clamped}%`;
          progressFill.style.width = `${clamped}%`;
        } else {
          progressPct.textContent = '';
          progressFill.style.width = '100%';
        }
      },
      openWindow: async ({ state } = {}) => {
        promotedFromHeadless = true;
        if (state && typeof state === 'object') {
          updateBoundViews('openWindow', state);
        }
        return await callGateway('ui', 'openWindow', { state: state ?? null });
      },
    },
  };

  window.FeiyuHost = FeiyuHost;

  async function runAction(actionName, payload) {
    clearErrorBoundary();
    const fn = actionsMap?.[actionName];
    if (typeof fn !== 'function') {
      showErrorBoundary({
        code: 'INVALID_ARGUMENT',
        message: `Action '${actionName}' is not defined in tool.js`,
        hint: 'Check actions export in tool.js.',
      });
      return;
    }
    try {
      const ctxObj = { actions: actionsMap, triggers: triggersMap };
      const result = await fn.call(ctxObj, payload ?? {}, FeiyuHost);
      updateBoundViews(actionName, result);
      return result;
    } catch (err) {
      showErrorBoundary(err);
    }
  }

  function renderTableRows(binding, rows) {
    const { tbody, columns, rowActions } = binding;
    clearEl(tbody);
    if (!rows.length) {
      const tr = document.createElement('tr');
      const td = document.createElement('td');
      td.colSpan = columns.length + (rowActions.length ? 1 : 0);
      td.className = 'fy-muted';
      td.textContent = '暂无数据';
      tr.appendChild(td);
      tbody.appendChild(tr);
      return;
    }
    rows.forEach((row) => {
      const tr = document.createElement('tr');
      columns.forEach((col) => {
        const td = document.createElement('td');
        const val = row?.[col.key];
        td.textContent = val == null ? '' : String(val);
        tr.appendChild(td);
      });
      if (rowActions.length) {
        const td = document.createElement('td');
        const wrap = document.createElement('div');
        wrap.className = 'fy-row';
        rowActions.forEach((act) => {
          const btn = document.createElement('button');
          btn.type = 'button';
          btn.className = 'fy-btn fy-btn-sm';
          btn.textContent = act.label;
          btn.onclick = () => runAction(act.action, row);
          wrap.appendChild(btn);
        });
        td.appendChild(wrap);
        tr.appendChild(td);
      }
      tbody.appendChild(tr);
    });
  }

  function renderCardFields(binding, dataObj) {
    binding.valueEls.forEach((valEl, key) => {
      const v = dataObj?.[key];
      valEl.textContent = v == null || v === '' ? '—' : String(v);
    });
  }

  function renderComponent(node) {
    if (!node || typeof node !== 'object') return document.createTextNode('');

    if (node.type === 'form') {
      const card = document.createElement('form');
      card.className = 'fy-card';
      if (node.id) card.dataset.sectionId = node.id;
      if (node.title) {
        const h = document.createElement('h3');
        h.className = 'fy-card-title';
        h.textContent = node.title;
        card.appendChild(h);
      }

      const formValues = {};

      (node.fields || []).forEach((f) => {
        const wrap = document.createElement('div');
        wrap.className = 'fy-field';

        const label = document.createElement('label');
        label.className = 'fy-label';
        label.textContent = f.label || f.name;
        if (f.required) {
          const req = document.createElement('span');
          req.className = 'fy-required';
          req.textContent = '*';
          label.appendChild(req);
        }
        wrap.appendChild(label);

        if (f.type === 'file') {
          const row = document.createElement('div');
          row.className = 'fy-row';
          const btn = document.createElement('button');
          btn.type = 'button';
          btn.className = 'fy-btn';
          btn.textContent = '选择文件';
          const info = document.createElement('span');
          info.className = 'fy-muted';
          info.textContent = '未选择文件';
          btn.onclick = async () => {
            try {
              const res = await FeiyuHost.fs.pickFile({
                accept: f.accept || [],
                multiple: Boolean(f.multiple),
                title: f.label || '选择文件',
              });
              const files = res?.files || [];
              if (files.length) {
                formValues[f.name] = f.multiple ? files : files[0];
                info.textContent = files.map((x) => x.name).join(', ');
              }
            } catch (err) {
              if (err?.code !== 'USER_CANCELLED') {
                showErrorBoundary(err);
              }
            }
          };
          row.append(btn, info);
          wrap.appendChild(row);
        } else if (f.type === 'select') {
          const sel = document.createElement('select');
          sel.className = 'fy-select';
          (f.options || []).forEach((opt) => {
            const o = document.createElement('option');
            o.value = typeof opt === 'object' ? opt.value : String(opt);
            o.textContent = typeof opt === 'object' ? (opt.label || opt.value) : String(opt);
            sel.appendChild(o);
          });
          if (f.defaultValue != null) sel.value = String(f.defaultValue);
          formValues[f.name] = sel.value;
          sel.onchange = () => { formValues[f.name] = sel.value; };
          wrap.appendChild(sel);
        } else if (f.type === 'checkbox') {
          const input = document.createElement('input');
          input.type = 'checkbox';
          input.checked = Boolean(f.defaultValue);
          formValues[f.name] = input.checked;
          input.onchange = () => { formValues[f.name] = input.checked; };
          wrap.appendChild(input);
        } else if (f.type === 'textarea') {
          const ta = document.createElement('textarea');
          ta.className = 'fy-textarea';
          ta.placeholder = f.placeholder || '';
          if (f.defaultValue != null) ta.value = String(f.defaultValue);
          formValues[f.name] = ta.value;
          ta.oninput = () => { formValues[f.name] = ta.value; };
          wrap.appendChild(ta);
        } else {
          const input = document.createElement('input');
          input.className = 'fy-input';
          input.type = f.type === 'number' ? 'number' : (f.type === 'date' ? 'date' : 'text');
          input.placeholder = f.placeholder || '';
          if (f.defaultValue != null) input.value = String(f.defaultValue);
          formValues[f.name] = f.type === 'number' && input.value !== '' ? Number(input.value) : input.value;
          input.oninput = () => {
            formValues[f.name] = f.type === 'number' && input.value !== '' ? Number(input.value) : input.value;
          };
          wrap.appendChild(input);
        }
        card.appendChild(wrap);
      });

      const submitBtn = document.createElement('button');
      submitBtn.type = 'submit';
      submitBtn.className = 'fy-btn fy-btn-primary';
      submitBtn.textContent = node.submitLabel || '执行';
      card.appendChild(submitBtn);

      const actionName = node.action || node.onSubmit;
      card.onsubmit = async (e) => {
        e.preventDefault();
        for (const f of (node.fields || [])) {
          const v = formValues[f.name];
          if (f.required && (v == null || v === '' || (Array.isArray(v) && !v.length))) {
            showToast('warning', `请填写必填项：${f.label || f.name}`);
            return;
          }
        }
        submitBtn.disabled = true;
        try {
          await runAction(actionName, { ...formValues });
        } finally {
          submitBtn.disabled = false;
        }
      };
      return card;
    }

    if (node.type === 'table') {
      const card = document.createElement('div');
      card.className = 'fy-card';
      if (node.id) card.dataset.sectionId = node.id;
      if (node.title) {
        const h = document.createElement('h3');
        h.className = 'fy-card-title';
        h.textContent = node.title;
        card.appendChild(h);
      }
      const columns = node.columns || [];
      const rowActions = node.actions || node.rowActions || [];

      const wrap = document.createElement('div');
      wrap.className = 'fy-table-wrap';
      const table = document.createElement('table');
      table.className = 'fy-table';
      const thead = document.createElement('thead');
      const tr = document.createElement('tr');
      columns.forEach((col) => {
        const th = document.createElement('th');
        th.textContent = col.label || col.key;
        tr.appendChild(th);
      });
      if (rowActions.length) {
        const th = document.createElement('th');
        th.textContent = '操作';
        tr.appendChild(th);
      }
      thead.appendChild(tr);

      const tbody = document.createElement('tbody');
      const emptyTr = document.createElement('tr');
      const emptyTd = document.createElement('td');
      emptyTd.colSpan = columns.length + (rowActions.length ? 1 : 0);
      emptyTd.className = 'fy-muted';
      emptyTd.textContent = '等待数据...';
      emptyTr.appendChild(emptyTd);
      tbody.appendChild(emptyTr);

      table.append(thead, tbody);
      wrap.appendChild(table);
      card.appendChild(wrap);

      tableBindings.push({
        bindResult: node.bindResult || null,
        tbody,
        columns,
        rowActions,
      });
      return card;
    }

    if (node.type === 'card') {
      const card = document.createElement('div');
      card.className = 'fy-card';
      if (node.id) card.dataset.sectionId = node.id;
      if (node.title) {
        const h = document.createElement('h3');
        h.className = 'fy-card-title';
        h.textContent = node.title;
        card.appendChild(h);
      }
      if (node.body) {
        const p = document.createElement('p');
        p.style.margin = '0 0 8px';
        p.textContent = String(node.body);
        card.appendChild(p);
      }
      if (Array.isArray(node.fields) && node.fields.length) {
        const valueEls = new Map();
        node.fields.forEach((f) => {
          const row = document.createElement('div');
          row.className = 'fy-space-between';
          row.style.padding = '5px 0';
          row.style.borderBottom = '1px solid var(--fy-border)';
          const kEl = document.createElement('span');
          kEl.className = 'fy-muted';
          kEl.textContent = f.label || f.key;
          const vEl = document.createElement('span');
          vEl.className = 'fy-mono';
          vEl.textContent = '—';
          valueEls.set(f.key, vEl);
          row.append(kEl, vEl);
          card.appendChild(row);
        });
        cardBindings.push({
          bindResult: node.bindResult || null,
          fields: node.fields,
          valueEls,
        });
      }
      (node.sections || node.children || []).forEach((child) => card.appendChild(renderComponent(child)));
      return card;
    }

    if (node.type === 'actions') {
      const card = document.createElement('div');
      card.className = 'fy-card fy-row';
      (node.items || []).forEach((item) => {
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.className = item.variant === 'primary'
          ? 'fy-btn fy-btn-primary'
          : (item.variant === 'danger' ? 'fy-btn fy-btn-danger' : 'fy-btn');
        btn.textContent = item.label;
        btn.onclick = () => runAction(item.action, item.payload || {});
        card.appendChild(btn);
      });
      return card;
    }

    return document.createTextNode('');
  }

  async function boot() {
    const params = new URLSearchParams(location.search);
    const toolId = params.get('toolId');
    if (!toolId) {
      showErrorBoundary({
        code: 'INVALID_ARGUMENT',
        message: 'Missing toolId query parameter.',
        hint: 'Launch tool via Feiyutai host.',
      });
      return;
    }

    try {
      const mod = await import(`/tool/${encodeURIComponent(toolId)}/tool.js`);
      const def = mod.default || {};
      const uiSpec = mod.ui || def.ui || (typeof def.render === 'function' ? def.render(FeiyuHost.ui) : null);
      actionsMap = mod.actions || def.actions || {};
      triggersMap = mod.triggers || def.triggers || {};

      if (!uiSpec || uiSpec.type !== 'page') {
        throw {
          code: 'INVALID_ARGUMENT',
          message: "tool.js must export ui: { type: 'page', title, sections: [...] } and actions.",
          hint: 'Refer to spec/contract.v1.json and feiyutai-skill/SKILL.md.',
        };
      }

      document.getElementById('page-title').textContent = uiSpec.title || toolId;
      document.getElementById('page-subtitle').textContent = uiSpec.subtitle || `工具 ID: ${toolId}`;
      clearEl(toolRoot);
      const sections = uiSpec.sections || uiSpec.children || [];
      sections.forEach((sec) => {
        toolRoot.appendChild(renderComponent(sec));
      });

      const triggerName = params.get('trigger');
      const isHeadless = params.get('headless') === '1';
      if (triggerName) {
        const fn = triggersMap?.[triggerName];
        try {
          if (typeof fn !== 'function') {
            throw {
              code: 'INVALID_ARGUMENT',
              message: `Trigger '${triggerName}' is not defined in tool.js`,
              hint: 'Check triggers export in tool.js.',
            };
          }
          const ctxObj = { actions: actionsMap, triggers: triggersMap };
          const result = await fn.call(ctxObj, {}, FeiyuHost);
          if (result && typeof result === 'object') {
            updateBoundViews(triggerName, result);
          }
        } catch (trigErr) {
          showErrorBoundary(trigErr);
        } finally {
          if (isHeadless && !promotedFromHeadless && invoke) {
            await invoke('headless_trigger_done').catch(() => {});
          }
        }
      }
    } catch (err) {
      document.getElementById('page-title').textContent = '工具加载失败';
      showErrorBoundary(err);
    }
  }

  window.addEventListener('error', (ev) => showErrorBoundary(ev.error || ev.message));
  window.addEventListener('unhandledrejection', (ev) => showErrorBoundary(ev.reason));
  boot();
})();
