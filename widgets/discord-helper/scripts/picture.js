// Loads a picture and draws it in red with ASCII characters over it, taken from the same picture.
var Picture = (function () {
	'use strict';
	const STOPS = [[0, 10, 1, 1], [.3, 74, 9, 7], [.62, 186, 32, 24], [.85, 255, 78, 62], [1, 255, 196, 182]];
	const RAMP = ' .:-=+*#%@';
	const images = new Map(), shaded = new Map();

	function red(t) {
		t = Math.max(0, Math.min(1, t));
		const i = Math.max(1, STOPS.findIndex((s) => t <= s[0])), a = STOPS[i - 1], b = STOPS[i], k = (t - a[0]) / (b[0] - a[0]);
		return [1, 2, 3].map((c) => Math.round(a[c] + (b[c] - a[c]) * k));
	}

	function shade(img, px, hot) {
		const c = document.createElement('canvas'); c.width = c.height = px;
		const g = c.getContext('2d', { willReadFrequently: true });
		g.imageSmoothingQuality = 'high'; g.drawImage(img, 0, 0, px, px);
		const d = g.getImageData(0, 0, px, px), light = new Float32Array(px * px);
		for (let i = 0; i < light.length; i++) light[i] = (d.data[i * 4] * .3 + d.data[i * 4 + 1] * .59 + d.data[i * 4 + 2] * .11) / 255 * (d.data[i * 4 + 3] / 255);
		// Stretch each picture to the full range so dark or washed-out ones still read.
		const sorted = Float32Array.from(light).sort(), lo = sorted[Math.floor(light.length * .02)], hi = Math.max(lo + .15, sorted[Math.floor(light.length * .98)]);
		const big = px > 90, under = (big ? .62 : .84) * (hot ? 1.12 : 1);
		for (let i = 0; i < light.length; i++) {
			light[i] = Math.max(0, Math.min(1, (light[i] - lo) / (hi - lo)));
			const rgb = red(.1 + light[i] * .82);
			for (let k = 0; k < 3; k++) d.data[i * 4 + k] = rgb[k] * under;
			d.data[i * 4 + 3] = 255;
		}
		g.putImageData(d, 0, 0);
		const fs = big ? Math.max(8, px / 18) : 7, cw = fs * .586, ch = fs * .92;
		g.font = '700 ' + fs + 'px "Cascadia Mono",Consolas,monospace'; g.textBaseline = 'top'; g.globalAlpha = big ? .95 : .5;
		for (let y = 0; y < px; y += ch) for (let x = 0; x < px; x += cw) {
			let sum = 0, n = 0;
			for (let v = y | 0; v < Math.min(px, y + ch); v += 2) for (let u = x | 0; u < Math.min(px, x + cw); u++) { sum += light[v * px + u]; n++; }
			const t = n ? sum / n : 0;
			g.fillStyle = 'rgb(' + red(.34 + t * (hot ? .66 : .56)) + ')';
			g.fillText(RAMP[Math.min(9, 1 + Math.floor(t * 8.9))], x, y);
		}
		return c;
	}

	function load(url, onReady) {
		const old = images.get(url);
		if (old && (old.ok || old.busy || Date.now() - old.at < 60000)) return old;
		if (images.size > 400) images.clear();
		const entry = { busy: true, ok: false, at: Date.now(), img: new Image() };
		images.set(url, entry);
		entry.img.crossOrigin = 'anonymous';
		entry.img.onload = () => { entry.busy = false; entry.ok = true; onReady(); };
		entry.img.onerror = () => { entry.busy = false; };
		entry.img.src = url;
		return entry;
	}

	// Paint every canvas[data-pic] under el; ones still loading keep their initials.
	function paint(el, onReady) {
		for (const c of el.querySelectorAll('canvas[data-pic]')) {
			const entry = load(c.dataset.pic, onReady);
			if (!entry.ok) continue;
			const px = Math.round(c.dataset.size * (window.devicePixelRatio || 1)), hot = !!c.closest('.talking'), id = [c.dataset.pic, px, hot].join(' ');
			if (c.painted === id) continue;
			if (!shaded.has(id)) { if (shaded.size > 300) shaded.clear(); shaded.set(id, shade(entry.img, px, hot)); }
			c.width = c.height = px; c.getContext('2d').drawImage(shaded.get(id), 0, 0); c.painted = id;
		}
	}
	return { paint, RAMP };
})();
