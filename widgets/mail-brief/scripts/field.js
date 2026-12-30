// The moving ASCII gradient: rises from the bottom and swells around mail that is due.
var Field = (function () {
	'use strict';
	const RAMP = " .:-=+*#%@", CW = 11, CH = 17, SHADES = ['#1c0504', '#2a0705', '#390a08', '#4a0d0a', '#5c110d', '#6f1511', '#841a15', '#9b201a', '#b32720', '#cc2e26'];
	const canvas = document.getElementById('field'), ink = canvas.getContext('2d');
	const glyphs = document.createElement('canvas'), lights = new Map();
	let cols = 0, rows = 0, W = 0, H = 0, seen = null, time = 0, wave = null;

	glyphs.width = CW * 10; glyphs.height = CH;
	const g = glyphs.getContext('2d');
	g.font = '700 17px "Cascadia Mono",Consolas,monospace'; g.textBaseline = 'top';
	for (let k = 1; k < 10; k++) { g.save(); g.beginPath(); g.rect(k * CW, 0, CW, CH); g.clip(); g.fillStyle = SHADES[k]; g.fillText(RAMP[k], k * CW, 0); g.restore(); }

	function size(w, h) {
		if (w === W && h === H) return;
		W = w; H = h; canvas.width = Math.ceil(w); canvas.height = Math.ceil(h);
		cols = Math.ceil(w / CW); rows = Math.ceil(h / CH); seen = new Int8Array(cols * rows);
		// Each column's share of the two waves, worked out once so drawing needs no trigonometry per character.
		wave = Array.from({ length: cols }, (_, i) => { const u = i * CW / 1000; return [Math.sin(u * 7), Math.cos(u * 7), Math.sin(u * 3.1), Math.cos(u * 3.1)]; });
		draw(0, new Map()); // the moving picture may be resting, so fill the new size now
	}
	// spots: Map of id -> [x, y, radius]
	function draw(seconds, spots) {
		if (!seen) return;
		time += seconds;
		for (const [id, s] of spots) lights.set(id, { s, a: lights.has(id) ? lights.get(id).a : 0, on: true });
		for (const [id, l] of lights) {
			l.a += ((spots.has(id) ? 1 : 0) - l.a) * .5;
			if (l.a < .02 && !spots.has(id)) lights.delete(id);
		}
		const all = [...lights.values()];
		for (let j = 0; j < rows; j++) { const y = j * CH, v = y / H, p1 = Math.sin(v * 4 + time * .5) * 1.5 + time * .35, p2 = -v * 5 - time * .28, s1 = Math.sin(p1), c1 = Math.cos(p1), s2 = Math.sin(p2), c2 = Math.cos(p2); for (let i = 0; i < cols; i++) {
			const x = i * CW, w = wave[i];
			let d = v * .72 - .06 + (w[0] * c1 + w[1] * s1 + w[2] * c2 + w[3] * s2) * .12;
			for (const { s, a } of all) { const p = (x - s[0]) / s[2], q = (y - s[1]) / (s[2] * .85), r = p * p + q * q; if (r < 6) d += Math.exp(-r) * .75 * a; }
			const k = Math.max(0, Math.min(9, Math.floor(d * 9.5))), at = j * cols + i;
			if (seen[at] === k) continue; // only touch characters that changed
			seen[at] = k; ink.clearRect(x, y, CW, CH);
			if (k) ink.drawImage(glyphs, k * CW, 0, CW, CH, x, y, CW, CH);
		} }
	}
	return { size, draw };
})();
