// Precision Illuminated Red-ASCII Rotary Encoder + Animated ASCII Studio Nib Emblem.
var Dial = (function () {
	'use strict';
	const RAMP = ' .:-=+*#%@';
	const CODE = '01#%@$&*+=/';
	const FONT = '"Cascadia Mono",Consolas,monospace';
	const TAU = Math.PI * 2;
	let activeDrag = null;

	const noise = (x, y, t) => {
		const v = Math.sin(x * 127.1 + y * 311.7 + t * 74.7) * 43758.5453;
		return v - Math.floor(v);
	};

	/* ---------- Animated Red-ASCII Artist Stylus/Nib Emblem (header badge) ---------- */
	function nib(cv, t, moving) {
		if (!cv) return;
		const css = cv.offsetWidth;
		if (!css) return;
		const px = Math.round(css * Math.min(2, window.devicePixelRatio || 1));
		if (cv.width !== px) cv.width = cv.height = px;
		const g = cv.getContext('2d');
		g.clearRect(0, 0, px, px);
		if (!moving) t = 4;

		const n = 7, cell = px / n;
		// Diagonal stylus/brush pixel mask on 7x7 ASCII matrix
		const shape = [
			'0000111',
			'0001111',
			'0011110',
			'0111100',
			'0111000',
			'1110000',
			'1100000',
		];
		g.font = '700 ' + (cell * 1.15).toFixed(1) + 'px ' + FONT;
		g.textAlign = 'center';
		g.textBaseline = 'middle';
		for (let y = 0; y < n; y++) {
			for (let x = 0; x < n; x++) {
				if (shape[y][x] !== '1') continue;
				const isTip = y >= 5;
				const r = noise(x, y, Math.floor(t / 4 + (x + y)));
				g.fillStyle = isTip ? 'rgba(255, 74, 63, 0.85)' : 'rgba(185, 28, 20, 0.65)';
				g.fillRect(x * cell, y * cell, cell + 0.5, cell + 0.5);
				g.fillStyle = isTip ? '#fff6f3' : 'hsl(' + (4 + r * 5) + ' 100% ' + (76 + r * 14) + '%)';
				g.fillText(CODE[Math.floor(r * CODE.length)], (x + 0.5) * cell, (y + 0.54) * cell);
			}
		}
	}

	/* ---------- Main Precision Red-ASCII Rotary Encoder ---------- */
	function draw(cv, opts) {
		if (!cv) return;
		const css = Math.min(cv.offsetWidth, cv.offsetHeight);
		if (!css) return;
		const dpr = Math.min(2, window.devicePixelRatio || 1);
		const px = Math.round(css * dpr);
		if (cv.width !== px || cv.height !== px) {
			cv.width = px;
			cv.height = px;
		}
		const g = cv.getContext('2d');
		g.clearRect(0, 0, px, px);

		const cx = px / 2, cy = px / 2;
		const rEdge = px * 0.484;
		const rTickOuter = px * 0.456;
		const rRing = px * 0.362;
		const rInner = px * 0.258;
		const mode = opts.mode || 'brush';
		const val = opts.value;
		const norm = Math.max(0, Math.min(1, opts.norm));
		const angle = opts.angle || 0;
		const flash = opts.flash || 0;
		const t = opts.beat || 0;

		// 1) Illuminated crimson light-table halo behind wheel
		const halo = g.createRadialGradient(cx, cy, rInner * 0.35, cx, cy, rEdge);
		halo.addColorStop(0, 'rgba(255, 74, 63, ' + (0.24 + flash * 0.16).toFixed(2) + ')');
		halo.addColorStop(0.55, 'rgba(145, 22, 16, 0.18)');
		halo.addColorStop(1, 'rgba(8, 2, 2, 0)');
		g.fillStyle = halo;
		g.beginPath(); g.arc(cx, cy, rEdge, 0, TAU); g.fill();

		// 2) Outer machined bezel ring + ASCII compass pips
		g.strokeStyle = 'rgba(195, 62, 54, 0.72)';
		g.lineWidth = Math.max(1.5, px * 0.005);
		g.beginPath(); g.arc(cx, cy, rEdge, 0, TAU); g.stroke();

		// 3) 60 Milled Vernier Ticks around 270-degree arc
		const startA = Math.PI * 0.75;
		const sweepA = Math.PI * 1.5;
		const totalTicks = 60;
		const activeTicks = Math.round(norm * totalTicks);

		for (let i = 0; i <= totalTicks; i++) {
			const frac = i / totalTicks;
			const a = startA + frac * sweepA;
			const major = i % 10 === 0;
			const mid = i % 5 === 0 && !major;
			const lit = i <= activeTicks;
			const len = major ? px * 0.068 : mid ? px * 0.046 : px * 0.026;
			const r0 = rTickOuter - len;
			const r1 = rTickOuter;

			g.strokeStyle = lit
				? (flash > 0 ? '#fff6f3' : (major ? '#fff6f3' : '#ff4a3f'))
				: (major ? '#8e2d26' : '#461411');
			g.lineWidth = major ? Math.max(2.4, px * 0.011) : mid ? Math.max(1.6, px * 0.008) : Math.max(1.2, px * 0.005);
			g.beginPath();
			g.moveTo(cx + Math.cos(a) * r0, cy + Math.sin(a) * r0);
			g.lineTo(cx + Math.cos(a) * r1, cy + Math.sin(a) * r1);
			g.stroke();
		}

		// 4) Recessed Track & Glowing Active Arc
		g.strokeStyle = '#340b09';
		g.lineWidth = Math.max(6, px * 0.026);
		g.beginPath(); g.arc(cx, cy, rRing, startA, startA + sweepA); g.stroke();

		g.save();
		g.shadowColor = '#ff4a3f';
		g.shadowBlur = px * (0.045 + flash * 0.04);
		g.strokeStyle = flash > 0 ? '#fff6f3' : '#ff4a3f';
		g.lineWidth = Math.max(5, px * 0.022);
		g.beginPath();
		g.arc(cx, cy, rRing, startA, startA + Math.max(0.06, norm * sweepA));
		g.stroke();
		g.restore();

		// 5) Subtle Rotating ASCII Reticle Ring
		g.save();
		g.translate(cx, cy);
		g.rotate(angle * 0.6 + t * 0.016);
		g.strokeStyle = 'rgba(255, 130, 118, 0.34)';
		g.lineWidth = Math.max(1.2, px * 0.005);
		g.setLineDash([px * 0.024, px * 0.032]);
		g.beginPath(); g.arc(0, 0, rInner + px * 0.038, 0, TAU); g.stroke();
		g.restore();

		// 6) Tactile Rotary Thumb Pip
		const knobA = startA + norm * sweepA;
		const kx = cx + Math.cos(knobA) * rRing;
		const ky = cy + Math.sin(knobA) * rRing;
		g.save();
		g.shadowColor = '#ff4a3f';
		g.shadowBlur = px * 0.045;
		g.fillStyle = '#080202';
		g.beginPath(); g.arc(kx, ky, px * 0.045, 0, TAU); g.fill();
		g.strokeStyle = '#fff6f3';
		g.lineWidth = Math.max(2.4, px * 0.011);
		g.stroke();
		g.fillStyle = '#ff4a3f';
		g.beginPath(); g.arc(kx, ky, px * 0.021, 0, TAU); g.fill();
		g.restore();

		// 7) Deep Matte Center Aperture Well
		const wellGrd = g.createRadialGradient(cx, cy, 4, cx, cy, rInner);
		wellGrd.addColorStop(0, '#1a0403');
		wellGrd.addColorStop(1, '#070101');
		g.fillStyle = wellGrd;
		g.beginPath(); g.arc(cx, cy, rInner, 0, TAU); g.fill();
		g.strokeStyle = flash > 0 ? '#fff6f3' : '#9c2f28';
		g.lineWidth = Math.max(2, px * 0.008);
		g.stroke();

		g.strokeStyle = 'rgba(255, 122, 110, 0.18)';
		g.lineWidth = 1;
		g.beginPath();
		g.moveTo(cx - rInner * 0.88, cy); g.lineTo(cx + rInner * 0.88, cy);
		g.moveTo(cx, cy - rInner * 0.88); g.lineTo(cx, cy + rInner * 0.88);
		g.stroke();

		// 8) Live Red-ASCII Mode Preview inside Center Aperture!
		if (mode === 'brush') {
			const br = Math.max(px * 0.026, rInner * (0.16 + norm * 0.72));
			const step = Math.max(6, Math.round(px * 0.032));
			g.font = '700 ' + Math.round(step * 1.18) + 'px ' + FONT;
			g.textAlign = 'center';
			g.textBaseline = 'middle';
			for (let y = -br; y <= br; y += step) {
				for (let x = -br; x <= br; x += step) {
					const dist = Math.hypot(x, y) / Math.max(1, br);
					if (dist > 1) continue;
					const shade = Math.max(0.2, 1 - dist * 0.68);
					const ch = RAMP[Math.min(9, Math.max(2, Math.floor(shade * 9.3)))];
					g.fillStyle = dist > 0.80 ? '#ffd8d0' : 'rgba(255, 74, 63, ' + (0.55 + shade * 0.45).toFixed(2) + ')';
					g.fillText(ch, cx + x, cy + y);
				}
			}
			g.save();
			g.shadowColor = '#ff4a3f';
			g.shadowBlur = px * 0.032;
			g.strokeStyle = '#fff6f3';
			g.lineWidth = Math.max(1.8, px * 0.008);
			g.beginPath(); g.arc(cx, cy, br, 0, TAU); g.stroke();
			g.restore();
		} else if (mode === 'zoom') {
			const box = rInner * (0.30 + norm * 0.54);
			g.strokeStyle = '#ff4a3f';
			g.lineWidth = Math.max(2.2, px * 0.009);
			g.strokeRect(cx - box, cy - box * 0.70, box * 2, box * 1.40);
			const m = box * 0.30;
			g.strokeStyle = '#fff6f3';
			g.lineWidth = Math.max(2.4, px * 0.011);
			g.beginPath();
			g.moveTo(cx - box, cy - box * 0.70 + m); g.lineTo(cx - box, cy - box * 0.70); g.lineTo(cx - box + m, cy - box * 0.70);
			g.moveTo(cx + box, cy + box * 0.70 - m); g.lineTo(cx + box, cy + box * 0.70); g.lineTo(cx + box - m, cy + box * 0.70);
			g.stroke();
		} else {
			const r = rInner * 0.74;
			const step = Math.max(6, Math.round(px * 0.034));
			g.font = '700 ' + Math.round(step * 1.15) + 'px ' + FONT;
			g.textAlign = 'center';
			g.textBaseline = 'middle';
			const idx = Math.min(9, Math.max(1, Math.round(norm * 9)));
			const ch = RAMP[idx];
			g.fillStyle = 'rgba(255, 74, 63, ' + (0.28 + norm * 0.72).toFixed(2) + ')';
			for (let y = -r; y <= r; y += step) {
				for (let x = -r; x <= r; x += step) {
					if (Math.hypot(x, y) <= r) g.fillText(ch, cx + x, cy + y);
				}
			}
			g.strokeStyle = '#fff6f3';
			g.lineWidth = Math.max(1.8, px * 0.008);
			g.beginPath(); g.arc(cx, cy, r, 0, TAU); g.stroke();
		}

		// 9) High-Contrast Large Readout Badge at bottom gap of 270° arc
		const label = mode === 'brush' ? ('SZ ' + Math.round(val)) : (Math.round(val) + '%');
		const sub = mode === 'brush' ? '[ / ]' : mode === 'zoom' ? 'ZOOM' : 'OPAC';

		const pillW = px * 0.44, pillH = px * 0.162;
		const pillX = cx - pillW / 2, pillY = cy + rRing - pillH * 0.34;
		g.fillStyle = '#0c0202';
		g.fillRect(pillX, pillY, pillW, pillH);
		g.strokeStyle = flash > 0 ? '#fff6f3' : '#ff4a3f';
		g.lineWidth = Math.max(2.2, px * 0.009);
		g.strokeRect(pillX, pillY, pillW, pillH);
		g.fillStyle = '#ff4a3f';
		g.fillRect(pillX, pillY, px * 0.022, pillH);

		g.fillStyle = '#ffffff';
		g.font = '700 ' + Math.round(px * 0.088) + 'px ' + FONT;
		g.textAlign = 'center';
		g.textBaseline = 'middle';
		g.fillText(label, cx + px * 0.008, pillY + pillH * 0.53);

		// Crisp mode pill centered cleanly in the upper channel (never overlaps inner well!)
		const tagY = cy - (rInner + rRing) * 0.50;
		const tagW = px * 0.22, tagH = px * 0.068;
		g.fillStyle = '#090202';
		g.fillRect(cx - tagW / 2, tagY - tagH / 2, tagW, tagH);
		g.fillStyle = '#ffc4b8';
		g.font = '700 ' + Math.round(px * 0.044) + 'px ' + FONT;
		g.fillText(sub, cx, tagY + px * 0.002);
	}

	function attach(container, handlers) {
		container.addEventListener('pointerdown', (e) => {
			const cv = e.target.closest('canvas#dial');
			if (!cv) return;
			const rect = cv.getBoundingClientRect();
			const cx = rect.left + rect.width / 2;
			const cy = rect.top + rect.height / 2;
			const dist = Math.hypot(e.clientX - cx, e.clientY - cy);
			const rInner = Math.min(rect.width, rect.height) * 0.24;
			cv.setPointerCapture(e.pointerId);
			activeDrag = {
				cv, pointerId: e.pointerId, cx, cy,
				lastAngle: Math.atan2(e.clientY - cy, e.clientX - cx),
				accum: 0, moved: false, centerTap: dist <= rInner,
			};
		});

		container.addEventListener('pointermove', (e) => {
			if (!activeDrag || e.pointerId !== activeDrag.pointerId) return;
			const a = Math.atan2(e.clientY - activeDrag.cy, e.clientX - activeDrag.cx);
			let delta = a - activeDrag.lastAngle;
			if (delta > Math.PI) delta -= TAU;
			if (delta < -Math.PI) delta += TAU;
			activeDrag.lastAngle = a;
			activeDrag.accum += delta;

			const DETENT = 0.24;
			while (activeDrag.accum >= DETENT) {
				activeDrag.accum -= DETENT;
				activeDrag.moved = true;
				handlers.onStep(1);
			}
			while (activeDrag.accum <= -DETENT) {
				activeDrag.accum += DETENT;
				activeDrag.moved = true;
				handlers.onStep(-1);
			}
		});

		const finish = (e) => {
			if (!activeDrag || e.pointerId !== activeDrag.pointerId) return;
			const wasCenterTap = activeDrag.centerTap && !activeDrag.moved;
			activeDrag = null;
			if (wasCenterTap && handlers.onCenterTap) handlers.onCenterTap();
		};
		container.addEventListener('pointerup', finish);
		container.addEventListener('pointercancel', finish);
	}

	return { draw, nib, attach };
})();
