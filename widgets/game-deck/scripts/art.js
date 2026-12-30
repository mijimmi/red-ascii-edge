// ASCII pictures: compact reactive arcade gamepad buddy + Red-Black ASCII cover/hero renderer.
var Art = (function () {
	'use strict';
	const CODE = '01#%@$&0110XF7', EDGE = ':;+*=', RAMP = ' .:-=+*#%@';
	const PALE = '#fff1ec', DARK = '#0a0101', RED = '#ff4a3f', TAU = Math.PI * 2;
	const FONT = '"Cascadia Mono",Consolas,monospace';
	const STOPS = [
		[0, 26, 4, 3],
		[0.24, 118, 18, 15],
		[0.54, 224, 46, 36],
		[0.80, 255, 118, 102],
		[1, 255, 236, 228]
	];

	const mask = document.createElement('canvas');
	const mc = mask.getContext('2d', { willReadFrequently: true });
	const images = new Map();
	const shaded = new Map();

	const noise = (x, y, t) => {
		const v = Math.sin(x * 127.1 + y * 311.7 + t * 74.7) * 43758.5453;
		return v - Math.floor(v);
	};
	const line = (c, p) => {
		c.beginPath();
		p.forEach((q, i) => (i ? c.lineTo(q[0], q[1]) : c.moveTo(q[0], q[1])));
		c.stroke();
	};

	function redTone(t) {
		t = Math.max(0, Math.min(1, t));
		const i = Math.max(1, STOPS.findIndex((s) => t <= s[0]));
		const a = STOPS[i - 1], b = STOPS[i];
		const k = (t - a[0]) / (b[0] - a[0]);
		return [1, 2, 3].map((c) => Math.round(a[c] + (b[c] - a[c]) * k));
	}

	/* ---------- Compact Reactive Gamepad Emblem (for Bay Header) ---------- */
	function padSilhouette(c, bob) {
		c.save();
		c.translate(0, bob);
		c.beginPath();
		c.moveTo(20, 24);
		c.lineTo(80, 24);
		c.quadraticCurveTo(92, 24, 95, 42);
		c.lineTo(96, 68);
		c.quadraticCurveTo(96, 86, 80, 86);
		c.quadraticCurveTo(70, 86, 63, 72);
		c.lineTo(37, 72);
		c.quadraticCurveTo(30, 86, 20, 86);
		c.quadraticCurveTo(4, 86, 4, 68);
		c.lineTo(5, 42);
		c.quadraticCurveTo(8, 24, 20, 24);
		c.closePath();
		c.fill();
		c.fillRect(19, 17, 19, 8);
		c.fillRect(62, 17, 19, 8);
		c.restore();
	}

	function pal(cv, t, moving) {
		const css = cv.offsetWidth;
		if (!css) return;
		const px = Math.round(css * (window.devicePixelRatio || 1));
		const mood = cv.dataset.pal || 'ready';
		const n = Math.max(10, Math.round(css / 6.5)), k = 3;
		if (cv.width !== px) cv.width = cv.height = px;
		if (!moving) t = 5;
		const bob = mood === 'playing' ? [0, -3, -4, -3, 0, 2][t % 6] : mood === 'launching' ? [0, -3, 0, 3][t % 4] : 0;

		mask.width = mask.height = n * k;
		mc.scale(n * k / 100, n * k / 100);
		mc.fillStyle = '#fff';
		padSilhouette(mc, bob);

		const m = mc.getImageData(0, 0, n * k, n * k).data;
		const g = cv.getContext('2d'), cell = px / n;
		g.setTransform(1, 0, 0, 1, 0, 0);
		g.clearRect(0, 0, px, px);
		g.font = '700 ' + (cell * 1.32).toFixed(1) + 'px ' + FONT;
		g.textAlign = 'center';
		g.textBaseline = 'middle';

		for (let y = 0; y < n; y++) {
			for (let x = 0; x < n; x++) {
				let sum = 0;
				for (let j = 0; j < k; j++)
					for (let i = 0; i < k; i++)
						sum += m[((y * k + j) * n * k + x * k + i) * 4 + 3];
				const cover = sum / (255 * k * k);
				if (cover < 0.2) continue;
				const r = noise(x, y, Math.floor(t / (mood === 'playing' ? 3 : 6) + noise(x, y, 0) * 6));
				const set = cover < 0.6 ? EDGE : CODE;
				g.fillStyle = 'rgba(165,20,14,' + (cover * 0.72).toFixed(2) + ')';
				g.fillRect(x * cell, y * cell, cell + 0.5, cell + 0.5);
				g.fillStyle = 'hsl(' + (4 + r * 5) + ' 100% ' + (78 - 22 * (y / n) + r * 10) + '%)';
				g.fillText(set[Math.floor(r * set.length)], (x + 0.5) * cell, (y + 0.55) * cell);
			}
		}

		g.setTransform(px / 100, 0, 0, px / 100, 0, 0);
		g.translate(0, bob);
		g.lineCap = 'square';
		g.lineJoin = 'miter';
		// Crisp D-pad & active buttons
		g.fillStyle = DARK;
		g.fillRect(15, 45, 18, 10); g.fillRect(19, 41, 10, 18);
		g.fillStyle = PALE;
		g.fillRect(17, 47, 14, 6); g.fillRect(21, 43, 6, 14);
		const activeBtn = mood === 'playing' ? t % 4 : -1;
		[[76, 43], [83, 50], [76, 57], [69, 50]].forEach(([bx, by], idx) => {
			g.beginPath(); g.arc(bx, by, 4.5, 0, TAU); g.fillStyle = DARK; g.fill();
			g.beginPath(); g.arc(bx, by, 2.7, 0, TAU); g.fillStyle = idx === activeBtn ? RED : PALE; g.fill();
		});
		// Mini expressive eyes in center
		for (const p of [[DARK, 9], [PALE, 3.8]]) {
			g.strokeStyle = g.fillStyle = p[0]; g.lineWidth = p[1];
			if (mood === 'bad') {
				line(g, [[40, 42], [47, 50]]); line(g, [[47, 42], [40, 50]]);
				line(g, [[53, 42], [60, 50]]); line(g, [[60, 42], [53, 50]]);
			} else if (mood === 'playing') {
				line(g, [[39, 42], [47, 46], [39, 50]]);
				line(g, [[61, 42], [53, 46], [61, 50]]);
			} else {
				const blink = t % 18 === 0;
				for (const ex of [43, 57]) {
					g.beginPath();
					if (blink) { g.moveTo(ex - 4, 46); g.lineTo(ex + 4, 46); g.stroke(); }
					else { g.arc(ex, 46, 3.6, 0, TAU); g.fill(); }
				}
			}
		}
	}

	/* ---------- Steam Cover & Hero Art Renderer ---------- */
	function renderArt(img, w, h, mode, hot, isHero) {
		const c = document.createElement('canvas');
		c.width = w; c.height = h;
		const g = c.getContext('2d', { willReadFrequently: true });
		g.imageSmoothingEnabled = true;
		g.imageSmoothingQuality = 'high';

		const iw = img.naturalWidth || img.width, ih = img.naturalHeight || img.height;
		const scale = Math.max(w / iw, h / ih);
		const dw = iw * scale, dh = ih * scale;
		// Bias portrait covers slightly higher so character faces stay centered
		const oy = isHero ? (h - dh) / 2 : (h - dh) * 0.25;
		g.drawImage(img, (w - dw) / 2, oy, dw, dh);

		if (mode === 'color') return c;

		const d = g.getImageData(0, 0, w, h);
		const data = d.data, n = w * h;
		const light = new Float32Array(n);
		const samples = [];
		const stride = Math.max(1, Math.floor(n / 2200));
		for (let i = 0; i < n; i++) {
			const lum = (data[i * 4] * 0.299 + data[i * 4 + 1] * 0.587 + data[i * 4 + 2] * 0.114) / 255;
			light[i] = lum;
			if (i % stride === 0) samples.push(lum);
		}
		samples.sort((a, b) => a - b);
		const lo = samples.length ? samples[Math.floor(samples.length * 0.04)] : 0;
		const hi = samples.length ? Math.max(lo + 0.22, samples[Math.floor(samples.length * 0.96)]) : 1;
		const lift = (mode === 'ascii' ? 0.90 : 1.0) * (hot ? 1.08 : 0.96);

		for (let i = 0; i < n; i++) {
			const norm = Math.max(0, Math.min(1, (light[i] - lo) / (hi - lo)));
			light[i] = norm;
			// Slightly deeper shadow floor on hero banners so white logos pop cleanly
			const rgb = redTone((isHero ? 0.08 : 0.14) + norm * (isHero ? 0.84 : 0.84));
			data[i * 4] = Math.min(255, Math.round(rgb[0] * lift));
			data[i * 4 + 1] = Math.min(255, Math.round(rgb[1] * lift));
			data[i * 4 + 2] = Math.min(255, Math.round(rgb[2] * lift));
			data[i * 4 + 3] = 255;
		}
		g.putImageData(d, 0, 0);

		if (mode === 'ascii') {
			const fs = isHero ? Math.max(9, Math.min(12, Math.round(h / 26))) : Math.max(7, Math.min(10, Math.round(w / 22)));
			const cw = fs * 0.62, ch = fs * 0.98;
			g.font = '700 ' + fs + 'px ' + FONT;
			g.textBaseline = 'top';
			g.globalAlpha = hot ? 0.44 : 0.34;
			for (let y = 0; y < h; y += ch) {
				for (let x = 0; x < w; x += cw) {
					const u = Math.min(w - 1, (x + cw * 0.5) | 0);
					const v = Math.min(h - 1, (y + ch * 0.5) | 0);
					const t = light[v * w + u];
					if (t < 0.14) continue;
					const rgb = redTone(0.46 + t * 0.54);
					g.fillStyle = 'rgb(' + rgb[0] + ',' + rgb[1] + ',' + rgb[2] + ')';
					g.fillText(RAMP[Math.min(9, 1 + Math.floor(t * 8.9))], x, y);
				}
			}
			g.globalAlpha = 1;
		}

		return c;
	}

	function drawFallback(cv, title) {
		const w = cv.width, h = cv.height;
		if (!w || !h) return;
		const g = cv.getContext('2d');
		g.fillStyle = '#140403';
		g.fillRect(0, 0, w, h);
		let seed = 17;
		for (const ch of title) seed = (seed * 31 + ch.codePointAt(0)) % 9973;
		const cell = Math.max(14, Math.round(Math.min(w, h) / 10));
		const cols = Math.ceil(w / cell), rows = Math.ceil(h / cell);
		g.font = '700 ' + Math.round(cell * 0.85) + 'px ' + FONT;
		g.textAlign = 'center'; g.textBaseline = 'middle';
		for (let y = 0; y < rows; y++) {
			for (let x = 0; x < cols; x++) {
				const r = noise(Math.min(x, cols - 1 - x), y, seed);
				if (r < 0.48) continue;
				g.fillStyle = 'rgba(175,28,20,' + (0.22 + r * 0.4).toFixed(2) + ')';
				g.fillRect(x * cell, y * cell, cell, cell);
				g.fillStyle = 'rgba(255,140,125,0.42)';
				g.fillText(CODE[Math.floor(r * CODE.length)], (x + 0.5) * cell, (y + 0.55) * cell);
			}
		}
		const words = title.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
		const abbr = (words.length > 1 ? words[0][0] + words[1][0] : (words[0] || '?').slice(0, 3)).toUpperCase();
		g.font = '700 ' + Math.round(Math.min(w, h) * 0.3) + 'px ' + FONT;
		g.lineWidth = Math.max(4, Math.min(w, h) * 0.06);
		g.lineJoin = 'round';
		g.strokeStyle = DARK; g.fillStyle = PALE;
		g.strokeText(abbr, w / 2, h * 0.46);
		g.fillText(abbr, w / 2, h * 0.46);
	}

	function load(url, onReady) {
		const old = images.get(url);
		if (old && (old.ok || old.busy || Date.now() - old.at < 30000)) return old;
		if (images.size > 200) images.clear();
		const entry = { busy: true, ok: false, failed: false, at: Date.now(), img: new Image() };
		images.set(url, entry);
		entry.img.crossOrigin = 'anonymous';
		entry.img.onload = () => { entry.busy = false; entry.ok = true; onReady(); };
		entry.img.onerror = () => { entry.busy = false; entry.failed = true; onReady(); };
		entry.img.src = url;
		return entry;
	}

	function covers(el, mode, onReady) {
		const dpr = Math.min(2, window.devicePixelRatio || 1);
		for (const c of el.querySelectorAll('canvas[data-art]')) {
			const cssW = c.offsetWidth, cssH = c.offsetHeight;
			if (!cssW || !cssH) continue;
			const w = Math.max(60, Math.round(cssW * dpr));
			const h = Math.max(60, Math.round(cssH * dpr));
			const url = c.dataset.art;
			const title = c.dataset.title || '';
			const isHero = c.dataset.kind === 'hero';
			const hot = !!c.closest('.hot, .sel');

			if (!url) {
				const fid = ['fb', title, w, h].join('|');
				if (c.painted === fid) continue;
				c.width = w; c.height = h;
				drawFallback(c, title);
				c.painted = fid;
				continue;
			}

			const entry = load(url, onReady);
			if (entry.failed) {
				const fid = ['fb', title, w, h].join('|');
				if (c.painted === fid) continue;
				c.width = w; c.height = h;
				drawFallback(c, title);
				c.painted = fid;
				continue;
			}
			if (!entry.ok) {
				if (!c.painted) {
					c.width = w; c.height = h;
					drawFallback(c, title);
					c.painted = 'loading';
				}
				continue;
			}

			const id = [url, w, h, mode, hot, isHero].join('|');
			if (c.painted === id) continue;
			if (!shaded.has(id)) {
				if (shaded.size > 220) shaded.clear();
				shaded.set(id, renderArt(entry.img, w, h, mode, hot, isHero));
			}
			c.width = w; c.height = h;
			c.getContext('2d').drawImage(shaded.get(id), 0, 0);
			c.painted = id;
		}
	}

	return {
		pal(el, t, moving) { el.querySelectorAll('canvas[data-pal]').forEach((c) => pal(c, t, moving)); },
		covers
	};
})();
