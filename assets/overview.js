(() => {
  const overview = document.querySelector('[data-overview-ticket]');
  if (!overview || typeof ReadableStream === 'undefined') return;
  const button = overview.querySelector('[data-overview-request]');
  const status = overview.querySelector('[data-overview-status]');
  const draft = overview.querySelector('.overview-draft');
  button.addEventListener('click', async () => {
    button.disabled = true;
    status.textContent = 'Waiting for the model…';
    const controller = new AbortController();
    try {
      const response = await fetch('/api/overview', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ ticket: overview.dataset.overviewTicket }),
        mode: 'same-origin',
        redirect: 'error',
        signal: controller.signal,
      });
      if (response.ok && response.body) {
        const reader = response.body.getReader();
        const decoder = new TextDecoder();
        let pending = '';
        while (true) {
          const { value, done } = await reader.read();
          if (done) break;
          const lines = (pending + decoder.decode(value, { stream: true })).split('\n');
          pending = lines.pop();
          for (const line of lines) {
            const update = JSON.parse(line);
            if (typeof update.html === 'string') {
              overview.innerHTML = update.html;
              return;
            }
            if (typeof update.draft === 'string') {
              if (draft.hidden) {
                button.hidden = true;
                status.textContent = 'Draft · citations pending';
                draft.hidden = false;
              }
              draft.textContent = update.draft;
            }
          }
        }
      }
    } catch {
      // Search results stay usable when the overview is unavailable.
    } finally {
      controller.abort();
    }
    draft.remove();
    button.hidden = true;
    status.textContent = 'AI Overview is unavailable for this search.';
  }, { once: true });
  overview.hidden = false;
})();
