// Retro-tactical ASCII perspective horizon grid + drifting crimson arcade sparks.
// Distinct from Mail Brief's plasma wave while staying 100% in the red-and-black ASCII family.
var Field = (function () {
	'use strict';
	const CW = 12, CH = 18;
	const FONT = '700 16px "Cascadia Mono",Consolas,monospace';
	const canvas = document.getElementById('field'), ctx = canvas.getContext('2d');
	let W = 0, H = 0, cols = 0, rows = 0, time = 0;
	let sparks = [];

	function seedSparks(w, h) {
		const count = Math.max(18, Math.min(48, Math.round((w * h) / 26000)));
		sparks = Array.from({ length: count }, (_, i) => ({
			x: ((i * 197.3) % 1) * w,
			y: ((i * 311.7) % 1) * h,
			vy: 8 + ((i * 53) % 18),
			glyph: ['.', ':', '+', '*', '\u00b7'][i % 5],
			bright: 0.25 + ((i * 29) % 55) / 100,
			phase: i * 1.7,
		}));
	}

	function size(w, h) {
		if (w === W && h === H) return;
		W = w; H = h;
		canvas.width = Math.ceil(w);
		canvas.height = Math.ceil(h);
		cols = Math.ceil(w / CW);
		rows = Math.ceil(h / CH);
		seedSparks(w, h);
		draw(0, false);
	}

	function draw(dt, playing) {
		if (!W || !H) return;
		const speed = playing ? 1.85 : 0.85;
		time += dt * speed;

		ctx.clearRect(0, 0, W, H);
		ctx.font = FONT;
		ctx.textBaseline = 'top';

		const horizonY = Math.round(H * 0.54);
		const cx = W * 0.5;

		// 1) Subtle receding ASCII perspective floor lines (bottom half)
		const floorH = Math.max(1, H - horizonY);
		const zLines = 8;
		for (let i = 0; i < zLines; i++) {
			// Exponential depth spacing scrolling toward viewer
			const raw = ((i / zLines) + (time * 0.14)) % 1;
			const depth = raw * raw;
			const y = horizonY + depth * floorH;
			const rowY = Math.floor(y / CH) * CH;
			const alpha = (0.10 + depth * 0.42).toFixed(2);
			ctx.fillStyle = 'rgba(180,36,28,' + alpha + ')';
			const ch = depth > 0.55 ? '=' : depth > 0.22 ? '-' : '.';
			for (let c = 0; c < cols; c += 2) {
				ctx.fillText(ch, c * CW, rowY);
			}
		}

		// 2) Vanishing-point perspective rays in ASCII
		const rays = 10;
		for (let r = -rays; r <= rays; r++) {
			const spread = r / rays;
			const steps = 11;
			for (let s = 1; s <= steps; s++) {
				const t = (s / steps);
				const depth = t * t;
				const y = horizonY + depth * floorH;
				const x = cx + spread * (W * 0.95) * (0.08 + depth * 0.92);
				if (x < -CW || x > W) continue;
				const gx = Math.floor(x / CW) * CW;
				const gy = Math.floor(y / CH) * CH;
				const alpha = (0.09 + depth * 0.36).toFixed(2);
				ctx.fillStyle = 'rgba(215,44,34,' + alpha + ')';
				const glyph = Math.abs(spread) < 0.08 ? '|' : spread < 0 ? '/' : '\\';
				ctx.fillText(glyph, gx, gy);
			}
		}

		// 3) Subtle horizon scanner line
		ctx.fillStyle = playing ? 'rgba(255,74,63,0.34)' : 'rgba(160,34,26,0.22)';
		for (let c = 0; c < cols; c++) {
			const wave = Math.sin(c * 0.35 + time * 2.2);
			if (wave > -0.25) ctx.fillText(wave > 0.55 ? ':' : '.', c * CW, horizonY - CH);
		}

		// 4) Drifting ASCII arcade sparks rising gently
		for (const sp of sparks) {
			sp.y -= sp.vy * dt * speed;
			if (sp.y < -CH) {
				sp.y = H + CH;
				sp.x = ((sp.x + 173) % Math.max(1, W));
			}
			const pulse = 0.55 + 0.45 * Math.sin(time * 2.4 + sp.phase);
			const a = (sp.bright * pulse * (playing ? 1.25 : 0.85)).toFixed(2);
			ctx.fillStyle = 'rgba(255,112,96,' + Math.min(0.85, Number(a)) + ')';
			const gx = Math.floor(sp.x / CW) * CW;
			const gy = Math.floor(sp.y / CH) * CH;
			ctx.fillText(sp.glyph, gx, gy);
		}
	}

	return { size, draw };
})();
