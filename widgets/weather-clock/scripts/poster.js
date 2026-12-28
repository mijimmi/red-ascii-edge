// ASCII-filled poster typography & multi-shaded ASCII weather emblems (Audio Deck visual language).
var Poster = (function () {
  'use strict';

  const FONT = '"Cascadia Mono","Cascadia Code",Consolas,monospace';
  const RAMP = ' .,:;=+*oxX#%@';
  const SHADES = 12;
  const CW = 6, CH = 10;

  function rgbLerp(a, b, t) {
    return 'rgb(' + a.map((v, i) => Math.round(v + (b[i] - v) * t)).join(',') + ')';
  }
  const DARK = [92, 16, 13];
  const CRIMSON = [255, 68, 56];
  const HOT = [255, 245, 242];
  function shadeColor(t) {
    return t < 0.55 ? rgbLerp(DARK, CRIMSON, t / 0.55) : rgbLerp(CRIMSON, HOT, (t - 0.55) / 0.45);
  }

  // Pre-rendered micro-glyph atlas for crisp ASCII poster fills
  const atlas = document.createElement('canvas');
  atlas.width = RAMP.length * CW;
  atlas.height = SHADES * CH;
  const ag = atlas.getContext('2d');
  ag.font = '700 ' + Math.round(CH * 0.94) + 'px ' + FONT;
  ag.textAlign = 'center';
  ag.textBaseline = 'middle';
  for (let s = 0; s < SHADES; s++) {
    ag.fillStyle = shadeColor(s / (SHADES - 1));
    for (let i = 1; i < RAMP.length; i++) {
      ag.fillText(RAMP[i], i * CW + CW * 0.5, s * CH + CH * 0.52);
    }
  }

  // Renders big bold poster lettering filled with shaded ASCII characters + dark silhouette & phosphor halo.
  function drawText(canvas, text, align) {
    if (!canvas) return;
    const W = Math.round(canvas.clientWidth || canvas.width || 0);
    const H = Math.round(canvas.clientHeight || canvas.height || 0);
    if (W < 8 || H < 8) return;

    const key = text + '|' + W + '|' + H + '|' + (align || 'left');
    if (canvas._posterKey === key) return;
    canvas._posterKey = key;

    const dpr = Math.min(2, window.devicePixelRatio || 1);
    canvas.width = Math.round(W * dpr);
    canvas.height = Math.round(H * dpr);
    const ctx = canvas.getContext('2d');
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, W, H);

    // Fit font size cleanly inside W x H
    const mask = document.createElement('canvas');
    let mg = mask.getContext('2d', { willReadFrequently: true });
    let px = Math.floor(H * 0.94);
    const face = (p) => '900 ' + p + 'px Impact, "Arial Black", "Segoe UI Black", sans-serif';
    mg.font = face(px);
    const rawW = mg.measureText(text).width;
    const maxW = W - 10;
    if (rawW > maxW && rawW > 0) px = Math.max(16, Math.floor(px * (maxW / rawW)));

    const gw = Math.max(1, Math.floor(W / CW));
    const gh = Math.max(1, Math.floor(H / CH));
    mask.width = gw * CW;
    mask.height = gh * CH;
    mg = mask.getContext('2d', { willReadFrequently: true });
    mg.font = face(px);
    mg.fillStyle = '#fff';
    mg.textBaseline = 'middle';
    const tw = mg.measureText(text).width;
    const ox = align === 'center' ? Math.max(2, (mask.width - tw) / 2)
      : align === 'right' ? Math.max(2, mask.width - tw - 4)
        : 2;
    const oy = mask.height * 0.53;
    mg.fillText(text, ox, oy);

    // 1) Dark crisp halo so the text pops cleanly over live rain / stars / sun rays
    ctx.save();
    ctx.shadowColor = 'rgba(5, 1, 1, 0.96)';
    ctx.shadowBlur = 14;
    ctx.fillStyle = 'rgba(10, 1, 1, 0.85)';
    ctx.font = face(px);
    ctx.textBaseline = 'middle';
    ctx.fillText(text, ox, oy);
    ctx.restore();

    // 2) Subtle crimson phosphor base silhouette + offset depth shadow
    const base = document.createElement('canvas');
    base.width = mask.width;
    base.height = mask.height;
    const bg = base.getContext('2d');
    bg.globalAlpha = 0.28;
    bg.drawImage(mask, 5, 3);
    bg.globalAlpha = 0.88;
    bg.drawImage(mask, 0, 0);
    bg.globalCompositeOperation = 'source-in';
    const grad = bg.createLinearGradient(0, 0, 0, base.height);
    grad.addColorStop(0, '#7d1a15');
    grad.addColorStop(0.55, '#470b09');
    grad.addColorStop(1, '#260504');
    bg.fillStyle = grad;
    bg.fillRect(0, 0, base.width, base.height);
    ctx.drawImage(base, 0, 0);

    // 3) Stamp ASCII glyphs inside the letterforms with top-to-bottom hot-to-crimson gradient
    const data = mg.getImageData(0, 0, mask.width, mask.height).data;
    const stepX = Math.max(1, Math.floor(CW / 3));
    const stepY = Math.max(1, Math.floor(CH / 3));
    for (let j = 0; j < gh; j++) {
      const yf = j / Math.max(1, gh - 1);
      for (let i = 0; i < gw; i++) {
        let sum = 0, cnt = 0;
        for (let v = 0; v < CH; v += stepY) {
          const rowBase = (j * CH + v) * mask.width;
          for (let u = 0; u < CW; u += stepX) {
            sum += data[(rowBase + i * CW + u) * 4 + 3];
            cnt++;
          }
        }
        const cov = sum / (255 * Math.max(1, cnt));
        if (cov < 0.26) continue;
        const gIdx = cov > 0.78
          ? RAMP.length - 1 - ((i * 31 + j * 17) % 4)
          : Math.max(4, Math.min(RAMP.length - 2, Math.round(cov * (RAMP.length - 1))));
        const sNorm = Math.max(0.15, Math.min(1, (1 - yf * 0.52) * (0.72 + cov * 0.28)));
        const sIdx = Math.min(SHADES - 1, Math.round(sNorm * (SHADES - 1)));
        ctx.drawImage(atlas, gIdx * CW, sIdx * CH, CW, CH, i * CW, j * CH, CW, CH);
      }
    }
  }

  // Multi-color animated ASCII weather emblem (15 x 7 cells)
  // Color keys: H = hot rose-white, R = bright red, M = mid crimson, D = dim ember
  const PAL = { H: '#ffe9e3', R: '#ff4236', M: '#c82d25', D: '#6e1713' };

  function emblemLines(mode, frame) {
    const f = frame % 4;
    if (mode === 'clear-day') {
      return f % 2 === 0 ? [
        ['      \\  |  /      ', '      R  H  R      '],
        ['    ·  .===.  ·    ', '    M  RHHHR  M    '],
        ['  --- ( @@@ ) ---  ', '  MRR H HHH H RRM  '],
        ['    ·  ' + "'" + '===' + "'" + '  ·    ', '    M  RHHHR  M    '],
        ['      /  |  \\      ', '      R  H  R      '],
        ['    ·    :    ·    ', '    D    M    D    ']
      ] : [
        ['    ·   \\|/   ·    ', '    D   RHR   D    '],
        ['      .+###+.      ', '      MRHHHRM      '],
        ['  === ( ### ) ===  ', '  RMR H HHH H RMR  '],
        ['      ' + "'" + '+###+' + "'" + '      ', '      MRHHHRM      '],
        ['    ·   /|\\   ·    ', '    D   RHR   D    '],
        ['         ·         ', '         M         ']
      ];
    }
    if (mode === 'clear-night') {
      const a = f % 2 === 0 ? '*' : '+';
      const b = f % 2 === 0 ? '+' : '·';
      return [
        ['  ' + a + '    .===.    ' + b + '  ', '  H    RHHHR    R  '],
        ['     .#/   \\.      ', '     HHR   MD      '],
        ['  ' + b + '  |#  (     ' + a + '   ', '  M  HH  R     H   '],
        ['     ' + "'" + '#\\___/' + "'" + '      ', '     HHRRRRM       '],
        ['   ·    ' + "'" + '==' + "'" + '   ' + b + '   ', '   D    MM   R   '],
        ['       ' + b + '     ·     ', '       R     D     ']
      ];
    }
    if (mode === 'rain') {
      const r1 = f % 2 === 0 ? '    /  /  /  /     ' : '   /  /  /  /      ';
      const r2 = f % 2 === 0 ? '   /  /  /  /      ' : '    /  /  /  /     ';
      return [
        ['     .-------.     ', '     MRRRRRRRM     '],
        ['   .(  #####  ).   ', '   MR  HHHHH  RM   '],
        ['  (=============)  ', '  MRRRRRRRRRRRRRM  '],
        [r1, '   H  R  H  R  H   '],
        [r2, '   R  H  R  H  R   '],
        ['   ·  _  ·  _  ·   ', '   D  M  D  M  D   ']
      ];
    }
    if (mode === 'storm') {
      const lit = f === 0;
      return [
        ['     .#######.     ', '     MRRRRRRRM     '],
        ['   .(#########).   ', '   RMRRRRRRRRRMR   '],
        ['  (=============)  ', '  MRRRRRRRRRRRRRM  '],
        [lit ? '   /   //##   /    ' : '   /   /  /   /    ', lit ? '   M   HHHH   M    ' : '   R   M  R   M    '],
        [lit ? '  /   ##//   /     ' : '  /   /  /   /     ', lit ? '  M   HHHH   M     ' : '  M   R  M   R     '],
        [lit ? '     //  ·  _      ' : '  ·  _  ·  _  ·    ', lit ? '     HH  R  M      ' : '  D  M  D  M  D    ']
      ];
    }
    if (mode === 'snow') {
      const s1 = f % 2 === 0 ? '   *   +   *   +   ' : '  +   *   +   *    ';
      const s2 = f % 2 === 0 ? '  +   *   +   *    ' : '   *   +   *   +   ';
      return [
        ['     .-------.     ', '     MRRRRRRRM     '],
        ['   .(  ~~~~~  ).   ', '   MR  HHHHH  RM   '],
        ['  (=============)  ', '  MRRRRRRRRRRRRRM  '],
        [s1, '  H  R  H  R  H  R '],
        [s2, '  R  H  R  H  R  H '],
        ['   ·   .   ·   .   ', '   M   D   M   D   ']
      ];
    }
    if (mode === 'fog') {
      const sh = f % 2 === 0;
      return [
        ['                   ', '                   '],
        [sh ? '  ~~~~~~~~~~~~~~~  ' : '   ~~~~~~~~~~~~~~  ', '  MRRRRRHHHHRRRRM  '],
        [sh ? '   -------------   ' : '  -------------    ', '  DRRRRMMMMMRRRRD  '],
        [sh ? '  ===============  ' : '   ==============  ', '  MRRHHHHHHHHHRRM  '],
        [sh ? '   ~~~~~~~~~~~~~   ' : '  ~~~~~~~~~~~~~    ', '  DRRRMMMMMMMRRRD  '],
        ['    ·  ·  ·  ·     ', '    D  M  D  M     ']
      ];
    }
    // cloudy
    const sh = f % 2 === 0;
    return [
      [sh ? '     .-------.     ' : '      .-------.    ', '     MRRHHHRRM     '],
      [sh ? '   .(  #####  ).   ' : '    .(  #####  ).  ', '   MR  HHHHH  RM   '],
      [sh ? '  (=============)  ' : '   (=============) ', '  MRRRRRRRRRRRRRM  '],
      [sh ? ' .~(~~~~~~~~~~~)~. ' : '  .~(~~~~~~~~~~~)~.', ' DM RRRRRRRRRRR MD '],
      ['   ·  ~  ~  ~  ·   ', '   D  M  R  M  D   '],
      ['                   ', '                   ']
    ];
  }

  function drawEmblem(canvas, mode, frame) {
    if (!canvas) return;
    const W = Math.round(canvas.clientWidth || canvas.width || 0);
    const H = Math.round(canvas.clientHeight || canvas.height || 0);
    if (W < 8 || H < 8) return;
    const key = mode + '|' + (frame % 4) + '|' + W + '|' + H;
    if (canvas._embKey === key) return;
    canvas._embKey = key;

    const dpr = Math.min(2, window.devicePixelRatio || 1);
    canvas.width = Math.round(W * dpr);
    canvas.height = Math.round(H * dpr);
    const ctx = canvas.getContext('2d');
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, W, H);

    const rows = emblemLines(mode, frame);
    const cols = 19, nrows = rows.length;
    const cellW = W / cols, cellH = H / nrows;
    const fontSize = Math.min(cellH * 0.92, cellW * 1.58);
    ctx.font = '700 ' + fontSize.toFixed(1) + 'px ' + FONT;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.shadowColor = 'rgba(255, 59, 48, 0.45)';
    ctx.shadowBlur = 8;

    for (let y = 0; y < nrows; y++) {
      const [chars, colors] = rows[y];
      for (let x = 0; x < Math.min(cols, chars.length); x++) {
        const ch = chars[x];
        if (ch === ' ') continue;
        ctx.fillStyle = PAL[colors[x]] || PAL.R;
        ctx.fillText(ch, (x + 0.5) * cellW, (y + 0.52) * cellH);
      }
    }
  }

  return { drawText, drawEmblem };
})();
