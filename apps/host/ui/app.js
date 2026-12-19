(() => {
  const invoke = window.__TAURI__?.core?.invoke;
  const modalRoot = document.getElementById('modal-root');
  const toastContainer = document.getElementById('toast-container');

  function toast(level, message) {
    const el = document.createElement('div');
    el.className = `fy-toast fy-toast-${level || 'info'}`;
    el.textContent = String(message || '');
    toastContainer.appendChild(el);
    setTimeout(() => el.remove(), 3500);
  }

  function clearEl(el) {
    while (el.firstChild) el.removeChild(el.firstChild);
  }

  function makeEmptyCard(text) {
    const empty = document.createElement('div');
    empty.className = 'fy-card';
    const p = document.createElement('p');
    p.className = 'fy-muted';
    p.style.margin = '0';
    p.textContent = text;
    empty.appendChild(p);
    return empty;
  }

  // Tabs switching
  document.querySelectorAll('.fy-tab').forEach((tab) => {
    tab.addEventListener('click', () => {
      document.querySelectorAll('.fy-tab').forEach((t) => t.classList.remove('active'));
      tab.classList.add('active');
      const name = tab.dataset.tab;
      ['tools', 'extension', 'trust', 'secrets', 'settings'].forEach((s) => {
        document.getElementById(`tab-${s}`).style.display = s === name ? 'block' : 'none';
      });
      if (name === 'tools') refreshTools();
      if (name === 'extension') refreshExtensionStatus();
      if (name === 'trust') refreshTrust();
      if (name === 'secrets') refreshSecrets();
      if (name === 'settings') refreshSettings();
    });
  });

  async function refreshExtensionStatus() {
    try {
      const st = await invoke('get_extension_status');
      const topBadge = document.getElementById('ext-topbar-badge');
      const badge = document.getElementById('ext-status-badge');
      const meta = document.getElementById('ext-detail-meta');

      if (st.connected) {
        topBadge.className = 'fy-badge fy-badge-green';
        topBadge.textContent = `浏览器扩展：已连接 v${st.extensionVersion || st.expectedVersion}`;
        badge.className = 'fy-badge fy-badge-green';
        badge.textContent = `已连接 (v${st.extensionVersion || st.expectedVersion})`;
      } else {
        topBadge.className = 'fy-badge fy-badge-red';
        topBadge.textContent = '浏览器扩展：未连接';
        badge.className = 'fy-badge fy-badge-red';
        badge.textContent = '未连接';
      }
      meta.textContent = `固定扩展 ID：${st.extensionId} · 本地目录：${st.extensionDir} · Native Messaging：${st.nmRegistered ? '已自动注册' : '待注册'}`;
    } catch (e) {
      // ignore if outside host
    }
  }

  document.getElementById('btn-refresh-ext')?.addEventListener('click', async () => {
    await refreshExtensionStatus();
    toast('info', '已刷新扩展连接状态');
  });

  document.getElementById('btn-open-ext-dir')?.addEventListener('click', async () => {
    try {
      await invoke('open_extension_dir');
    } catch (e) {
      toast('error', `打开目录失败: ${e}`);
    }
  });

  document.getElementById('btn-copy-edge-url')?.addEventListener('click', async () => {
    try {
      await invoke('copy_text_main', { text: 'edge://extensions' });
      toast('success', '已复制 edge://extensions，请粘贴到 Edge 地址栏打开');
    } catch (e) {
      toast('error', `复制失败: ${e}`);
    }
  });

  document.getElementById('btn-copy-chrome-url')?.addEventListener('click', async () => {
    try {
      await invoke('copy_text_main', { text: 'chrome://extensions' });
      toast('success', '已复制 chrome://extensions，请粘贴到 Chrome 地址栏打开');
    } catch (e) {
      toast('error', `复制失败: ${e}`);
    }
  });

  function riskBadge(risk) {
    const span = document.createElement('span');
    if (risk === 'red') {
      span.className = 'fy-badge fy-badge-red';
      span.textContent = '红灯 · 高敏';
    } else if (risk === 'yellow') {
      span.className = 'fy-badge fy-badge-yellow';
      span.textContent = '黄灯 · 可选';
    } else {
      span.className = 'fy-badge fy-badge-green';
      span.textContent = '绿灯 · 基础';
    }
    return span;
  }

  async function refreshTools() {
    const container = document.getElementById('tools-list');
    try {
      const tools = await invoke('list_tools');
      clearEl(container);
      if (!tools.length) {
        container.appendChild(makeEmptyCard('暂未安装工具。点击右上角“导入工具包（.fyt）”开始使用。'));
        return;
      }
      tools.forEach((t) => {
        const card = document.createElement('div');
        card.className = 'fy-card';
        const top = document.createElement('div');
        top.className = 'fy-space-between';

        const left = document.createElement('div');
        const h = document.createElement('div');
        h.className = 'fy-row';
        const title = document.createElement('strong');
        title.textContent = t.name;
        const ver = document.createElement('span');
        ver.className = 'fy-muted fy-mono';
        ver.textContent = `v${t.version}`;
        const trust = document.createElement('span');
        trust.className = t.trustLevel === 'teamTrusted' ? 'fy-badge fy-badge-green' : 'fy-badge fy-badge-yellow';
        trust.textContent = t.trustLevel === 'teamTrusted' ? '团队受信任' : '未验证来源';
        h.append(title, ver, trust);

        const desc = document.createElement('p');
        desc.className = 'fy-muted';
        desc.style.margin = '4px 0 0';
        desc.textContent = `${t.description || ''} · 作者：${t.author} · 已授权限 ${t.grantedPermissions.length} 项`;
        left.append(h, desc);

        const right = document.createElement('div');
        right.className = 'fy-row';
        const btnOpen = document.createElement('button');
        btnOpen.className = 'fy-btn fy-btn-primary fy-btn-sm';
        btnOpen.type = 'button';
        btnOpen.textContent = '打开运行';
        btnOpen.onclick = async () => {
          try {
            await invoke('launch_tool', { toolId: t.id });
          } catch (e) {
            toast('error', `启动失败: ${e}`);
          }
        };
        const btnDel = document.createElement('button');
        btnDel.className = 'fy-btn fy-btn-sm';
        btnDel.type = 'button';
        btnDel.textContent = '卸载';
        btnDel.onclick = async () => {
          try {
            await invoke('uninstall_tool', { toolId: t.id });
            toast('info', `已卸载 ${t.name}`);
            refreshTools();
          } catch (e) {
            toast('error', `卸载失败: ${e}`);
          }
        };
        right.append(btnOpen, btnDel);
        top.append(left, right);
        card.appendChild(top);

        const hotkeys = (t.triggers || []).filter((tr) => tr.type === 'hotkey');
        if (hotkeys.length) {
          const trigBox = document.createElement('div');
          trigBox.style.marginTop = '10px';
          trigBox.style.paddingTop = '8px';
          trigBox.style.borderTop = '1px solid var(--fy-border)';
          const enabledSet = new Set(t.enabledTriggers || []);
          hotkeys.forEach((tr) => {
            const row = document.createElement('div');
            row.className = 'fy-space-between';
            row.style.marginTop = '4px';
            const label = document.createElement('span');
            label.className = 'fy-muted fy-mono';
            label.textContent = `后台快捷键：${tr.keys || '(未指定)'} → ${tr.handler}`;
            const toggleWrap = document.createElement('label');
            toggleWrap.className = 'fy-row';
            const cb = document.createElement('input');
            cb.type = 'checkbox';
            cb.checked = enabledSet.has(tr.handler);
            cb.onchange = async () => {
              try {
                await invoke('toggle_tool_trigger', {
                  toolId: t.id,
                  handler: tr.handler,
                  enabled: cb.checked,
                });
                toast('success', cb.checked ? `已启用快捷键 ${tr.keys}` : `已关闭快捷键 ${tr.keys}`);
              } catch (e) {
                cb.checked = !cb.checked;
                toast('error', `更新快捷键状态失败: ${e}`);
              }
            };
            const txt = document.createElement('span');
            txt.className = 'fy-muted';
            txt.textContent = '启用';
            toggleWrap.append(cb, txt);
            row.append(label, toggleWrap);
            trigBox.appendChild(row);
          });
          card.appendChild(trigBox);
        }

        container.appendChild(card);
      });
    } catch (e) {
      toast('error', `加载工具列表失败: ${e}`);
    }
  }

  function openInstallModal(preview) {
    clearEl(modalRoot);
    const backdrop = document.createElement('div');
    backdrop.className = 'fy-modal-backdrop';
    const modal = document.createElement('div');
    modal.className = 'fy-modal';

    const h = document.createElement('h3');
    h.className = 'fy-card-title';
    h.textContent = preview.upgradeKind === 'fresh'
      ? `导入新工具：${preview.name} (v${preview.version})`
      : `更新工具：${preview.name} (v${preview.existingVersion} → v${preview.version})`;

    // Safe DOM construction (no innerHTML with untrusted bundle metadata)
    const meta = document.createElement('p');
    meta.className = 'fy-muted';
    const authorText = document.createTextNode(`作者：${preview.author} · 信任状态：`);
    const trustStrong = document.createElement('strong');
    trustStrong.textContent = preview.trustLevel === 'teamTrusted' ? '团队受信任作者' : '未加入团队信任库';
    const br = document.createElement('br');
    const fpLabel = document.createTextNode('公钥指纹：');
    const fpSpan = document.createElement('span');
    fpSpan.className = 'fy-mono';
    fpSpan.textContent = preview.fingerprint;
    meta.append(authorText, trustStrong, br, fpLabel, fpSpan);

    modal.append(h, meta);

    if (preview.upgradeKind === 'downgrade') {
      const warn = document.createElement('div');
      warn.className = 'fy-error-box';
      warn.textContent = `注意：当前包版本（v${preview.version}）低于已安装版本（v${preview.existingVersion}），请确认是否为预期降级。`;
      modal.appendChild(warn);
    }

    const isTrusted = preview.trustLevel === 'teamTrusted';
    const hasRedBlocked = !isTrusted && preview.permissions.some((p) => p.risk === 'red');
    if (hasRedBlocked) {
      const warn = document.createElement('div');
      warn.className = 'fy-error-box';
      warn.textContent = '安全拦截：未受信任来源的工具申请了红灯高敏权限。请先在“团队信任库”导入作者公钥后再安装。';
      modal.appendChild(warn);
    }

    const permTitle = document.createElement('h4');
    permTitle.style.margin = '12px 0 8px';
    permTitle.textContent = '权限清单（绿灯自动生效，黄灯可按需开关，红灯需团队信任）：';
    modal.appendChild(permTitle);

    const checkboxes = new Map();
    const list = document.createElement('div');
    preview.permissions.forEach((p) => {
      const row = document.createElement('div');
      row.className = 'fy-space-between';
      row.style.padding = '6px 0';
      row.style.borderBottom = '1px solid var(--fy-border)';

      const left = document.createElement('div');
      left.className = 'fy-row';
      left.appendChild(riskBadge(p.risk));
      const code = document.createElement('span');
      code.className = 'fy-mono';
      code.textContent = p.permission;
      left.appendChild(code);
      if (p.isNew) {
        const tag = document.createElement('span');
        tag.className = 'fy-badge fy-badge-red';
        tag.textContent = '本次新增';
        left.appendChild(tag);
      }

      const right = document.createElement('label');
      right.className = 'fy-row';
      const cb = document.createElement('input');
      cb.type = 'checkbox';
      if (p.risk === 'green') {
        cb.checked = true;
        cb.disabled = true;
      } else if (p.risk === 'yellow') {
        cb.checked = true;
        cb.disabled = false;
      } else {
        cb.checked = isTrusted;
        cb.disabled = true;
      }
      checkboxes.set(p.permission, cb);
      right.appendChild(cb);
      row.append(left, right);
      list.appendChild(row);
    });
    modal.appendChild(list);

    const actions = document.createElement('div');
    actions.className = 'fy-row';
    actions.style.justifyContent = 'flex-end';
    actions.style.marginTop = '16px';

    const btnCancel = document.createElement('button');
    btnCancel.className = 'fy-btn';
    btnCancel.type = 'button';
    btnCancel.textContent = '取消';
    btnCancel.onclick = () => clearEl(modalRoot);

    const btnInstall = document.createElement('button');
    btnInstall.className = 'fy-btn fy-btn-primary';
    btnInstall.type = 'button';
    btnInstall.textContent = '确认安装';
    btnInstall.disabled = hasRedBlocked;
    btnInstall.onclick = async () => {
      const approved = [];
      checkboxes.forEach((cb, perm) => {
        if (cb.checked) approved.push(perm);
      });
      btnInstall.disabled = true;
      try {
        await invoke('install_bundle', {
          fytPath: preview.fytPath,
          approvedPermissions: approved,
        });
        clearEl(modalRoot);
        toast('success', `已安装 ${preview.name} (v${preview.version})`);
        refreshTools();
      } catch (e) {
        btnInstall.disabled = false;
        toast('error', `安装失败: ${e}`);
      }
    };

    actions.append(btnCancel, btnInstall);
    modal.appendChild(actions);
    backdrop.appendChild(modal);
    modalRoot.appendChild(backdrop);
  }

  document.getElementById('btn-import-fyt').addEventListener('click', async () => {
    try {
      const fytPath = await invoke('pick_fyt_file');
      if (!fytPath) return;
      const preview = await invoke('inspect_bundle', { fytPath });
      openInstallModal(preview);
    } catch (e) {
      toast('error', `验签或解析失败: ${e}`);
    }
  });

  async function refreshTrust() {
    const container = document.getElementById('trust-list');
    try {
      const keys = await invoke('list_team_trust');
      clearEl(container);
      if (!keys.length) {
        container.appendChild(makeEmptyCard('尚未导入任何团队信任公钥。'));
        return;
      }
      const card = document.createElement('div');
      card.className = 'fy-card fy-table-wrap';
      const table = document.createElement('table');
      table.className = 'fy-table';
      const thead = document.createElement('thead');
      const headTr = document.createElement('tr');
      ['作者 / 标签', '公钥指纹'].forEach((label) => {
        const th = document.createElement('th');
        th.textContent = label;
        headTr.appendChild(th);
      });
      thead.appendChild(headTr);
      const tbody = document.createElement('tbody');
      keys.forEach((k) => {
        const tr = document.createElement('tr');
        const td1 = document.createElement('td');
        td1.textContent = k.author || '';
        const td2 = document.createElement('td');
        td2.className = 'fy-mono';
        td2.textContent = k.fingerprint || '';
        tr.append(td1, td2);
        tbody.appendChild(tr);
      });
      table.append(thead, tbody);
      card.appendChild(table);
      container.appendChild(card);
    } catch (e) {
      toast('error', `加载信任库失败: ${e}`);
    }
  }

  document.getElementById('btn-import-trust').addEventListener('click', async () => {
    try {
      const filePath = await invoke('pick_trust_file');
      if (!filePath) return;
      const count = await invoke('import_team_trust', { filePath });
      toast('success', `已导入 ${count} 条团队信任公钥`);
      refreshTrust();
    } catch (e) {
      toast('error', `导入失败: ${e}`);
    }
  });

  async function refreshSecrets() {
    const container = document.getElementById('secrets-list');
    try {
      const items = await invoke('list_secrets');
      clearEl(container);
      if (!items.length) {
        container.appendChild(makeEmptyCard('暂无已保存凭证。'));
        return;
      }
      const card = document.createElement('div');
      card.className = 'fy-card fy-table-wrap';
      const table = document.createElement('table');
      table.className = 'fy-table';
      const thead = document.createElement('thead');
      const headTr = document.createElement('tr');
      ['别名', '绑定域名模式', '操作'].forEach((label) => {
        const th = document.createElement('th');
        th.textContent = label;
        headTr.appendChild(th);
      });
      thead.appendChild(headTr);
      const tbody = document.createElement('tbody');
      items.forEach((item) => {
        const tr = document.createElement('tr');
        const td1 = document.createElement('td');
        td1.className = 'fy-mono';
        td1.textContent = item.alias;
        const td2 = document.createElement('td');
        td2.className = 'fy-mono';
        td2.textContent = item.urlPattern;
        const td3 = document.createElement('td');
        const btn = document.createElement('button');
        btn.className = 'fy-btn fy-btn-sm';
        btn.type = 'button';
        btn.textContent = '删除';
        btn.onclick = async () => {
          try {
            await invoke('delete_secret', { alias: item.alias });
            toast('info', `已删除凭证 ${item.alias}`);
            refreshSecrets();
          } catch (e) {
            toast('error', `删除失败: ${e}`);
          }
        };
        td3.appendChild(btn);
        tr.append(td1, td2, td3);
        tbody.appendChild(tr);
      });
      table.append(thead, tbody);
      card.appendChild(table);
      container.appendChild(card);
    } catch (e) {
      toast('error', `加载凭证列表失败: ${e}`);
    }
  }

  document.getElementById('btn-save-secret').addEventListener('click', async () => {
    const alias = document.getElementById('secret-alias').value.trim();
    const urlPattern = document.getElementById('secret-pattern').value.trim();
    const value = document.getElementById('secret-value').value;
    if (!alias || !urlPattern || !value) {
      toast('warning', '请完整填写别名、绑定域名模式和凭证内容');
      return;
    }
    try {
      await invoke('save_secret', { alias, value, urlPattern });
      document.getElementById('secret-value').value = '';
      toast('success', `凭证 ${alias} 已加密保存到系统钥匙串`);
      refreshSecrets();
    } catch (e) {
      toast('error', `保存凭证失败: ${e}`);
    }
  });

  async function refreshSettings() {
    try {
      const ai = await invoke('get_ai_config');
      document.getElementById('ai-endpoint').value = ai.endpoint || '';
      document.getElementById('ai-chat-model').value = ai.chatModel || '';
      document.getElementById('ai-vision-model').value = ai.visionModel || '';
      document.getElementById('ai-secret-alias').value = ai.secretAlias || '';
    } catch (e) {
      // ignore
    }
    try {
      const u = await invoke('get_host_update_config');
      const teamText = u.teamName ? `团队：${u.teamName} · ` : '';
      const epText = u.updateEndpoint || '默认 GitHub Releases';
      document.getElementById('update-config-meta').textContent =
        `${teamText}当前版本 v${u.currentVersion} · 更新源：${epText}`;
    } catch (e) {
      // ignore
    }
  }

  document.getElementById('btn-save-ai')?.addEventListener('click', async () => {
    const config = {
      endpoint: document.getElementById('ai-endpoint').value.trim(),
      chatModel: document.getElementById('ai-chat-model').value.trim(),
      visionModel: document.getElementById('ai-vision-model').value.trim(),
      secretAlias: document.getElementById('ai-secret-alias').value.trim(),
    };
    try {
      await invoke('save_ai_config_cmd', { config });
      toast('success', '已保存宿主 AI 代理配置');
    } catch (e) {
      toast('error', `保存失败: ${e}`);
    }
  });

  document.getElementById('btn-export-skill')?.addEventListener('click', async () => {
    const statusEl = document.getElementById('skill-export-status');
    try {
      const targetDir = await invoke('pick_skill_export_dir');
      if (!targetDir) return;
      const res = await invoke('export_official_skill_cmd', { targetDir });
      if (statusEl) {
        statusEl.textContent = `已导出 ${res.fileCount} 个官方 Skill 文件至：${res.exportedDir}`;
      }
      toast('success', `已导出官方 AI Skill（共 ${res.fileCount} 个文件）`);
    } catch (e) {
      if (statusEl) statusEl.textContent = `导出失败: ${e}`;
      toast('error', `导出官方 AI Skill 失败: ${e}`);
    }
  });

  document.getElementById('btn-import-team-config')?.addEventListener('click', async () => {
    try {
      const filePath = await invoke('pick_team_config_file');
      if (!filePath) return;
      const res = await invoke('import_team_config', { filePath });
      toast('success', `已导入团队配置（信任公钥 ${res.importedKeys} 条）`);
      refreshSettings();
      refreshTrust();
    } catch (e) {
      toast('error', `导入团队配置失败: ${e}`);
    }
  });

  document.getElementById('btn-check-update')?.addEventListener('click', async () => {
    const statusEl = document.getElementById('update-check-status');
    const installBtn = document.getElementById('btn-install-update');
    if (installBtn) installBtn.style.display = 'none';
    statusEl.textContent = '正在检查更新...';
    try {
      const res = await invoke('check_host_update');
      statusEl.textContent = `${res.message}（来源：${res.endpointUsed}）`;
      if (res.available) {
        if (installBtn) {
          installBtn.style.display = 'inline-flex';
          installBtn.disabled = false;
          installBtn.textContent = res.latestVersion
            ? `立即下载并安装 v${res.latestVersion}`
            : '立即下载并安装更新';
        }
        toast('info', res.message);
      }
    } catch (e) {
      statusEl.textContent = `检查更新失败: ${e}`;
      toast('error', `检查更新失败: ${e}`);
    }
  });

  document.getElementById('btn-install-update')?.addEventListener('click', async () => {
    const statusEl = document.getElementById('update-check-status');
    const installBtn = document.getElementById('btn-install-update');
    if (installBtn) {
      installBtn.disabled = true;
      installBtn.textContent = '正在下载并安装...';
    }
    statusEl.textContent = '正在下载并校验更新签名，请稍候...';
    try {
      const msg = await invoke('install_host_update');
      statusEl.textContent = msg || '更新已安装，请重启肥鱼台完成切换。';
      toast('success', statusEl.textContent);
    } catch (e) {
      statusEl.textContent = `安装更新失败: ${e}`;
      toast('error', `安装更新失败: ${e}`);
      if (installBtn) {
        installBtn.disabled = false;
        installBtn.textContent = '立即下载并安装更新';
      }
    }
  });

  async function init() {
    try {
      const info = await invoke('host_info');
      document.getElementById('host-meta').textContent =
        `宿主 v${info.hostVersion} · 契约 API v${info.apiVersion} · ${info.os}/${info.arch}`;
    } catch (e) {
      document.getElementById('host-meta').textContent = '宿主状态未知（请通过肥鱼台桌面端运行）';
    }
    refreshTools();
    refreshExtensionStatus();
    setInterval(refreshExtensionStatus, 5000);
  }

  init();
})();
