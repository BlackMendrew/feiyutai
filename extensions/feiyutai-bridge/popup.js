(() => {
  const dot = document.getElementById('status-dot');
  const statusText = document.getElementById('status-text');
  const metaText = document.getElementById('meta-text');

  function render(res) {
    if (res?.connected) {
      dot.classList.add('ok');
      statusText.textContent = '已连接肥鱼台宿主';
    } else {
      dot.classList.remove('ok');
      statusText.textContent = '未连接到宿主（请先启动肥鱼台）';
    }
    metaText.textContent = `版本 v${res?.version || '?'} · ID: ${res?.id || ''}`;
  }

  chrome.runtime.sendMessage({ type: 'popup_status' }, render);
  document.getElementById('btn-reconnect').addEventListener('click', () => {
    chrome.runtime.sendMessage({ type: 'popup_reconnect' }, render);
  });
})();
