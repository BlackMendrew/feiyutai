(() => {
  if (window.__feiyutaiContentLoaded) return;
  window.__feiyutaiContentLoaded = true;

  const BANNER_ID = '__feiyutai_automation_banner__';
  const INTERACTIVE_SELECTOR =
    'input, textarea, select, button, a[href], [role="button"], [role="textbox"], [role="combobox"], [role="checkbox"], [role="radio"], [role="link"], [contenteditable="true"]';

  let recording = false;
  let recordedSteps = [];
  let recordClickHandler = null;
  let recordChangeHandler = null;

  function showBanner(text) {
    let el = document.getElementById(BANNER_ID);
    if (!el) {
      el = document.createElement('div');
      el.id = BANNER_ID;
      Object.assign(el.style, {
        position: 'fixed',
        top: '10px',
        left: '50%',
        transform: 'translateX(-50%)',
        zIndex: '2147483647',
        background: '#d97706',
        color: '#ffffff',
        padding: '8px 18px',
        borderRadius: '999px',
        fontSize: '13px',
        fontWeight: '600',
        fontFamily: '-apple-system, BlinkMacSystemFont, "Segoe UI", "Microsoft YaHei", sans-serif',
        boxShadow: '0 4px 16px rgba(0,0,0,0.25)',
        pointerEvents: 'none',
      });
      document.documentElement.appendChild(el);
    }
    el.textContent = text || '肥鱼台工具正在操作当前页面（按 Ctrl+Alt+. 立即停止）';
  }

  function clearBanner() {
    const el = document.getElementById(BANNER_ID);
    if (el) el.remove();
  }

  function isVisible(el) {
    if (!el || !(el instanceof Element)) return false;
    const style = window.getComputedStyle(el);
    if (style.display === 'none' || style.visibility === 'hidden' || Number(style.opacity) === 0) {
      return false;
    }
    const rect = el.getBoundingClientRect();
    return rect.width > 0 && rect.height > 0;
  }

  function isPasswordField(el) {
    return el.tagName === 'INPUT' && (el.type || '').toLowerCase() === 'password';
  }

  function getAccessibleLabel(el) {
    const ariaLabel = el.getAttribute('aria-label');
    if (ariaLabel && ariaLabel.trim()) return ariaLabel.trim();

    const labelledBy = el.getAttribute('aria-labelledby');
    if (labelledBy) {
      const text = labelledBy
        .split(/\s+/)
        .map((id) => document.getElementById(id)?.textContent?.trim() || '')
        .filter(Boolean)
        .join(' ');
      if (text) return text;
    }

    if (el.id) {
      const lbl = document.querySelector(`label[for="${CSS.escape(el.id)}"]`);
      if (lbl && lbl.textContent?.trim()) return lbl.textContent.trim();
    }

    const parentLabel = el.closest('label');
    if (parentLabel) {
      const clone = parentLabel.cloneNode(true);
      clone.querySelectorAll('input, select, textarea').forEach((n) => n.remove());
      const t = clone.textContent?.trim();
      if (t) return t;
    }

    const placeholder = el.getAttribute('placeholder');
    if (placeholder && placeholder.trim()) return placeholder.trim();

    const title = el.getAttribute('title');
    if (title && title.trim()) return title.trim();

    return '';
  }

  function getElementRole(el) {
    const explicit = el.getAttribute('role');
    if (explicit) return explicit.toLowerCase();
    const tag = el.tagName.toLowerCase();
    if (tag === 'button') return 'button';
    if (tag === 'a') return 'link';
    if (tag === 'select') return 'combobox';
    if (tag === 'textarea') return 'textbox';
    if (tag === 'input') {
      const t = (el.type || 'text').toLowerCase();
      if (t === 'button' || t === 'submit' || t === 'reset') return 'button';
      if (t === 'checkbox') return 'checkbox';
      if (t === 'radio') return 'radio';
      return 'textbox';
    }
    return tag;
  }

  function buildFallbackSelector(el) {
    if (el.id) return `#${CSS.escape(el.id)}`;
    const tag = el.tagName.toLowerCase();
    const name = el.getAttribute('name');
    if (name) return `${tag}[name="${CSS.escape(name)}"]`;
    const parts = [];
    let cur = el;
    while (cur && cur.nodeType === 1 && parts.length < 4) {
      let seg = cur.tagName.toLowerCase();
      const parent = cur.parentElement;
      if (parent) {
        const siblings = Array.from(parent.children).filter((c) => c.tagName === cur.tagName);
        if (siblings.length > 1) {
          seg += `:nth-of-type(${siblings.indexOf(cur) + 1})`;
        }
      }
      parts.unshift(seg);
      cur = parent;
    }
    return parts.join(' > ');
  }

  function describeElement(el) {
    const tag = el.tagName.toLowerCase();
    const role = getElementRole(el);
    const label = getAccessibleLabel(el);
    const rawText = (el.innerText || el.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 80);
    const text = isPasswordField(el) ? '' : rawText;
    const name = el.getAttribute('name') || undefined;
    const placeholder = el.getAttribute('placeholder')?.trim() || undefined;
    const out = {
      tag,
      role,
      selector: buildFallbackSelector(el),
    };
    if (label) out.label = label;
    if (text) out.text = text;
    if (name) out.name = name;
    if (placeholder) out.placeholder = placeholder;
    return out;
  }

  function collectCandidates(limit = 30) {
    const nodes = Array.from(document.querySelectorAll(INTERACTIVE_SELECTOR)).filter(isVisible);
    return nodes.slice(0, limit).map(describeElement);
  }

  function matchSemantic(target) {
    if (!target || typeof target !== 'object') return [];
    const visible = Array.from(document.querySelectorAll(INTERACTIVE_SELECTOR)).filter(isVisible);

    // 1. Semantic matching: label / text / role / placeholder
    const hasSemantic = Boolean(target.label || target.text || target.role || target.placeholder);
    if (hasSemantic) {
      const wantRole = target.role ? String(target.role).toLowerCase() : null;
      const wantLabel = target.label ? String(target.label).trim().toLowerCase() : null;
      const wantText = target.text ? String(target.text).trim().toLowerCase() : null;
      const wantPlaceholder = target.placeholder ? String(target.placeholder).trim().toLowerCase() : null;

      const exactMatches = [];
      const partialMatches = [];

      for (const el of visible) {
        const role = getElementRole(el);
        if (wantRole && role !== wantRole) continue;

        const label = getAccessibleLabel(el).toLowerCase();
        const text = (el.innerText || el.textContent || '').replace(/\s+/g, ' ').trim().toLowerCase();
        const placeholder = (el.getAttribute('placeholder') || '').trim().toLowerCase();

        let exact = true;
        let partial = true;

        if (wantLabel) {
          if (label !== wantLabel) exact = false;
          if (!label.includes(wantLabel)) partial = false;
        }
        if (wantText) {
          if (text !== wantText) exact = false;
          if (!text.includes(wantText)) partial = false;
        }
        if (wantPlaceholder) {
          if (placeholder !== wantPlaceholder) exact = false;
          if (!placeholder.includes(wantPlaceholder)) partial = false;
        }

        if (exact) exactMatches.push(el);
        else if (partial) partialMatches.push(el);
      }

      if (exactMatches.length > 0) return exactMatches;
      if (partialMatches.length > 0) return partialMatches;
    }

    // 2. Fallback CSS selector
    if (target.selector) {
      try {
        return Array.from(document.querySelectorAll(target.selector)).filter(isVisible);
      } catch {
        return [];
      }
    }
    return [];
  }

  function resolveSingleElement(target) {
    const matches = matchSemantic(target);
    if (matches.length === 0) {
      return {
        error: {
          code: 'BROWSER_ELEMENT_NOT_FOUND',
          message: `Could not locate target element: ${JSON.stringify(target)}`,
          hint: '请查看 error.context.candidates 中返回的当前页面可见表单项与按钮列表，优先使用 { label, text, role } 语义定位。',
          fixCommand: `fyt inspect ${location.origin}/*`,
          context: { url: location.href, candidates: collectCandidates(30) },
        },
      };
    }
    if (matches.length > 1) {
      return {
        error: {
          code: 'BROWSER_ELEMENT_AMBIGUOUS',
          message: `Target matched ${matches.length} elements: ${JSON.stringify(target)}`,
          hint: '请结合 error.context.candidates 补充更精确的 role、label 或兜底 selector。',
          fixCommand: `fyt inspect ${location.origin}/*`,
          context: {
            url: location.href,
            candidates: matches.slice(0, 15).map(describeElement),
          },
        },
      };
    }
    return { element: matches[0] };
  }

  function setNativeValue(el, value) {
    const strVal = String(value ?? '');
    if (el.tagName === 'INPUT') {
      const proto = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value');
      if (proto && proto.set) proto.set.call(el, strVal);
      else el.value = strVal;
    } else if (el.tagName === 'TEXTAREA') {
      const proto = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value');
      if (proto && proto.set) proto.set.call(el, strVal);
      else el.value = strVal;
    } else if (el.tagName === 'SELECT') {
      el.value = strVal;
    } else if (el.isContentEditable) {
      el.textContent = strVal;
    }
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  }

  async function waitForTarget(target, timeoutMs = 10000) {
    const deadline = Date.now() + Math.max(200, Math.min(timeoutMs, 30000));
    while (Date.now() <= deadline) {
      const matches = matchSemantic(target);
      if (matches.length >= 1) {
        return { found: true, matched: describeElement(matches[0]).selector };
      }
      await new Promise((r) => setTimeout(r, 200));
    }
    return { found: false, matched: '' };
  }

  function startRecording() {
    if (recording) return;
    recording = true;
    recordedSteps = [];
    showBanner('肥鱼台正在录制网页操作（按终端 Enter 或 Ctrl+Alt+. 结束）');

    recordClickHandler = (ev) => {
      const el = ev.target?.closest?.(INTERACTIVE_SELECTOR);
      if (!el || el.id === BANNER_ID) return;
      const tag = el.tagName.toLowerCase();
      if (tag === 'input' && !['button', 'submit', 'checkbox', 'radio'].includes((el.type || '').toLowerCase())) {
        return;
      }
      recordedSteps.push({
        action: 'click',
        url: location.href,
        target: describeElement(el),
      });
    };

    recordChangeHandler = (ev) => {
      const el = ev.target;
      if (!el || !['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName)) return;
      recordedSteps.push({
        action: 'fill',
        url: location.href,
        target: describeElement(el),
        value: isPasswordField(el) ? '***' : String(el.value ?? ''),
      });
    };

    document.addEventListener('click', recordClickHandler, true);
    document.addEventListener('change', recordChangeHandler, true);
  }

  function stopRecording() {
    if (recordClickHandler) document.removeEventListener('click', recordClickHandler, true);
    if (recordChangeHandler) document.removeEventListener('change', recordChangeHandler, true);
    recordClickHandler = null;
    recordChangeHandler = null;
    recording = false;
    clearBanner();
    const steps = recordedSteps.slice();
    recordedSteps = [];
    return steps;
  }

  chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    const { action, params } = msg || {};

    if (action === 'clearBanner') {
      clearBanner();
      sendResponse({ ok: true });
      return false;
    }

    if (action === 'recordStart') {
      startRecording();
      sendResponse({ ok: true, data: { recording: true, url: location.href } });
      return false;
    }

    if (action === 'recordStop') {
      const steps = stopRecording();
      sendResponse({ ok: true, data: { steps } });
      return false;
    }

    if (action === 'browser.snapshot') {
      sendResponse({
        ok: true,
        data: {
          url: location.href,
          title: document.title,
          elements: collectCandidates(60),
        },
      });
      return false;
    }

    if (action === 'browser.waitFor') {
      showBanner();
      waitForTarget(params?.target, params?.timeoutMs)
        .then((data) => {
          clearBanner();
          sendResponse({ ok: true, data });
        })
        .catch((e) => {
          clearBanner();
          sendResponse({
            ok: false,
            error: { code: 'HOST_INTERNAL_ERROR', message: String(e), hint: 'Retry waitFor.' },
          });
        });
      return true; // async response
    }

    if (action === 'browser.fill') {
      showBanner();
      try {
        const res = resolveSingleElement(params?.target);
        if (res.error) {
          sendResponse({ ok: false, error: res.error });
          return false;
        }
        const el = res.element;
        el.focus();
        if (params?.clearFirst !== false) {
          setNativeValue(el, '');
        }
        setNativeValue(el, params?.value ?? '');
        sendResponse({
          ok: true,
          data: {
            matched: describeElement(el).selector,
            value: isPasswordField(el) ? '***' : String(params?.value ?? ''),
          },
        });
      } finally {
        setTimeout(clearBanner, 600);
      }
      return false;
    }

    if (action === 'browser.click') {
      showBanner();
      try {
        const res = resolveSingleElement(params?.target);
        if (res.error) {
          sendResponse({ ok: false, error: res.error });
          return false;
        }
        const el = res.element;
        el.scrollIntoView({ block: 'center', behavior: 'instant' });
        el.click();
        sendResponse({
          ok: true,
          data: { matched: describeElement(el).selector },
        });
      } finally {
        setTimeout(clearBanner, 600);
      }
      return false;
    }

    if (action === 'browser.read') {
      const res = resolveSingleElement(params?.target);
      if (res.error) {
        sendResponse({ ok: false, error: res.error });
        return false;
      }
      const el = res.element;
      const isPwd = isPasswordField(el);
      const rawValue = 'value' in el ? String(el.value ?? '') : undefined;
      sendResponse({
        ok: true,
        data: {
          text: isPwd ? '***' : (el.innerText || el.textContent || '').trim(),
          value: isPwd ? '***' : rawValue,
        },
      });
      return false;
    }

    return false;
  });
})();
