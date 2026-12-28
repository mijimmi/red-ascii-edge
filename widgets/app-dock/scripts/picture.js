// Renders transparent app icons in bright, readable Red & Black ASCII (or Red Mono / Original).
var Picture = (function () {
  'use strict';
  const STOPS = [
    [0, 56, 8, 7],
    [0.26, 150, 24, 20],
    [0.56, 244, 56, 46],
    [0.82, 255, 126, 110],
    [1, 255, 236, 228]
  ];
  const RAMP = ' .:-=+*#%@';
  const images = new Map();
  const shaded = new Map();

  function red(t) {
    t = Math.max(0, Math.min(1, t));
    const i = Math.max(1, STOPS.findIndex((s) => t <= s[0]));
    const a = STOPS[i - 1], b = STOPS[i];
    const k = (t - a[0]) / (b[0] - a[0]);
    return [1, 2, 3].map((c) => Math.round(a[c] + (b[c] - a[c]) * k));
  }

  function renderIcon(img, px, mode, hot) {
    const c = document.createElement('canvas');
    c.width = c.height = px;
    const g = c.getContext('2d', { willReadFrequently: true });
    g.imageSmoothingEnabled = true;
    g.imageSmoothingQuality = 'high';
    g.drawImage(img, 0, 0, px, px);

    if (mode === 'color') return c;

    const d = g.getImageData(0, 0, px, px);
    const data = d.data;
    const n = px * px;
    const light = new Float32Array(n);
    const alpha = new Float32Array(n);
    const opaqueLums = [];

    for (let i = 0; i < n; i++) {
      const a = data[i * 4 + 3] / 255;
      alpha[i] = a;
      if (a > 0.08) {
        const lum = (data[i * 4] * 0.299 + data[i * 4 + 1] * 0.587 + data[i * 4 + 2] * 0.114) / 255;
        light[i] = lum;
        if (a > 0.35) opaqueLums.push(lum);
      }
    }

    opaqueLums.sort((x, y) => x - y);
    const lo = opaqueLums.length ? opaqueLums[Math.floor(opaqueLums.length * 0.04)] : 0;
    const hi = opaqueLums.length ? Math.max(lo + 0.18, opaqueLums[Math.floor(opaqueLums.length * 0.96)]) : 1;

    const under = (mode === 'ascii' ? 0.92 : 1.0) * (hot ? 1.1 : 1.0);
    for (let i = 0; i < n; i++) {
      const a = alpha[i];
      if (a <= 0.05) {
        data[i * 4 + 3] = 0;
        continue;
      }
      const norm = Math.max(0, Math.min(1, (light[i] - lo) / (hi - lo)));
      light[i] = norm;
      const rgb = red(0.24 + norm * 0.74);
      data[i * 4] = Math.min(255, Math.round(rgb[0] * under));
      data[i * 4 + 1] = Math.min(255, Math.round(rgb[1] * under));
      data[i * 4 + 2] = Math.min(255, Math.round(rgb[2] * under));
      data[i * 4 + 3] = Math.round(a * 255);
    }
    g.putImageData(d, 0, 0);

    if (mode === 'ascii') {
      const fs = px >= 96 ? Math.max(7, Math.round(px / 15)) : 6;
      const cw = fs * 0.6;
      const ch = fs * 0.92;
      g.font = '700 ' + fs + 'px "Cascadia Mono",Consolas,monospace';
      g.textBaseline = 'top';
      g.globalAlpha = hot ? 0.56 : 0.42;
      for (let y = 0; y < px; y += ch) {
        for (let x = 0; x < px; x += cw) {
          let sum = 0, aSum = 0, cnt = 0;
          const yEnd = Math.min(px, y + ch);
          const xEnd = Math.min(px, x + cw);
          for (let v = y | 0; v < yEnd; v++) {
            for (let u = x | 0; u < xEnd; u++) {
              const idx = v * px + u;
              sum += light[idx] * alpha[idx];
              aSum += alpha[idx];
              cnt++;
            }
          }
          if (!cnt || aSum / cnt < 0.36) continue;
          const t = sum / Math.max(0.001, aSum);
          g.fillStyle = 'rgb(' + red(0.48 + t * (hot ? 0.52 : 0.46)) + ')';
          g.fillText(RAMP[Math.min(9, 1 + Math.floor(t * 8.9))], x, y);
        }
      }
      g.globalAlpha = 1;
    }

    return c;
  }

  function load(url, onReady) {
    const old = images.get(url);
    if (old && (old.ok || old.busy || Date.now() - old.at < 30000)) return old;
    if (images.size > 300) images.clear();
    const entry = { busy: true, ok: false, at: Date.now(), img: new Image() };
    images.set(url, entry);
    entry.img.crossOrigin = 'anonymous';
    entry.img.onload = () => { entry.busy = false; entry.ok = true; onReady(); };
    entry.img.onerror = () => { entry.busy = false; };
    entry.img.src = url;
    return entry;
  }

  function paint(el, mode, onReady) {
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    for (const c of el.querySelectorAll('canvas[data-pic]')) {
      const entry = load(c.dataset.pic, onReady);
      if (!entry.ok) continue;
      const px = Math.round(Number(c.dataset.size) * dpr);
      const hot = !!c.closest('.active');
      const id = [c.dataset.pic, px, mode, hot].join('|');
      if (c.painted === id) continue;
      if (!shaded.has(id)) {
        if (shaded.size > 300) shaded.clear();
        shaded.set(id, renderIcon(entry.img, px, mode, hot));
      }
      c.width = c.height = px;
      const ctx = c.getContext('2d');
      ctx.clearRect(0, 0, px, px);
      ctx.drawImage(shaded.get(id), 0, 0);
      c.painted = id;
      const box = c.parentElement;
      if (box) box.classList.add('has-pic');
    }
  }

  return { paint, RAMP };
})();
