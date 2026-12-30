// The four Power characters. Each body is a shape filled with flickering code, the face is drawn on top.
var PowerArt = (function () {
  'use strict';
  const CODE = '01#%@$&0110XF7';
  const EDGE = ':;+*=';
  const FACE = '#fff1ec';
  const TAU = Math.PI * 2;
  const mask = document.createElement('canvas');
  const mc = mask.getContext('2d', { willReadFrequently: true });

  // Bodies, in a 100 by 100 space
  const body = {
    sleep(c) {
      c.beginPath(); c.arc(44, 56, 41, 0, TAU); c.fill();
      c.globalCompositeOperation = 'destination-out';
      c.beginPath(); c.arc(72, 32, 31, 0, TAU); c.fill();
      c.globalCompositeOperation = 'source-over';
    },
    lock(c) {
      c.lineWidth = 12;
      c.beginPath(); c.moveTo(29, 48); c.lineTo(29, 28); c.arc(50, 28, 21, Math.PI, 0); c.lineTo(71, 48); c.stroke();
      c.fillRect(11, 44, 78, 52);
    },
    shutdown(c) {
      c.lineWidth = 13;
      c.beginPath(); c.arc(50, 55, 38, -Math.PI / 2 + 0.55, Math.PI * 1.5 - 0.55); c.stroke();
      c.fillRect(43.5, 2, 13, 38);
    },
    restart(c, t) {
      // A quick full turn now and then, resting in between
      const p = Math.min(1, (t % 24) / 8);
      c.translate(50, 52); c.rotate(p * TAU); c.translate(-50, -52);
      c.lineWidth = 13;
      c.beginPath(); c.arc(50, 52, 37, 0.1, TAU - 0.95); c.stroke();
      c.beginPath(); c.moveTo(93, 6); c.lineTo(93, 43); c.lineTo(56, 36); c.fill();
    }
  };

  function line(c, pts) {
    c.beginPath();
    pts.forEach((p, i) => (i ? c.lineTo(p[0], p[1]) : c.moveTo(p[0], p[1])));
    c.stroke();
  }

  const face = {
    sleep(c, t) {
      c.beginPath(); c.arc(21, 57, 7, 0.2, Math.PI - 0.2); c.stroke();
      c.beginPath(); c.arc(45, 68, 7, 0.2, Math.PI - 0.2); c.stroke();
      c.beginPath(); c.arc(28, 78, 3 + (t % 8 < 4 ? 1 : 0), 0, TAU); c.fill();
      const up = t % 8;
      const z = (x, y, s) => line(c, [[x, y], [x + s, y], [x, y + s], [x + s, y + s]]);
      z(58, 34 - up * 0.6, 11);
      z(77, 12 - up * 0.6, 15);
    },
    lock(c, t) {
      if (t % 22 === 0) { line(c, [[24, 64], [39, 64]]); line(c, [[61, 64], [76, 64]]); }
      else {
        c.beginPath(); c.moveTo(22, 54); c.lineTo(41, 62); c.lineTo(38, 70); c.lineTo(25, 68); c.fill();
        c.beginPath(); c.moveTo(78, 54); c.lineTo(59, 62); c.lineTo(62, 70); c.lineTo(75, 68); c.fill();
      }
      c.beginPath(); c.arc(50, 76, 5, 0, TAU); c.fill();
      c.fillRect(47.4, 77, 5.2, 13);
    },
    shutdown(c) {
      for (const x of [34, 66]) { line(c, [[x - 5, 49], [x + 5, 59]]); line(c, [[x + 5, 49], [x - 5, 59]]); }
      line(c, [[38, 71], [62, 71]]);
      c.beginPath(); c.arc(55, 72, 5, 0, Math.PI); c.stroke();
    },
    restart(c, t) {
      const a = -(t % 12) / 12 * TAU;
      const wide = c.lineWidth;
      if (wide < 8) c.lineWidth = 2.6;
      for (const x of [36, 64]) {
        c.beginPath();
        for (let i = 0; i <= 24; i++) {
          const r = 0.5 + i * 0.44, q = a + i * 0.52;
          c[i ? 'lineTo' : 'moveTo'](x + Math.cos(q) * r, 48 + Math.sin(q) * r);
        }
        c.stroke();
      }
      c.lineWidth = wide;
      line(c, [[38, 72], [44, 68], [50, 72], [56, 68], [62, 72]]);
    }
  };

  // Steady noise: the same cell keeps its character for a while
  function noise(x, y, t) {
    const v = Math.sin(x * 127.1 + y * 311.7 + t * 74.7) * 43758.5453;
    return v - Math.floor(v);
  }

  function draw(cv, t, moving) {
    const css = cv.offsetWidth;
    if (!css) return;
    const px = Math.round(css * (window.devicePixelRatio || 1));
    if (cv.width !== px) cv.width = cv.height = px;
    const id = cv.dataset.art, n = Math.max(15, Math.round(css / 8.5)), k = 3;
    if (!moving) t = 9;

    mask.width = mask.height = n * k; // also clears it
    mc.scale(n * k / 100, n * k / 100);
    mc.fillStyle = mc.strokeStyle = '#fff';
    body[id](mc, t);
    const m = mc.getImageData(0, 0, n * k, n * k).data;

    const g = cv.getContext('2d'), cell = px / n;
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.clearRect(0, 0, px, px);
    g.font = '700 ' + (cell * 1.32).toFixed(1) + 'px "Cascadia Mono", Consolas, monospace';
    g.textAlign = 'center';
    g.textBaseline = 'middle';
    // Every few seconds a strip slips sideways for one step, like a bad signal
    const slip = moving && (t + id.length * 5) % 19 === 0 ? Math.floor(noise(t, 1, 2) * n) : -9;
    for (let y = 0; y < n; y++) {
      const off = Math.abs(y - slip) < 2 ? cell * 1.6 : 0;
      for (let x = 0; x < n; x++) {
        let sum = 0;
        for (let j = 0; j < k; j++) for (let i = 0; i < k; i++) sum += m[((y * k + j) * n * k + x * k + i) * 4 + 3];
        const cover = sum / (255 * k * k);
        if (cover < 0.2) continue;
        const r = noise(x, y, Math.floor(t / 6 + noise(x, y, 0) * 6));
        const set = cover < 0.6 ? EDGE : CODE;
        const light = 76 - 20 * (y / n) + r * 10 - (cover < 0.6 ? 12 : 0);
        // A dark red block behind each character keeps the shape solid
        g.fillStyle = 'rgba(150, 18, 12, ' + (cover * 0.62).toFixed(2) + ')';
        g.fillRect(x * cell + off, y * cell, cell + 0.5, cell + 0.5);
        g.fillStyle = 'hsl(' + (4 + r * 5) + ' 100% ' + light + '%)';
        g.fillText(set[Math.floor(r * set.length)], (x + 0.5) * cell + off, (y + 0.55) * cell);
      }
    }

    // Face: a dark outline first, so it reads on top of the code
    g.setTransform(px / 100, 0, 0, px / 100, 0, 0);
    g.lineCap = 'square';
    g.lineJoin = 'miter';
    for (const pass of [['#0a0101', 11], [FACE, 4.2]]) {
      g.strokeStyle = g.fillStyle = pass[0];
      g.lineWidth = pass[1];
      if (pass[0] !== FACE) { g.shadowColor = '#0a0101'; g.shadowBlur = px * 0.03; } else g.shadowBlur = 0;
      face[id](g, t);
    }
  }

  return {
    paint(el, t, moving) { el.querySelectorAll('canvas[data-art]').forEach((c) => draw(c, t, moving)); }
  };
})();
