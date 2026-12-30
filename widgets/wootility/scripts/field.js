// Red-ASCII Hall-Effect Magnetic Flux Field: rippling crimson ASCII waves
// inspired by Wooting 80HE Lekker Hall-Effect magnetic sensors.
var Field = (function () {
	'use strict';
	const RAMP = ' .:-=~+*#%@';
	const CW = 13, CH = 19;
	const SHADES = ['#1b0403', '#290705', '#390a07', '#4c0e0a', '#61130e', '#781812', '#921f17', '#ad261d', '#ca2f25', '#e63c32'];
	const canvas = document.getElementById('field'), ctx = canvas.getContext('2d');
	const glyphs = document.createElement('canvas');
	let W = 0, H = 0, cols = 0, rows = 0, time = 0, pulse = 0;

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
		draw(0);
	}

	function ping() { pulse = 1.0; }

	function draw(dt) {
		if (!W || !H) return;
		time += dt;
		if (pulse > 0) pulse = Math.max(0, pulse - dt * 2.2);
		ctx.clearRect(0, 0, W, H);

		for (let j = 0; j < rows; j++) {
			const y = j * CH;
			const yn = y / Math.max(1, H);
			// Magnetic flux horizontal wave bands centered around the 80HE keyboard chassis
			for (let i = 0; i < cols; i++) {
				const x = i * CW;
				const xn = x / Math.max(1, W);
				const wave1 = Math.sin(xn * 9.0 - time * 1.1 + Math.sin(yn * 5.0) * 1.4);
				const wave2 = Math.cos((xn * 4.5 + yn * 3.8) + time * 0.65);
				const centerBoost = Math.exp(-Math.pow((yn - 0.52) * 2.1, 2)) * 0.45;
				const d = (wave1 * 0.28 + wave2 * 0.18 + 0.32) * (0.55 + centerBoost) + yn * 0.25 + pulse * 0.28;
				const k = Math.max(0, Math.min(9, Math.floor(d * 8.2)));
				if (k > 0) ctx.drawImage(glyphs, k * CW, 0, CW, CH, x, y, CW, CH);
			}
		}
	}

	return { size, draw, ping };
})();
