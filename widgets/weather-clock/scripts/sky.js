// Live crimson ASCII sky & weather particle renderer.
// Uses a pre-rendered glyph atlas + dirty-cell diffing so 5 FPS continuous motion uses near-zero CPU.
var Sky = (function () {
  'use strict';
  const CW = 11, CH = 18;
  const CHARS = " .,:;-~=+*#%/@|\\'\"^_o";
  const SHADES = [
    '#1c0403', '#2e0705', '#470d09', '#64130e',
    '#871b15', '#b0261e', '#db352b', '#ff5447', '#ffe2da'
  ];
  const CHAR_IDX = {};
  for (let i = 0; i < CHARS.length; i++) CHAR_IDX[CHARS[i]] = i;

  const canvas = document.getElementById('sky');
  const ink = canvas.getContext('2d');
  const atlas = document.createElement('canvas');
  atlas.width = CHARS.length * CW;
  atlas.height = SHADES.length * CH;
  const ag = atlas.getContext('2d');
  ag.font = '700 17px "Cascadia Mono","Cascadia Code",Consolas,monospace';
  ag.textBaseline = 'top';
  ag.textAlign = 'center';
  for (let s = 0; s < SHADES.length; s++) {
    ag.fillStyle = SHADES[s];
    for (let i = 1; i < CHARS.length; i++) {
      ag.save();
      ag.beginPath();
      ag.rect(i * CW, s * CH, CW, CH);
      ag.clip();
      ag.fillText(CHARS[i], i * CW + CW * 0.5, s * CH + 1);
      ag.restore();
    }
  }

  let cols = 0, rows = 0, W = 0, H = 0;
  let seen = null, next = null, wave = null;
  let time = 0;
  let stars = [], drops = [], flakes = [], splashes = [], meteor = null, flash = 0, bolt = [];

  const pack = (ci, si) => (ci ? ((si & 15) << 8) | (ci & 255) : 0);
  const clamp = (v, a, b) => (v < a ? a : v > b ? b : v);
  const hash = (x, y) => {
    const n = Math.sin(x * 127.1 + y * 311.7) * 43758.5453;
    return n - Math.floor(n);
  };

  function seedParticles() {
    const area = Math.max(1, cols * rows);
    const starCount = clamp(Math.round(area * 0.046), 36, 170);
    stars = Array.from({ length: starCount }, () => ({
      x: Math.floor(Math.random() * cols),
      y: Math.floor(Math.random() * Math.max(1, rows * 0.88)),
      phase: Math.random() * Math.PI * 2,
      speed: 0.7 + Math.random() * 1.9,
      big: Math.random() < 0.28
    }));

    const dropCount = clamp(Math.round(cols * 1.05), 40, 190);
    drops = Array.from({ length: dropCount }, () => ({
      x: Math.random() * cols,
      y: Math.random() * rows,
      vy: 1.45 + Math.random() * 1.65,
      vx: -0.46 - Math.random() * 0.24,
      heavy: Math.random() < 0.48
    }));

    const flakeCount = clamp(Math.round(cols * 0.78), 30, 145);
    flakes = Array.from({ length: flakeCount }, () => ({
      x: Math.random() * cols,
      y: Math.random() * rows,
      vy: 0.24 + Math.random() * 0.34,
      phase: Math.random() * Math.PI * 2,
      sway: 0.28 + Math.random() * 0.48,
      ch: Math.random() < 0.42 ? '*' : Math.random() < 0.72 ? '+' : '.'
    }));

    splashes = [];
    meteor = null;
    flash = 0;
    bolt = [];
  }

  function size(w, h) {
    if (w === W && h === H) return;
    W = w; H = h;
    canvas.width = Math.ceil(w);
    canvas.height = Math.ceil(h);
    cols = Math.max(1, Math.ceil(w / CW));
    rows = Math.max(1, Math.ceil(h / CH));
    seen = new Int16Array(cols * rows).fill(-1);
    next = new Int16Array(cols * rows);
    wave = Array.from({ length: cols }, (_, i) => {
      const u = (i * CW) / 900;
      return [Math.sin(u * 6.2), Math.cos(u * 6.2), Math.sin(u * 2.8), Math.cos(u * 2.8)];
    });
    seedParticles();
    ink.clearRect(0, 0, canvas.width, canvas.height);
  }

  function put(x, y, ch, shade) {
    const ix = x | 0, iy = y | 0;
    if (ix < 0 || ix >= cols || iy < 0 || iy >= rows) return;
    const ci = CHAR_IDX[ch] || 0;
    if (!ci) return;
    const si = clamp(shade | 0, 0, SHADES.length - 1);
    const val = pack(ci, si);
    const at = iy * cols + ix;
    if ((next[at] >> 8) <= si || next[at] === 0) next[at] = val;
  }

  function drawHorizon(strength) {
    const ramp = ['.', ':', '-', '=', '+', '*'];
    const t1 = time * 0.36, t2 = -time * 0.24;
    for (let j = 0; j < rows; j++) {
      const v = j / Math.max(1, rows - 1);
      if (v < 0.38) continue;
      const p1 = Math.sin(v * 3.8 + t1) * 1.25 + t1;
      const p2 = -v * 4.5 + t2;
      const s1 = Math.sin(p1), c1 = Math.cos(p1), s2 = Math.sin(p2), c2 = Math.cos(p2);
      for (let i = 0; i < cols; i++) {
        const w = wave[i];
        const d = (v - 0.46) * 1.15 * strength + (w[0] * c1 + w[1] * s1 + w[2] * c2 + w[3] * s2) * 0.09 * strength;
        if (d <= 0.05) continue;
        const k = clamp(Math.floor(d * ramp.length), 0, ramp.length - 1);
        const s = clamp(Math.floor(d * 5.0), 0, 4);
        next[j * cols + i] = pack(CHAR_IDX[ramp[k]], s);
      }
    }
  }

  function drawStars(dim) {
    for (const st of stars) {
      const tw = 0.5 + 0.5 * Math.sin(time * st.speed + st.phase);
      if (dim && tw < 0.42) continue;
      const bright = st.big && tw > 0.74;
      const ch = bright ? '*' : tw > 0.52 ? '+' : tw > 0.24 ? ':' : '.';
      const sh = dim ? (bright ? 5 : 2) : (bright ? 8 : tw > 0.56 ? 6 : tw > 0.28 ? 4 : 2);
      put(st.x, st.y, ch, sh);
    }
    if (!dim) {
      if (!meteor && Math.random() < 0.03) {
        meteor = {
          x: cols * (0.25 + Math.random() * 0.7),
          y: Math.random() * rows * 0.3,
          vx: -2.4 - Math.random() * 1.4,
          vy: 0.65 + Math.random() * 0.4,
          life: 10 + Math.floor(Math.random() * 6)
        };
      }
      if (meteor) {
        put(meteor.x, meteor.y, '*', 8);
        put(meteor.x - meteor.vx * 0.5, meteor.y - meteor.vy * 0.5, '/', 7);
        put(meteor.x - meteor.vx, meteor.y - meteor.vy, ':', 5);
        put(meteor.x - meteor.vx * 1.5, meteor.y - meteor.vy * 1.5, '.', 3);
        meteor.x += meteor.vx;
        meteor.y += meteor.vy;
        meteor.life--;
        if (meteor.life <= 0 || meteor.x < -3 || meteor.y >= rows) meteor = null;
      }
    }
  }

  function drawSunRays() {
    const sx = cols * 0.85, sy = rows * 0.14;
    const maxR = Math.hypot(cols, rows * 2);
    const ramp = ['.', ':', '-', '=', '+', '*', '#'];
    for (let j = 0; j < rows; j++) {
      for (let i = 0; i < cols; i++) {
        const dx = i - sx, dy = (j - sy) * 1.75;
        const r = Math.hypot(dx, dy);
        const ang = Math.atan2(dy, dx);
        const rays = 0.5 + 0.5 * Math.sin(ang * 7 - time * 0.52) * Math.cos(ang * 3 + time * 0.24);
        const falloff = Math.exp(-r / (maxR * 0.38));
        const core = Math.exp(-r * r / 42);
        const intensity = core * 1.0 + falloff * (0.24 + 0.56 * rays);
        if (intensity < 0.13) continue;
        const idx = clamp(Math.floor(intensity * ramp.length), 0, ramp.length - 1);
        const sh = clamp(Math.floor(intensity * 8.2), 1, 8);
        put(i, j, ramp[idx], sh);
      }
    }
  }

  function drawClouds(density, isNight, canopyOnly) {
    const maxRow = canopyOnly ? Math.max(4, Math.floor(rows * 0.34)) : Math.floor(rows * 0.78);
    const ramp = ['.', '-', '~', '=', '*', '#'];
    for (let j = 0; j < maxRow; j++) {
      const yf = j / Math.max(1, maxRow);
      const env = canopyOnly ? (1 - yf * 0.92) : Math.sin(yf * Math.PI) * 0.88 + 0.12;
      for (let i = 0; i < cols; i++) {
        const x1 = i * 0.082 + time * 0.22;
        const x2 = i * 0.04 + time * 0.11;
        const n = (Math.sin(x1 + Math.sin(j * 0.45) * 1.3) * 0.5 +
          Math.cos(x2 - j * 0.32) * 0.5 +
          Math.sin(i * 0.16 - j * 0.6 + time * 0.18) * 0.35);
        const val = (n * 0.5 + 0.5) * env * density;
        if (val < 0.4) continue;
        const norm = clamp((val - 0.4) / 0.6, 0, 1);
        const ch = ramp[clamp(Math.floor(norm * ramp.length), 0, ramp.length - 1)];
        const sh = clamp(Math.floor(norm * (isNight ? 5.2 : 6.5)) + 1, 1, isNight ? 5 : 7);
        put(i, j, ch, sh);
      }
    }
  }

  function drawFog() {
    const ramp = ['.', ':', '-', '~', '='];
    for (let j = 0; j < rows; j++) {
      const drift = time * (0.28 + (j % 3) * 0.12) * (j % 2 ? 1 : -0.75);
      const band = 0.5 + 0.5 * Math.sin(j * 0.55 + time * 0.25);
      for (let i = 0; i < cols; i++) {
        const w = 0.5 + 0.5 * Math.sin(i * 0.09 + drift) * Math.cos(i * 0.04 - drift * 0.6);
        const v = w * (0.45 + 0.55 * band);
        if (v < 0.34) continue;
        const norm = (v - 0.34) / 0.66;
        const ch = ramp[clamp(Math.floor(norm * ramp.length), 0, ramp.length - 1)];
        put(i, j, ch, clamp(Math.floor(norm * 5.6), 1, 5));
      }
    }
  }

  function drawRain(heavy) {
    const count = heavy ? drops.length : Math.floor(drops.length * 0.78);
    for (let k = 0; k < count; k++) {
      const d = drops[k];
      const speed = heavy ? 1.32 : 1.0;
      d.x += d.vx * speed;
      d.y += d.vy * speed;
      if (d.y >= rows) {
        if (splashes.length < 22 && Math.random() < 0.48) {
          splashes.push({ x: clamp(d.x, 1, cols - 2), life: 3 });
        }
        d.y = -Math.random() * 4;
        d.x = Math.random() * (cols + 8);
      }
      if (d.x < -2) d.x += cols + 4;
      const ch = d.heavy ? '/' : (Math.random() < 0.55 ? '/' : "'");
      const sh = d.heavy ? (heavy ? 8 : 7) : 5;
      put(d.x, d.y, ch, sh);
      if (d.heavy) put(d.x - d.vx * 0.45, d.y - d.vy * 0.45, ':', Math.max(2, sh - 3));
    }
    for (let i = splashes.length - 1; i >= 0; i--) {
      const s = splashes[i];
      const ch = s.life === 3 ? 'o' : s.life === 2 ? '_' : '.';
      put(s.x, rows - 1, ch, s.life + 3);
      if (s.life === 2) { put(s.x - 1, rows - 1, '.', 3); put(s.x + 1, rows - 1, '.', 3); }
      s.life--;
      if (s.life <= 0) splashes.splice(i, 1);
    }
  }

  function drawStorm() {
    drawClouds(1.12, true, true);
    drawRain(true);
    if (flash <= 0 && Math.random() < 0.026) {
      flash = 3;
      bolt = [];
      let bx = Math.floor(cols * (0.16 + Math.random() * 0.68));
      const endY = Math.floor(rows * (0.55 + Math.random() * 0.35));
      for (let by = 0; by < endY; by++) {
        const step = Math.random() < 0.55 ? -1 : 1;
        bolt.push([bx, by, step < 0 ? '/' : '\\']);
        bx = clamp(bx + step, 1, cols - 2);
      }
    }
    if (flash > 0) {
      const sh = flash === 3 ? 8 : flash === 2 ? 7 : 5;
      for (const [bx, by, ch] of bolt) {
        put(bx, by, flash === 3 ? '#' : ch, sh);
        if (flash === 3) {
          put(bx - 1, by, ':', 6);
          put(bx + 1, by, ':', 6);
        }
      }
      flash--;
    }
  }

  function drawSnow() {
    for (const f of flakes) {
      f.y += f.vy;
      f.x += Math.sin(time * 0.8 + f.phase) * f.sway;
      if (f.y >= rows) { f.y = -Math.random() * 3; f.x = Math.random() * cols; }
      if (f.x < 0) f.x += cols;
      if (f.x >= cols) f.x -= cols;
      const sh = f.ch === '*' ? 8 : f.ch === '+' ? 6 : 4;
      put(f.x, f.y, f.ch, sh);
    }
    for (let i = 0; i < cols; i++) {
      if (hash(i, 99) > 0.32) put(i, rows - 1, hash(i, 42) > 0.5 ? '.' : '_', 3);
    }
  }

  function draw(dt, mode, isDay) {
    if (!seen) return;
    next.fill(0);
    if (mode !== 'off') {
      time += dt;
      drawHorizon(mode === 'clear-day' ? 0.52 : mode === 'storm' ? 0.42 : 0.72);
      if (mode === 'clear-day') drawSunRays();
      else if (mode === 'clear-night') drawStars(false);
      else if (mode === 'cloudy') {
        if (!isDay) drawStars(true);
        drawClouds(0.95, !isDay, false);
      } else if (mode === 'fog') drawFog();
      else if (mode === 'rain') {
        drawClouds(0.85, !isDay, true);
        drawRain(false);
      } else if (mode === 'storm') drawStorm();
      else if (mode === 'snow') {
        drawClouds(0.6, !isDay, true);
        drawSnow();
      } else {
        drawStars(false);
      }
    }

    for (let j = 0; j < rows; j++) {
      const rowOff = j * cols;
      const py = j * CH;
      for (let i = 0; i < cols; i++) {
        const at = rowOff + i;
        const val = next[at];
        if (seen[at] === val) continue;
        seen[at] = val;
        const px = i * CW;
        ink.clearRect(px, py, CW, CH);
        if (val) {
          const ci = val & 255;
          const si = val >> 8;
          ink.drawImage(atlas, ci * CW, si * CH, CW, CH, px, py, CW, CH);
        }
      }
    }
  }

  return { size, draw };
})();
