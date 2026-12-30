// LiteApp Runtime: Lightweight Ad/Tracker Shield + Native Shortcuts + Zoom
(function () {
  if (window.__liteappInit) return;
  window.__liteappInit = true;

  const ADBLOCK = __LITEAPP_ADBLOCK__;

  if (ADBLOCK) {
    const BLOCKED = [
      'doubleclick.net',
      'googlesyndication.com',
      'googleadservices.com',
      'googletagmanager.com',
      'google-analytics.com',
      'pagead2.googlesyndication.com',
      'adnxs.com',
      'amazon-adsystem.com',
      'criteo.com',
      'criteo.net',
      'taboola.com',
      'outbrain.com',
      'pubmatic.com',
      'rubiconproject.com',
      'openx.net',
      'casalemedia.com',
      'scorecardresearch.com',
      'quantserve.com',
      'hotjar.com',
      'clarity.ms',
      'ads-twitter.com',
      'adservice.google.com',
      'imasdk.googleapis.com',
      'prebid',
      'moatads.com',
      'indexww.com',
      '3lift.com',
      'bidswitch.net',
      'lijit.com',
      'sharethrough.com',
      'tapad.com',
      'adsafeprotected.com',
      'doubleverify.com'
    ];

    const isBlocked = (u) => {
      if (!u || typeof u !== 'string') return false;
      const s = u.toLowerCase();
      for (let i = 0; i < BLOCKED.length; i++) {
        if (s.includes(BLOCKED[i])) return true;
      }
      return false;
    };

    const origFetch = window.fetch;
    if (origFetch) {
      window.fetch = function (input, init) {
        const url = typeof input === 'string' ? input : (input && input.url) || '';
        if (isBlocked(url)) {
          return Promise.resolve(new Response('', { status: 204 }));
        }
        return origFetch.apply(this, arguments);
      };
    }

    const origOpen = XMLHttpRequest.prototype.open;
    XMLHttpRequest.prototype.open = function (method, url) {
      if (isBlocked(String(url || ''))) {
        this.__laBlocked = true;
        return;
      }
      return origOpen.apply(this, arguments);
    };
    const origSend = XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.send = function () {
      if (this.__laBlocked) return;
      return origSend.apply(this, arguments);
    };

    const injectCSS = () => {
      if (document.getElementById('__liteapp_css')) return;
      const st = document.createElement('style');
      st.id = '__liteapp_css';
      st.textContent = `
        ins.adsbygoogle,
        iframe[id^="google_ads_iframe"],
        iframe[src*="doubleclick.net"],
        iframe[src*="googlesyndication.com"],
        [id^="div-gpt-ad"],
        [data-ad-slot],
        .sidebar-ad,
        .ad-slot,
        .chess-ad,
        .ad-container,
        #ad-sidebar {
          display: none !important;
          visibility: hidden !important;
          height: 0 !important;
          min-height: 0 !important;
          pointer-events: none !important;
        }
      `;
      (document.head || document.documentElement).appendChild(st);
    };

    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', injectCSS, { once: true });
    } else {
      injectCSS();
    }
  }

  // Persistent per-app zoom + subtle toast
  let zoom = 1.0;
  try {
    const saved = parseFloat(localStorage.getItem('__liteapp_zoom') || '1');
    if (saved >= 0.6 && saved <= 2.0) zoom = saved;
  } catch (_) {}

  const applyZoom = (val, notify) => {
    zoom = Math.round(Math.min(2.0, Math.max(0.6, val)) * 20) / 20;
    try { localStorage.setItem('__liteapp_zoom', String(zoom)); } catch (_) {}
    if (document.documentElement) {
      document.documentElement.style.zoom = zoom === 1 ? '' : String(zoom);
    }
    if (notify) toast(`Zoom ${Math.round(zoom * 100)}%`);
  };

  if (zoom !== 1) {
    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', () => applyZoom(zoom, false), { once: true });
    } else {
      applyZoom(zoom, false);
    }
  }

  let toastTimer = null;
  const toast = (msg) => {
    let el = document.getElementById('__liteapp_toast');
    if (!el) {
      el = document.createElement('div');
      el.id = '__liteapp_toast';
      Object.assign(el.style, {
        position: 'fixed',
        bottom: '16px',
        right: '16px',
        zIndex: '2147483647',
        background: 'rgba(12, 16, 24, 0.92)',
        color: '#e6edf6',
        border: '1px solid rgba(255,255,255,0.12)',
        borderRadius: '10px',
        padding: '7px 12px',
        fontFamily: 'system-ui, -apple-system, sans-serif',
        fontSize: '12px',
        fontWeight: '600',
        letterSpacing: '0.01em',
        boxShadow: '0 8px 24px rgba(0,0,0,0.45)',
        transition: 'opacity 160ms ease',
        pointerEvents: 'none'
      });
      document.documentElement.appendChild(el);
    }
    el.textContent = msg;
    el.style.opacity = '1';
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { el.style.opacity = '0'; }, 1300);
  };

  const sendIpc = (payload) => {
    try { window.ipc.postMessage(JSON.stringify(payload)); } catch (_) {}
  };

  window.addEventListener('keydown', (e) => {
    if (e.key === 'F5' || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'r' && !e.shiftKey)) {
      e.preventDefault();
      location.reload();
    } else if (e.key === 'F11') {
      e.preventDefault();
      sendIpc({ cmd: 'toggle_fullscreen' });
    } else if (e.altKey && e.key === 'ArrowLeft') {
      e.preventDefault();
      history.back();
    } else if (e.altKey && e.key === 'ArrowRight') {
      e.preventDefault();
      history.forward();
    } else if (e.ctrlKey && (e.key === '=' || e.key === '+')) {
      e.preventDefault();
      applyZoom(zoom + 0.1, true);
    } else if (e.ctrlKey && e.key === '-') {
      e.preventDefault();
      applyZoom(zoom - 0.1, true);
    } else if (e.ctrlKey && e.key === '0') {
      e.preventDefault();
      applyZoom(1.0, true);
    } else if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === 'c') {
      e.preventDefault();
      navigator.clipboard && navigator.clipboard.writeText(location.href).then(() => toast('URL copied'));
    } else if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === 'o') {
      e.preventDefault();
      sendIpc({ cmd: 'open_external', url: location.href });
      toast('Opening in browser');
    } else if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === 'm') {
      e.preventDefault();
      sendIpc({ cmd: 'open_manager' });
    }
  });
})();
