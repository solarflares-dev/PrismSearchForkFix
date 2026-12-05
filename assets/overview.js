(() => {
  const card = document.querySelector('[data-ai-overview][data-overview-query]');
  if (!card || !('fetch' in window) || !('URL' in window) || !('JSON' in window)) return;
  const button = card.querySelector('[data-overview-request]');
  const status = card.querySelector('[data-overview-status]');
  const list = document.querySelector('[data-result-list]');
  if (!button || !status || !list) return;

  const clean = (text, limit) => (text || '').replace(/\s+/g, ' ').trim().slice(0, limit);
  const sources = [];
  const hosts = new Set();
  for (const item of list.querySelectorAll(':scope > .result')) {
    const link = item.querySelector('h2 a[href]');
    const snippet = item.querySelector('.snippet');
    if (!link || !snippet) continue;
    const excerpt = clean(snippet.textContent, 280);
    if (!excerpt) continue;
    let url;
    try { url = new URL(link.getAttribute('href')); } catch { continue; }
    if (url.protocol !== 'http:' && url.protocol !== 'https:') continue;
    const host = url.hostname.replace(/^www\./, '');
    if (!host || !host.includes('.') || hosts.has(host)) continue;
    const tld = host.slice(host.lastIndexOf('.') + 1);
    if (/^\d+$/.test(tld) || ['onion', 'i2p', 'local', 'internal', 'invalid', 'test', 'example', 'localhost', 'lan'].includes(tld)) continue;
    hosts.add(host);
    const title = clean(link.getAttribute('aria-label') || link.textContent, 120);
    sources.push({ title, url: url.href.slice(0, 4096), snippet: excerpt });
    if (sources.length === 4) break;
  }
  if (sources.length < 2) {
    status.textContent = 'Not enough result excerpts to generate an overview.';
    button.disabled = true;
    return;
  }

  button.addEventListener('click', async () => {
    button.disabled = true;
    status.textContent = 'Generating AI Overview…';
    try {
      const response = await fetch('/api/overview', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ q: card.dataset.overviewQuery, sources }),
        mode: 'same-origin',
        redirect: 'error',
      });
      if (!response.ok) throw new Error((await response.text()).trim() || 'AI Overview is unavailable.');
      const template = document.createElement('template');
      template.innerHTML = await response.text();
      if (!template.content.querySelector('.ai-overview')) throw new Error('Invalid response.');
      card.replaceWith(template.content);
    } catch (error) {
      status.textContent = error.message || 'AI Overview is unavailable.';
      button.disabled = false;
    }
  });
})();
