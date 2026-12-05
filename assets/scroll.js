(() => {
  const section = document.querySelector('[data-search-results]');
  const list = section?.querySelector('[data-result-list]');
  const form = section?.querySelector('[data-more-form]');
  const next = form?.querySelector('[data-next-page]');
  const status = section?.querySelector('[data-scroll-status]');
  const sentinel = section?.querySelector('[data-scroll-sentinel]');
  if (!list || !form || !next || !status || !sentinel || !('IntersectionObserver' in window) ||
      !('DOMParser' in window) || !('fetch' in window) || !('URLSearchParams' in window)) return;

  const keys = new Set(Array.from(list.querySelectorAll('.result[data-result-key]'), (item) => item.dataset.resultKey));
  const allowedTags = new Set(['LI', 'P', 'A', 'IMG', 'H2', 'SPAN', 'UL']);
  const allowedAttributes = new Set(['class', 'role', 'aria-label', 'aria-hidden', 'title', 'alt', 'width', 'height', 'loading', 'decoding', 'tabindex']);
  const copyNode = (node) => {
    if (node.nodeType === Node.TEXT_NODE) return document.createTextNode(node.textContent);
    if (node.nodeType !== Node.ELEMENT_NODE || !allowedTags.has(node.tagName)) return null;
    const copy = document.createElement(node.tagName.toLowerCase());
    for (const attribute of node.attributes) {
      if (allowedAttributes.has(attribute.name)) copy.setAttribute(attribute.name, attribute.value);
    }
    if (node.tagName === 'A') {
      try {
        const url = new URL(node.getAttribute('href'));
        if (url.protocol === 'http:' || url.protocol === 'https:') {
          copy.href = url.href;
          copy.rel = 'noreferrer';
        }
      } catch { /* Invalid links remain inert. */ }
    }
    if (node.tagName === 'IMG' && /^data:image\/(?:png|jpeg|gif|webp|x-icon);base64,[a-z0-9+/=]+$/i.test(node.getAttribute('src') || '')) {
      copy.src = node.getAttribute('src');
    }
    for (const child of node.childNodes) {
      const copied = copyNode(child);
      if (copied) copy.appendChild(copied);
    }
    return copy;
  };

  let busy = false;
  let stopped = false;
  let note;
  const observer = new IntersectionObserver((entries) => {
    if (entries.some((entry) => entry.isIntersecting)) load();
  }, { rootMargin: '180px' });

  const stop = (message) => {
    stopped = true;
    observer.disconnect();
    status.textContent = message;
  };
  const load = async () => {
    if (busy || stopped) return;
    busy = true;
    observer.disconnect();
    status.textContent = 'Loading more results.';
    try {
      const page = Number(next.value);
      if (!Number.isSafeInteger(page) || page < 1) throw new Error('Invalid page');
      const body = new URLSearchParams(new FormData(form));
      body.set('page', String(page));
      const response = await fetch('/search', { method: 'POST', body, mode: 'same-origin', redirect: 'error' });
      if (!response.ok && response.status !== 502) throw new Error('Search failed');
      const parsed = new DOMParser().parseFromString(await response.text(), 'text/html');
      const results = parsed.querySelector('[data-search-results]');
      if (!results) throw new Error('Invalid response');
      const returnedList = results.querySelector('[data-result-list]');
      const returnedNext = results.querySelector('[data-more-form] [data-next-page]');
      const returnedPage = Number(returnedNext?.value);
      if (returnedNext && (!Number.isSafeInteger(returnedPage) || returnedPage !== page + 1)) throw new Error('Invalid next page');
      const issues = results.querySelector('.provider-notes');
      if (!response.ok && (!issues || returnedNext)) throw new Error('Invalid failure response');
      if (issues) {
        if (!note) {
          note = document.createElement('p');
          note.className = 'provider-notes';
          status.parentElement.before(note);
        }
        note.textContent = `Page ${page} source issues: ${Array.from(issues.querySelectorAll('li'), (item) => item.textContent.trim()).join('; ')}`;
      }
      const items = returnedList ? Array.from(returnedList.querySelectorAll(':scope > .result[data-result-key]')) : [];
      const fresh = [];
      for (const item of items) {
        const key = item.dataset.resultKey;
        if (!key || keys.has(key)) continue;
        const copy = copyNode(item);
        if (!copy) continue;
        keys.add(key);
        copy.dataset.resultKey = key;
        fresh.push(copy);
      }
      for (const item of fresh) list.appendChild(item);
      const total = section.querySelector('[data-result-count]');
      if (fresh.length && total) total.textContent = `${keys.size} results`;
      if (returnedNext) {
        next.value = returnedNext.value;
        status.textContent = '';
      } else {
        stop(response.ok ? 'No more results.' : 'No sources returned more results.');
      }
    } catch {
      form.hidden = false;
      stop('Could not load more results.');
    } finally {
      busy = false;
      if (!stopped) observer.observe(sentinel);
    }
  };
  form.hidden = true;
  observer.observe(sentinel);
})();
