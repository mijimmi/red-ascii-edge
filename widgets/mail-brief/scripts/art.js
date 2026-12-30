// ASCII pictures: the envelope whose mood follows your mail, and a badge for each sender.
var Art = (function () {
	'use strict';
	const CODE = '01#%@$&0110XF7', EDGE = ':;+*=', PALE = '#fff1ec', DARK = '#0a0101', TAU = Math.PI * 2;
	const FONT = '"Cascadia Mono",Consolas,monospace';
	const mask = document.createElement('canvas'), mc = mask.getContext('2d', { willReadFrequently: true });
	// The same cell keeps its character for a while, so the picture flickers instead of boiling.
	const noise = (x, y, t) => { const v = Math.sin(x * 127.1 + y * 311.7 + t * 74.7) * 43758.5453; return v - Math.floor(v); };
	const line = (c, p) => { c.beginPath(); p.forEach((q, i) => (i ? c.lineTo(q[0], q[1]) : c.moveTo(q[0], q[1]))); c.stroke(); };
	const lift = (t) => [0, 1, 2, 2, 1, 0][t % 6];

	/* ---------- the envelope, in a 100 by 100 space. Moods: clear, act, hot, bad ---------- */
	const isOpen = (mood) => mood === 'act' || mood === 'hot';
	function body(c, mood) {
		if (!isOpen(mood)) { c.fillRect(5, 22, 90, 64); return; }
		c.fillRect(5, 38, 90, 56);
		c.beginPath(); c.moveTo(5, 40); c.lineTo(50, 6); c.lineTo(95, 40); c.fill();
	}
	function letter(c, mood, t) {
		const y = 12 - lift(mood === 'hot' ? t * 2 : t) * 1.5;
		c.fillStyle = DARK; c.fillRect(24, y - 3, 52, 45 - y);
		c.fillStyle = PALE; c.fillRect(27, y, 46, 40 - y);
		c.fillStyle = '#d3221a'; c.fillRect(47, y + 4, 6, 12); c.fillRect(47, y + 19, 6, 5);
	}
	function face(c, mood, t) {
		if (!isOpen(mood)) c.translate(0, -10);
		if (mood === 'bad') { for (const x of [24, 76]) { line(c, [[x - 5, 67], [x + 5, 77]]); line(c, [[x + 5, 67], [x - 5, 77]]); } line(c, [[42, 82], [58, 82]]); return; }
		if (mood === 'clear') {
			const shut = t % 24 < 20;
			for (const x of [24, 76]) { c.beginPath(); if (shut) c.arc(x, 77, 6.5, Math.PI + .25, -.25); else c.arc(x, 73, 3, 0, TAU); c.stroke(); }
			c.beginPath(); c.arc(50, 77, 8, .15, Math.PI - .15); c.stroke();
			return;
		}
		const look = [0, 0, 0, 3, 3, 0, 0, -3, -3][t % 9];
		if (mood === 'hot') { line(c, [[21, 56], [33, 62], [21, 68]]); line(c, [[79, 56], [67, 62], [79, 68]]); line(c, [[38, 79], [44, 75], [50, 79], [56, 75], [62, 79]]); return; }
		for (const x of [28, 72]) { c.beginPath(); c.arc(x + look, 62, t % 19 === 0 ? 1 : 5, 0, TAU); c.fill(); }
		c.beginPath(); c.arc(50 + look / 2, 77, 4, 0, TAU); c.stroke();
	}
	function pal(cv, t, moving) {
		const css = cv.offsetWidth; if (!css) return;
		const px = Math.round(css * (window.devicePixelRatio || 1)), mood = cv.dataset.pal, n = Math.max(14, Math.round(css / 8.5)), k = 3;
		if (cv.width !== px) cv.width = cv.height = px;
		if (!moving) t = 5;
		mask.width = mask.height = n * k; // also clears it
		mc.scale(n * k / 100, n * k / 100); mc.fillStyle = '#fff'; body(mc, mood);
		const m = mc.getImageData(0, 0, n * k, n * k).data, g = cv.getContext('2d'), cell = px / n;
		g.setTransform(1, 0, 0, 1, 0, 0); g.shadowBlur = 0; g.clearRect(0, 0, px, px);
		g.font = '700 ' + (cell * 1.32).toFixed(1) + 'px ' + FONT; g.textAlign = 'center'; g.textBaseline = 'middle';
		for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) {
			let sum = 0;
			for (let j = 0; j < k; j++) for (let i = 0; i < k; i++) sum += m[((y * k + j) * n * k + x * k + i) * 4 + 3];
			const cover = sum / (255 * k * k); if (cover < .2) continue;
			const r = noise(x, y, Math.floor(t / 6 + noise(x, y, 0) * 6)), set = cover < .6 ? EDGE : CODE;
			g.fillStyle = 'rgba(150,18,12,' + (cover * .62).toFixed(2) + ')'; g.fillRect(x * cell, y * cell, cell + .5, cell + .5);
			g.fillStyle = 'hsl(' + (4 + r * 5) + ' 100% ' + (78 - 24 * (y / n) + r * 10 - (cover < .6 ? 12 : 0)) + '%)';
			g.fillText(set[Math.floor(r * set.length)], (x + .5) * cell, (y + .55) * cell);
		}
		g.setTransform(px / 100, 0, 0, px / 100, 0, 0); g.lineCap = 'square'; g.lineJoin = 'miter';
		if (isOpen(mood)) letter(g, mood, t);
		// The closed flap stays dim: in white it looks like angry eyebrows
		else for (const p of [[DARK, 6], ['#ff8d80', 1.8]]) { g.strokeStyle = p[0]; g.lineWidth = p[1]; line(g, [[8, 25], [50, 49], [92, 25]]); }
		// A dark outline first, so the face reads on top of the code
		for (const p of [[DARK, 11], [PALE, 4.2]]) { g.strokeStyle = g.fillStyle = p[0]; g.lineWidth = p[1]; g.shadowColor = DARK; g.shadowBlur = p[0] === DARK ? px * .03 : 0; g.save(); face(g, mood, t); g.restore(); }
	}

	/* ---------- a sender's badge: its own mirrored pattern of code, with initials on top ---------- */
	function badge(cv) {
		const css = cv.offsetWidth; if (!css) return;
		const px = Math.round(css * (window.devicePixelRatio || 1)), name = cv.dataset.who, n = 7, cell = px / n, g = cv.getContext('2d');
		cv.width = cv.height = px;
		let seed = 7; for (const ch of name) seed = (seed * 31 + ch.codePointAt(0)) % 9973;
		g.font = '700 ' + (cell * 1.25).toFixed(1) + 'px ' + FONT; g.textAlign = 'center'; g.textBaseline = 'middle';
		for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) {
			const r = noise(Math.min(x, n - 1 - x), y, seed), on = r > .45;
			g.fillStyle = on ? 'rgba(190,30,22,' + (.35 + r * .5).toFixed(2) + ')' : '#1c0605'; g.fillRect(x * cell, y * cell, cell + .5, cell + .5);
			if (on) { g.fillStyle = 'rgba(255,140,125,.55)'; g.fillText(CODE[Math.floor(r * CODE.length)], (x + .5) * cell, (y + .55) * cell); }
		}
		const words = name.split(/[^\p{L}\p{N}]+/u).filter(Boolean), text = (words.length > 1 ? [...words[0]][0] + [...words[1]][0] : [...(words[0] || '?')].slice(0, 2).join('')).toUpperCase();
		g.font = '700 ' + Math.round(px * .5) + 'px ' + FONT; g.lineJoin = 'round'; g.lineWidth = px * .16; g.strokeStyle = DARK; g.fillStyle = PALE;
		g.strokeText(text, px / 2, px * .53); g.fillText(text, px / 2, px * .53);
		cv.drawn = css;
	}
	return {
		pal(el, t, moving) { el.querySelectorAll('canvas[data-pal]').forEach((c) => pal(c, t, moving)); },
		badges(el) { el.querySelectorAll('canvas[data-who]').forEach((c) => { if (c.drawn !== c.offsetWidth) badge(c); }); },
	};
})();
