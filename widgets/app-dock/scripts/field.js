// The moving red ASCII gradient field: rises softly from the bottom and swells behind the active app tile.
var Field = (function () {
  'use strict';
  const CW = 11, CH = 17;
  const SHADES = ['#180403', '#250605', '#340907', '#450c09', '#57100c', '#6a1410', '#7f1914', '#961f19', '#ae261f', '#c82d25'];
  const canvas = document.getElementById('field');
  const ink = canvas.getContext('2d');
  const glyphs = document.createElement('canvas');
  const lights = new Map();
  let cols = 0, rows = 0, W = 0, H = 0, seen = null, time = 0, wave = null;

  glyphs.width = CW * 10;
  glyphs.height = CH;
  const g = glyphs.getContext('2d');
  g.font = '700 17px "Cascadia Mono",Consolas,monospace';
  g.textBaseline = 'top';
  for (let k = 1; k < 10; k++) {
    g.save();
    g.beginPath();
    g.rect(k * CW, 0, CW, CH);
    g.clip();
    g.fillStyle = SHADES[k];
    g.fillText(Picture.RAMP[k], k * CW, 0);
    g.restore();
  }

  function size(w, h) {
    if (w === W && h === H) return;
    W = w; H = h;
    canvas.width = Math.ceil(w);
    canvas.height = Math.ceil(h);
    cols = Math.ceil(w / CW);
    rows = Math.ceil(h / CH);
    seen = new Int8Array(cols * rows);
    seen.fill(-1);
    wave = Array.from({ length: cols }, (_, i) => {
      const u = i * CW / 1000;
      return [Math.sin(u * 7), Math.cos(u * 7), Math.sin(u * 3.1), Math.cos(u * 3.1)];
    });
    draw(0, new Map());
  }

  function draw(seconds, spots) {
    if (!seen) return;
    time += seconds;
    for (const [id, s] of spots) lights.set(id, { s, a: lights.has(id) ? lights.get(id).a : 0 });
    for (const [id, l] of lights) {
      l.a += ((spots.has(id) ? 1 : 0) - l.a) * 0.45;
      if (l.a < 0.02 && !spots.has(id)) lights.delete(id);
    }
    const all = [...lights.values()];
    for (let j = 0; j < rows; j++) {
      const y = j * CH, v = y / Math.max(1, H);
      const p1 = Math.sin(v * 4 + time * 0.45) * 1.4 + time * 0.32;
      const p2 = -v * 5 - time * 0.24;
      const s1 = Math.sin(p1), c1 = Math.cos(p1), s2 = Math.sin(p2), c2 = Math.cos(p2);
      for (let i = 0; i < cols; i++) {
        const x = i * CW, w = wave[i];
        let d = v * 0.62 - 0.08 + (w[0] * c1 + w[1] * s1 + w[2] * c2 + w[3] * s2) * 0.11;
        for (const { s, a } of all) {
          const p = (x - s[0]) / s[2], q = (y - s[1]) / (s[2] * 0.85), r = p * p + q * q;
          if (r < 6) d += Math.exp(-r) * 0.68 * a;
        }
        const k = Math.max(0, Math.min(9, Math.floor(d * 9.5)));
        const at = j * cols + i;
        if (seen[at] === k) continue;
        seen[at] = k;
        ink.clearRect(x, y, CW, CH);
        if (k) ink.drawImage(glyphs, k * CW, 0, CW, CH, x, y, CW, CH);
      }
    }
  }

  return { size, draw };
})();
