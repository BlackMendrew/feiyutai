const NM_HOST_NAME = 'com.feiyutai.host';
const EXT_VERSION = chrome.runtime.getManifest().version;
const RECONNECT_ALARM = 'feiyutai-reconnect-check';

let port = null;
let connected = false;
let reconnectTimer = null;
let activeRecordingTabId = null;

/**
 * Strict URL pattern matching synchronized with Host's `browser_pattern_allowed`:
 * - Exact scheme, host (case-insensitive), and port
 * - Path boundary enforced for trailing `*` (prevents `/app*` or `/app/*` from matching `/apple`)
 */
function matchUrlPattern(urlStr, pattern) {
  if (!urlStr || !pattern) return false;
  try {
    const isWildcard = pattern.endsWith('*');
    const base = isWildcard ? pattern.slice(0, -1) : pattern;
    if (base.includes('*')) return false;

    const u = new URL(urlStr);
    const p = new URL(base);
    if (u.protocol !== p.protocol) return false;
    if (u.hostname.toLowerCase() !== p.hostname.toLowerCase()) return false;
    if (u.port !== p.port) return false;
    if (u.username || u.password || p.username || p.password) return false;

    if (isWildcard) {
      if (p.pathname.endsWith('/')) {
        return u.pathname.startsWith(p.pathname);
      }
      return u.pathname === p.pathname || u.pathname.startsWith(`${p.pathname}/`);
    }
    return u.pathname === p.pathname && u.search === p.search;
  } catch {
    return false;
  }
}

async function findMatchingTab(urlPattern) {
  const tabs = await chrome.tabs.query({});
  const matched = tabs.filter((t) => t.id != null && matchUrlPattern(t.url || '', urlPattern));
  if (!matched.length) return null;
  const active = matched.find((t) => t.active);
  return active || matched[0];
}

async function ensureContentScript(tabId) {
  await chrome.scripting.executeScript({
    target: { tabId },
    files: ['content.js'],
  });
}

async function sendTabMessage(tabId, payload) {
  await ensureContentScript(tabId);
  return await chrome.tabs.sendMessage(tabId, payload);
}

async function clearAllBanners() {
  const tabs = await chrome.tabs.query({});
  await Promise.all(
    tabs.map(async (t) => {
      if (t.id == null || !/^https?:\/\//.test(t.url || '')) return;
      try {
        await chrome.tabs.sendMessage(t.id, { action: 'clearBanner' });
      } catch {
        // Tab may not have content script injected; ignore
      }
    }),
  );
}

function sendToHost(msg) {
  if (port) {
    try {
      port.postMessage(msg);
    } catch {
      connected = false;
    }
  }
}

async function handleHostRequest(msg) {
  const { requestId, action, params } = msg;

  if (action === 'hello_ack') {
    connected = true;
    const expected = params?.expectedExtensionVersion;
    if (expected && expected !== EXT_VERSION) {
      // Guard against infinite reload loops: at most one auto-reload per target version per session
      try {
        const stored = await chrome.storage.session.get('reloadedForVersion');
        if (stored?.reloadedForVersion !== expected) {
          await chrome.storage.session.set({ reloadedForVersion: expected });
          chrome.runtime.reload();
        }
      } catch {
        // Ignore session storage unavailability
      }
    }
    return;
  }

  if (action === 'ping') {
    sendToHost({
      requestId,
      ok: true,
      data: { extensionVersion: EXT_VERSION, connected: true },
    });
    return;
  }

  if (action === 'browser.cancel') {
    if (activeRecordingTabId != null) {
      try {
        await chrome.tabs.sendMessage(activeRecordingTabId, { action: 'recordStop' });
      } catch {}
      activeRecordingTabId = null;
    }
    await clearAllBanners();
    sendToHost({ requestId, ok: true, data: { cancelled: true } });
    return;
  }

  if (action === 'browser.recordStop') {
    const tabId = activeRecordingTabId;
    activeRecordingTabId = null;
    if (tabId == null) {
      sendToHost({
        requestId,
        ok: false,
        error: {
          code: 'BROWSER_TAB_NOT_FOUND',
          message: 'No active recording tab in this browser',
          hint: '确认录制已在此浏览器中启动。',
        },
      });
      return;
    }
    try {
      const resp = await chrome.tabs.sendMessage(tabId, { action: 'recordStop' });
      sendToHost({ requestId, ok: true, data: resp?.data || { steps: [] } });
    } catch (e) {
      sendToHost({
        requestId,
        ok: false,
        error: {
          code: 'HOST_INTERNAL_ERROR',
          message: String(e?.message || e),
          hint: '确认目标标签页仍处于打开状态。',
        },
      });
    }
    return;
  }

  const urlPattern = params?.urlPattern;
  if (!urlPattern) {
    sendToHost({
      requestId,
      ok: false,
      error: {
        code: 'INVALID_ARGUMENT',
        message: `Action '${action}' requires 'urlPattern'`,
        hint: 'Pass { urlPattern } matching the target open browser tab.',
      },
    });
    return;
  }

  const tab = await findMatchingTab(urlPattern);
  if (!tab) {
    sendToHost({
      requestId,
      ok: false,
      error: {
        code: 'BROWSER_TAB_NOT_FOUND',
        message: `No open browser tab matches urlPattern '${urlPattern}'`,
        hint: '请确认目标网页已在 Edge/Chrome 中打开，并检查 urlPattern 通配符是否正确。',
        fixCommand: `fyt inspect ${urlPattern}`,
      },
    });
    return;
  }

  try {
    if (action === 'browser.recordStart') {
      activeRecordingTabId = tab.id;
      const resp = await sendTabMessage(tab.id, { action: 'recordStart' });
      sendToHost({ requestId, ok: true, data: resp?.data || { recording: true, url: tab.url } });
      return;
    }

    const resp = await sendTabMessage(tab.id, { action, params });
    if (resp && resp.ok) {
      sendToHost({ requestId, ok: true, data: resp.data });
    } else {
      sendToHost({
        requestId,
        ok: false,
        error: resp?.error || {
          code: 'HOST_INTERNAL_ERROR',
          message: 'Content script returned empty response',
          hint: 'Refresh the target webpage and retry.',
        },
      });
    }
  } catch (e) {
    sendToHost({
      requestId,
      ok: false,
      error: {
        code: 'HOST_INTERNAL_ERROR',
        message: String(e?.message || e),
        hint: '请刷新目标网页后重试，或确认页面非浏览器受限内置页（edge:// / chrome://）。',
      },
    });
  }
}

function ensureReconnectAlarm() {
  try {
    chrome.alarms.create(RECONNECT_ALARM, { periodInMinutes: 0.5 });
  } catch {
    // Fallback for older browsers that require >= 1 min
    try {
      chrome.alarms.create(RECONNECT_ALARM, { periodInMinutes: 1 });
    } catch {}
  }
}

function connectNative() {
  if (reconnectTimer) {
    clearTimeout(reconnectTimer);
    reconnectTimer = null;
  }
  if (port) return;
  try {
    port = chrome.runtime.connectNative(NM_HOST_NAME);
    connected = true;
    port.onMessage.addListener((msg) => {
      handleHostRequest(msg);
    });
    port.onDisconnect.addListener(() => {
      connected = false;
      port = null;
      ensureReconnectAlarm();
      reconnectTimer = setTimeout(connectNative, 3000);
    });
    sendToHost({
      type: 'hello',
      extensionVersion: EXT_VERSION,
    });
  } catch {
    connected = false;
    port = null;
    ensureReconnectAlarm();
    reconnectTimer = setTimeout(connectNative, 5000);
  }
}

chrome.alarms.onAlarm.addListener((alarm) => {
  if (alarm.name === RECONNECT_ALARM && !port) {
    connectNative();
  }
});

chrome.runtime.onStartup.addListener(() => {
  ensureReconnectAlarm();
  if (!port) connectNative();
});

chrome.runtime.onInstalled.addListener(() => {
  ensureReconnectAlarm();
  if (!port) connectNative();
});

chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  if (msg?.type === 'popup_status') {
    sendResponse({ connected, version: EXT_VERSION, id: chrome.runtime.id });
    return false;
  }
  if (msg?.type === 'popup_reconnect') {
    if (port) {
      try { port.disconnect(); } catch {}
      port = null;
    }
    connectNative();
    sendResponse({ connected, version: EXT_VERSION, id: chrome.runtime.id });
    return false;
  }
  return false;
});

ensureReconnectAlarm();
connectNative();
