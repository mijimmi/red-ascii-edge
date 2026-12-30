// Audio Deck: media player + per-app mixer, Spotify library or timed lyrics, drawn as a character grid.
// Usage: AudioDeck.mount(element). Exposes one global, window.AudioDeck.
(function () {
  "use strict";
  const API = window.AUDIO_DECK_API || "http://127.0.0.1:47815";
  const CW = 14, CH = 28, FX = 7, FY = 14, FONT = "'Cascadia Mono', Consolas, monospace";
  // Colours come from the --ad-* variables in audio-deck.css, so a host page can restyle the deck.
  let BG, FAINT, DIM, RED, HOT, SUB, BTN_BG, ROW_BG, redRgb, hotRgb, darkRgb;
  function readColours(el) {
    const st = getComputedStyle(el), v = n => st.getPropertyValue("--ad-" + n).trim();
    const rgb = h => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16));
    [BG, FAINT, DIM, RED, HOT] = ["bg", "faint", "dim", "main", "hot"].map(v);
    redRgb = rgb(RED); hotRgb = rgb(HOT); darkRgb = redRgb.map((c, i) => Math.round(c * 0.12 + rgb(BG)[i] * 0.88));
    SUB = "rgb(" + redRgb.map((c, i) => Math.round(c * 0.45 + hotRgb[i] * 0.55)).join(",") + ")";
    BTN_BG = "rgb(" + redRgb.map((c, i) => Math.round(c * 0.19 + rgb(BG)[i] * 0.81)).join(",") + ")";
    ROW_BG = "rgb(" + redRgb.map((c, i) => Math.round(c * 0.08 + rgb(BG)[i] * 0.92)).join(",") + ")";
  }
  const RAMP = " .,:;=+*oxX#%@", SHADES = 10;
  const FRAME_MS = 66;

  const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
  const wide = c => c.codePointAt(0) >= 0x1100 && /[\u1100-\u115f\u2e80-\ua4cf\uac00-\ud7a3\uf900-\ufaff\ufe30-\ufe6f\uff00-\uff60\u{1f300}-\u{1faff}]/u.test(c);
  const len = s => [...s].reduce((n, c) => n + (wide(c) ? 2 : 1), 0);
  function fit(s, w) {
    if (len(s) <= w) return s;
    let out = "", n = 0;
    for (const c of s) { const k = wide(c) ? 2 : 1; if (n + k > w - 1) break; out += c; n += k; }
    return out.trimEnd() + "~";
  }
  const time = s => Math.floor(s / 60) + ":" + String(Math.floor(s % 60)).padStart(2, "0");
  const shade = t => { // black -> red -> hot white
    const a = t < 0.75 ? [darkRgb, redRgb, t / 0.75] : [redRgb, hotRgb, (t - 0.75) / 0.25];
    return "rgb(" + a[0].map((v, i) => Math.round(v + (a[1][i] - v) * a[2])).join(",") + ")";
  };

  // Small glyphs are stamped from an atlas; thousands of fillText calls per frame would be too slow.
  function atlas(w, h) {
    const c = document.createElement("canvas"); c.width = w * RAMP.length; c.height = h * SHADES;
    const g = c.getContext("2d");
    g.font = "bold " + (h * 0.92) + "px " + FONT; g.textAlign = "center"; g.textBaseline = "middle";
    for (let s = 0; s < SHADES; s++) { g.fillStyle = shade(s / (SHADES - 1)); for (let i = 0; i < RAMP.length; i++) g.fillText(RAMP[i], i * w + w / 2, s * h + h / 2 + 0.5); }
    return { c, w, h, stamp(ctx, i, s, x, y) { if (i > 0) ctx.drawImage(c, i * w, s * h, w, h, x, y, w, h); } };
  }

  // ---- lyrics text ----
  // A line is { text, s, e, words: [{ t, gap, s, e }] } in seconds; gap means a space follows the word.
  function lyricLine(text, s, e, given) {
    const words = [];
    for (const p of given || text.split(/\s+/).map(t => ({ t: t + " " }))) {
      const t = p.t.trim(), gap = /\s$/.test(p.t); if (!t) { if (words.length) words[words.length - 1].gap = true; continue; }
      const parts = [...t].some(wide) ? [...t] : [t]; // Chinese, Japanese and Korean wrap and burn by character
      parts.forEach((c, i) => words.push({ t: c, gap: gap && i === parts.length - 1, s: p.s === undefined ? undefined : i ? undefined : p.s }));
    }
    // Words without their own time share the time around them by length.
    for (let i = 0; i < words.length;) {
      let j = i + 1; while (j < words.length && words[j].s === undefined) j++;
      const from = words[i].s === undefined ? s : words[i].s, to = j < words.length ? words[j].s : e, all = words.slice(i, j).reduce((n, w) => n + len(w.t) + 1, 0);
      let at = from; for (; i < j; i++) { words[i].s = at; at += Math.max(0, to - from) * (len(words[i].t) + 1) / all; words[i].e = at; }
    }
    return { text, s, e, words };
  }
  function readWordTimes(file) { // lrclib's "lyricsfile": one time per word
    const un = v => v[0] === "'" ? v.slice(1, -1).replace(/''/g, "'") : v[0] === '"' ? JSON.parse(v) : v, out = []; let l = null, m;
    for (const row of file.slice(file.indexOf("\nlines:") + 1).split("\n")) {
      if (/^plain:/.test(row)) break;
      if ((m = /^- text: ?(.*)$/.exec(row))) out.push(l = { text: un(m[1]), given: [] });
      else if (l && (m = /^  (start|end)_ms: (\d+)/.exec(row))) l[m[1]] = m[2] / 1000;
      else if (l && (m = /^  - text: ?(.*)$/.exec(row))) l.given.push({ t: un(m[1]) });
      else if (l && l.given.length && (m = /^    start_ms: (\d+)/.exec(row))) l.given[l.given.length - 1].s = m[1] / 1000;
    }
    if (out.some(o => !(o.end >= o.start))) return [];
    return out.filter(o => o.text.trim()).map(o => lyricLine(o.text, o.start, o.end, o.given.length ? o.given : null));
  }
  function readLineTimes(lrc) { // the usual [mm:ss.xx] format; an empty line ends the one before it
    const all = [];
    for (const row of lrc.split("\n")) {
      const stamps = [...row.matchAll(/\[(\d+):(\d+(?:\.\d+)?)\]/g)], text = row.replace(/\[[^\]]*\]|<\d+:[\d.]+>/g, "").trim();
      for (const m of stamps) all.push({ s: m[1] * 60 + +m[2], text });
    }
    all.sort((a, b) => a.s - b.s);
    return all.map((o, i) => o.text && lyricLine(o.text, o.s, Math.min(i + 1 < all.length ? all[i + 1].s : 1e9, o.s + 1 + len(o.text) * 0.13))).filter(Boolean);
  }
  const LYRICS = "https://lrclib.net/api/", plainName = t => t.toLowerCase().normalize("NFKD").replace(/[^\p{L}\p{N}]/gu, "");
  async function askLyrics(path, q) {
    const r = await fetch(LYRICS + path + "?" + new URLSearchParams(q), { signal: AbortSignal.timeout(15000) });
    if (r.status === 404) return null; if (!r.ok) throw new Error("lyrics answered " + r.status);
    return r.json();
  }
  async function findLyrics(title, artist, dur) {
    const by = artist.replace(/ - Topic$/, "").split(/[,;]| feat\.? | ft\.? /i)[0].trim();
    const name = title.replace(/\s*[([][^)\]]*\b(feat|ft|with|official|video|audio|lyrics?|remaster(ed)?|visuali[sz]er|explicit)\b[^)\]]*[)\]]/ig, "").replace(/\s+-\s+[^-]*\b(remaster(ed)?|version|edit|mono|stereo)\b.*$/i, "").trim() || title;
    const tries = [[by, name]], cut = name.indexOf(" - "); if (cut > 0) tries.push([name.slice(0, cut), name.slice(cut + 3)]); // videos are often called "Artist - Song"
    const near = r => !dur || Math.abs(r.duration - dur), found = [];
    const timed = () => found.filter(r => dur && r.syncedLyrics && near(r) <= 3).sort((a, b) => (b.hasWordSync ? 1 : 0) - (a.hasWordSync ? 1 : 0) || near(a) - near(b))[0]; // another cut of the song would drift
    for (const [a, t] of tries) {
      if (!a || !t) continue;
      const same = r => { const x = plainName(r.artistName || ""), y = plainName(a), u = plainName(r.trackName || ""), v = plainName(t); return x && u && (x.includes(y) || y.includes(x)) && (u.includes(v) || v.includes(u)); };
      const one = dur ? await askLyrics("get", { artist_name: a, track_name: t, duration: Math.round(dur) }) : null; if (one) found.push(one);
      if (!timed()) found.push(...(await askLyrics("search", { artist_name: a, track_name: t }) || []).filter(same));
      if (timed()) break;
    }
    const r = timed();
    if (r) {
      let lines = []; if (r.lyricsfile) try { lines = readWordTimes(r.lyricsfile); } catch (_) { } // its layout may change; the plain times still work
      if (!lines.length) lines = readLineTimes(r.syncedLyrics);
      if (lines.length) return { status: "timed", lines };
    }
    if (found.some(f => f.instrumental && near(f) <= 3)) return { status: "instrumental" };
    const text = found.map(f => f.plainLyrics || (f.syncedLyrics || "").replace(/\[[^\]]*\]\s?/g, "")).find(t => t.trim());
    return text ? { status: "untimed", text: text.trim().split("\n") } : { status: "none" };
  }

  function mount(el) {
    el.id = "audio-deck";
    readColours(el);
    const cv = document.createElement("canvas"), field = document.createElement("input"); el.replaceChildren(cv, field);
    field.className = "ad-field"; field.type = "text"; field.maxLength = 60; field.autocomplete = "off"; field.spellcheck = false; field.setAttribute("aria-label", "Search Spotify");
    const ctx = cv.getContext("2d", { alpha: false });
    let artAtlas = atlas(FX, FY), titleAtlas = atlas(5, 9);
    let cols = 0, rows = 0, ox = 0, oy = 0, prev = [], next = [], hits = [], dead = false;

    // ---- state ----
    let online = null, media = null, mixer = null, stateAt = 0;
    let art = { key: null, src: "", lum: null, n: 0, img: null, born: 0 };
    let strip = { key: null, c: null };
    let view = "player", page = 0, drag = null, pressed = null, pressedUntil = 0;
    let side = "mixer"; try { const v = localStorage.getItem("audio-deck-side"); if (v === "library" || v === "lyrics") side = v; } catch (_) { }
    const VIS_MODES = ["spectrum", "mirror", "wave", "pulse", "fire", "matrix"];
    let visMode = "spectrum", visBadgeUntil = 0;
    try { const vm = localStorage.getItem("audio-deck-vis"); if (VIS_MODES.includes(vm)) visMode = vm; } catch (_) { }
    const toggleVis = () => {
      visMode = VIS_MODES[(VIS_MODES.indexOf(visMode) + 1) % VIS_MODES.length];
      visBadgeUntil = performance.now() + 1800;
      try { localStorage.setItem("audio-deck-vis", visMode); } catch (_) { }
      say("VISUALIZER: " + visMode.toUpperCase());
    };
    const LYR_MODES = ["burn", "scroll", "karaoke", "terminal", "glitch", "spotlight", "cascade", "matrix", "wave"];
    let lyrMode = "burn", lyrBadgeUntil = 0;
    try { const lm = localStorage.getItem("audio-deck-lyr"); if (LYR_MODES.includes(lm)) lyrMode = lm; } catch (_) { }
    const toggleLyr = () => {
      lyrMode = LYR_MODES[(LYR_MODES.indexOf(lyrMode) + 1) % LYR_MODES.length];
      lyrBadgeUntil = performance.now() + 1800;
      try { localStorage.setItem("audio-deck-lyr", lyrMode); } catch (_) { }
      say("LYRICS: " + lyrMode.toUpperCase());
    };
    const choose = v => { side = v; outs.open = false; setTyping(false); try { localStorage.setItem("audio-deck-side", v); } catch (_) { } };
    const held = {};   // values the finger just set, shown until the helper catches up
    const seen = {};   // apps that have made sound stay at the front, so faders don't jump around
    const heard = {};  // when each app last made sound; quiet ones leave the mixer after a while
    const QUIET_MS = 15000;
    let showQuiet = false; try { showQuiet = localStorage.getItem("audio-deck-quiet") === "show"; } catch (_) { }
    const levels = {}; // smoothed peaks
    const wave = [];
    const calm = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

    // ---- helper ----
    const post = (path, body) => fetch(API + path, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }).catch(() => {});
    async function poll() {
      if (dead) return;
      let wait = 90;
      try {
        const r = await fetch(API + "/state", { signal: AbortSignal.timeout(4000) });
        if (!r.ok) throw new Error("helper answered " + r.status);
        const s = await r.json();
        online = true; if (lib.phys) typed(s.typing); if (lib.phys) wait = 45; mixer = s.mixer; media = s.media; stateAt = performance.now();
        for (const a of mixer.apps) { if (a.active) seen[a.id] = true; if (a.p > 0.001) heard[a.id] = stateAt; }
        wave.push(mixer.master ? mixer.master.p : 0); if (wave.length > 400) wave.shift();
        const nextKey = media ? (media.artKey || "") : "";
        if (nextKey !== art.key) {
          if (!nextKey) {
            art.key = "";
            loadArt("");
          } else {
            const ar = await fetch(API + "/art", { signal: AbortSignal.timeout(4000) });
            if (ar.ok) {
              const a = await ar.json();
              art.key = a.key || "";
              loadArt(a.src || "");
            }
          }
        }
      } catch (e) {
        online = false; mixer = null; readPlugin(); wait = 2000;
      }
      setTimeout(poll, document.hidden ? 2000 : isQuietNow() ? 500 : wait);
    }

    // Without the helper, iCUE's own media plugin still gives track, art and play/skip.
    const plugin = () => window.plugins && window.plugins.Mediadataprovider;
    function readPlugin() {
      const p = plugin();
      if (!p || !p.songName) { media = null; if (art.src) loadArt(""); art.key = null; return; }
      media = { source: "", title: p.songName, artist: p.artist || "", album: p.album || "", playing: !!p.isPlaying, pos: 0, dur: 0 };
      stateAt = performance.now();
      art.key = null;
      if ((p.thumbnail || "") !== art.src) loadArt(p.thumbnail || "");
    }
    function command(cmd, to) {
      if (online) { post("/media", { cmd, to }); return; }
      const p = plugin(); if (!p) return;
      if (cmd === "toggle") p.triggerPlayPause(); else if (cmd === "next") p.triggerNextTrack(); else if (cmd === "prev") p.triggerPreviousTrack();
      setTimeout(readPlugin, 300);
    }

    // ---- album art -> brightness grid ----
    function loadArt(src) {
      art.src = src; art.img = null; art.lum = null; art.born = performance.now();
      artStatic = ""; artFrame = -9;
      if (!src) return;
      const im = new Image();
      im.onload = () => { if (art.src === src) { art.img = im; art.lum = null; art.born = performance.now(); artStatic = ""; artFrame = -9; } };
      im.onerror = () => { if (art.src === src) { art.key = null; art.src = ""; art.img = null; art.lum = null; artStatic = ""; } };
      im.src = src;
    }
    function sampleArt(nx, ny) {
      const c = document.createElement("canvas"); c.width = nx; c.height = ny;
      const g = c.getContext("2d", { willReadFrequently: true }), im = art.img;
      const k = Math.max(nx * FX / im.width, ny * FY / im.height), sw = nx * FX / k, sh = ny * FY / k;
      g.imageSmoothingQuality = "high";
      g.drawImage(im, (im.width - sw) / 2, (im.height - sh) / 2, sw, sh, 0, 0, nx, ny);
      const d = g.getImageData(0, 0, nx, ny).data, lum = new Float32Array(nx * ny);
      for (let i = 0; i < lum.length; i++) lum[i] = (d[i * 4] * 0.35 + d[i * 4 + 1] * 0.5 + d[i * 4 + 2] * 0.15) / 255;
      const sorted = Float32Array.from(lum).sort(), lo = sorted[Math.floor(lum.length * 0.03)], hi = sorted[Math.floor(lum.length * 0.98)];
      for (let i = 0; i < lum.length; i++) lum[i] = clamp((lum[i] - lo) / Math.max(0.08, hi - lo), 0, 1);
      art.lum = lum; art.nx = nx; art.ny = ny;
    }
    function vinyl(dx, dy, t) { // shown when a track has no cover
      const r = Math.hypot(dx, dy);
      if (r > 0.94 || r < 0.05) return 0;
      const a = Math.atan2(dy, dx) - t;
      if (r < 0.32) return 0.75 + 0.2 * Math.sign(Math.sin(a * 2));
      return 0.16 + 0.1 * Math.sin(r * 70) + 0.5 * Math.pow(Math.abs(Math.cos(a)), 14);
    }

    // Fine layer: a block of the page drawn with half-size characters. fn returns brightness 0..1.
    function fine(x, y, w, h, fn, glyph) {
      reserve(x, y, w, h);
      const px = ox + x * CW, py = oy + y * CH, nx = w * 2, ny = h * 2;
      ctx.fillStyle = BG; ctx.fillRect(px, py, w * CW, h * CH);
      for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) {
        const v = clamp(fn(i, j, nx, ny), 0, 1);
        if (v > 0.03) artAtlas.stamp(ctx, glyph ? glyph(v, i, j) : Math.max(1, Math.round(v * (RAMP.length - 1))), Math.round(v * (SHADES - 1)), px + i * FX, py + j * FY);
      }
    }
    const hash = (i, j) => ((i * 7919 + j * 104729 + ((i * j) % 31) * 613) % 997) / 997;

    let spin = 0, glitch = 0, bands = [], lastPeak = 0;
    let frameNo = 0, artFrame = -9, artSeenFrame = -9, artStatic = "";
    function drawArt(x, y, w, h, now, playing) {
      const reveal = clamp((now - art.born) / 900, 0, 1);
      const staticKey = !playing && reveal >= 1 && glitch <= 0 ? (art.key || "") + "|" + art.src + "|" + (art.img ? 1 : 0) + "|" + x + "," + y + "," + w + "," + h : "";
      if (staticKey && staticKey === artStatic && artSeenFrame === frameNo - 1) { artSeenFrame = frameNo; reserve(x, y, w, h); return; }
      // The cover is the most expensive part, so it redraws every other frame.
      if (artFrame === frameNo - 1 && artSeenFrame === frameNo - 1) { artSeenFrame = frameNo; reserve(x, y, w, h); return; }
      artFrame = artSeenFrame = frameNo;
      const nx = w * 2, ny = h * 2;
      if (art.img && (!art.lum || art.nx !== nx || art.ny !== ny)) sampleArt(nx, ny);
      if (playing) spin += 0.12;
      const lv = levels.master || 0, peak = mixer && mixer.master ? mixer.master.p : 0;
      if (playing && !calm && peak - lastPeak > 0.16 && glitch <= 0) { // a hard hit tears a few rows sideways
        glitch = 3; bands = [0, 1, 2].map(() => ({ at: Math.random() * ny, h: 1 + Math.random() * 4, by: Math.round((Math.random() - 0.5) * 18) }));
      }
      lastPeak = peak; glitch--;
      const beat = playing ? 0.84 + 0.34 * lv : 0.5, scan = (now / 45) % (ny * 1.6), edge = nx * 0.3, k = Math.min(nx * FX, ny * FY) / 2;
      fine(x, y, w, h, (i, j) => {
        let si = i; if (glitch > 0) for (const b of bands) if (j >= b.at && j < b.at + b.h) si = clamp(i + b.by, 0, nx - 1);
        // New covers resolve out of static.
        if (reveal < 1 && hash(i, j) > reveal) return Math.random() * 0.5;
        let v = (art.lum ? art.lum[j * nx + si] : vinyl((i + 0.5 - nx / 2) * FX / k, (j + 0.5 - ny / 2) * FY / k, spin)) * beat;
        if (playing && Math.abs(j - scan) < 1) v += 0.1;
        // The right side comes apart into loose characters.
        const t = (nx - i) / edge;
        if (art.lum && t < 1) { if (hash(i, j) > t * 1.25) return 0; v *= 0.35 + 0.65 * t; }
        return v;
      });
      artStatic = !playing && reveal >= 1 && glitch <= 0 ? (art.key || "") + "|" + art.src + "|" + (art.img ? 1 : 0) + "|" + x + "," + y + "," + w + "," + h : "";
    }

    // ---- title: poster lettering filled with small characters ----
    function drawTitle(text, x, y, w, h, now) {
      const H = h * CH, W = w * CW, key = text + "|" + H + "|" + W, A = titleAtlas;
      if (strip.key !== key) {
        const face = px => "400 " + Math.round(px) + "px Impact, 'Arial Black', sans-serif";
        const m = document.createElement("canvas"); let g = m.getContext("2d");
        g.font = face(H * 0.92);
        const over = (g.measureText(text).width + 24) / W; // slightly too long shrinks, much too long scrolls
        const font = face(H * 0.92 / (over > 1 && over < 1.45 ? over : 1)); g.font = font; const tw = Math.min(6000, Math.ceil(g.measureText(text).width) + 12);
        const gw = Math.ceil(tw / A.w), gh = Math.floor(H / A.h);
        m.width = gw * A.w; m.height = gh * A.h; g = m.getContext("2d", { willReadFrequently: true });
        g.font = font; g.fillStyle = "#fff"; g.textBaseline = "middle"; g.fillText(text, 2, m.height * 0.54);
        const d = g.getImageData(0, 0, m.width, m.height).data;
        const c = document.createElement("canvas"); c.width = m.width + 10; c.height = m.height; const o = c.getContext("2d");
        o.globalAlpha = 0.35; o.drawImage(m, 10, 0); o.globalAlpha = 1; o.drawImage(m, 0, 0); o.globalCompositeOperation = "source-in"; o.fillStyle = shade(0.42); o.fillRect(0, 0, c.width, c.height); o.globalCompositeOperation = "source-over";
        for (let j = 0; j < gh; j++) for (let i = 0; i < gw; i++) {
          let s = 0; for (let v = 0; v < A.h; v += 2) for (let u = 0; u < A.w; u += 2) s += d[((j * A.h + v) * m.width + i * A.w + u) * 4 + 3];
          s /= 255 * Math.ceil(A.h / 2) * Math.ceil(A.w / 2);
          if (s > 0.3) A.stamp(o, s > 0.8 ? RAMP.length - 1 - ((i * 31 + j * 17) % 4) : Math.max(4, Math.round(s * 11)), Math.round((1 - j / gh * 0.3) * (SHADES - 1)), i * A.w, j * A.h);
        }
        strip = { key, c, born: now };
      }
      const px = ox + x * CW, py = oy + y * CH;
      ctx.save(); ctx.beginPath(); ctx.rect(px, py, W, H); ctx.clip();
      ctx.fillStyle = BG; ctx.fillRect(px, py, W, H);
      if (strip.c.width <= W) ctx.drawImage(strip.c, px, py);
      else { // too long: hold, then scroll round
        const loop = strip.c.width + 120, off = Math.max(0, (now - strip.born) / 1000 - 2.5) * 70 % loop;
        ctx.drawImage(strip.c, Math.round(px - off), py); ctx.drawImage(strip.c, Math.round(px - off + loop), py);
      }
      ctx.restore();
    }

    // ---- character grid ----
    const GLASS = "\u0001"; // cells painted by drawArt/drawTitle
    let clipTop = 0, clipEnd = Infinity; // rows a scrolled list may draw in
    function put(x, y, s, color, bg) {
      if (y < clipTop || y >= Math.min(rows, clipEnd)) return;
      for (const c of s) {
        if (x >= 0 && x < cols) next[y * cols + x] = c + "|" + color + "|" + (bg || "");
        x++;
        if (wide(c)) { if (x < cols) next[y * cols + x] = GLASS; x++; }
      }
    }
    const reserve = (x, y, w, h) => { for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) next[(y + j) * cols + x + i] = GLASS; };
    const EIGHTHS = "▁▂▃▄▅▆▇█";
    function paintCell(i, cell) {
      const x = ox + (i % cols) * CW, y = oy + ((i / cols) | 0) * CH;
      const [c, color, bg] = cell ? cell.split("|", 1)[0] === "" ? ["|", ...cell.slice(2).split("|")] : cell.split("|") : [" ", "", ""];
      ctx.fillStyle = bg || BG; ctx.fillRect(x, y, wide(c) ? CW * 2 : CW, CH);
      if (c === " ") return;
      ctx.fillStyle = color;
      const e = EIGHTHS.indexOf(c);
      if (e >= 0) { const h = Math.round(CH * (e + 1) / 8); ctx.fillRect(x, y + CH - h, CW, h); return; }
      ctx.fillText(c, x, y + 21);
    }
    function flush() {
      ctx.font = "600 24px " + FONT; ctx.textBaseline = "alphabetic"; ctx.textAlign = "left";
      for (let i = 0; i < next.length; i++) if (next[i] !== prev[i]) { if (next[i] !== GLASS) paintCell(i, next[i]); }
      const t = prev; prev = next; next = t; next.fill(undefined);
    }

    // ---- widgets ----
    const isDown = id => pressed === id && performance.now() < pressedUntil;
    const tri = (u, v, a, b) => u >= Math.min(a, b) && u <= Math.max(a, b) && Math.abs(v - 0.5) < 0.5 * Math.abs((u - b) / (a - b));
    const box = (u, a, b) => u >= a && u <= b;
    const ICONS = {
      play: (u, v) => tri(u, v, 0.14, 0.98),
      pause: (u) => box(u, 0.14, 0.4) || box(u, 0.6, 0.86),
      next: (u, v) => tri(u, v, 0.04, 0.78) || box(u, 0.8, 0.98),
      prev: (u, v) => tri(u, v, 0.96, 0.22) || box(u, 0.02, 0.2),
      more: (u, v) => Math.abs(u - (0.75 - Math.abs(v - 0.5))) < 0.17,
    };
    // Shapes cut out of dense characters. size is the fraction of the block's height it fills.
    function icon(name, x, y, w, h, size, id, live) {
      const A = titleAtlas, H = h * CH * size, W = Math.min(H, w * CW), px = ox + (x + w / 2) * CW - W / 2, py = oy + (y + h / 2) * CH - H / 2, f = ICONS[name], down = isDown(id);
      reserve(x, y, w, h); ctx.fillStyle = BG; ctx.fillRect(ox + x * CW, oy + y * CH, w * CW, h * CH);
      const nx = Math.floor(W / A.w), ny = Math.floor(H / A.h);
      ctx.fillStyle = down ? RED : live ? shade(0.42) : FAINT;
      for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) if (f((i + 0.5) / nx, (j + 0.5) / ny)) ctx.fillRect(px + i * A.w, py + j * A.h, A.w + 0.5, A.h + 0.5);
      for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) if (f((i + 0.5) / nx, (j + 0.5) / ny))
        A.stamp(ctx, RAMP.length - 1 - ((i * 31 + j * 17) % 4), down ? SHADES - 1 : live ? Math.round((1 - j / ny * 0.3) * (SHADES - 1)) : 2, px + i * A.w, py + j * A.h);
    }
    function heading(x, y, w, a, b, pick) {
      a = fit(a, w); put(x, y, a, HOT);
      b = b && w - len(a) > 8 ? fit(b.toUpperCase(), w - len(a) - 6 - (pick ? 2 : 0)) + (pick ? (outs.open ? " \u25b2" : " \u25bc") : "") : "";
      const fill = w - len(a) - 2 - (b ? len(b) + 1 : 0);
      for (let i = 0; i < fill; i++) put(x + len(a) + 1 + i, y, i % 6 ? "-" : "+", FAINT);
      if (b) put(x + w - len(b), y, b, pick ? (outs.open || isDown("outputs") ? HOT : RED) : DIM);
      if (b && pick) hits.push({ x: x + w - len(b) - 1, y: y - 1, w: len(b) + 2, h: 2.9, id: "outputs", tap: pick });
    }
    // Slow sparks in the empty space; louder music lifts more of them.
    const sparks = Array.from({ length: 46 }, () => ({ x: Math.random(), y: Math.random(), s: 0.3 + Math.random(), c: ".:'*,"[(Math.random() * 5) | 0] }));
    function embers() {
      const lv = levels.master || 0;
      sparks.forEach((e, i) => {
        if (!calm) { e.y -= e.s * (0.0025 + lv * 0.007); e.x += Math.sin(e.y * 20 + i) * 0.0006; }
        if (e.y < 0) { e.y = 1; e.x = Math.random(); }
        put(Math.floor(e.x * cols), Math.floor(e.y * rows), e.c, i / sparks.length < 0.35 + lv ? DIM : FAINT);
      });
    }

    function drawPlayer(x, y, w, h, now) {
      const m = media, playing = !!(m && m.playing), full = w >= 90, narrow = w < 40;
      let tx, ty, tw, bx = x, bw = w, wy; // text column, controls column, first free row for the waveform
      if (full) { const a = Math.min(h * 2, w - 44); drawArt(x, y, a, h, now, playing); tx = x + a + 1; tw = w - a - 1; ty = y; bx = tx; bw = tw; }
      else if (narrow) { const a = h - 11; drawArt(x, y, w, a, now, playing); tx = x; tw = w; ty = y + a; }
      else if (h >= 20) { const a = Math.min(26, w - 22); drawArt(x, y, a, h - 13, now, playing); tx = x + a + 1; tw = w - a - 1; ty = y; }
      else { const a = Math.min(h * 2, w - 28); drawArt(x, y, a, h, now, playing); tx = x + a + 1; tw = w - a - 1; ty = y; bx = tx; bw = tw; }
      const roomy = full || (!narrow && h >= 20), titleH = full ? 6 : roomy ? 5 : 4;
      if (roomy) { heading(tx, ty, tw, playing ? "NOW PLAYING" : m ? "PAUSED" : "SILENCE", m && m.source ? m.source.replace(/\.exe$/i, "").split(/[!_]/)[0] : ""); ty += 2; }
      reserve(tx, ty, tw, titleH);
      drawTitle((m ? m.title || "Untitled" : "No signal").toUpperCase(), tx, ty, tw, titleH, now); ty += titleH + (roomy ? 1 : 0);
      put(tx, ty++, fit(m ? m.artist || "Unknown artist" : "Waiting for a song", tw), HOT);
      if (roomy && m && m.album && m.album !== m.title) put(tx, ty, fit(m.album, tw), DIM);
      ty++;
      wy = full ? ty + 1 : roomy ? y + h - 12 : ty;
      const by = y + h - 3, py = by - (roomy ? 2 : 1), wh = Math.min(8, py - wy - (roomy ? 1 : 0));
      if (wh >= 2) drawWave(bx, wy, bw, wh, playing, now);
      if (m && m.dur > 0) drawProgress(bx, py, bw, by + 1, m, now);
      const side = Math.min(16, Math.floor(bw / 3.4)), mid = 8, cx = bx + (bw >> 1), gap = Math.max(4, Math.min(9, (bw >> 1) - mid / 2 - 6));
      const key = (name, id, kx, kw, size) => { icon(name, kx, by, kw, 3, size, id, !!m); hits.push({ x: kx - 1, y: by - 0.5, w: kw + 2, h: 3.5, id, tap: () => m && command(id) }); };
      const sw = Math.min(6, gap);
      key("prev", "prev", cx - mid / 2 - sw - (gap > 8 ? 3 : 0), sw, 0.72); key(playing ? "pause" : "play", "toggle", cx - mid / 2, mid, 0.95); key("next", "next", cx + mid / 2 + (gap > 8 ? 3 : 0), sw, 0.72);
      if (m && bw >= 48) {
        const word = (id, on, label, kx) => { put(kx, by + 1, label, isDown(id) || on ? HOT : DIM); hits.push({ x: kx - 1, y: by, w: 8, h: 3, id, tap: () => command(id) }); };
        if (m.canShuffle) word("shuffle", m.shuffle, "SHUF", bx + 8);
        if (m.canRepeat) word("repeat", m.repeat !== "none", m.repeat === "track" ? "RPT1" : "RPT", bx + bw - 13);
      }
    }
    function position(m, now) {
      let pos = m.pos + (m.playing ? (now - stateAt) / 1000 : 0);
      if (drag && drag.kind === "seek") pos = drag.v * m.dur;
      else if (held.seek && now < held.seek.until) pos = held.seek.v * m.dur;
      return clamp(pos, 0, m.dur);
    }
    function drawProgress(x, y, w, ty, m, now) {
      const pos = position(m, now);
      const n = Math.round(pos / m.dur * (w - 1));
      for (let i = 0; i < w; i++) put(x + i, y, i < n ? "=" : i === n ? "█" : i % 6 ? "-" : "+", i === n ? HOT : i < n ? shade(0.35 + 0.4 * i / Math.max(1, n)) : FAINT);
      put(x, ty, time(pos), HOT); const e = "-" + time(m.dur - pos); put(x + w - e.length, ty, e, DIM);
      if (m.canSeek) hits.push({ x, y: y - 1.2, w, h: 2.7, id: "seek", seek: true });
    }
    // Reactive crimson visualizers: tap to cycle SPECTRUM -> MIRROR -> WAVE -> PULSE -> FIRE -> MATRIX.
    const visBars = [], visPeaks = [], visRings = [], visRain = [];
    let visFire = { nx: 0, ny: 0, a: null };
    let visPrevLv = 0, visLastAt = 0, visRingAt = 0;
    function drawVisBadge(x, y, now) {
      if (now >= visBadgeUntil) return;
      const idx = VIS_MODES.indexOf(visMode) + 1;
      const label = " " + visMode.toUpperCase() + " " + idx + "/" + VIS_MODES.length + " ";
      const px = ox + x * CW + 4, py = oy + y * CH + 4;
      ctx.save();
      ctx.font = "700 18px " + FONT;
      const tw = ctx.measureText(label).width;
      ctx.fillStyle = BG; ctx.fillRect(px - 2, py - 2, tw + 4, 24);
      ctx.strokeStyle = RED; ctx.lineWidth = 1.5; ctx.strokeRect(px - 2, py - 2, tw + 4, 24);
      ctx.fillStyle = HOT; ctx.textBaseline = "top"; ctx.textAlign = "left";
      ctx.fillText(label, px, py + 2);
      ctx.restore();
    }
    function updateBars(nbars, now, playing, energy, punch, lv, maxRecent) {
      const t = now / 1000;
      while (visBars.length < nbars) { visBars.push(0); visPeaks.push(0); }
      for (let b = 0; b < nbars; b++) {
        const u = nbars > 1 ? b / (nbars - 1) : 0.5;
        const center = 1 - Math.abs(u * 2 - 1);
        const histIdx = wave.length - 1 - Math.floor(Math.abs(u - 0.5) * 2 * Math.min(28, wave.length));
        const histV = histIdx >= 0 ? clamp((wave[histIdx] || 0) / maxRecent, 0, 1) : energy;
        let target;
        if (playing && (energy > 0.02 || lv > 0.002)) {
          const w1 = 0.5 + 0.5 * Math.sin(b * 0.62 + t * 6.4);
          const w2 = 0.5 + 0.5 * Math.cos(b * 1.17 - t * 4.3 + histV * 3.1);
          const w3 = 0.5 + 0.5 * Math.sin(b * 2.05 + t * 8.8);
          const shape = 0.34 + 0.66 * Math.pow(center, 0.55);
          const dyn = (energy * 0.58 + histV * 0.42) * (0.48 + 0.52 * (w1 * 0.5 + w2 * 0.35 + w3 * 0.15));
          target = clamp((dyn + punch * (0.35 + 0.65 * center)) * shape * 1.18, 0.08, 1);
        } else {
          target = 0.07 + 0.11 * (0.5 + 0.5 * Math.sin(b * 0.38 - t * 1.9)) * (0.45 + 0.55 * center);
        }
        visBars[b] = target > visBars[b] ? visBars[b] + (target - visBars[b]) * 0.62 : visBars[b] * 0.8 + target * 0.2;
        if (visBars[b] >= visPeaks[b]) visPeaks[b] = visBars[b];
        else visPeaks[b] = Math.max(visBars[b], visPeaks[b] - (playing ? 0.032 : 0.015));
      }
    }
    function drawWave(x, y, w, h, playing, now) {
      const nx = w * 2, ny = h * 2;
      hits.push({ x, y, w, h, id: "vis", tap: toggleVis });
      const recent = wave.slice(-Math.min(90, Math.max(24, nx)));
      const maxRecent = Math.max(0.06, ...recent);
      const lv = levels.master || 0;
      const rawPeak = mixer && mixer.master ? mixer.master.p : 0;
      const energy = playing ? clamp((lv * 0.7 + rawPeak * 0.3) / maxRecent, 0, 1.15) : 0;
      const punch = playing ? clamp((lv - visPrevLv) * 5.5, 0, 0.75) : 0;
      if (now - visLastAt > 35) { visPrevLv = lv; visLastAt = now; }

      if (visMode === "wave") {
        const hi = Math.max(0.03, ...wave.slice(-nx));
        const lo = Math.min(...wave.slice(-nx).filter(v => v > 0), hi) * 0.65;
        const at = i => {
          const v = wave[wave.length - nx + i] || 0;
          if (!playing && !v) return 0.12 + 0.07 * Math.sin(i * 0.16 + now / 520);
          const n = v ? clamp(0.14 + 0.86 * (v - lo) / Math.max(0.015, hi - lo), 0, 1) : 0.08;
          return n * (0.85 + 0.15 * Math.sin(i * 0.25 - now / 180));
        };
        const tSec = now / 320;
        fine(x, y, w, h, (i, j) => {
          const smooth = (at(i - 2) + at(i - 1) * 2 + at(i) * 3 + at(i + 1) * 2 + at(i + 2)) / 9;
          const k = clamp(Math.pow(smooth, 0.92) * (playing ? 0.96 : 0.35), 0.05, 0.98);
          const d = Math.abs(j + 0.5 - ny / 2) / (ny / 2);
          if (d > k) {
            const crest = d - k < 1.35 / (ny / 2);
            if (playing && crest && smooth > 0.35) return 0.95;
            return j === ny >> 1 && i % 2 === 0 ? 0.15 : 0;
          }
          const spine = 1 - d / Math.max(k, 0.02);
          const shimmer = 0.08 * Math.sin(i * 0.35 - tSec + j * 0.7);
          const edgeHot = d > k * 0.78 ? 0.28 : 0;
          return clamp((playing ? 0.92 : 0.42) * (0.28 + 0.62 * spine + edgeHot) + shimmer, 0, 1);
        });
      } else if (visMode === "mirror") {
        // Center-out symmetrical EQ bars with dual top & bottom white-hot peak-hold caps.
        const stride = 3, nbars = Math.max(6, Math.floor((nx + 1) / stride));
        const padX = Math.floor((nx - (nbars * stride - 1)) / 2);
        const mid = (ny - 1) / 2, half = Math.max(1.5, mid);
        updateBars(nbars, now, playing, energy, punch, lv, maxRecent);
        fine(x, y, w, h, (i, j) => {
          const bi = i - padX;
          const dist = Math.abs(j - mid);
          if (bi < 0) return dist < 0.6 && i % 2 === 0 ? 0.18 : 0;
          const b = (bi / stride) | 0;
          if (b >= nbars || bi % stride === 2) return dist < 0.6 && i % 2 === 0 ? 0.18 : 0;
          const bh = visBars[b] * half, ph = visPeaks[b] * half;
          if (playing && ph >= 0.9 && Math.abs(dist - ph) < 0.65) return 1.0;
          if (dist <= bh) {
            const frac = dist / Math.max(1, half);
            return clamp(playing ? 0.42 + 0.52 * frac : 0.24 + 0.28 * frac, 0, 0.92);
          }
          return dist < 0.6 ? 0.22 : 0;
        });
      } else if (visMode === "pulse") {
        // Expanding concentric shockwave rings + reactive central bass core.
        const shouldSpawn = playing
          ? (punch > 0.14 && now - visRingAt > 180) || (energy > 0.25 && now - visRingAt > 520)
          : now - visRingAt > 1800;
        if (shouldSpawn) {
          visRingAt = now;
          visRings.push({ r: 0.05, v: playing ? 0.032 + energy * 0.04 : 0.015, power: playing ? clamp(0.65 + punch + energy * 0.35, 0.5, 1) : 0.42 });
          if (visRings.length > 7) visRings.shift();
        }
        for (let k = visRings.length - 1; k >= 0; k--) {
          visRings[k].r += visRings[k].v;
          if (visRings[k].r > 1.25) visRings.splice(k, 1);
        }
        const cx = (nx - 1) / 2, cy = (ny - 1) / 2, rx = Math.max(1, nx * 0.5), ry = Math.max(1, ny * 0.58);
        const coreR = playing ? 0.14 + energy * 0.22 + punch * 0.16 : 0.12 + 0.04 * Math.sin(now / 500);
        const t = now / 450;
        fine(x, y, w, h, (i, j) => {
          const dx = (i - cx) / rx, dy = (j - cy) / ry;
          const r = Math.hypot(dx, dy);
          let val = 0;
          if (r < coreR) val = Math.max(val, clamp((playing ? 1.0 : 0.55) * (1 - r / coreR * 0.45), 0, 1));
          for (const ring of visRings) {
            const diff = Math.abs(r - ring.r);
            if (diff < 0.085) {
              const fade = clamp(1 - ring.r * 0.72, 0.15, 1);
              val = Math.max(val, ring.power * fade * (1 - diff / 0.085));
            }
          }
          if (val < 0.06 && Math.abs(dy) < 0.12 && i % 4 === 0) {
            val = 0.12 + 0.08 * Math.sin(i * 0.2 - t);
          }
          return clamp(val, 0, 1);
        });
      } else if (visMode === "fire") {
        // Roaring audio-reactive ASCII flames fueled by live audio energy & bass punches.
        if (visFire.nx !== nx || visFire.ny !== ny || !visFire.a) {
          visFire = { nx, ny, a: new Float32Array(nx * ny) };
        }
        const a = visFire.a;
        const reach = playing ? clamp(0.28 + energy * 0.85 + punch * 0.55, 0.2, 1.15) : 0.24;
        const cool = 1.65 / Math.max(2, reach * ny);
        for (let j = 0; j < ny - 1; j++) {
          for (let i = 0; i < nx; i++) {
            const from = clamp(i + ((Math.random() * 3) | 0) - 1, 0, nx - 1);
            a[j * nx + i] = Math.max(0, a[(j + 1) * nx + from] - Math.random() * cool);
          }
        }
        for (let i = 0; i < nx; i++) {
          const u = i / Math.max(1, nx - 1);
          const center = 0.55 + 0.45 * (1 - Math.abs(u * 2 - 1));
          const spark = playing ? (0.55 + 0.45 * energy + punch * 0.4) * center : 0.35 + 0.25 * Math.random();
          a[(ny - 1) * nx + i] = Math.random() < (playing ? 0.88 : 0.55) ? clamp(spark * (0.75 + Math.random() * 0.35), 0, 1) : 0.15;
        }
        fine(x, y, w, h, (i, j) => a[j * nx + i]);
      } else if (visMode === "matrix") {
        // Audio-reactive falling crimson phosphor data streams that surge on beats.
        const colsR = Math.max(8, Math.floor(nx / 2));
        while (visRain.length < colsR) {
          visRain.push({ y: Math.random() * ny, sp: 0.25 + Math.random() * 0.55, len: 3 + Math.random() * 5 });
        }
        const boost = playing ? 0.65 + energy * 1.45 + punch * 1.2 : 0.32;
        for (let c = 0; c < colsR; c++) {
          const d = visRain[c];
          d.y += d.sp * boost;
          if (d.y - d.len > ny) {
            d.y = -Math.random() * 3;
            d.sp = 0.25 + Math.random() * 0.6;
            d.len = clamp(3 + Math.random() * 4 + (playing ? energy * 5 : 0), 3, ny + 2);
          }
        }
        fine(x, y, w, h, (i, j) => {
          if (i % 2 === 1) return 0;
          const d = visRain[(i >> 1) % colsR];
          const tail = d.y - j;
          if (tail < 0 || tail > d.len) return 0;
          if (tail < 1.1) return playing ? 1.0 : 0.62;
          const fade = 1 - tail / d.len;
          return clamp((playing ? 0.82 : 0.42) * fade * fade + 0.08, 0, 0.9);
        });
      } else {
        // SPECTRUM mode (default): crisp 2-subcell EQ bars with floating hot-white peak caps & subtle reflection.
        const stride = 3, nbars = Math.max(6, Math.floor((nx + 1) / stride));
        const padX = Math.floor((nx - (nbars * stride - 1)) / 2);
        const refH = ny >= 8 ? Math.max(2, Math.floor(ny * 0.24)) : 0;
        const baseRow = ny - refH - 1;
        const barMaxH = Math.max(2, baseRow);
        updateBars(nbars, now, playing, energy, punch, lv, maxRecent);

        fine(x, y, w, h, (i, j) => {
          const bi = i - padX;
          if (bi < 0) return j === baseRow && i % 2 === 0 ? 0.14 : 0;
          const b = (bi / stride) | 0;
          if (b >= nbars || bi % stride === 2) return j === baseRow && i % 2 === 0 ? 0.14 : 0;

          const bh = visBars[b] * barMaxH;
          const ph = visPeaks[b] * barMaxH;

          if (j <= baseRow) {
            const dist = baseRow - j;
            const capRow = Math.round(ph);
            if (playing && capRow >= 1 && dist === capRow) return 1.0;
            if (dist <= bh) {
              const frac = dist / Math.max(1, barMaxH);
              const tip = bh - dist < 1.1 ? 0.2 : 0;
              return clamp((playing ? 0.32 + 0.58 * frac + tip : 0.22 + 0.32 * frac), 0, 0.94);
            }
            return j === baseRow ? 0.18 : 0;
          }
          const rdist = j - baseRow;
          if (rdist <= bh * 0.42) {
            return clamp((playing ? 0.38 : 0.2) * (1 - rdist / Math.max(1, refH + 0.5)), 0, 0.42);
          }
          return 0;
        });
      }
      drawVisBadge(x, y, now);
    }

    // Muted and turned-down apps stay, or there would be no way to bring them back.
    const isQuiet = a => { const k = held[a.id], now = performance.now(); return !(a.m || a.v < 0.01 || now - (heard[a.id] || -1e9) < QUIET_MS || (k && now - k.until < QUIET_MS) || (drag && drag.id === a.id)); };
    function channels() {
      const list = mixer.apps.filter(a => showQuiet || !isQuiet(a)).sort((a, b) => (seen[b.id] ? 1 : 0) - (seen[a.id] ? 1 : 0));
      if (mixer.master) list.unshift({ ...mixer.master, id: "master", name: "Master", active: true });
      const now = performance.now();
      return list.map(c => {
        const k = held[c.id]; if (k && now < k.until) c = { ...c, ...k.set };
        return c;
      });
    }
    function setVolume(id, set) {
      const k = held[id] = held[id] || { set: {} };
      Object.assign(k.set, set); k.until = performance.now() + 700;
      if ("m" in set) { post("/volume", { id, m: set.m }); return; }
      k.want = set.v;
      if (k.busy) return;             // one request in flight; the newest value goes next
      k.busy = true;
      (async () => { while (k.want !== undefined) { const v = k.want; k.want = undefined; await post("/volume", { id, v }); } k.busy = false; })();
    }
    // The right-hand pane's title doubles as the switch between its views.
    function paneHeading(x, y, w, choice, right, pick) {
      if (!choice) { heading(x, y, w, side.toUpperCase(), right, pick); return; }
      heading(x + 27, y, w - 27, "", right, pick);
      [["mixer", "MIXER", 0, 8], ["library", "LIBRARY", 8, 10], ["lyrics", "LYRICS", 18, 9]].forEach(([v, label, at, span]) => {
        const on = side === v; put(x + at, y, on ? "[" + label + "]" : " " + label + " ", on ? BG : SUB, on ? RED : BTN_BG);
        hits.push({ x: x + at - 0.5, y: y - 1, w: span, h: 2.9, id: "side" + v, tap: () => choose(v) });
      });
    }
    function noHelper(x, y, w) {
      (online === null ? ["Connecting..."] : ["Volume helper is not running.", "", "Start AudioDeckHelper.exe", "and this fills in by itself."]).forEach((t, i) => put(x, y + i, fit(t, w), i ? SUB : HOT));
    }
    function drawMixer(x, y, w, h, choice) {
      const quiet = mixer ? mixer.apps.filter(isQuiet).length : 0, label = showQuiet ? "HIDE QUIET" : quiet ? "+" + quiet + " QUIET" : "";
      paneHeading(x, y, label ? w - label.length - 2 : w, choice, mixer ? mixer.device || "No output" : "", mixer && toggleOutputs);
      if (label) {
        put(x + w - label.length, y, label, isDown("quiet") ? HOT : RED);
        hits.push({ x: x + w - label.length - 2, y: y - 1, w: label.length + 3, h: 2.9, id: "quiet", tap: () => { showQuiet = !showQuiet; page = 0; try { localStorage.setItem("audio-deck-quiet", showQuiet ? "show" : "hide"); } catch (_) { } } });
      }
      if (!mixer) { noHelper(x, y + 2, w); return; }
      const vertical = h >= 11 && w >= 40, all = channels(), lead = h >= 16 ? 2 : 1, top = y + lead, rh = h - lead;
      if (outs.open) { drawOutputs(x, top, w, rh); note(x, y + h, w); return; }
      const count = cw => vertical ? Math.floor((cw - 2) / 10) : Math.floor(rh / 2);
      let per = count(w), iw = w;
      if (all.length > per) { iw = w - 6; per = count(iw); }
      const pages = Math.max(1, Math.ceil((all.length - 1) / Math.max(1, per - 1))); page %= pages;
      const show = [all[0], ...all.slice(1 + page * (per - 1), 1 + (page + 1) * (per - 1))].filter(Boolean);
      // Master burns wider than the rest.
      const n = Math.max(show.length, pages > 1 ? per : 0), slot = Math.min(15, (iw - 2) / n);
      show.forEach((c, i) => vertical ? flame(c, x + Math.round(i * slot) + (i ? 3 : 0), top, Math.floor(slot) - 2 + (i ? 0 : 3), rh) : bar(c, x, top + i * 2, iw));
      if (pages > 1) {
        const my = top + ((rh - 3) >> 1);
        icon("more", x + w - 4, my, 4, 3, 0.6, "page", true); put(x + w - 4, my + 3, (page + 1) + "/" + pages, DIM);
        hits.push({ x: x + w - 5, y: top, w: 6, h: rh, id: "page", tap: () => { page++; } });
      }
      note(x, y + h, w);
    }
    // Tapping the output's name lists every output Windows has, to switch between them.
    const outs = { open: false, items: [], scroll: 0, at: 0, busy: false, error: "" };
    const toggleOutputs = () => { outs.open = !outs.open; outs.scroll = 0; outs.at = 0; lib.vel = 0; };
    async function loadOutputs() {
      outs.busy = true;
      try { const r = await fetch(API + "/outputs", { signal: AbortSignal.timeout(5000) }); if (!r.ok) throw new Error("helper answered " + r.status); outs.items = (await r.json()).items; outs.error = ""; }
      catch (_) { outs.error = "Could not read the outputs. The volume helper may need an update."; }
      outs.busy = false; outs.at = performance.now();
    }
    function useOutput(o) {
      outs.open = false; if (o.on) return;
      ask("/output", { id: o.id }, "NOW ON " + o.name, "Windows did not switch to " + o.name);
    }
    function drawOutputs(x, y, w, h) {
      if (!outs.busy && (!outs.at || performance.now() - outs.at > 2500)) loadOutputs(); // plugged in or out while open
      if (!outs.items.length || outs.error) { twoLines(outs.error || (outs.at ? "No outputs found." : "Loading..."), w).forEach((t, i) => put(x, y + i, t, HOT)); return; }
      const across = w >= 70 ? 2 : 1, cw = across > 1 ? (w - 4) >> 1 : w - 2, off = scroller(outs, Math.ceil(outs.items.length / across) * 3, x, y, w, h);
      clipTop = y; clipEnd = y + h;
      outs.items.forEach((o, i) => {
        const ox = x + (i % across) * (cw + 2), oy = y + Math.floor(i / across) * 3 - off, id = "out" + o.id, [, name, by] = o.name.match(/^(.*?) \((.*)\)$/) || [0, o.name, ""], hot = o.on || isDown(id);
        put(ox, oy, o.on ? "[x]" : "[ ]", o.on ? HOT : RED); put(ox + 4, oy, fit(name, cw - 4), hot ? BG : HOT, hot ? RED : ""); put(ox + 4, oy + 1, fit(by, cw - 4), RED);
        const a = Math.max(y, oy - 0.5), b = Math.min(y + h, oy + 2.5); if (b > a) hits.push({ x: ox - 0.5, y: a, w: cw, h: b - a, id, list: outs, tap: () => useOutput(o) });
      });
      clipTop = 0; clipEnd = Infinity;
    }
    // Shared by every list: glides, stays in range, takes swipes and draws the scrollbar. Returns the first row to show.
    function scroller(P, total, x, y, w, h) {
      const max = Math.max(0, total - h);
      if (!drag && Math.abs(lib.vel) > 0.02) { P.scroll += lib.vel; lib.vel *= 0.9; }
      P.scroll = clamp(P.scroll, 0, max);
      hits.push({ x, y, w, h, id: "list", list: P });
      if (max) { const t = Math.max(2, Math.round(h * h / total)), ty = Math.round(P.scroll / max * (h - t)); for (let j = 0; j < h; j++) put(x + w - 1, y + j, j >= ty && j < ty + t ? "#" : ":", j >= ty && j < ty + t ? RED : FAINT); }
      return Math.round(P.scroll);
    }
    function twoLines(t, w) {
      if (len(t) <= w) return [t];
      const cut = t.lastIndexOf(" ", w);
      return cut > 0 ? [t.slice(0, cut), fit(t.slice(cut + 1), w)] : [[...t].slice(0, w).join(""), fit([...t].slice(w).join(""), w)];
    }
    function meterColor(f) { return f > 0.85 ? HOT : f > 0.45 ? RED : DIM; }

    // Each app is a fire. The bright line is its volume, which is also as high as the flames can
    // reach; the app's real output level feeds them.
    const fires = {};
    function burn(id, nx, ny, reach) {
      let f = fires[id];
      if (!f || f.nx !== nx || f.ny !== ny) f = fires[id] = { nx, ny, a: new Float32Array(nx * ny), at: 0 };
      const now = performance.now(); if (now - f.at < 50) return f.a; f.at = now;
      const a = f.a, cool = 2 / Math.max(1.5, reach * ny);
      for (let j = 0; j < ny - 1; j++) for (let i = 0; i < nx; i++) {
        const from = clamp(i + ((Math.random() * 3) | 0) - 1, 0, nx - 1);
        a[j * nx + i] = Math.max(0, a[(j + 1) * nx + from] - Math.random() * cool);
      }
      for (let i = 0; i < nx; i++) a[(ny - 1) * nx + i] = reach > 0.01 ? 0.75 + Math.random() * 0.25 : 0;
      return a;
    }
    function flame(c, x, y, w, h) {
      const master = c.id === "master", small = h < 14, F = h - (small ? 4 : 6), fy = y + 1, live = c.active && !c.m, id = "mute:" + c.id;
      const pct = String(Math.round(c.v * 100));
      put(x, y, pct, c.m ? DIM : HOT);
      const reach = c.m ? 0 : c.v * Math.pow(levels[c.id] || 0, 0.42), heat = burn(c.id, w * 2, F * 2, reach);
      const line = clamp(Math.round((1 - c.v) * (F * 2 - 1)), 0, F * 2 - 1);
      fine(x, fy, w, F, (i, j, nx, ny) => {
        if (j === line) return c.m ? 0.35 : 1;
        if (j < line) return i % 4 === 0 && j % 2 === 0 ? 0.1 : 0;
        const bed = c.m ? (hash(i, j) < 0.3 ? 0.16 : 0) : (live || master ? 0.17 : 0.12) + 0.14 * j / ny;
        return Math.max(bed, heat[j * nx + i]);
      }, (v, i, j) => j === line ? 6 : v < 0.32 ? 3 : Math.round(v * (RAMP.length - 1)));
      (small ? [fit(c.name.toUpperCase(), w + 1)] : twoLines(c.name.toUpperCase(), w + 1)).forEach((t, i) => put(x, y + F + 1 + i, t, master ? HOT : live ? RED : DIM));
      put(x, y + h - 1 - (small ? 0 : 1), c.m ? "[MUTED]" : "[MUTE]", isDown(id) || c.m ? HOT : DIM);
      hits.push({ x: x - 1, y: y, w: w + 2, h: h - 3, id: "vol:" + c.id, vol: c, span: -F * CH });
      hits.push({ x: x - 1, y: y + h - 3, w: w + 2, h: 3, id, tap: () => setVolume(c.id, { m: !c.m }) });
    }
    function bar(c, x, y, w) {
      const nw = clamp(Math.floor(w * 0.24), 8, 16), bx = x + nw + 1, bw = w - nw - 1 - 5 - 7, live = c.active && !c.m;
      put(x, y, fit(c.name.toUpperCase(), nw), c.id === "master" ? HOT : live ? RED : DIM);
      const n = Math.round(c.v * bw);
      put(bx, y, (c.m ? "x" : "#").repeat(n), c.m ? FAINT : live ? RED : DIM); if (n && !c.m) put(bx + n - 1, y, "█", HOT);
      put(bx + n, y, ".".repeat(bw - n), DIM);
      const k = Math.round((levels[c.id] || 0) * bw); for (let i = 0; i < k; i++) put(bx + i, y + 1, "▔", meterColor(i / bw));
      put(bx + bw + 1, y, String(Math.round(c.v * 100)).padStart(3), c.m ? DIM : HOT);
      const id = "mute:" + c.id, down = isDown(id);
      put(x + w - 6, y, c.m ? "[OFF]" : "[ON ]", down ? BG : c.m ? HOT : DIM, down ? RED : "");
      hits.push({ x, y: y - 0.25, w: w - 7, h: 2, id: "vol:" + c.id, vol: c, span: bw * CW });
      hits.push({ x: x + w - 7, y: y - 0.25, w: 7, h: 2, id, tap: () => setVolume(c.id, { m: !c.m }) });
    }

    // ---- Spotify library ----
    const lib = { section: "playlists", searchTab: "all", open: null, q: "", find: "", phys: false, want: false, direct: 0, n: 0, rev: 0, pages: {}, note: null, vel: 0, timer: 0 };
    const SECTIONS = [["search", "SEARCH"], ["playlists", "PLAYLISTS"], ["liked", "LIKED"], ["recent", "RECENT"], ["albums", "ALBUMS"]];
    const SEARCH_TABS = [["all", "ALL"], ["songs", "SONGS"], ["playlists", "LISTS"], ["albums", "ALBUMS"], ["artists", "ARTISTS"]];
    const say = (text, bad) => { lib.note = { text, bad, until: performance.now() + (bad ? 4500 : 2200) }; };

    // Playlist cover cache: pre-rendered 84x84 Red-Black ASCII duotone tiles matching AudioDeck's exact --ad-* palette.
    const plCovers = new Map();
    const plCoverQueue = [];
    let plCoverActive = 0, vinylTile = null;
    function renderCoverTile(im, pw, ph) {
      const c = document.createElement("canvas"); c.width = pw; c.height = ph;
      const g = c.getContext("2d", { willReadFrequently: true });
      const k = Math.max(pw / im.width, ph / im.height), sw = pw / k, sh = ph / k;
      g.imageSmoothingQuality = "high";
      g.drawImage(im, (im.width - sw) / 2, (im.height - sh) / 2, sw, sh, 0, 0, pw, ph);
      const idata = g.getImageData(0, 0, pw, ph), d = idata.data, lum = new Float32Array(pw * ph);
      for (let i = 0; i < lum.length; i++) lum[i] = (d[i * 4] * 0.35 + d[i * 4 + 1] * 0.5 + d[i * 4 + 2] * 0.15) / 255;
      const sorted = Float32Array.from(lum).sort();
      const lo = sorted[Math.floor(lum.length * 0.03)], hi = sorted[Math.floor(lum.length * 0.98)], span = Math.max(0.08, hi - lo);
      // Map luminance cleanly onto AudioDeck's BG -> darkRgb -> redRgb -> hotRgb ramp.
      const bgRgb = [1, 3, 5].map(i => parseInt(BG.slice(i, i + 2), 16));
      for (let i = 0; i < lum.length; i++) {
        const t = clamp((lum[i] - lo) / span, 0, 1);
        let r, gr, b;
        if (t < 0.22) { const u = t / 0.22; r = bgRgb[0] + (darkRgb[0] - bgRgb[0]) * u; gr = bgRgb[1] + (darkRgb[1] - bgRgb[1]) * u; b = bgRgb[2] + (darkRgb[2] - bgRgb[2]) * u; }
        else if (t < 0.78) { const u = (t - 0.22) / 0.56; r = darkRgb[0] + (redRgb[0] - darkRgb[0]) * u; gr = darkRgb[1] + (redRgb[1] - darkRgb[1]) * u; b = darkRgb[2] + (redRgb[2] - darkRgb[2]) * u; }
        else { const u = (t - 0.78) / 0.22; r = redRgb[0] + (hotRgb[0] - redRgb[0]) * u; gr = redRgb[1] + (hotRgb[1] - redRgb[1]) * u; b = redRgb[2] + (hotRgb[2] - redRgb[2]) * u; }
        const scan = ((i / pw | 0) % 3 === 0) ? 0.84 : 1;
        d[i * 4] = Math.round(r * scan); d[i * 4 + 1] = Math.round(gr * scan); d[i * 4 + 2] = Math.round(b * scan); d[i * 4 + 3] = 255;
      }
      g.putImageData(idata, 0, 0);
      // Subtle ASCII luminance micro-glyph texture stamped over the duotone cover for native AudioDeck cohesion.
      const A = titleAtlas, nx = Math.floor(pw / A.w), ny = Math.floor(ph / A.h);
      g.save(); g.globalAlpha = 0.34;
      for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) {
        const px = Math.min(pw - 1, Math.floor((i + 0.5) * A.w)), py = Math.min(ph - 1, Math.floor((j + 0.5) * A.h));
        const v = clamp((lum[py * pw + px] - lo) / span, 0, 1);
        if (v > 0.14) A.stamp(g, Math.max(1, Math.round(v * (RAMP.length - 1))), Math.round(v * (SHADES - 1)), i * A.w, j * A.h);
      }
      g.restore();
      return c;
    }
    function getVinylTile(pw, ph) {
      if (vinylTile && vinylTile.width === pw && vinylTile.height === ph) return vinylTile;
      const c = document.createElement("canvas"); c.width = pw; c.height = ph;
      const g = c.getContext("2d"), A = titleAtlas, nx = Math.floor(pw / A.w), ny = Math.floor(ph / A.h);
      g.fillStyle = BG; g.fillRect(0, 0, pw, ph);
      for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) {
        const v = vinyl(((i + 0.5) / nx - 0.5) * 2, ((j + 0.5) / ny - 0.5) * 2, 0.4);
        if (v > 0.04) A.stamp(g, Math.max(1, Math.round(v * (RAMP.length - 1))), Math.round(v * (SHADES - 1)), i * A.w, j * A.h);
      }
      return vinylTile = c;
    }
    function pumpCovers() {
      while (plCoverActive < 4 && plCoverQueue.length) {
        const url = plCoverQueue.shift(), entry = plCovers.get(url);
        if (!entry || entry.state !== "queued") continue;
        entry.state = "loading"; plCoverActive++;
        fetch(API + "/cover?u=" + encodeURIComponent(url), { signal: AbortSignal.timeout(10000) })
          .then(r => { if (!r.ok) throw new Error("cover " + r.status); return r.blob(); })
          .then(blob => new Promise((ok, bad) => {
            const obj = URL.createObjectURL(blob), im = new Image();
            im.onload = () => { URL.revokeObjectURL(obj); ok(im); };
            im.onerror = () => { URL.revokeObjectURL(obj); bad(new Error("decode")); };
            im.src = obj;
          }))
          .then(im => { entry.canvas = renderCoverTile(im, 6 * CW, 3 * CH); entry.state = "ready"; if (!dead) frame(); })
          .catch(() => { entry.state = "fail"; })
          .finally(() => { plCoverActive--; pumpCovers(); });
      }
    }
    function getPlaylistCover(url) {
      if (!url) return null;
      let entry = plCovers.get(url);
      if (!entry) {
        if (plCovers.size > 160) plCovers.clear();
        entry = { state: "queued", canvas: null };
        plCovers.set(url, entry);
        plCoverQueue.push(url);
        pumpCovers();
      }
      return entry;
    }
    function current() { // the list on show
      const key = lib.open ? "open:" + lib.open.uri : lib.section === "search" ? "search:" + lib.find : lib.section;
      return lib.pages[key] = lib.pages[key] || { key, status: "new", items: [], groups: null, more: false, next: 0, at: 0, scroll: 0, busy: false };
    }
    async function load(P, more) {
      if (P.busy) return; P.busy = true;
      const [view, ...rest] = P.key.split(":"), arg = rest.join(":"), offset = more ? P.next : 0;
      let r;
      try {
        const res = await fetch(API + "/library?view=" + view + "&offset=" + offset + (view === "open" ? "&uri=" : "&q=") + encodeURIComponent(arg), { signal: AbortSignal.timeout(30000) });
        if (!res.ok) throw new Error("helper answered " + res.status);
        r = await res.json();
      } catch (e) { r = { status: "error", error: "The helper did not answer." }; }
      P.busy = false; P.at = performance.now();
      if (r.status === "error" && P.items.length) { P.more = false; say(r.error, true); return; } // keep what is already listed
      P.status = r.status; P.error = r.error; P.groups = r.groups || null; P.more = !!r.more;
      if (r.status !== "ready") { P.items = []; return; }
      P.items = r.groups ? [].concat(r.groups.songs, r.groups.artists, r.groups.playlists, r.groups.albums) : more ? P.items.concat(r.items) : r.items;
      P.next = offset + 50;
    }
    async function ask(path, body, done, failed) {
      let r; try { r = await (await post(path, body)).json(); } catch (e) { r = { ok: false, error: "The helper did not answer." }; }
      say(r.ok ? done : r.error || failed || "That did not work.", !r.ok);
    }
    function play(item, P) {
      const body = { uri: item.uri };
      if (item.kind === "track") {
        if (lib.open) body.context = lib.open.uri; // carry on through the playlist or album
        else if (!P.groups) { const songs = P.items.filter(i => i.kind === "track"); body.list = songs.slice(songs.indexOf(item)).slice(0, 100).map(i => i.uri); }
      }
      say("STARTING " + item.title); ask("/play", body, "PLAYING " + item.title);
    }
    function find(now) {
      clearTimeout(lib.timer);
      const go = () => { const q = lib.q.trim(); if (q === lib.find) return; delete lib.pages["search:" + lib.find]; lib.find = q; lib.vel = 0; };
      if (now) go(); else lib.timer = setTimeout(go, 650); // search once the typing pauses
    }
    // Real typing goes into the text field. If iCUE did not take the keyboard, the helper takes it and passes the text on.
    const typingNow = () => lib.phys || (document.activeElement === field && document.hasFocus());
    async function setTyping(on) {
      lib.want = on;
      if (!on) { field.blur(); if (lib.phys) { lib.phys = false; post("/type", { close: true }); } return; }
      field.value = lib.q; field.focus({ preventScroll: true });
      if (lib.phys) return;
      const direct = lib.direct;
      await new Promise(r => setTimeout(r, 250)); // let iCUE react to the tap first
      if (!lib.want || lib.phys || lib.direct !== direct) return; // keys are already arriving here, so no help needed
      try {
        const r = await (await post("/type", { open: true, text: lib.q })).json();
        if (r.ok && !lib.want) post("/type", { close: true });
        else if (r.ok) { lib.n = r.n; lib.rev = r.rev; lib.phys = true; }
      } catch (_) { }
    }
    function typed(t) {
      if (!t || t.n !== lib.n) return;
      if (t.rev > lib.rev) { lib.rev = t.rev; lib.q = field.value = t.text; find(lib.q === ""); }
      if (!t.on) { lib.phys = false; if (t.ended === "done") { setTyping(false); find(true); } }
      frame();
    }
    field.addEventListener("input", () => { lib.direct++; lib.q = field.value; if (lib.phys) post("/type", { text: lib.q }); find(lib.q === ""); frame(); });
    field.addEventListener("keydown", e => { if (e.key === "Enter" || e.key === "Escape") { e.preventDefault(); setTyping(false); find(true); frame(); } });
    field.addEventListener("pointerdown", () => { setTyping(true); frame(); });
    let fieldAt = null, fieldWas = "";
    function placeField() { // keep the real field over the drawn one, so a tap lands on it
      const f = fieldAt, css = f ? `left:${ox + f[0] * CW}px;top:${oy + f[1] * CH}px;width:${f[2] * CW}px;height:${f[3] * CH}px;pointer-events:auto` : "";
      if (css !== fieldWas) field.style.cssText = fieldWas = css;
    }
    const button = (x, y, text, id, tap, h) => { const d = isDown(id); put(x, y, text, d ? BG : HOT, d ? RED : BTN_BG); hits.push({ x: x - 1, y: y - (h || 3) / 2 + 0.5, w: len(text) + 2, h: h || 3, id, tap }); };

    function drawLibrary(x, y, w, h, choice) {
      const end = y + h;
      // Clear background sparks inside the library pane so text stays crisp and easy to scan.
      for (let ry = y; ry < end; ry++) put(x, ry, " ".repeat(w), HOT, BG);
      if (choice || h >= 16) { paneHeading(x, y, w, choice, "SPOTIFY"); y += 2; }
      if (!online) { noHelper(x, y, w); return; }
      const P = current(), now = performance.now(), blank = lib.section === "search" && !lib.open && !lib.find;
      if (!blank && !P.busy && (!P.at || (P.status === "login" && now - P.at > 2500) || (P.status === "ready" && P.next <= 50 && !P.groups && now - P.at > 120000))) load(P);
      if (P.status === "login") {
        if (lib.want) setTyping(false);
        put(x, y, fit("Connect Spotify to see your music here.", w), HOT);
        twoLines("The setup page opens in your browser. You only do this once.", w).forEach((t, i) => put(x, y + 1 + i, t, SUB));
        button(x, y + 5, "[ CONNECT SPOTIFY ]", "connect", () => { post("/connect", {}); say("OPENED IN YOUR BROWSER"); }, 4); note(x, end, w); return;
      }
      if (lib.open) {
        button(x, y, "[ < ]", "back", () => { lib.open = null; lib.vel = 0; });
        button(x + w - 8, y, "[ PLAY ]", "playall", () => play(lib.open, P));
        put(x + 7, y, fit(lib.open.title, w - 17), HOT); y += 2;
      } else {
        let cx = x;
        for (const [id, label] of SECTIONS) {
          if (cx > x && cx + label.length > x + w) { cx = x; y += 2; }
          const on = lib.section === id, down = isDown("sec" + id);
          put(cx, y, label, on || down ? BG : SUB, on || down ? HOT : "");
          if (on) put(cx, y + 1, "=".repeat(label.length), RED);
          hits.push({ x: cx - 1, y: y - 0.7, w: label.length + 2, h: 2.4, id: "sec" + id, tap: () => { lib.section = id; lib.vel = 0; setTyping(id === "search"); } });
          cx += label.length + 2;
        }
        y += choice || h >= 16 ? 3 : 2;
      }
      if (lib.section === "search" && !lib.open) {
        const live = typingNow(), cursor = live && now % 1000 < 550 ? "_" : " ", hint = w < 40 ? "" : live ? "KEYBOARD ON" : "TAP TO TYPE", room = w - 4 - hint.length; let q = lib.q; while (len(q) > room) q = [...q].slice(1).join("");
        put(x, y, " ".repeat(w), HOT, ROW_BG);
        put(x, y, "> ", HOT, ROW_BG); put(x + 2, y, q || (live || hint ? "" : "Tap to type"), q ? HOT : SUB, ROW_BG); if (live) put(x + 2 + len(q), y, cursor, HOT, ROW_BG);
        put(x + w - hint.length, y, hint, live ? HOT : SUB, ROW_BG); fieldAt = [x, y - 0.8, w, 2.6];
        hits.push({ x, y: y - 0.8, w, h: 2.6, id: "field", tap: () => setTyping(true) });
        put(x, y + 1, "-".repeat(w), DIM); y += 2;
        // Category filter bar for Search: jump directly to ALL, SONGS, LISTS (playlists), ALBUMS, or ARTISTS.
        let fx = x;
        for (const [tid, tlbl] of SEARCH_TABS) {
          const cnt = P.groups && tid !== "all" && P.groups[tid] ? P.groups[tid].length : null;
          const text = cnt !== null && w >= 62 ? tlbl + ":" + cnt : tlbl;
          if (fx > x && fx + text.length + 2 > x + w) { fx = x; y++; }
          const on = lib.searchTab === tid, down = isDown("stab" + tid);
          put(fx, y, on ? "[" + text + "]" : " " + text + " ", on || down ? BG : SUB, on || down ? RED : BTN_BG);
          hits.push({ x: fx - 0.5, y: y - 0.4, w: text.length + 2.5, h: 1.9, id: "stab" + tid, tap: () => { lib.searchTab = tid; P.scroll = 0; lib.vel = 0; } });
          fx += text.length + 2;
        }
        y += 2;
      }
      drawList(P, x, y, w, end - y, now, blank);
      note(x, end, w);
    }
    function note(x, end, w) {
      const n = lib.note; if (!n || performance.now() > n.until) return;
      put(x, end - 1, fit(" " + n.text, w - 1).padEnd(w), n.bad ? HOT : BG, n.bad ? FAINT : RED);
    }
    function drawList(P, x, y, w, h, now, blank) {
      if (h < 2) return;
      const empty = blank ? "" : P.status === "error" ? P.error : P.busy || P.status === "new" ? (P.items.length ? "" : "Loading" + ".".repeat(1 + (now / 350 | 0) % 3)) : P.items.length ? "" : P.groups ? "Nothing found." : "Nothing here yet.";
      if (empty) {
        twoLines(empty, w).forEach((t, i) => put(x, y + i, t, HOT));
        if (P.status === "error" && h >= 5) button(x, y + 3, "[ TRY AGAIN ]", "retry", () => load(P)); return;
      }
      // Lay the list out as lines: headings, songs one per line, everything else two across when there is room.
      const showCovers = !lib.open && (lib.section === "playlists" || (lib.section === "search" && !!P.groups));
      const lines = [], two = showCovers ? w >= 74 : w >= 70; let total = 0;
      const rowTall = showCovers ? 4 : 3;
      const add = (o, tall) => { lines.push({ ...o, at: total, tall }); total += tall; };
      const addItems = items => { for (let i = 0; i < items.length; i++) if (two && items[i].kind !== "track" && items[i + 1]) add({ items: [items[i], items[++i]], n: i }, rowTall); else add({ items: [items[i]], n: i + 1 }, rowTall); };
      if (P.groups) {
        const order = [["songs", "SONGS"], ["playlists", "PLAYLISTS"], ["albums", "ALBUMS"], ["artists", "ARTISTS"]];
        const chosen = lib.searchTab === "all" ? order : order.filter(([k]) => k === lib.searchTab);
        for (const [k, label] of chosen) {
          const arr = P.groups[k] || [];
          if (arr.length) {
            if (lib.searchTab === "all") add({ head: label + " (" + arr.length + ")" }, 2);
            addItems(lib.searchTab === "all" ? arr.slice(0, 4) : arr);
          }
        }
        if (!lines.length) { put(x, y, fit("Nothing found in " + lib.searchTab.toUpperCase() + ".", w), HOT); return; }
      } else addItems(P.items);
      const off = scroller(P, total, x, y, w, h), iw = w - 2;
      if (P.more && !P.busy && P.scroll > total - 2 * h) load(P, true);
      clipTop = y; clipEnd = y + h;
      for (const l of lines) {
        const ly = y + l.at - off; if (ly + l.tall <= y || ly >= y + h) continue;
        if (l.head) { put(x, ly, l.head + " " + "-".repeat(Math.max(0, iw - l.head.length - 1)), SUB); continue; }
        const cw = l.items.length > 1 || (two && l.items[0].kind !== "track") ? (iw - 2) >> 1 : iw;
        l.items.forEach((it, i) => showCovers
          ? drawPlaylistItem(P, it, l.n + i, x + i * (cw + 2), ly, cw, y, y + h, now)
          : drawItem(P, it, l.n + i, x + i * (cw + 2), ly, cw, y, y + h));
      }
      clipTop = 0; clipEnd = Infinity;
    }
    function drawPlaylistItem(P, it, n, x, y, w, top, end, now) {
      const song = it.kind === "track", id = "item" + n + it.uri, act = "act" + n + it.uri;
      const on = song && !!media && media.title.toLowerCase() === it.title.toLowerCase() && it.sub.toLowerCase().startsWith((media.artist || "?").split(/[,;]/)[0].toLowerCase());
      const hot = isDown(id) || on, down = isDown(act);
      const covW = 6, covH = 3, actW = 5, tx = x + covW + 1, tw = Math.max(4, w - covW - actW - 2);
      const rbg = hot ? RED : n % 2 === 1 ? ROW_BG : "";
      const subBg = hot ? BTN_BG : rbg;
      // Right-hand text rows (3 rows tall to match the 84x84 square cover).
      if (rbg) {
        put(tx - 1, y, " ".repeat(w - covW), HOT, rbg);
        put(tx - 1, y + 1, " ".repeat(w - covW), SUB, subBg);
        put(tx - 1, y + 2, " ".repeat(w - covW), DIM, subBg);
      }
      put(tx, y, fit(it.title, tw), hot ? BG : HOT, rbg);
      put(tx, y + 1, fit(it.sub, tw), hot ? HOT : SUB, subBg);
      const kindTag = song ? (on ? "PLAYING" : "SONG") : it.kind === "album" ? "ALBUM" : it.kind === "artist" ? "ARTIST" : (it.open ? "OPEN" : "PLAY");
      const meta = (on ? ">>" : String(n).padStart(2, "0")) + "  " + kindTag;
      put(tx, y + 2, fit(meta, tw), hot ? SUB : DIM, subBg);
      const actX = x + w - actW;
      put(actX, y, song ? "[ + ]" : "[ > ]", down ? BG : HOT, down ? HOT : BTN_BG);

      // Draw the 84x84 Red-ASCII cover tile clipped cleanly inside the list viewport.
      const v0 = Math.max(top, y), v1 = Math.min(end, y + covH);
      if (v1 > v0) {
        reserve(x, v0, covW, v1 - v0);
        const cx = ox + x * CW, cy = oy + y * CH, pw = covW * CW, ph = covH * CH;
        ctx.save();
        ctx.beginPath(); ctx.rect(cx, oy + top * CH, pw, (end - top) * CH); ctx.clip();
        ctx.fillStyle = BG; ctx.fillRect(cx, cy, pw, ph);
        const cov = getPlaylistCover(it.img);
        if (cov && cov.canvas) {
          ctx.drawImage(cov.canvas, cx, cy, pw, ph);
        } else if (!it.img || (cov && cov.state === "fail")) {
          ctx.drawImage(getVinylTile(pw, ph), cx, cy, pw, ph);
        } else {
          // Subtle Red-ASCII shimmer placeholder while the cover downloads.
          const A = titleAtlas, nx = Math.floor(pw / A.w), ny = Math.floor(ph / A.h), phs = (now / 180) | 0;
          for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) {
            const h = hash(i + phs, j * 3 + n);
            if (h > 0.45) A.stamp(ctx, 1 + ((i * 7 + j * 13 + phs) % 6), h > 0.8 ? 5 : 2, cx + i * A.w, cy + j * A.h);
          }
        }
        ctx.strokeStyle = hot ? HOT : down ? RED : DIM;
        ctx.lineWidth = hot ? 2 : 1;
        ctx.strokeRect(cx + 0.5, cy + 0.5, pw - 1, ph - 1);
        ctx.restore();
      }

      const a = Math.max(top, y - 0.25), b = Math.min(end, y + covH + 0.25); if (b <= a) return;
      const splitX = actX - 0.5;
      hits.push({ x: x - 0.35, y: a, w: splitX - (x - 0.35), h: b - a, id, list: P, tap: () => { setTyping(false); if (it.open) { lib.open = it; lib.vel = 0; } else play(it, P); } });
      hits.push({ x: splitX, y: a, w: actW + 0.85, h: b - a, id: act, list: P, tap: () => song ? ask("/queue", { uri: it.uri }, "QUEUED " + it.title) : play(it, P) });
    }
    function drawItem(P, it, n, x, y, w, top, end) {
      const song = it.kind === "track", id = "item" + n + it.uri, act = "act" + n + it.uri, on = song && !!media && media.title.toLowerCase() === it.title.toLowerCase() && it.sub.toLowerCase().startsWith((media.artist || "?").split(/[,;]/)[0].toLowerCase());
      const lead = w >= 34 ? 4 : 0, actW = 5, tw = w - lead - actW - 2, hot = isDown(id) || on;
      const rbg = hot ? RED : n % 2 === 1 ? ROW_BG : "";
      if (rbg) { put(x, y, " ".repeat(w), HOT, rbg); put(x, y + 1, " ".repeat(w), SUB, hot ? BTN_BG : rbg); }
      if (lead) put(x, y, on ? ">>" : String(n).padStart(2, "0").slice(-3), hot ? BG : SUB, rbg);
      put(x + lead, y, fit(it.title, tw), hot ? BG : HOT, rbg); put(x + lead, y + 1, fit(it.sub, tw), hot ? HOT : SUB, hot ? BTN_BG : rbg);
      const down = isDown(act), actX = x + w - actW;
      put(actX, y, song ? "[ + ]" : "[ > ]", down ? BG : HOT, down ? HOT : BTN_BG);
      // Tight, non-overlapping bounds aligned cleanly to the 2-row item block and its [ + ] / [ > ] button.
      const a = Math.max(top, y - 0.25), b = Math.min(end, y + 2.25); if (b <= a) return;
      const splitX = actX - 0.5;
      hits.push({ x: x - 0.35, y: a, w: splitX - (x - 0.35), h: b - a, id, list: P, tap: () => { setTyping(false); if (it.open) { lib.open = it; lib.vel = 0; } else play(it, P); } });
      hits.push({ x: splitX, y: a, w: actW + 0.85, h: b - a, id: act, list: P, tap: () => song ? ask("/queue", { uri: it.uri }, "QUEUED " + it.title) : play(it, P) });
    }

    // ---- lyrics ----
    // Songs are looked up only while this view is open. Other apps' titles (a browser video, say) are not sent anywhere until asked.
    const MUSIC_APPS = /spotif|music|tidal|deezer|foobar|winamp|qobuz/i, BURN = 1.1;
    const lyr = { songs: new Map(), key: "", since: 0, asked: "", sheets: [], bits: [], fire: null };
    function lookUp(key, m) {
      const S = { status: "busy", nudge: 0, scroll: 0 }; lyr.songs.set(key, S); if (lyr.songs.size > 40) lyr.songs.delete(lyr.songs.keys().next().value);
      findLyrics(m.title, m.artist || "", m.dur || 0).then(r => Object.assign(S, r), () => { S.status = "error"; }).then(() => { if (!dead) frame(); });
      return S;
    }
    function drawLyrics(x, y, w, h, choice) {
      const end = y + h, now = performance.now(), m = media;
      const modeTag = now < lyrBadgeUntil
        ? lyrMode.toUpperCase() + " " + (LYR_MODES.indexOf(lyrMode) + 1) + "/" + LYR_MODES.length
        : lyrMode.toUpperCase();
      if (choice || h >= 16) { paneHeading(x, y, w, choice, modeTag); y += 2; }
      for (let r = y; r < end; r++) put(x, r, " ".repeat(w), HOT, BG); // no background sparks behind the words
      const tell = (...t) => { let r = y; t.forEach((s, i) => twoLines(s, w).forEach(l => put(x, r++, l, i ? SUB : HOT))); return r; };
      if (!online) { noHelper(x, y, w); return; }
      if (!m || !m.title) { tell("Nothing is playing.", "Play a song and its lyrics appear here."); return; }
      const key = m.title + "|" + m.artist + "|" + Math.round(m.dur); if (key !== lyr.key) { lyr.key = key; lyr.since = now; lyr.bits = []; }
      let S = lyr.songs.get(key);
      if (!S && !MUSIC_APPS.test(m.source || "") && lyr.asked !== key) {
        const r = tell("This is not from a music app.", "Its title is only looked up if you ask."); button(x, r + 1, "[ FIND LYRICS ]", "findlyrics", () => { lyr.asked = key; }); return;
      }
      if (!S && now - lyr.since > 600) S = lookUp(key, m); // not while skipping through songs
      if (!S || S.status === "busy") { tell("Finding the lyrics" + ".".repeat(1 + (now / 350 | 0) % 3)); return; }
      if (S.status === "error") { const r = tell("Could not reach the lyrics site."); button(x, r + 1, "[ TRY AGAIN ]", "relyrics", () => lyr.songs.delete(key)); return; }
      if (S.status === "none") { tell("No lyrics found for this song."); return; }
      if (S.status === "instrumental") { tell("This one has no words."); return; }
      if (S.status === "timed") { drawTimed(S, key, m, x, y, w, end - y, now); return; }
      put(x, y, fit("NOT TIMED. SWIPE TO READ.", w), SUB); y += 2;
      const rowsOf = S.w === w ? S.rows : (S.w = w, S.rows = S.text.flatMap(t => wrap(t, w - 2))), off = scroller(S, rowsOf.length, x, y, w, end - y);
      rowsOf.slice(off, off + end - y).forEach((t, i) => put(x, y + i, t, HOT));
    }
    function wrap(t, w) {
      const out = []; let row = "";
      for (const word of t.split(" ")) { if (row && len(row) + 1 + len(word) > w) { out.push(row); row = ""; } row += (row ? " " : "") + word; while (len(row) > w) { const k = Math.max(1, [...row].findIndex((_, i, a) => len(a.slice(0, i + 1).join("")) > w)); out.push([...row].slice(0, k).join("")); row = [...row].slice(k).join(""); } }
      return [...out, row];
    }
    function drawLyrBadgeCanvas(x, y, now) {
      if (now >= lyrBadgeUntil) return;
      const idx = LYR_MODES.indexOf(lyrMode) + 1;
      const label = " " + lyrMode.toUpperCase() + " " + idx + "/" + LYR_MODES.length + " ";
      const px = ox + x * CW + 4, py = oy + y * CH + 4;
      ctx.save();
      ctx.font = "700 18px " + FONT;
      const tw = ctx.measureText(label).width;
      ctx.fillStyle = BG; ctx.fillRect(px - 2, py - 2, tw + 4, 24);
      ctx.strokeStyle = RED; ctx.lineWidth = 1.5; ctx.strokeRect(px - 2, py - 2, tw + 4, 24);
      ctx.fillStyle = HOT; ctx.textBaseline = "top"; ctx.textAlign = "left";
      ctx.fillText(label, px, py + 2);
      ctx.restore();
    }
    function drawLyrBadgeGrid(x, y, w, now) {
      if (now >= lyrBadgeUntil) return;
      const idx = LYR_MODES.indexOf(lyrMode) + 1;
      const label = " " + lyrMode.toUpperCase() + " " + idx + "/" + LYR_MODES.length + " ";
      put(x + Math.max(0, w - label.length), y, fit(label, w), BG, RED);
    }
    function drawFuse(L, i, line, x, r, w, t) {
      const wait = line.s - t;
      const label = wait > 4 ? " IN " + time(wait) : "", n = w - label.length;
      const from = wait > 0 ? (i ? L[i - 1].e : 0) : line.s, to = wait > 0 ? line.s : line.e;
      const at = Math.round(clamp((t - from) / Math.max(0.1, to - from), 0, 1) * n);
      for (let c = 0; c < n; c++) put(x + c, r, c < at ? (c % 4 ? " " : ".") : c === at ? "*+x"[calm ? 0 : frameNo % 3] : c < at + 3 ? "=" : "-", c < at ? FAINT : c === at ? HOT : c < at + 3 ? SUB : DIM);
      if (label) put(x + n, r, label, HOT);
    }
    // Tap the lyrics area to cycle styles: BURN -> SCROLL -> KARAOKE -> TERMINAL -> GLITCH -> SPOTLIGHT -> CASCADE -> MATRIX -> WAVE.
    function drawTimed(S, key, m, x, y, w, h, now) {
      const L = S.lines; if (!L || !L.length) return;
      const t = position(m, now) + S.nudge; let i = L.length - 1; while (i >= 0 && L[i].s > t) i--;
      const burnAt = n => Math.min(L[n].e + 0.35, n + 1 < L.length ? Math.max(L[n + 1].s, L[n].s + 0.35) : 1e9); // a finished line catches fire then
      const extraBurn = lyrMode === "burn" ? BURN : 0.25;
      if (i + 1 < L.length && (i < 0 || t > burnAt(i) + extraBurn)) i++; // finished: show what is coming
      if (i < 0) i = 0;
      const tune = h >= 18 ? 2 : 0, bodyH = h - tune;
      const line = L[i], next = L[i + 1], old = i && t < burnAt(i - 1) + BURN ? i - 1 : -1;
      hits.push({ x, y, w, h: bodyH, id: "lyrmode", tap: toggleLyr });

      if (lyrMode === "scroll") {
        drawScrollLyrics(L, i, x, y, w, bodyH, t, now);
      } else if (lyrMode === "terminal") {
        drawTerminalLyrics(L, i, x, y, w, bodyH, t, now, m.playing);
      } else if (lyrMode === "spotlight") {
        drawSpotlightLyrics(L, i, x, y, w, bodyH, t, now, m.playing);
      } else if (lyrMode === "cascade") {
        drawCascadeLyrics(L, i, x, y, w, bodyH, t, now, m.playing);
      } else if (lyrMode === "matrix") {
        drawMatrixLyrics(L, i, x, y, w, bodyH, t, now, m.playing);
      } else if (lyrMode === "wave") {
        drawWaveLyrics(L, i, x, y, w, bodyH, t, now, m.playing);
      } else if (lyrMode === "karaoke") {
        const before = bodyH >= 11 ? 1 : 0, fuse = bodyH >= 7 ? 1 : 0, after = bodyH >= 14 ? 2 : bodyH >= 8 ? 1 : 0, big = Math.max(2, bodyH - before - fuse - after);
        if (before && i) put(x, y, fit(L[i - 1].text, w), DIM);
        let r = y + before;
        drawKaraokeLyrics(line, x, r, w, big, t, now, m.playing);
        drawLyrBadgeCanvas(x, r, now);
        r += big;
        if (fuse) { drawFuse(L, i, line, x, r, w, t); r++; }
        if (after && next) { if (after >= 2) largeText(next.text, x, r, w, SUB); else put(x, r, fit(next.text, w), SUB); }
      } else if (lyrMode === "glitch") {
        const before = bodyH >= 11 ? 1 : 0, fuse = bodyH >= 7 ? 1 : 0, after = bodyH >= 16 ? 4 : bodyH >= 11 ? 2 : bodyH >= 7 ? 1 : 0, big = Math.max(2, bodyH - before - fuse - after);
        if (before && i) put(x, y, fit(L[i - 1].text, w), DIM);
        let r = y + before;
        drawGlitchLyrics(L, i, key, x, r, w, big, t, now, m.playing);
        drawLyrBadgeCanvas(x, r, now);
        r += big;
        if (fuse) { drawFuse(L, i, line, x, r, w, t); r++; }
        if (after === 1) { if (next) put(x, r, fit(next.text, w), SUB); }
        else if (after) { if (next) largeText(next.text, x, r, w, SUB); if (after > 2 && L[i + 2]) put(x, r + 2, fit(L[i + 2].text, w), RED); }
        if (next && t > line.s + 0.4) burningSheet(next, key + (i + 1), w * CW, big * CH);
      } else {
        // BURN (default): flaming poster letters, fuse, and upcoming lines.
        const before = bodyH >= 11 ? 1 : 0, fuse = bodyH >= 7 ? 1 : 0, after = bodyH >= 16 ? 4 : bodyH >= 11 ? 2 : bodyH >= 7 ? 1 : 0, big = Math.max(2, bodyH - before - fuse - after);
        if (before && i) put(x, y, fit(L[i - 1].text, w), DIM);
        let r = y + before;
        drawBurning(L, i, old, burnAt, key, x, r, w, big, t, now, m.playing);
        drawLyrBadgeCanvas(x, r, now);
        r += big;
        if (fuse) { drawFuse(L, i, line, x, r, w, t); r++; }
        if (after === 1) { if (next) put(x, r, fit(next.text, w), SUB); }
        else if (after) {
          if (next) largeText(next.text, x, r, w, SUB);
          if (after > 2 && L[i + 2]) put(x, r + 2, fit(L[i + 2].text, w), RED);
        }
        if (next && t > line.s + 0.4) burningSheet(next, key + (i + 1), w * CW, big * CH);
      }

      if (tune) {
        const ny = y + h - 1, by = Math.abs(S.nudge), move = d => () => { S.nudge = clamp(Math.round((S.nudge + d) * 4) / 4, -10, 10); };
        button(x, ny, "[ EARLIER ]", "earlier", move(0.25)); button(x + w - 9, ny, "[ LATER ]", "later", move(-0.25));
        const s = w < 38 ? (by ? (S.nudge > 0 ? "+" : "-") + by + "s" : "") : by ? by + "s " + (S.nudge > 0 ? "EARLIER" : "LATER") : "OUT OF STEP?"; put(x + ((w + 2 - s.length) >> 1), ny, s, by ? HOT : RED);
      }
    }

    // Style 2: SCROLL — multi-line synced feed (Spotify-style) with word-by-word highlight on the active line.
    function drawScrollLyrics(L, idx, x, y, w, h, t, now) {
      if (h < 2) return;
      const cw = Math.max(8, w - 4);
      const wrapWords = words => {
        const rows = []; let row = [], rw = 0;
        for (const wd of words) {
          const wl = len(wd.t), sp = row.length && row[row.length - 1].gap ? 1 : 0;
          if (row.length && rw + sp + wl > cw) { rows.push(row); row = []; rw = 0; }
          row.push(wd); rw += (row.length > 1 && row[row.length - 2].gap ? 1 : 0) + wl;
        }
        if (row.length) rows.push(row);
        return rows.length ? rows : [[]];
      };
      const curRows = wrapWords(L[idx].words);
      const activeTop = Math.max(0, Math.min(h - curRows.length, Math.floor((h - curRows.length) * 0.36)));
      // Active line with glowing rail and word-level progress.
      curRows.forEach((rw, ri) => {
        const ry = y + activeTop + ri; if (ry < y || ry >= y + h) return;
        put(x, ry, " ".repeat(w), HOT, ROW_BG);
        put(x, ry, ri === 0 ? ">> " : "   ", RED, ROW_BG);
        let cx = x + 3;
        for (const wd of rw) {
          const wl = len(wd.t);
          if (cx + wl > x + w) break;
          const active = t >= wd.s && t <= Math.max(wd.e, wd.s + 0.18);
          const sung = t > wd.e;
          put(cx, ry, wd.t, active ? BG : sung ? HOT : SUB, active ? RED : ROW_BG);
          cx += wl + (wd.gap ? 1 : 0);
        }
      });
      // Past lines scrolling up above the active line.
      let py = activeTop - 2;
      for (let li = idx - 1; li >= 0 && py >= 0; li--) {
        const rows = wrap(L[li].text, cw), dist = idx - li;
        const col = dist === 1 ? DIM : FAINT;
        for (let ri = rows.length - 1; ri >= 0 && py >= 0; ri--) {
          put(x + 3, y + py, rows[ri], col);
          py--;
        }
        py--;
      }
      // Upcoming lines queued cleanly below.
      let ny = activeTop + curRows.length + 1;
      for (let li = idx + 1; li < L.length && ny < h; li++) {
        const rows = wrap(L[li].text, cw), dist = li - idx;
        const col = dist === 1 ? SUB : dist === 2 ? RED : DIM;
        for (let ri = 0; ri < rows.length && ny < h; ri++) {
          put(x + 3, y + ny, rows[ri], col);
          ny++;
        }
        ny++;
      }
      drawLyrBadgeGrid(x, y, w, now);
    }

    // Style 3: KARAOKE — crisp bold centered lettering with smooth horizontal word-sync glow fill.
    function drawKaraokeLyrics(line, x, y, w, h, t, now, playing) {
      const W = w * CW, H = h * CH, px = ox + x * CW, py = oy + y * CH, lv = levels.master || 0;
      reserve(x, y, w, h);
      ctx.save(); ctx.beginPath(); ctx.rect(px, py, W, H); ctx.clip();
      ctx.fillStyle = BG; ctx.fillRect(px, py, W, H);
      // Group words into wrapped lines at the largest crisp bold font size that fits.
      const face = sz => "700 " + sz + "px " + FONT;
      let sz = Math.min(84, Math.floor(H * 0.48)), rows = [];
      for (; sz >= 20; sz = Math.floor(sz * 0.9)) {
        ctx.font = face(sz);
        const spaceW = ctx.measureText(" ").width;
        rows = [[]]; let rw = 0, ok = true;
        for (const wd of line.words) {
          const ww = ctx.measureText(wd.t).width;
          if (ww > W - 24) ok = false;
          const prevGap = rows[rows.length - 1].length && rows[rows.length - 1][rows[rows.length - 1].length - 1].gap ? spaceW : 0;
          if (rows[rows.length - 1].length && rw + prevGap + ww > W - 24) { rows.push([]); rw = 0; }
          const gap = rows[rows.length - 1].length && rows[rows.length - 1][rows[rows.length - 1].length - 1].gap ? spaceW : 0;
          rows[rows.length - 1].push({ ...wd, ww, off: rw + gap });
          rw += gap + ww;
        }
        if ((ok && rows.length * (sz * 1.24) <= H - 18) || sz <= 20) break;
      }
      ctx.font = face(sz); ctx.textBaseline = "middle"; ctx.textAlign = "left";
      const lineH = sz * 1.24, topY = py + (H - rows.length * lineH) / 2 + lineH / 2;
      rows.forEach((rw, ri) => {
        const last = rw[rw.length - 1], rowW = last ? last.off + last.ww : 0;
        const startX = px + Math.max(12, (W - rowW) / 2), cy = topY + ri * lineH;
        for (const wd of rw) {
          const wx = startX + wd.off;
          const dur = Math.max(0.16, wd.e - wd.s);
          const p = clamp((t - wd.s) / dur, 0, 1);
          // Unsung base in crimson.
          ctx.fillStyle = DIM;
          ctx.fillText(wd.t, wx, cy);
          // Swept karaoke highlight clipped smoothly across the word.
          if (p > 0) {
            ctx.save();
            ctx.beginPath(); ctx.rect(wx - 2, cy - lineH * 0.65, (wd.ww + 4) * p, lineH * 1.3); ctx.clip();
            ctx.shadowColor = RED; ctx.shadowBlur = playing ? 10 + lv * 16 : 6;
            ctx.fillStyle = p < 1 ? HOT : SUB;
            ctx.fillText(wd.t, wx, cy);
            ctx.restore();
            // Active sweep bar under the word being sung right now.
            if (p > 0 && p < 1) {
              ctx.fillStyle = RED;
              ctx.fillRect(wx, cy + sz * 0.52, wd.ww * p, 3);
              ctx.fillStyle = HOT;
              ctx.fillRect(wx + wd.ww * p - 2, cy + sz * 0.52 - 1, 4, 5);
            }
          }
        }
      });
      ctx.restore();
    }

    // Style 4: TERMINAL — CRT red-terminal transcript that types the active line live with a blinking cursor.
    function drawTerminalLyrics(L, idx, x, y, w, h, t, now, playing) {
      if (h < 3) return;
      const prefixW = 8, cw = Math.max(8, w - prefixW - 1);
      const line = L[idx], next = L[idx + 1];
      // Build how much of the current line has been typed so far, synced to word timestamps.
      let typed = "";
      for (const wd of line.words) {
        if (t < wd.s) break;
        const chars = [...wd.t], dur = Math.max(0.14, wd.e - wd.s);
        const frac = clamp((t - wd.s) / dur, 0, 1);
        const count = frac >= 1 ? chars.length : Math.max(1, Math.ceil(chars.length * frac));
        typed += chars.slice(0, count).join("") + (frac >= 1 && wd.gap ? " " : "");
      }
      const curCursor = (!playing || Math.floor(now / 360) % 2 === 0) ? "\u2588" : "_";
      const curRows = wrap((typed || "") + curCursor, cw);
      const nextRows = next ? wrap("// " + next.text, cw).slice(0, 2) : [];
      const reserveBottom = nextRows.length ? nextRows.length + 1 : 0;
      const curTop = Math.max(0, Math.min(h - curRows.length - reserveBottom, Math.floor((h - curRows.length - reserveBottom) * 0.62)));

      // Past terminal log lines with [mm:ss] timestamps.
      let py = curTop - 2;
      for (let li = idx - 1; li >= 0 && py >= 0; li--) {
        const rows = wrap(L[li].text, cw), col = idx - li === 1 ? DIM : FAINT;
        for (let ri = rows.length - 1; ri >= 0 && py >= 0; ri--) {
          if (ri === 0) put(x, y + py, "[" + time(L[li].s) + "]", FAINT);
          put(x + prefixW, y + py, rows[ri], col);
          py--;
        }
        py--;
      }
      // Active prompt line typing out in HOT white.
      curRows.forEach((row, ri) => {
        const ry = y + curTop + ri; if (ry < y || ry >= y + h) return;
        put(x, ry, " ".repeat(w), HOT, ROW_BG);
        if (ri === 0) put(x, ry, "[" + time(line.s) + "]", RED, ROW_BG);
        put(x + prefixW - 2, ry, ri === 0 ? "> " : "  ", HOT, ROW_BG);
        put(x + prefixW, ry, row, HOT, ROW_BG);
      });
      // Queued upcoming line as a dim comment.
      const ny = curTop + curRows.length + 1;
      nextRows.forEach((row, ri) => {
        if (ny + ri < h) put(x + prefixW, y + ny + ri, row, DIM);
      });
      drawLyrBadgeGrid(x, y, w, now);
    }

    // Style 5: GLITCH — cyberpunk signal-decode poster letters with beat-reactive horizontal tearing & echo trails.
    function drawGlitchLyrics(L, i, key, x, y, w, h, t, now, playing) {
      const W = w * CW, H = h * CH, px = ox + x * CW, py = oy + y * CH, A = titleAtlas, lv = levels.master || 0;
      reserve(x, y, w, h); ctx.save(); ctx.beginPath(); ctx.rect(px, py, W, H); ctx.clip();
      ctx.fillStyle = BG; ctx.fillRect(px, py, W, H);
      const Q = burningSheet(L[i], key + i, W, H);
      if (!Q.born) Q.born = now;
      const live = playing && !calm;
      const tear = live && (lv > 0.32 || glitch > 0 || (frameNo % 17 === 0 && lv > 0.12));
      const slices = tear ? [0, 1, 2].map(k => ({
        y: Math.floor(((frameNo * 37 + k * 71) % Math.max(1, H - 18))),
        h: 8 + ((frameNo * 13 + k * 29) % 26),
        dx: (((frameNo * 19 + k * 43) % 25) - 12) * (0.6 + lv)
      })) : [];
      const copy = (k, a, b, cw, ch, dx = 0) => ctx.drawImage(Q.c, a, k * H + b, cw, ch, px + a + dx, py + b, cw, ch);

      for (const o of Q.toks) {
        if (!o.cells.length) continue;
        const dt = t - o.s;
        if (dt < 0) {
          // Unsung: faint ghosted silhouette.
          ctx.globalAlpha = 0.45; copy(3, ...o.box); ctx.globalAlpha = 1;
        } else if (dt < 0.28 && live) {
          // Decoding from scrambled signal glyphs into crisp white-hot lettering.
          const p = dt / 0.28;
          for (const [a, b, , , r] of o.cells) {
            if (r < p) copy(1, a, b, A.w, A.h);
            else A.stamp(ctx, 2 + ((a * 7 + b * 13 + frameNo * 5) % (RAMP.length - 3)), 5 + (frameNo % 4), px + a, py + b);
          }
        } else {
          const stage = t <= Math.max(o.e, o.s + 0.35) ? 1 : 2;
          if (live && stage === 1) {
            // Subtle chromatic crimson ghost echo while being sung.
            ctx.globalAlpha = 0.32; copy(3, ...o.box, Math.round(4 + lv * 8)); ctx.globalAlpha = 1;
          }
          copy(stage, ...o.box);
        }
      }
      // Beat-triggered horizontal slice tears.
      const dpr = window.devicePixelRatio || 1;
      for (const sl of slices) {
        const sx = clamp(Math.round(px * dpr), 0, ctx.canvas.width - 1);
        const sy = clamp(Math.round((py + sl.y) * dpr), 0, ctx.canvas.height - 1);
        const sw = Math.min(Math.round(W * dpr), ctx.canvas.width - sx);
        const sh = Math.min(Math.round(sl.h * dpr), ctx.canvas.height - sy);
        if (sw > 0 && sh > 0) ctx.drawImage(ctx.canvas, sx, sy, sw, sh, px + sl.dx, py + sl.y, sw / dpr, sh / dpr);
      }
      // Crisp CRT scanline sweep.
      if (live) {
        const sy = py + ((now / 14) % H);
        ctx.fillStyle = "rgba(255,234,228,0.14)";
        ctx.fillRect(px, sy, W, 3);
      }
      ctx.restore();
    }

    // Style 6: SPOTLIGHT — clean minimalist centered cinema lyrics with active-word focus & beat bars.
    function drawSpotlightLyrics(L, idx, x, y, w, h, t, now, playing) {
      const W = w * CW, H = h * CH, px = ox + x * CW, py = oy + y * CH, lv = levels.master || 0;
      const line = L[idx], next = L[idx + 1];
      reserve(x, y, w, h);
      ctx.save(); ctx.beginPath(); ctx.rect(px, py, W, H); ctx.clip();
      ctx.fillStyle = BG; ctx.fillRect(px, py, W, H);
      // Subtle reactive framing bars top & bottom.
      const barW = Math.round(W * clamp(0.18 + (playing ? lv * 0.65 : 0.08), 0.14, 0.88));
      const bx = px + (W - barW) / 2;
      ctx.fillStyle = playing ? RED : FAINT;
      ctx.fillRect(bx, py + 10, barW, 2);
      ctx.fillRect(bx, py + H - 12, barW, 2);

      // Fit active line cleanly in centered bold mono.
      const face = sz => "700 " + sz + "px " + FONT;
      const availH = next ? H * 0.6 : H * 0.78;
      let sz = Math.min(68, Math.floor(availH * 0.55)), rows = [];
      for (; sz >= 18; sz = Math.floor(sz * 0.9)) {
        ctx.font = face(sz);
        const sp = ctx.measureText(" ").width;
        rows = [[]]; let rw = 0, ok = true;
        for (const wd of line.words) {
          const ww = ctx.measureText(wd.t).width;
          if (ww > W - 36) ok = false;
          const prevGap = rows[rows.length - 1].length && rows[rows.length - 1][rows[rows.length - 1].length - 1].gap ? sp : 0;
          if (rows[rows.length - 1].length && rw + prevGap + ww > W - 36) { rows.push([]); rw = 0; }
          const gap = rows[rows.length - 1].length && rows[rows.length - 1][rows[rows.length - 1].length - 1].gap ? sp : 0;
          rows[rows.length - 1].push({ ...wd, ww, off: rw + gap });
          rw += gap + ww;
        }
        if ((ok && rows.length * (sz * 1.28) <= availH) || sz <= 18) break;
      }
      ctx.font = face(sz); ctx.textBaseline = "middle"; ctx.textAlign = "left";
      const lineH = sz * 1.28, blockH = rows.length * lineH;
      const centerY = py + (next ? H * 0.44 : H * 0.5) - blockH / 2 + lineH / 2;
      rows.forEach((rw, ri) => {
        const last = rw[rw.length - 1], rowW = last ? last.off + last.ww : 0;
        const startX = px + (W - rowW) / 2, cy = centerY + ri * lineH;
        for (const wd of rw) {
          const active = t >= wd.s && t <= Math.max(wd.e, wd.s + 0.25);
          const sung = t > wd.e;
          ctx.save();
          if (active) { ctx.shadowColor = RED; ctx.shadowBlur = playing ? 16 + lv * 18 : 8; ctx.fillStyle = HOT; }
          else ctx.fillStyle = sung ? SUB : DIM;
          ctx.fillText(wd.t, startX + wd.off, cy);
          ctx.restore();
        }
      });
      // Soft centered next-line preview below.
      if (next && H >= 120) {
        const nsz = Math.max(15, Math.min(24, Math.floor(sz * 0.5)));
        ctx.font = "500 " + nsz + "px " + FONT;
        ctx.textAlign = "center"; ctx.fillStyle = DIM;
        const maxCh = Math.max(10, Math.floor((W - 40) / (nsz * 0.62)));
        ctx.fillText(fit(next.text, maxCh), px + W / 2, py + H - 34);
      }
      drawLyrBadgeCanvas(x, y, now);
      ctx.restore();
    }

    // Style 7: CASCADE — kinetic diagonal staircase typography; words slide in on cue and pop oversized when active.
    function drawCascadeLyrics(L, idx, x, y, w, h, t, now, playing) {
      const W = w * CW, H = h * CH, px = ox + x * CW, py = oy + y * CH, lv = levels.master || 0;
      const line = L[idx], next = L[idx + 1];
      reserve(x, y, w, h);
      ctx.save(); ctx.beginPath(); ctx.rect(px, py, W, H); ctx.clip();
      ctx.fillStyle = BG; ctx.fillRect(px, py, W, H);
      // Group words into 2-4 crisp kinetic chunks so each phrase steps diagonally across the stage.
      const words = line.words || [];
      const targetChunks = clamp(Math.ceil(words.length / 2), 1, Math.min(4, Math.max(1, Math.floor(H / 64))));
      const per = Math.max(1, Math.ceil(words.length / targetChunks));
      const chunks = [];
      for (let k = 0; k < words.length; k += per) {
        const part = words.slice(k, k + per);
        const text = part.map((wd, pi) => wd.t + (wd.gap && pi < part.length - 1 ? " " : "")).join("").trim();
        if (text) chunks.push({ text, s: part[0].s, e: part[part.length - 1].e });
      }
      if (!chunks.length) chunks.push({ text: line.text || "", s: line.s, e: line.e });
      const usableH = next && H >= 150 ? H - 44 : H - 16;
      let sz = Math.min(62, Math.floor(usableH / (chunks.length * 1.28)));
      sz = Math.max(18, sz);
      ctx.font = "700 " + sz + "px " + FONT;
      // Shrink font if any chunk is wider than 78% of the stage.
      let widest = 0;
      for (const ch of chunks) widest = Math.max(widest, ctx.measureText(ch.text.toUpperCase()).width);
      if (widest > W * 0.78 && widest > 0) sz = Math.max(16, Math.floor(sz * (W * 0.78) / widest));
      const rowH = Math.min(usableH / chunks.length, sz * 1.38);
      const topY = py + (usableH - rowH * chunks.length) / 2 + rowH / 2;

      chunks.forEach((ch, ci) => {
        const label = ch.text.toUpperCase();
        const dt = t - ch.s;
        const enter = calm ? 1 : clamp(dt / 0.24, 0, 1);
        const ease = 1 - Math.pow(1 - enter, 3);
        const active = t >= ch.s && t <= Math.max(ch.e, ch.s + 0.35);
        const sung = t > ch.e;
        const scale = active ? 1.08 + (playing ? lv * 0.08 : 0) : 1;
        ctx.font = "700 " + Math.round(sz * scale) + "px " + FONT;
        const tw = ctx.measureText(label).width;
        const frac = chunks.length > 1 ? ci / (chunks.length - 1) : 0.5;
        const restX = px + 18 + frac * Math.max(0, W - tw - 36);
        const slide = dt < 0 ? 48 : (1 - ease) * 48;
        const cx = restX + slide, cy = topY + ci * rowH;

        ctx.save();
        ctx.textBaseline = "middle"; ctx.textAlign = "left";
        if (dt < 0) {
          ctx.globalAlpha = 0.28; ctx.fillStyle = DIM; ctx.fillText(label, restX, cy);
        } else {
          // Diagonal accent rail beside the active chunk.
          if (active) {
            ctx.fillStyle = RED;
            ctx.fillRect(cx - 12, cy - sz * 0.45, 5, sz * 0.9);
            ctx.shadowColor = RED; ctx.shadowBlur = playing ? 14 + lv * 16 : 8;
          }
          ctx.fillStyle = active ? HOT : sung ? SUB : DIM;
          ctx.fillText(label, cx, cy);
        }
        ctx.restore();
      });
      if (next && H >= 150) {
        ctx.font = "500 18px " + FONT; ctx.textAlign = "right"; ctx.textBaseline = "bottom"; ctx.fillStyle = DIM;
        ctx.fillText(">> " + fit(next.text, Math.max(10, Math.floor((W - 44) / 11))), px + W - 16, py + H - 12);
      }
      drawLyrBadgeCanvas(x, y, now);
      ctx.restore();
    }

    // Style 8: MATRIX — falling crimson phosphor rain that locks into crisp glowing words as they are sung.
    const lyrRain = [];
    const RAIN_CHARS = "01:;.+=*#%@<>[]/";
    function drawMatrixLyrics(L, idx, x, y, w, h, t, now, playing) {
      const W = w * CW, H = h * CH, px = ox + x * CW, py = oy + y * CH, lv = levels.master || 0;
      const line = L[idx], next = L[idx + 1];
      reserve(x, y, w, h);
      ctx.save(); ctx.beginPath(); ctx.rect(px, py, W, H); ctx.clip();
      ctx.fillStyle = BG; ctx.fillRect(px, py, W, H);

      // Soft crimson phosphor rain columns behind the lyrics.
      const colStep = 18, nCols = Math.max(8, Math.floor(W / colStep)), rowStep = 18, nRows = Math.max(6, Math.ceil(H / rowStep));
      while (lyrRain.length < nCols) lyrRain.push({ y: Math.random() * nRows, sp: 0.14 + Math.random() * 0.28, len: 4 + Math.floor(Math.random() * 7), seed: (Math.random() * 997) | 0 });
      const speed = calm ? 0 : (playing ? 0.8 + lv * 1.4 : 0.28);
      ctx.font = "600 15px " + FONT; ctx.textBaseline = "top"; ctx.textAlign = "center";
      for (let c = 0; c < nCols; c++) {
        const d = lyrRain[c];
        d.y += d.sp * speed;
        if (d.y - d.len > nRows) { d.y = -Math.random() * 4; d.len = 4 + Math.floor(Math.random() * 8); }
        const rx = px + c * colStep + colStep / 2;
        for (let k = 0; k < d.len; k++) {
          const ry = Math.floor(d.y) - k;
          if (ry < 0 || ry >= nRows) continue;
          const ch = RAIN_CHARS[(d.seed + ry * 7 + (frameNo >> 2) + k) % RAIN_CHARS.length];
          ctx.fillStyle = k === 0 ? RED : k < 3 ? DIM : FAINT;
          ctx.globalAlpha = k === 0 ? 0.65 : 0.45 * (1 - k / d.len);
          ctx.fillText(ch, rx, py + ry * rowStep);
        }
      }
      ctx.globalAlpha = 1;

      // Fit active line cleanly over the rain inside subtle dark phosphor plates so legibility stays 100%.
      const face = sz => "700 " + sz + "px " + FONT;
      let sz = Math.min(64, Math.floor(H * 0.42)), rows = [];
      for (; sz >= 18; sz = Math.floor(sz * 0.9)) {
        ctx.font = face(sz);
        const sp = ctx.measureText(" ").width;
        rows = [[]]; let rw = 0, ok = true;
        for (const wd of line.words) {
          const ww = ctx.measureText(wd.t).width;
          if (ww > W - 36) ok = false;
          const prevGap = rows[rows.length - 1].length && rows[rows.length - 1][rows[rows.length - 1].length - 1].gap ? sp : 0;
          if (rows[rows.length - 1].length && rw + prevGap + ww > W - 36) { rows.push([]); rw = 0; }
          const gap = rows[rows.length - 1].length && rows[rows.length - 1][rows[rows.length - 1].length - 1].gap ? sp : 0;
          rows[rows.length - 1].push({ ...wd, ww, off: rw + gap });
          rw += gap + ww;
        }
        if ((ok && rows.length * (sz * 1.32) <= H * 0.72) || sz <= 18) break;
      }
      ctx.font = face(sz); ctx.textBaseline = "middle"; ctx.textAlign = "left";
      const lineH = sz * 1.32, topY = py + (H - rows.length * lineH) / 2 + lineH / 2;
      rows.forEach((rw, ri) => {
        const last = rw[rw.length - 1], rowW = last ? last.off + last.ww : 0;
        const startX = px + (W - rowW) / 2, cy = topY + ri * lineH;
        // Dark phosphor backing strip for crisp contrast against rain.
        ctx.fillStyle = "rgba(5,0,1,0.82)";
        ctx.fillRect(startX - 10, cy - sz * 0.62, rowW + 20, sz * 1.24);
        for (const wd of rw) {
          const wx = startX + wd.off, dt = t - wd.s;
          const active = t >= wd.s && t <= Math.max(wd.e, wd.s + 0.28);
          let shown = wd.t;
          if (dt < 0) {
            ctx.fillStyle = FAINT; ctx.fillText(wd.t, wx, cy); continue;
          } else if (dt < 0.2 && !calm) {
            // Brief matrix-decode lock-in as each word triggers.
            const chars = [...wd.t], lock = Math.floor((dt / 0.2) * chars.length);
            shown = chars.map((c, ci) => ci < lock ? c : RAIN_CHARS[(ci * 11 + frameNo * 3) % RAIN_CHARS.length]).join("");
          }
          ctx.save();
          if (active) {
            ctx.fillStyle = BTN_BG;
            ctx.fillRect(wx - 4, cy - sz * 0.54, wd.ww + 8, sz * 1.08);
            ctx.strokeStyle = RED; ctx.lineWidth = 1.5;
            ctx.strokeRect(wx - 4, cy - sz * 0.54, wd.ww + 8, sz * 1.08);
            ctx.shadowColor = RED; ctx.shadowBlur = 12 + lv * 14;
            ctx.fillStyle = HOT;
          } else {
            ctx.fillStyle = SUB;
          }
          ctx.fillText(shown, wx, cy);
          ctx.restore();
        }
      });
      if (next && H >= 140) {
        ctx.font = "500 17px " + FONT; ctx.textAlign = "center"; ctx.textBaseline = "bottom"; ctx.fillStyle = DIM;
        const ntxt = fit(next.text, Math.max(10, Math.floor((W - 36) / 10.5)));
        const nw = ctx.measureText(ntxt).width;
        ctx.fillStyle = "rgba(5,0,1,0.85)"; ctx.fillRect(px + (W - nw) / 2 - 8, py + H - 30, nw + 16, 22);
        ctx.fillStyle = DIM; ctx.fillText(ntxt, px + W / 2, py + H - 11);
      }
      drawLyrBadgeCanvas(x, y, now);
      ctx.restore();
    }

    // Style 9: WAVE — audio-reactive oscillating typography; words ride a live sine wave and crest into white-hot glow.
    function drawWaveLyrics(L, idx, x, y, w, h, t, now, playing) {
      const W = w * CW, H = h * CH, px = ox + x * CW, py = oy + y * CH, lv = levels.master || 0;
      const line = L[idx], next = L[idx + 1];
      reserve(x, y, w, h);
      ctx.save(); ctx.beginPath(); ctx.rect(px, py, W, H); ctx.clip();
      ctx.fillStyle = BG; ctx.fillRect(px, py, W, H);

      // Subtle live sine carrier line running through the middle.
      const phase = now / 260, amp = calm ? 0 : (playing ? 10 + lv * 22 : 5);
      ctx.beginPath();
      for (let sx = 0; sx <= W; sx += 8) {
        const sy = py + H * 0.5 + Math.sin(sx * 0.018 - phase) * (amp * 0.9);
        if (sx === 0) ctx.moveTo(px + sx, sy); else ctx.lineTo(px + sx, sy);
      }
      ctx.strokeStyle = FAINT; ctx.lineWidth = 2; ctx.stroke();

      const face = sz => "700 " + sz + "px " + FONT;
      let sz = Math.min(64, Math.floor(H * 0.4)), rows = [];
      for (; sz >= 18; sz = Math.floor(sz * 0.9)) {
        ctx.font = face(sz);
        const sp = ctx.measureText(" ").width;
        rows = [[]]; let rw = 0, ok = true;
        for (const wd of line.words) {
          const ww = ctx.measureText(wd.t).width;
          if (ww > W - 36) ok = false;
          const prevGap = rows[rows.length - 1].length && rows[rows.length - 1][rows[rows.length - 1].length - 1].gap ? sp : 0;
          if (rows[rows.length - 1].length && rw + prevGap + ww > W - 36) { rows.push([]); rw = 0; }
          const gap = rows[rows.length - 1].length && rows[rows.length - 1][rows[rows.length - 1].length - 1].gap ? sp : 0;
          rows[rows.length - 1].push({ ...wd, ww, off: rw + gap });
          rw += gap + ww;
        }
        if ((ok && rows.length * (sz * 1.45) <= H * 0.72) || sz <= 18) break;
      }
      ctx.font = face(sz); ctx.textBaseline = "middle"; ctx.textAlign = "left";
      const lineH = sz * 1.45, topY = py + (next && H >= 150 ? H * 0.44 : H * 0.5) - (rows.length * lineH) / 2 + lineH / 2;
      let wordNum = 0;
      rows.forEach((rw, ri) => {
        const last = rw[rw.length - 1], rowW = last ? last.off + last.ww : 0;
        const startX = px + (W - rowW) / 2, baseY = topY + ri * lineH;
        for (const wd of rw) {
          const wx = startX + wd.off;
          const active = t >= wd.s && t <= Math.max(wd.e, wd.s + 0.28);
          const sung = t > wd.e;
          const bob = calm ? 0 : Math.sin(wordNum * 0.85 - phase * 1.15) * (active ? amp * 0.65 : amp * 0.35);
          const lift = active ? -Math.min(14, sz * 0.22) - (playing ? lv * 8 : 0) : 0;
          const wy = baseY + bob + lift;
          // Under-word EQ ripple bars when active.
          if (active) {
            const bars = Math.max(3, Math.floor(wd.ww / 8));
            for (let b = 0; b < bars; b++) {
              const bh = 4 + Math.abs(Math.sin(phase * 1.8 + b * 0.9 + wordNum)) * (playing ? 12 + lv * 18 : 6);
              ctx.fillStyle = b % 2 ? RED : DIM;
              ctx.fillRect(wx + b * 8, wy + sz * 0.52, 4, bh);
            }
          }
          ctx.save();
          if (active) { ctx.shadowColor = RED; ctx.shadowBlur = playing ? 16 + lv * 16 : 8; ctx.fillStyle = HOT; }
          else ctx.fillStyle = sung ? SUB : DIM;
          ctx.fillText(wd.t, wx, wy);
          ctx.restore();
          wordNum++;
        }
      });
      if (next && H >= 150) {
        ctx.font = "500 18px " + FONT; ctx.textAlign = "center"; ctx.textBaseline = "bottom"; ctx.fillStyle = DIM;
        ctx.fillText(fit(next.text, Math.max(10, Math.floor((W - 40) / 11))), px + W / 2, py + H - 14);
      }
      drawLyrBadgeCanvas(x, y, now);
      ctx.restore();
    }
    function largeText(text, x, y, w, color) { // two rows: one line of large letters, or two of normal ones
      const W = w * CW, px = ox + x * CW, py = oy + y * CH, size = Math.min(38, Math.floor(W / (len(text) * CW) * 24));
      if (size < 24) { twoLines(text, w).forEach((l, i) => put(x, y + i, l, color)); return; }
      reserve(x, y, w, 2); ctx.fillStyle = BG; ctx.fillRect(px, py, W, CH * 2);
      ctx.font = "600 " + size + "px " + FONT; ctx.textBaseline = "middle"; ctx.textAlign = "left"; ctx.fillStyle = color; ctx.fillText(fit(text, w), px, py + CH);
    }
    // The line is drawn once per stage of burning (unlit, being sung, sung, dying, ash); each frame copies pieces from those.
    const STAGES = [[0.56, 0.62], [1, 0.95], [0.86, 0.72], [0.34, 0.25], [0.12, 0]];
    function burningSheet(line, id, W, H) {
      const made = lyr.sheets.find(q => q.id === id && q.W === W && q.H === H); if (made) return made;
      const A = titleAtlas, canvas = (w, h) => { const c = document.createElement("canvas"); c.width = w; c.height = h; return c; };
      const mask = canvas(W, H), g = mask.getContext("2d", { willReadFrequently: true }), face = px => "400 " + px + "px Impact, 'Arial Black', sans-serif";
      g.font = face(100); const toks = line.words.map(o => ({ s: o.s, e: Math.max(o.e, o.s + 0.35), t: o.t.toUpperCase(), gap: o.gap, w100: g.measureText(o.t.toUpperCase()).width })), space = g.measureText(" ").width * 1.15;
      const groups = []; let open = null; // pieces of one word stay together
      for (const o of toks) { if (!open) groups.push(open = { toks: [], w: 0 }); open.toks.push(o); open.w += o.w100; if (o.gap || wide(o.t)) { open.gap = o.gap; open = null; } }
      const floor = H > 260 ? FY * 5 : 0, room = H - floor; // the flames keep their own strip below the words
      let px = Math.min(300, room * 0.8), out;
      for (;; px *= 0.94) { // the biggest lettering that fits
        const k = px / 100; out = [[]]; let at = 0, ok = true;
        for (const q of groups) { if (at && at + q.w * k > W - 10) { out.push([]); at = 0; } if (q.w * k > W - 10) ok = false; q.at = at; out[out.length - 1].push(q); at += (q.w + (q.gap ? space : 0)) * k; }
        if ((ok && out.length * px <= room) || px < 24) break;
      }
      g.font = face(px); g.fillStyle = "#fff"; g.textBaseline = "alphabetic";
      const top = Math.max(0, (room - out.length * px) / 2);
      out.forEach((row, r) => row.forEach(q => { let tx = 4 + q.at; for (const o of q.toks) { o.x = tx; o.y = top + r * px; o.w = o.w100 * px / 100; o.h = px; g.fillText(o.t, tx, o.y + px * 0.9); tx += o.w; } }));
      const d = g.getImageData(0, 0, W, H).data, sheet = canvas(W, H * STAGES.length), o = sheet.getContext("2d"), tint = canvas(W, H), n = tint.getContext("2d");
      const crisp = px < 100; // small lettering is trimmed to its true edge, or it could not be read
      STAGES.forEach(([lit, fill], k) => {
        if (fill) { n.globalCompositeOperation = "source-over"; n.clearRect(0, 0, W, H); n.drawImage(mask, 0, 0); n.globalCompositeOperation = "source-in"; n.fillStyle = shade(lit * 0.8); n.fillRect(0, 0, W, H); o.globalAlpha = crisp ? Math.min(1, fill + 0.3) : fill; o.drawImage(tint, 0, k * H); o.globalAlpha = 1; }
      });
      for (const q of toks) {
        q.cells = []; const i0 = Math.round(q.x / A.w), i1 = Math.min(Math.floor(W / A.w), Math.round((q.x + q.w) / A.w)), j0 = Math.round(q.y / A.h), j1 = Math.min(Math.floor(H / A.h), Math.round((q.y + q.h) / A.h)); // rounded alike, so neighbours never share a cell
        q.box = [i0 * A.w, j0 * A.h, (i1 - i0) * A.w, (j1 - j0) * A.h];
        for (let j = j0; j < j1; j++) for (let i = i0; i < i1; i++) {
          let c = 0; for (let v = 0; v < A.h; v += 2) for (let u = 0; u < A.w; u += 2) c += d[((j * A.h + v) * W + i * A.w + u) * 4 + 3]; c /= 255 * 15;
          if (c < 0.12) continue;
          const f = (j - j0) / Math.max(1, j1 - j0), r = hash(i + 3, j + 7);
          q.cells.push([i * A.w, j * A.h, clamp((i * A.w - q.x) / q.w, 0, 1), f, r]);
          if (c > 0.3) STAGES.forEach(([lit], k) => { if (k < 4 || r < 0.2) A.stamp(o, c > 0.8 ? RAMP.length - 1 - ((i * 31 + j * 17) % 4) : Math.max(4, Math.round(c * 11)), clamp(Math.round(lit * (1 - f * 0.25) * (SHADES - 1)), 1, SHADES - 1), i * A.w, k * H + j * A.h); });
        }
      }
      if (crisp) { const m5 = canvas(W, H * STAGES.length), q = m5.getContext("2d"); STAGES.forEach((_, k) => q.drawImage(mask, 0, k * H)); o.globalCompositeOperation = "destination-in"; o.drawImage(m5, 0, 0); }
      const Q = { id, W, H, c: sheet, toks, born: 0 }; lyr.sheets.unshift(Q); lyr.sheets.length = Math.min(3, lyr.sheets.length); // the last line, this one and the next
      return Q;
    }
    function drawBurning(L, i, old, burnAt, key, x, y, w, h, t, now, playing) {
      const W = w * CW, H = h * CH, px = ox + x * CW, py = oy + y * CH, A = titleAtlas, lv = levels.master || 0, bits = lyr.bits, live = playing && !calm;
      reserve(x, y, w, h); ctx.save(); ctx.beginPath(); ctx.rect(px, py, W, H); ctx.clip(); ctx.fillStyle = BG; ctx.fillRect(px, py, W, H);
      const Q = burningSheet(L[i], key + i, W, H), P = old >= 0 && burningSheet(L[old], key + old, W, H);
      if (!Q.born) Q.born = now;
      if (!calm) drawFire(px, py, W, H, live ? 0.3 + lv * 0.8 : 0, live && Q.toks.find(o => t >= o.s && t < o.e), live && t > burnAt(i) || old >= 0);
      const spark = (a, b, up) => { if (live && bits.length < 260) bits.push({ x: a, y: b, vx: (Math.random() - 0.5) * 3, vy: -3 - Math.random() * 6 - up * 4, born: now, life: 350 + Math.random() * 800 }); };
      const letters = (Q, fireAt, shown, under) => { // under: the last line, burning away quickly below the new one
        const copy = (k, a, b, cw, ch) => ctx.drawImage(Q.c, a, k * H + b, cw, ch, px + a, py + b, cw, ch);
        for (const o of Q.toks) {
          if (!o.cells.length) continue;
          const lit = fireAt + (under ? 0 : o.x / W * 0.3); // the fire runs along the line
          if (t < o.s) { if (shown >= 1) copy(0, ...o.box); else for (const [a, b, , , r] of o.cells) if (r < shown) copy(0, a, b, A.w, A.h); }
          else if (t < o.e && t < lit) { const sweep = Math.min(o.e - o.s, 0.8); for (const [a, b, u] of o.cells) copy(t < o.s + u * sweep ? 0 : 1, a, b, A.w, A.h); }
          else if (t < lit) { // sung: stays readable, and glows with the music
            copy(2, ...o.box);
            if (live) for (let n = o.cells.length * (0.02 + lv * 0.1); n > 0; n--) { const c = o.cells[Math.random() * o.cells.length | 0]; copy(1, c[0], c[1], A.w, A.h); if (c[3] < 0.3 && Math.random() < 0.02 + lv * 0.03) spark(c[0], c[1], lv); }
          } else for (const [a, b, , f, r] of o.cells) {
            const gone = (t - lit) * (under ? 1.8 : 1) - r * 0.35 - f * 0.25; // the top catches first and it eats its way down
            const k = gone < 0 ? (under ? 0 : 2) : gone < 0.1 ? 1 : gone < 0.24 ? 3 : 4;
            if (k < 4 || !under) copy(k, a, b, A.w, A.h);
            if (k === 1 && Math.random() < 0.12) spark(a, b, lv);
          }
        }
      };
      if (P) letters(P, burnAt(old), 1, true);
      letters(Q, burnAt(i), calm ? 1 : clamp((now - Q.born) / 350, 0, 1));
      lyr.bits = bits.filter(b => now - b.born < b.life && b.y > -FY);
      for (const b of lyr.bits) {
        if (live) { b.x += b.vx + Math.sin(now / 130 + b.y / 20); b.y += b.vy; }
        const v = 1 - (now - b.born) / b.life; artAtlas.stamp(ctx, Math.max(1, Math.round(v * 10)), Math.round(v * (SHADES - 1)), Math.round(px + b.x), Math.round(py + b.y));
      }
      ctx.restore();
    }
    // Low flames under the words. They rise with the music, highest below the word being sung.
    function drawFire(px, py, W, H, heat, word, burning) {
      const nx = Math.floor(W / FX), ny = H > 260 ? 11 : 4; if (ny < 3) return;
      let F = lyr.fire; if (!F || F.nx !== nx || F.ny !== ny) F = lyr.fire = { nx, ny, v: new Float32Array(nx * (ny + 1)) };
      const V = F.v, top = H - ny * FY, n = frameNo;
      if (heat) {
        for (let i = 0; i < nx; i++) { // tongues that wander along the floor
          const at = i * FX, near = word && at > word.x - 14 && at < word.x + word.w + 14, wave = 0.5 + 0.28 * Math.sin(i * 0.37 + n * 0.11) + 0.22 * Math.sin(i * 0.83 - n * 0.17);
          V[ny * nx + i] = (0.2 + wave * wave) * (heat + (near ? 0.6 : 0) + (burning ? 0.3 : 0)) * (0.7 + 0.5 * Math.random());
        }
        const cool = 1.5 / ny;
        for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) { const u = (j + 1) * nx, side = clamp(i + (Math.random() * 3 | 0) - 1, 0, nx - 1); V[j * nx + i] = Math.max(0, V[u + side] * 0.6 + V[u + i] * 0.4 - cool * Math.random() * 0.9); }
      }
      for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) { const v = Math.min(1, V[j * nx + i]); if (v > 0.12) artAtlas.stamp(ctx, Math.max(1, Math.round(v * 11)), Math.round((0.12 + v * 0.5) * (SHADES - 1)), px + i * FX, py + top + j * FY); }
    }

    // ---- frame ----
    function frame() {
      if (!cols) return;
      const now = performance.now(); hits = []; frameNo++; fieldAt = null;
      const peaks = {}; if (mixer) { if (mixer.master) peaks.master = mixer.master.p; mixer.apps.forEach(a => { peaks[a.id] = a.m ? 0 : a.p; }); }
      for (const id of new Set([...Object.keys(levels), ...Object.keys(peaks)])) { const p = peaks[id] || 0, l = levels[id] || 0; levels[id] = p > l ? p : l * 0.8 + p * 0.2; }
      embers();
      const tabs = (x, y, w, h, across) => [["player", "MUSIC"], ["mixer", "MIXER"], ["library", "LISTS"], ["lyrics", "LYRICS"]].forEach(([v, label], i) => {
        const tw = w / 4, th = h / 4, bx = across ? x + Math.floor(i * tw) : x, by = across ? y : y + Math.floor(i * th), on = view === "player" ? v === view : v === side;
        if (across) put(bx, by, label, on ? BG : RED, on ? RED : ""); else put(bx, by + ((th / 2) | 0), (on ? "> " : "  ") + label, on ? HOT : DIM);
        hits.push({ x: bx, y: across ? by - 1 : by, w: across ? tw : w + 1, h: across ? 3 : th, id: "tab" + v, tap: () => { view = v; if (v !== "player") choose(v); else setTyping(false); } });
      });
      const pane = (x, y, w, h, choice) => (side === "library" ? drawLibrary : side === "lyrics" ? drawLyrics : drawMixer)(x, y, w, h, choice);
      const typing = side === "library" && typingNow() && lib.section === "search" && !lib.open;
      if (cols >= 100 && rows >= 16) {
        const pw = cols >= 150 ? Math.round(cols * 0.62) : Math.round(cols * 0.58);
        drawPlayer(0, 0, pw, rows, now); pane(pw + 2, 0, cols - pw - 2, rows, true);
      } else if (cols < 40) {
        if (view === "player") drawPlayer(0, 0, cols, rows - 2, now); else pane(0, 0, cols, rows - 2);
        tabs(0, rows - 1, cols, 1, true);
      } else if (rows >= 40) {
        const ph = Math.round(rows * 0.58); drawPlayer(0, 0, cols, ph, now); pane(0, ph + 2, cols, rows - ph - 2, true);
      } else if (rows >= 20) {
        if (typing) pane(0, 0, cols, rows, true); // more room for results while typing
        else { drawPlayer(0, 0, cols, 12, now); pane(0, 13, cols, rows - 13, true); }
      } else {
        const w = cols - 10;
        if (view === "player") drawPlayer(0, 0, w, rows, now); else pane(0, 0, w, rows);
        tabs(cols - 8, 0, 8, rows, false);
      }
      flush(); placeField();
    }
    function resize() {
      const w = el.clientWidth, h = el.clientHeight, d = window.devicePixelRatio || 1; if (!w || !h) return;
      const pad = 12;
      cols = Math.floor((w - pad * 2) / CW); rows = Math.floor((h - pad) / CH);
      cv.width = Math.round(w * d); cv.height = Math.round(h * d); ctx.setTransform(d, 0, 0, d, 0, 0);
      ox = Math.floor((w - cols * CW) / 2); oy = Math.floor((h - rows * CH) / 2);
      ctx.fillStyle = BG; ctx.fillRect(0, 0, w, h);
      prev = new Array(cols * rows); next = new Array(cols * rows); art.lum = null; artFrame = artSeenFrame = -9; artStatic = ""; frame();
    }

    // ---- touch ----
    const at = e => { const r = cv.getBoundingClientRect(), k = el.clientWidth / r.width; return { x: (e.clientX - r.left) * k, y: (e.clientY - r.top) * k }; };
    cv.addEventListener("pointerdown", e => {
      const p = at(e), gx = (p.x - ox) / CW, gy = (p.y - oy) / CH;
      const hit = hits.slice().reverse().find(b => gx >= b.x && gx < b.x + b.w && gy >= b.y && gy < b.y + b.h);
      if (!hit || drag) return;
      e.preventDefault(); try { cv.setPointerCapture(e.pointerId); } catch (_) { }
      // Lists wait for the finger to lift, so a swipe scrolls instead of playing something.
      if (hit.list) { lib.vel = 0; pressed = hit.id; pressedUntil = Infinity; drag = { kind: "list", pid: e.pointerId, hit, start: p.y, last: p.y, from: hit.list.scroll, moved: false }; }
      else if (hit.tap) { pressed = hit.id; pressedUntil = performance.now() + 160; hit.tap(); }
      else if (hit.seek) drag = { kind: "seek", pid: e.pointerId, hit, v: clamp((gx - hit.x) / hit.w, 0, 1) };
      // Faders move with the finger instead of jumping to it, so a stray touch can't blast the volume.
      else if (hit.vol) drag = { kind: "vol", pid: e.pointerId, hit, id: hit.vol.id, from: hit.vol.v, start: hit.span < 0 ? p.y : p.x, last: hit.vol.v };
      frame();
    });
    cv.addEventListener("pointermove", e => {
      if (!drag || e.pointerId !== drag.pid) return;
      const p = at(e);
      if (drag.kind === "list") {
        if (!drag.moved && Math.abs(p.y - drag.start) > 22) { drag.moved = true; pressed = null; }
        if (drag.moved) { drag.hit.list.scroll = drag.from - (p.y - drag.start) / CH; lib.vel = clamp(lib.vel * 0.5 - (p.y - drag.last) / CH * 0.5, -4, 4); }
        drag.last = p.y; drag.t = performance.now();
      }
      else if (drag.kind === "seek") drag.v = clamp(((p.x - ox) / CW - drag.hit.x) / drag.hit.w, 0, 1);
      else {
        const v = Math.round(clamp(drag.from + ((drag.hit.span < 0 ? p.y : p.x) - drag.start) / drag.hit.span, 0, 1) * 100) / 100;
        if (v !== drag.last) { drag.last = v; setVolume(drag.id, { v }); }
      }
      frame();
    });
    const end = e => {
      if (!drag || e.pointerId !== drag.pid) return;
      if (drag.kind === "seek" && e.type === "pointerup" && media) { held.seek = { v: drag.v, until: performance.now() + 1200 }; command("seek", drag.v * media.dur); }
      if (drag.kind === "list") {
        pressedUntil = performance.now() + 160;
        if (!drag.moved && e.type === "pointerup" && drag.hit.tap) drag.hit.tap();
        if (performance.now() - (drag.t || 0) > 90) lib.vel = 0; // finger rested before lifting
      }
      drag = null; frame();
    };
    cv.addEventListener("pointerup", end); cv.addEventListener("pointercancel", end);

    cv.addEventListener("mousedown", e => e.preventDefault()); // touching the results must not end the typing
    cv.addEventListener("wheel", e => {
      const p = at(e), gx = (p.x - ox) / CW, gy = (p.y - oy) / CH, hit = hits.find(b => b.id === "list" && gx >= b.x && gx < b.x + b.w && gy >= b.y && gy < b.y + b.h);
      if (hit) { e.preventDefault(); lib.vel = 0; hit.list.scroll += Math.sign(e.deltaY) * 3; frame(); }
    }, { passive: false });

    const ro = new ResizeObserver(resize); ro.observe(el); resize();
    // Always keep gentle embers/UI alive; step at ~5 fps when quiet, full ~15 fps when active.
    let tick = 0;
    function isQuietNow() { return !(media && media.playing) && !drag && Math.abs(lib.vel) < 0.02 && (levels.master || 0) < 0.002 && !(mixer && mixer.master && mixer.master.p > 0.002); }
    const timer = setInterval(() => {
      if (document.hidden) return;
      if (!isQuietNow() || tick++ % 3 === 0) frame();
    }, FRAME_MS);
    poll();
    return { onData() { readColours(el); artAtlas = atlas(FX, FY); titleAtlas = atlas(5, 9); strip.key = null; lyr.sheets = []; plCovers.clear(); vinylTile = null; resize(); }, destroy() { setTyping(false); dead = true; clearInterval(timer); clearTimeout(lib.timer); ro.disconnect(); el.replaceChildren(); } };
  }
  window.AudioDeck = { mount };
})();
