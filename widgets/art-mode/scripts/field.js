// Rich Red-Black ASCII Drafting Wave + Architectural Registration Crosshairs + Edge Rulers.
// Unmistakably in Jimmy's Red-ASCII family while uniquely styled as an illuminated artist drafting table.
var Field = (function () {
	'use strict';
	const RAMP = ' .:-=+*#%@';
	const CW = 13, CH = 19;
	const SHADES = ['#1b0403', '#290705', '#390a07', '#4b0d0a', '#5f120d', '#751711', '#8e1d16', '#a8241c', '#c42c23', '#e0382e'];
	const canvas = document.getElementById('field'), ctx = canvas.getContext('2d');
	const glyphs = document.createElement('canvas');
	let W = 0, H = 0, cols = 0, rows = 0, time = 0, pulse = 0, wave = null;

	glyphs.width = CW * 10; glyphs.height = CH;
	const g = glyphs.getContext('2d');
	g.font = '700 17px "Cascadia Mono",Consolas,monospace';
	g.textBaseline = 'top';
	for (let k = 1; k < 10; k++) {
		g.save(); g.beginPath(); g.rect(k * CW, 0, CW, CH); g.clip();
		g.fillStyle = SHADES[k]; g.fillText(RAMP[k], k * CW, 0); g.restore();
	}

	function size(w, h) {
		if (w === W && h === H) return;
		W = w; H = h;
		canvas.width = Math.ceil(w);
		canvas.height = Math.ceil(h);
		cols = Math.ceil(w / CW);
		rows = Math.ceil(h / CH);
		wave = Array.from({ length: cols }, (_, i) => {
			const u = i * CW / 900;
			return [Math.sin(u * 6.5), Math.cos(u * 6.5), Math.sin(u * 2.8), Math.cos(u * 2.8)];
		});
		draw(0);
	}

	function ping() { pulse = 1.0; }

	function draw(dt) {
		if (!W || !H || !wave) return;
		time += dt;
		if (pulse > 0) pulse = Math.max(0, pulse - dt * 2.2);

		ctx.clearRect(0, 0, W, H);

		// 1) Red-ASCII flowing drafting wave concentrated around the rotary dial center & lower edge
		const cx = W * 0.48, cy = H * 0.50;
		const radX = W * 0.34, radY = H * 0.44;
		for (let j = 0; j < rows; j++) {
			const y = j * CH, v = y / Math.max(1, H);
			const p1 = Math.sin(v * 3.8 + time * 0.45) * 1.4 + time * 0.30;
			const p2 = -v * 4.5 - time * 0.24;
			const s1 = Math.sin(p1), c1 = Math.cos(p1), s2 = Math.sin(p2), c2 = Math.cos(p2);
			const q = (y - cy) / radY;
			for (let i = 0; i < cols; i++) {
				const x = i * CW, w = wave[i];
				const p = (x - cx) / radX;
				const r2 = p * p + q * q;
				let d = v * 0.52 - 0.10 + (w[0] * c1 + w[1] * s1 + w[2] * c2 + w[3] * s2) * 0.13;
				if (r2 < 3.5) d += Math.exp(-r2 * 0.9) * (0.48 + pulse * 0.34);
				const k = Math.max(0, Math.min(9, Math.floor(d * 8.5)));
				if (k > 0) ctx.drawImage(glyphs, k * CW, 0, CW, CH, x, y, CW, CH);
			}
		}

		// 2) Architectural "+" registration marks & subtle top/bottom ASCII drafting ruler
		ctx.font = '700 13px "Cascadia Mono",Consolas,monospace';
		ctx.textAlign = 'center';
		ctx.textBaseline = 'middle';
		ctx.fillStyle = 'rgba(255, 110, 96, ' + (0.30 + pulse * 0.25).toFixed(2) + ')';
		for (let y = 36; y < H; y += 72) {
			for (let x = 36; x < W; x += 72) {
				ctx.fillText('+', x, y);
			}
		}
		ctx.fillStyle = 'rgba(255, 90, 78, 0.42)';
		const step = 16, off = Math.floor(time * 7) % step;
		for (let x = off; x < W; x += step) {
			const idx = Math.floor((x - off) / step);
			const ch = idx % 8 === 0 ? '|' : idx % 4 === 0 ? ':' : '.';
			ctx.fillText(ch, x, 6);
			ctx.fillText(ch, x, H - 6);
		}
	}

	return { size, draw, ping };
})();
