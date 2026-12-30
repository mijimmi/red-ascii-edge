// iCUE looks for this exact global assignment.
icueEvents = {
  onICUEInitialized: function () { AppDock.settings(); },
  onDataUpdated: function () { AppDock.settings(); }
};

var AppDock = (function () {
  'use strict';
  const HELPER = window.location.protocol === 'http:' ? '' : 'http://127.0.0.1:47865';
  const SLOTS = [
    [840, 344], [840, 696], [1688, 696], [2536, 696],
    [696, 416], [696, 840], [696, 1688], [696, 2536]
  ];
  const SVG_MIN = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4.5v9.5m-4-3.5 4 4 4-4M5 19h14" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="square" stroke-linejoin="miter"/></svg>';
  const SVG_CLOSE = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5.5 5.5l13 13M18.5 5.5l-13 13" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="square"/></svg>';
  const SVG_SCREEN = '<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="2.5" y="4.5" width="12" height="9.5" fill="none" stroke="currentColor" stroke-width="2.1"/><rect x="9.5" y="10" width="12" height="9.5" fill="var(--panel)" stroke="currentColor" stroke-width="2.1"/><path d="M13 14.8h5.5m-2-2 2.2 2-2.2 2" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="square"/></svg>';

  const SVG_RECENT = '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"/><path d="M12 7v5.4l3.4 2" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"/></svg>';
  const POWER = [
    { id: 'sleep', label: 'Sleep', ask: 'Put this PC to sleep?', note: 'Your apps stay open.', cmd: 'zzz' },
    { id: 'lock', label: 'Lock', ask: 'Lock this PC?', note: 'Your apps stay open. You sign in again to come back.', cmd: 'lockdown' },
    { id: 'shutdown', label: 'Shut down', ask: 'Shut down this PC?', note: 'All apps will close. Save your work first.', cmd: 'poweroff' },
    { id: 'restart', label: 'Restart', ask: 'Restart this PC?', note: 'All apps will close. Save your work first.', cmd: 'reboot' }
  ];

  const SNAP_PRESETS = [
    { id: 'left',      label: 'Left Half',  box: [3, 3, 27, 30] },
    { id: 'right',     label: 'Right Half', box: [30, 3, 27, 30] },
    { id: 'max',       label: 'Maximize',   box: [3, 3, 54, 30] },
    { id: 'center',    label: 'Center',     box: [10, 6, 40, 24] },
    { id: 'top-left',  label: 'Top Left',   box: [3, 3, 27, 15] },
    { id: 'top-right', label: 'Top Right',  box: [30, 3, 27, 15] },
    { id: 'bot-left',  label: 'Bot Left',   box: [3, 18, 27, 15] },
    { id: 'bot-right', label: 'Bot Right',  box: [30, 18, 27, 15] }
  ];

  const root = document.getElementById('root');
  const app = document.getElementById('app');
  const over = document.getElementById('over');

  let state = null;
  let link = 'start'; // start | offline | on
  let tab = 'open';   // open | snap | recent | power
  let snapTarget = null; // explicitly chosen hwnd in Snap view (falls back to active window)
  let snapMonitor = null; // explicitly chosen desktop monitor index (null = follow target window's monitor)
  let opts = { iconStyle: 'ascii', subtitles: true, moving: true, confirmClose: true };
  const still = window.matchMedia('(prefers-reduced-motion: reduce)');
  const lively = () => opts.moving && !still.matches;
  let beat = 0; // steps of the Power characters
  let askClose = null; // { hwnd, name, subtitle }
  let askPower = null; // { id, at }: waiting for a yes
  let hideRecent = false;
  try { hideRecent = localStorage.getItem('appdock-hide-recent') === '1'; } catch { /* not kept then */ }
  let toast = '', toastTimer = 0;
  let held = false, dirty = false;
  let scale = 1, VW = 0, VH = 0, size = 'medium';

  /* ---------- iCUE settings ---------- */
  function readProp(name, fallback) {
    try {
      const v = Function('return typeof ' + name + ' === "undefined" ? undefined : ' + name)();
      return v === undefined || v === null || v === '' ? fallback : v;
    } catch { return fallback; }
  }

  function settings() {
    opts = {
      iconStyle: String(readProp('iconStyle', 'ascii')),
      subtitles: readProp('showSubtitles', true) !== false,
      moving: readProp('movingBackground', true) !== false,
      confirmClose: readProp('confirmClose', true) !== false
    };
    render();
    sendHotkey();
  }

  // The helper keeps the shortcut; only the widget inside iCUE knows the setting.
  let sentHotkey = '';
  async function sendHotkey() {
    const id = String(readProp('searchHotkey', ''));
    if (!id || link !== 'on' || id === sentHotkey) return;
    sentHotkey = id;
    const out = await act('search-hotkey', { id, key: window.APPDOCK_KEY });
    if (!out.action) sentHotkey = ''; // not reached: again on the next connection
  }

  /* ---------- helper connection ---------- */
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

  async function listen() {
    for (;;) {
      const ctrl = new AbortController();
      let dog = setTimeout(() => ctrl.abort(), 8000);
      try {
        const res = await fetch(HELPER + '/api/events', { signal: ctrl.signal, cache: 'no-store' });
        if (!res.ok) throw new Error('HTTP ' + res.status);
        const reader = res.body.getReader();
        const dec = new TextDecoder();
        let rest = '';
        for (;;) {
          clearTimeout(dog);
          dog = setTimeout(() => ctrl.abort(), 22000);
          const { done, value } = await reader.read();
          if (done) break;
          const lines = (rest + dec.decode(value, { stream: true })).split('\n');
          rest = lines.pop();
          const last = lines.filter(Boolean).pop();
          if (last) {
            state = JSON.parse(last);
            if (link !== 'on') { link = 'on'; sentHotkey = ''; sendHotkey(); }
            const wins = state.windows || [];
            if (askClose && !wins.some((w) => w.hwnd === askClose.hwnd)) askClose = null;
            if (snapTarget && !wins.some((w) => w.hwnd === snapTarget)) snapTarget = null;
            render();
          }
        }
      } catch {
        // Helper not running or disconnected; retry smoothly
      }
      clearTimeout(dog);
      if (link !== 'offline') { link = 'offline'; askClose = askPower = null; render(); }
      await sleep(2200);
    }
  }

  async function act(type, payload) {
    try {
      const res = await fetch(HELPER + '/api/action', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(Object.assign({ type }, payload || {}))
      });
      const out = await res.json();
      if (!out.ok) {
        say(out.error || 'Action failed');
        return out;
      }
      if (out.action === 'minimize') say('Minimized ' + out.label);
      else if (out.action === 'focus') say('Opened ' + out.label);
      else if (out.action === 'close') say('Closing ' + out.label);
      else if (out.action === 'launch') say('Launching ' + out.label);
      else if (out.action === 'minimize-all') say('Minimized ' + out.label);
      else if (out.action === 'restore-all') say('Restored ' + out.label);
      else if (out.action === 'power') say(out.label);
      else if (out.action === 'snap') say(out.label);
      else if (out.action === 'move-monitor') say(out.label);
      else if (out.action === 'next-monitor') say(out.label);
      return out;
    } catch {
      say('Helper not reachable');
      return { ok: false };
    }
  }

  function say(text) {
    toast = text;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { toast = ''; renderOver(); }, 1800);
    renderOver();
  }

  /* ---------- helpers ---------- */
  const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => '&#' + c.charCodeAt(0) + ';');
  const escTint = (s) => esc(s).replace(/(\p{Extended_Pictographic})/gu, '<span class="em">$1</span>');

  function initials(name) {
    return String(name || '?').split(/[\s_-]+/).filter(Boolean).slice(0, 2).map((w) => [...w][0]).join('').toUpperCase() || '?';
  }

  function iconMarkup(iconKey, name, px) {
    const src = iconKey ? (HELPER + '/api/icon?id=' + encodeURIComponent(iconKey)) : '';
    return '<span class="ico"><span>' + esc(initials(name)) + '</span>'
      + (src ? '<canvas data-pic="' + esc(src) + '" data-size="' + px + '"></canvas>' : '')
      + '</span>';
  }

  function ago(ms) {
    if (!ms) return '';
    const m = Math.max(0, Math.floor((Date.now() - ms) / 60000));
    if (m < 1) return 'now';
    if (m < 60) return m + 'm';
    if (m < 1440) return Math.floor(m / 60) + 'h';
    return Math.floor(m / 1440) + 'd';
  }

  function pickCols(count) {
    const solo = hideRecent ? 1 : 0; // room for one more column
    if (size === 'xwide') return count <= 4 ? Math.max(2, count) : count <= 10 ? 5 + solo : 6 + solo;
    if (size === 'wide') return count <= 3 ? Math.max(2, count) : 4 + solo;
    if (size === 'tall') return 2;
    if (size === 'medium') return count <= 2 ? 2 : 3;
    return 3;
  }

  function iconSizeForSlot() {
    if (size === 'small') return 50;
    if (size === 'xwide') return 72;
    if (size === 'wide') return 66;
    return 62;
  }

  function activeSnapWindow(windows) {
    if (!windows.length) return null;
    if (snapTarget) {
      const found = windows.find((w) => w.hwnd === snapTarget);
      if (found) return found;
    }
    return windows.find((w) => w.active) || windows[0];
  }

  /* ---------- markup builders ---------- */
  function windowCard(w, icoPx) {
    const cls = 'card' + (w.active ? ' active' : w.minimized ? ' minimized' : '');
    const badge = w.active
      ? '<span class="badge live">ACTIVE</span>'
      : w.minimized
        ? '<span class="badge min">MIN</span>'
        : '<span class="badge">OPEN</span>';
    const minBtn = w.minimized
      ? ''
      : '<button class="act-btn min-act" type="button" data-do="minimize" data-hwnd="' + esc(w.hwnd) + '" aria-label="Minimize ' + esc(w.name) + '">' + SVG_MIN + '</button>';
    const closeBtn = '<button class="act-btn cls-act" type="button" data-do="ask-close" data-hwnd="' + esc(w.hwnd) + '" data-name="' + esc(w.name) + '" data-sub="' + esc(w.subtitle || '') + '" aria-label="Close ' + esc(w.name) + '">' + SVG_CLOSE + '</button>';
    const sub = opts.subtitles && w.subtitle
      ? '<span class="app-sub cut">' + escTint(w.subtitle) + '</span>'
      : '';
    return '<article class="' + cls + '" data-hwnd="' + esc(w.hwnd) + '">'
      + '<button class="card-hit" type="button" data-do="toggle" data-hwnd="' + esc(w.hwnd) + '" aria-label="' + esc((w.active ? 'Minimize ' : 'Open ') + w.name) + '"></button>'
      + '<div class="card-top">' + badge + '<div class="card-acts">' + minBtn + closeBtn + '</div></div>'
      + '<div class="card-body">'
      + iconMarkup(w.icon, w.name, icoPx)
      + '<div class="labels"><span class="app-name cut">' + esc(w.name) + '</span>' + sub + '</div>'
      + '</div></article>';
  }

  function recentCard(r, icoPx) {
    const cls = 'card' + (r.running ? '' : ' closed');
    const badge = r.running
      ? '<span class="badge">OPEN</span>'
      : '<span class="badge recent-tag">' + esc(ago(r.lastUsed) || 'RECENT') + '</span>';
    return '<article class="' + cls + '">'
      + '<button class="card-hit" type="button" data-do="launch" data-id="' + esc(r.id) + '" aria-label="Launch ' + esc(r.name) + '"></button>'
      + '<div class="card-top">' + badge + '<div class="card-acts"><span class="wake-glyph" aria-hidden="true">&#8599;</span></div></div>'
      + '<div class="card-body">'
      + iconMarkup(r.icon, r.name, icoPx)
      + '<div class="labels"><span class="app-name cut">' + esc(r.name) + '</span>'
      + (opts.subtitles ? '<span class="app-sub cut">' + (r.running ? 'Switch to window' : 'Tap to launch') + '</span>' : '')
      + '</div></div></article>';
  }

  function recentRow(r) {
    const sub = r.running ? 'Running' : (ago(r.lastUsed) ? 'Used ' + ago(r.lastUsed) + ' ago' : 'Recent');
    return '<button class="rrow' + (r.running ? ' running' : '') + '" type="button" data-do="launch" data-id="' + esc(r.id) + '">'
      + iconMarkup(r.icon, r.name, 50)
      + '<span class="cut"><span class="rname cut" style="display:block">' + esc(r.name) + '</span><span class="rmeta cut" style="display:block">' + esc(sub) + '</span></span>'
      + '<span class="rgo">' + (r.running ? 'SHOW' : 'OPEN') + '</span>'
      + '</button>';
  }

  function snapSvg(box) {
    const [x, y, w, h] = box;
    return '<svg class="snap-glyph" viewBox="0 0 60 36" aria-hidden="true">'
      + '<rect x="1" y="1" width="58" height="34" fill="#080202" stroke="#7d2520" stroke-width="1.6"/>'
      + '<line x1="30" y1="2" x2="30" y2="34" stroke="#471311" stroke-width="1" stroke-dasharray="2 2"/>'
      + '<line x1="2" y1="18" x2="58" y2="18" stroke="#471311" stroke-width="1" stroke-dasharray="2 2"/>'
      + '<rect x="' + x + '" y="' + y + '" width="' + w + '" height="' + h + '" fill="#ff3b30" fill-opacity="0.88" stroke="#ffe9e3" stroke-width="1.4"/>'
      + '</svg>';
  }

  function snapView(windows) {
    if (!windows.length) {
      return '<div class="grid-wrap"><div class="empty"><h2>No windows to snap</h2><p>Open an app first, then arrange it here.</p></div></div>';
    }
    const target = activeSnapWindow(windows);
    const monitors = (state.monitors && state.monitors.length) ? state.monitors : [{ index: 0, label: 'SCR 1', primary: true }];
    const activeMon = snapMonitor !== null && snapMonitor < monitors.length
      ? snapMonitor
      : (target && typeof target.monitor === 'number' ? target.monitor : 0);

    const pills = windows.map((w) => {
      const sel = target && w.hwnd === target.hwnd;
      const monTag = monitors.length > 1 ? '<span class="mtag">' + ((w.monitor || 0) + 1) + '</span>' : '';
      return '<button class="tpill' + (sel ? ' on' : '') + (w.minimized ? ' min' : '') + '" type="button" data-snap-target="' + esc(w.hwnd) + '">'
        + iconMarkup(w.icon, w.name, 30)
        + '<span class="cut">' + esc(w.name) + '</span>'
        + monTag
        + '</button>';
    }).join('');

    const monitorSwitch = monitors.length > 1
      ? '<div class="seg mon-seg" role="group" aria-label="Target screen">'
        + monitors.map((m) =>
            '<button type="button" class="' + (activeMon === m.index ? 'on' : '') + '" data-snap-mon="' + m.index + '" data-hwnd="' + esc(target ? target.hwnd : '') + '">'
            + esc(m.label) + '</button>'
          ).join('')
        + '</div>'
      : '';

    const tiles = SNAP_PRESETS.map((p) =>
      '<button class="snap-tile" type="button" data-do="snap" data-preset="' + p.id + '" data-hwnd="' + esc(target ? target.hwnd : '') + '" data-mon="' + activeMon + '">'
      + snapSvg(p.box)
      + '<span class="snap-lbl">' + esc(p.label) + '</span>'
      + '</button>'
    ).join('');

    return '<div class="snap-wrap">'
      + '<div class="snap-bar">'
      + '<span class="snap-k">TARGET</span>'
      + '<div class="tpills scroll" data-keep>' + pills + '</div>'
      + monitorSwitch
      + '</div>'
      + '<div class="snap-grid-wrap scroll" data-keep><div class="snap-grid">' + tiles + '</div></div>'
      + '</div>';
  }

  function powerView() {
    return '<div class="power-grid">' + POWER.map((p) =>
      '<button class="power-tile" type="button" data-power="' + p.id + '">'
      + '<canvas class="pico" data-art="' + p.id + '" aria-hidden="true"></canvas>'
      + '<span class="plabel">' + p.label + '<span class="pcmd" aria-hidden="true">$ ' + p.cmd + '<i>_</i></span></span></button>'
    ).join('') + '</div>';
  }

  function showRecent(on) {
    hideRecent = !on;
    try { localStorage.setItem('appdock-hide-recent', on ? '0' : '1'); } catch { /* not kept then */ }
    if (!on && tab === 'recent') tab = 'open';
    render();
  }

  // Asks first. The yes button only starts to work after a moment, so a double tap can't answer by itself.
  let powerTimer = 0;
  function askForPower(id) {
    askPower = id ? { id, at: performance.now() } : null;
    clearTimeout(powerTimer);
    if (id) powerTimer = setTimeout(() => askForPower(null), 20000);
    renderOver();
  }

  /* ---------- layout & render ---------- */
  function measure() {
    const W = window.innerWidth, H = window.innerHeight;
    scale = 1;
    if (W < 600 || H < 300) {
      const s = SLOTS.reduce((a, b) =>
        Math.abs(Math.log((W / H) * (b[1] / b[0]))) < Math.abs(Math.log((W / H) * (a[1] / a[0]))) ? b : a
      );
      scale = Math.min(W / s[0], H / s[1]) || 1;
    }
    VW = W / scale;
    VH = H / scale;
    root.style.width = VW + 'px';
    root.style.height = VH + 'px';
    root.style.transform = scale === 1 ? '' : 'scale(' + scale + ')';
    Field.size(VW, VH);
    size = VH < 460 ? 'small' : VH > 1000 ? 'tall' : VW > 2100 ? 'xwide' : VW > 1300 ? 'wide' : 'medium';
  }

  function put(el, html) {
    if (el.shown === html) return false;
    const keeps = [...el.querySelectorAll('[data-keep]')];
    const saved = keeps.map((x) => [x.scrollTop, x.scrollLeft]);
    el.innerHTML = html;
    el.shown = html;
    [...el.querySelectorAll('[data-keep]')].forEach((x, i) => {
      if (saved[i]) { x.scrollTop = saved[i][0]; x.scrollLeft = saved[i][1]; }
    });
    return true;
  }

  function renderOver() {
    const power = askPower && POWER.find((p) => p.id === askPower.id);
    const dialog = power
      ? '<div class="veil" data-do="cancel-power"><section class="notice" role="alertdialog" aria-modal="true" aria-label="' + power.ask + '">'
        + '<h1>' + power.ask + '</h1><p>' + power.note + '</p>'
        + '<div class="do">'
        + '<button class="go main" type="button" data-do="confirm-power">' + power.label + '</button>'
        + '<button class="go" type="button" data-do="cancel-power">Cancel</button>'
        + '</div></section></div>'
      : askClose
      ? '<div class="veil" data-do="cancel-close"><section class="notice" role="dialog" aria-modal="true">'
        + '<h1>Close ' + esc(askClose.name) + '?</h1>'
        + (askClose.subtitle ? '<p class="cut">' + escTint(askClose.subtitle) + '</p>' : '<p>This sends a normal close request to the window.</p>')
        + '<div class="do">'
        + '<button class="go main" type="button" data-do="confirm-close">Close</button>'
        + '<button class="go" type="button" data-do="cancel-close">Cancel</button>'
        + '</div></section></div>'
      : '';
    put(over, dialog + (toast ? '<div class="toast cut" role="status">' + esc(toast) + '</div>' : ''));
  }

  function render() {
    if (held) { dirty = true; return; }
    dirty = false;
    measure();

    if (link !== 'on' || !state) {
      app.className = 'bare';
      const title = link === 'start' ? 'Starting' : 'Helper offline';
      const msg = link === 'start'
        ? 'Connecting to App Dock Helper...'
        : 'Start App Dock Helper on this PC, and allow local permissions for this widget in iCUE.';
      put(app, '<section class="notice" role="status"><h1>' + title + '</h1><p>' + msg + '</p></section>');
      renderOver();
      return;
    }

    const dual = size === 'wide' || size === 'xwide' || size === 'tall';
    if (tab === 'recent' && (dual || hideRecent)) tab = 'open';
    const rail = dual && !hideRecent;

    const windows = state.windows || [];
    const recentAll = state.recent || [];
    const recentClosed = recentAll.filter((r) => !r.running);
    const recentRailItems = recentClosed.length ? recentClosed : recentAll;
    const icoPx = iconSizeForSlot();

    app.className = size + (VW < 760 ? ' narrow' : '') + (dual && hideRecent ? ' solo' : '');

    const showSnap = tab === 'snap', showPower = tab === 'power';
    const showRecentInMain = !dual && tab === 'recent';
    const recentOrdered = recentClosed.concat(recentAll.filter((r) => r.running));

    // Where Recent is hidden, one small button brings it back.
    const recentBtn = hideRecent
      ? '<button class="hbtn icon" type="button" data-recent="show" aria-label="Show recent apps">' + SVG_RECENT + (dual ? 'Recent' : '') + '</button>'
      : showRecentInMain ? '<button class="hbtn" type="button" data-recent="hide" aria-label="Hide recent apps">Hide</button>' : '';

    const desktopBtn = tab === 'open'
      ? '<button class="hbtn' + (state.desktopHidden ? ' on' : '') + '" type="button" data-do="desktop">'
        + (state.desktopHidden ? 'Restore' : '&mdash; All') + '</button>'
      : '';

    const powerTab = '<button type="button" class="' + (showPower ? 'on' : '') + '" data-tab="power">Power</button>';
    const seg = dual
      ? '<div class="seg" role="tablist">'
        + '<button type="button" class="' + (tab === 'open' ? 'on' : '') + '" data-tab="open">Apps</button>'
        + '<button type="button" class="' + (tab === 'snap' ? 'on' : '') + '" data-tab="snap">Snap</button>'
        + powerTab + '</div>'
      : '<div class="seg" role="tablist">'
        + '<button type="button" class="' + (tab === 'open' ? 'on' : '') + '" data-tab="open">Open</button>'
        + '<button type="button" class="' + (tab === 'snap' ? 'on' : '') + '" data-tab="snap">Snap</button>'
        + (hideRecent ? '' : '<button type="button" class="' + (tab === 'recent' ? 'on' : '') + '" data-tab="recent">Recent</button>')
        + powerTab + '</div>';

    const mainTitle = showPower ? 'Power' : showSnap ? 'Snap Grid' : showRecentInMain ? 'Recent' : 'Windows';
    const mainCount = showSnap || showPower ? null : showRecentInMain ? recentOrdered.length : windows.length;
    const mainCols = pickCols(mainCount || 0);

    let mainContent;
    if (showPower) {
      mainContent = powerView();
    } else if (showSnap) {
      mainContent = snapView(windows);
    } else if (showRecentInMain) {
      const body = recentOrdered.length
        ? '<div class="cards" style="--cols:' + mainCols + '">' + recentOrdered.map((r) => recentCard(r, icoPx)).join('') + '</div>'
        : '<div class="empty"><h2>No recent apps</h2><p>Apps you open will appear here automatically.</p></div>';
      mainContent = '<div class="grid-wrap scroll" data-keep>' + body + '</div>';
    } else {
      const body = windows.length
        ? '<div class="cards" style="--cols:' + mainCols + '">' + windows.map((w) => windowCard(w, icoPx)).join('') + '</div>'
        : '<div class="empty"><h2>Desktop clear</h2><p>No open windows right now. Launch an app from Recent.</p></div>';
      mainContent = '<div class="grid-wrap scroll" data-keep>' + body + '</div>';
    }

    const mainHtml = '<section class="pane">'
      + '<header class="head">'
      + '<div class="head-title"><h1>' + mainTitle + '</h1>' + (mainCount !== null ? '<span class="count">[' + mainCount + ']</span>' : '') + '</div>'
      + seg + desktopBtn + recentBtn
      + '</header>'
      + mainContent
      + '</section>';

    const railHtml = rail
      ? '<aside class="recent-pane">'
        + '<header class="head"><div class="head-title"><h2>Recent</h2><span class="count">[' + recentRailItems.length + ']</span></div><button class="hbtn" type="button" data-recent="hide" aria-label="Hide recent apps">Hide</button></header>'
        + '<div class="recent-list scroll" data-keep>'
        + (recentRailItems.length ? recentRailItems.map(recentRow).join('') : '<div class="empty"><p>No recent apps yet.</p></div>')
        + '</div></aside>'
      : '';

    put(app, mainHtml + railHtml);
    renderOver();
    Picture.paint(app, opts.iconStyle, soon);
    if (showPower) PowerArt.paint(app, beat, lively());
  }

  let repaintTimer = 0;
  function soon() {
    if (!repaintTimer) repaintTimer = setTimeout(() => { repaintTimer = 0; Picture.paint(app, opts.iconStyle, soon); }, 30);
  }

  /* ---------- touch & pointer interactions ---------- */
  let drag = null;
  const releaseHold = () => {
    if (held) {
      held = false;
      setTimeout(() => { if (dirty) render(); }, 0);
    }
  };

  root.addEventListener('pointerdown', (e) => {
    held = true;
    clearTimeout(releaseHold.t);
    releaseHold.t = setTimeout(releaseHold, 3500);

    if (e.pointerType === 'mouse') {
      const sc = e.target.closest('.scroll');
      if (sc) {
        drag = { el: sc, x: e.clientX, y: e.clientY, left: sc.scrollLeft, top: sc.scrollTop, moved: false };
      }
    }
  });

  window.addEventListener('pointermove', (e) => {
    if (!drag || !e.buttons) return;
    const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
    if (Math.abs(dx) > 10 || Math.abs(dy) > 10) drag.moved = true;
    if (drag.moved) {
      drag.el.scrollLeft = drag.left - dx / scale;
      drag.el.scrollTop = drag.top - dy / scale;
    }
  });

  for (const ev of ['pointerup', 'pointercancel']) {
    window.addEventListener(ev, () => {
      releaseHold();
      setTimeout(() => { drag = null; }, 0);
    });
  }

  root.addEventListener('click', (e) => {
    if (drag && drag.moved) { e.preventDefault(); e.stopPropagation(); return; }
    const btn = e.target.closest('button');
    if (!btn) {
      if (e.target.dataset && e.target.dataset.do === 'cancel-close') {
        askClose = null;
        renderOver();
      } else if (e.target.dataset && e.target.dataset.do === 'cancel-power') askForPower(null);
      return;
    }
    const d = btn.dataset;
    if (d.tab) {
      tab = d.tab;
      render();
    } else if (d.recent) {
      showRecent(d.recent === 'show');
    } else if (d.power) {
      askForPower(d.power);
    } else if (d.do === 'cancel-power') {
      askForPower(null);
    } else if (d.do === 'confirm-power') {
      if (!askPower || performance.now() - askPower.at < 700) return;
      const id = askPower.id;
      askForPower(null);
      act('power', { id, key: window.APPDOCK_KEY || '' });
    } else if (d.snapTarget) {
      snapTarget = d.snapTarget;
      snapMonitor = null; // follow newly picked window's current screen
      render();
    } else if (d.snapMon !== undefined) {
      const m = Number(d.snapMon);
      snapMonitor = m;
      render();
      act('move-monitor', { hwnd: d.hwnd, monitor: m });
    } else if (d.do === 'snap') {
      const mon = d.mon !== undefined ? Number(d.mon) : undefined;
      act('snap', { hwnd: d.hwnd, preset: d.preset, monitor: mon });
    } else if (d.do === 'next-monitor') {
      act('next-monitor', { hwnd: d.hwnd });
    } else if (d.do === 'toggle') {
      act('toggle', { hwnd: d.hwnd });
    } else if (d.do === 'minimize') {
      e.stopPropagation();
      act('minimize', { hwnd: d.hwnd });
    } else if (d.do === 'ask-close') {
      e.stopPropagation();
      if (!opts.confirmClose) {
        act('close', { hwnd: d.hwnd });
      } else {
        askClose = { hwnd: d.hwnd, name: d.name || 'this app', subtitle: d.sub || '' };
        renderOver();
      }
    } else if (d.do === 'confirm-close') {
      const target = askClose;
      askClose = null;
      renderOver();
      if (target) act('close', { hwnd: target.hwnd });
    } else if (d.do === 'cancel-close') {
      askClose = null;
      renderOver();
    } else if (d.do === 'launch') {
      act('launch', { id: d.id });
    } else if (d.do === 'desktop') {
      act('desktop');
    }
  }, true);

  /* ---------- ASCII wave animation loop ---------- */
  setInterval(() => {
    if (document.hidden) return;
    const spots = new Map();
    const active = app.querySelector('.card.active, .tpill.on');
    if (active) {
      const b = active.getBoundingClientRect();
      spots.set('active', [
        (b.left + b.width / 2) / scale,
        (b.top + b.height / 2) / scale,
        Math.max(b.width, b.height) / scale * 1.05
      ]);
    }
    Field.draw(lively() ? 0.25 : 0, spots);
    if (tab === 'power' && link === 'on' && lively()) PowerArt.paint(app, ++beat, true);
  }, 250);

  document.title = 'App Dock';
  setInterval(() => { if (!document.hidden && link === 'on') render(); }, 30000);
  window.addEventListener('resize', render);

  setTimeout(() => { settings(); listen(); }, 0);
  return { settings };
})();

if (typeof iCUE_initialized !== 'undefined' && iCUE_initialized) AppDock.settings();
