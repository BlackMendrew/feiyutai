(() => {
  const invoke = window.__TAURI__?.core?.invoke;
  document.getElementById('btn-kill').addEventListener('click', async () => {
    if (invoke) {
      try {
        await invoke('trigger_kill_switch');
      } catch {}
    }
  });
})();
