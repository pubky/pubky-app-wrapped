// Injected at document start of every page the harness opens.
(() => {
  // Pubky Ring is not installed: keep the sign-in link the app copies or the deeplink it opens.
  window.__auth = null;
  try {
    Object.defineProperty(navigator.clipboard, 'writeText', { value: (t) => ((window.__auth = t), Promise.resolve()) });
  } catch {}
  try {
    navigation.addEventListener('navigate', (e) => {
      if (e.destination.url.startsWith('pubkyauth://')) {
        e.preventDefault();
        window.__auth = e.destination.url;
      }
    });
  } catch {}

  window.__longTasks = [];
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) window.__longTasks.push([Math.round(e.startTime), Math.round(e.duration)]);
    }).observe({ type: 'longtask', buffered: true });
  } catch {}

  // Every React commit with the path it left, through the hook React calls for DevTools: the route's commit is the
  // first one after a click whose path is no longer /home.
  window.__commits = [];
  window.__REACT_DEVTOOLS_GLOBAL_HOOK__ = {
    supportsFiber: true,
    renderers: new Map(),
    inject() {
      return 1;
    },
    checkDCE() {},
    onScheduleFiberRoot() {},
    onCommitFiberUnmount() {},
    onPostCommitFiberRoot() {},
    onCommitFiberRoot() {
      window.__commits.push([Math.round(performance.now()), location.pathname]);
    },
  };

  // Every 250 ms on /home, the post ids of the cards shown with their content (no skeleton inside); kept on change.
  const F = (window.__feed = { samples: [], firstCard: null });
  const postIdOf = (el) => {
    const k = Object.keys(el).find((x) => x.startsWith('__reactFiber$'));
    let f = k ? el[k] : null;
    for (let i = 0; f && i < 15; i++, f = f.return) {
      const p = f.memoizedProps;
      if (p && typeof p.postId === 'string') return p.postId;
    }
    return '?';
  };
  const shown = (card) =>
    !!card.querySelector('[data-cy="post-text"], img, video') &&
    ![...card.querySelectorAll('[data-slot="skeleton"]')].some((e) => !e.closest('[data-testid="network-tags-arriving"]'));
  let lastKey = '';
  setInterval(() => {
    if (!location.pathname.startsWith('/home')) return;
    const cards = [...document.querySelectorAll('[data-cy="post-card"]')];
    const ids = cards.slice(0, 40).filter(shown).map(postIdOf);
    const t = Math.round(performance.now());
    if (ids.length > 0 && F.firstCard === null) F.firstCard = t;
    // Until the first card: what holds a skeleton in the first three cards (the nearest marked element above it).
    if (F.firstCard === null && cards.length > 0) {
      const holds = cards
        .slice(0, 3)
        .map((c) =>
          [...c.querySelectorAll('[data-slot="skeleton"]')]
            .filter((e) => !e.closest('[data-testid="network-tags-arriving"]'))
            .map((e) => {
              const o = e.parentElement?.closest('[data-testid],[data-cy]');
              return o ? (o.getAttribute('data-testid') ?? o.getAttribute('data-cy')) : '?';
            })
            .join(',') + (c.querySelector('[data-cy="post-text"], img, video') ? '' : ' (no text)'),
        )
        .join(' | ');
      if (holds !== F.holdsLast) (F.holds ??= []).push([t, cards.length, (F.holdsLast = holds)]);
    }
    // What Home shows, kept on change: the first run's note, cards (shown of mounted), a skeleton, or nothing yet.
    const state = document.querySelector('[data-testid="network-first-run"]')
      ? 'first-run'
      : cards.length > 0
        ? `cards ${ids.length}/${cards.length}`
        : document.querySelector('[data-slot="skeleton"]')
          ? 'skeleton'
          : 'blank';
    if (state !== F.stateLast) (F.states ??= []).push([t, (F.stateLast = state)]);
    const key = ids.join(',');
    if (key === lastKey) return;
    lastKey = key;
    F.samples.push([t, ids]);
  }, 250);
})();
