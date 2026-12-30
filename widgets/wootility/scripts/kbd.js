// Interactive Wooting 80HE (80% ANSI) Hardware Schematic,
// Live Red-ASCII Hall-Effect Lekker Switch Cutaway, and Animated W-Crest.
var Kbd80 = (function () {
	'use strict';
	const CODE = '01#%@$&W80HE';
	const FONT = '"Cascadia Mono",Consolas,monospace';
	const noise = (x, y, t) => { const v = Math.sin(x * 127.1 + y * 311.7 + t * 74.7) * 43758.5453; return v - Math.floor(v); };

	const ROWS = [
		[
			{ l: 'ESC', r: 0, c: 0, w: 1 }, { gap: 0.45 },
			{ l: 'F1', r: 0, c: 2, w: 1 }, { l: 'F2', r: 0, c: 3, w: 1 }, { l: 'F3', r: 0, c: 4, w: 1 }, { l: 'F4', r: 0, c: 5, w: 1 }, { gap: 0.35 },
			{ l: 'F5', r: 0, c: 6, w: 1 }, { l: 'F6', r: 0, c: 7, w: 1 }, { l: 'F7', r: 0, c: 8, w: 1 }, { l: 'F8', r: 0, c: 9, w: 1 }, { gap: 0.35 },
			{ l: 'F9', r: 0, c: 10, w: 1 }, { l: 'F10', r: 0, c: 11, w: 1 }, { l: 'F11', r: 0, c: 12, w: 1 }, { l: 'F12', r: 0, c: 13, w: 1 }, { gap: 0.35 },
			{ l: 'LED BAR', r: 0, c: 15, w: 3.1, bar: true },
		],
		[
			{ l: '`', r: 1, c: 0, w: 1 }, { l: '1', r: 1, c: 1, w: 1 }, { l: '2', r: 1, c: 2, w: 1 }, { l: '3', r: 1, c: 3, w: 1 },
			{ l: '4', r: 1, c: 4, w: 1 }, { l: '5', r: 1, c: 5, w: 1 }, { l: '6', r: 1, c: 6, w: 1 }, { l: '7', r: 1, c: 7, w: 1 },
			{ l: '8', r: 1, c: 8, w: 1 }, { l: '9', r: 1, c: 9, w: 1 }, { l: '0', r: 1, c: 10, w: 1 }, { l: '-', r: 1, c: 11, w: 1 },
			{ l: '=', r: 1, c: 12, w: 1 }, { l: 'BKSP', r: 1, c: 13, w: 2 }, { gap: 0.35 },
			{ l: 'INS', r: 1, c: 14, w: 1 }, { l: 'HM', r: 1, c: 15, w: 1 }, { l: 'PU', r: 1, c: 16, w: 1 },
		],
		[
			{ l: 'TAB', r: 2, c: 0, w: 1.5 }, { l: 'Q', r: 2, c: 1, w: 1 }, { l: 'W', r: 2, c: 2, w: 1, hot: true }, { l: 'E', r: 2, c: 3, w: 1 },
			{ l: 'R', r: 2, c: 4, w: 1 }, { l: 'T', r: 2, c: 5, w: 1 }, { l: 'Y', r: 2, c: 6, w: 1 }, { l: 'U', r: 2, c: 7, w: 1 },
			{ l: 'I', r: 2, c: 8, w: 1 }, { l: 'O', r: 2, c: 9, w: 1 }, { l: 'P', r: 2, c: 10, w: 1 }, { l: '[', r: 2, c: 11, w: 1 },
			{ l: ']', r: 2, c: 12, w: 1 }, { l: '\\', r: 2, c: 13, w: 1.5 }, { gap: 0.35 },
			{ l: 'DEL', r: 2, c: 14, w: 1 }, { l: 'END', r: 2, c: 15, w: 1 }, { l: 'PD', r: 2, c: 16, w: 1 },
		],
		[
			{ l: 'CAPS', r: 3, c: 0, w: 1.75 }, { l: 'A', r: 3, c: 1, w: 1, hot: true }, { l: 'S', r: 3, c: 2, w: 1, hot: true }, { l: 'D', r: 3, c: 3, w: 1, hot: true },
			{ l: 'F', r: 3, c: 4, w: 1 }, { l: 'G', r: 3, c: 5, w: 1 }, { l: 'H', r: 3, c: 6, w: 1 }, { l: 'J', r: 3, c: 7, w: 1 },
			{ l: 'K', r: 3, c: 8, w: 1 }, { l: 'L', r: 3, c: 9, w: 1 }, { l: ';', r: 3, c: 10, w: 1 }, { l: "'", r: 3, c: 11, w: 1 },
			{ l: 'ENTER', r: 3, c: 13, w: 2.25 }, { gap: 3.45 },
		],
		[
			{ l: 'SHIFT', r: 4, c: 0, w: 2.25 }, { l: 'Z', r: 4, c: 2, w: 1 }, { l: 'X', r: 4, c: 3, w: 1 }, { l: 'C', r: 4, c: 4, w: 1 },
			{ l: 'V', r: 4, c: 5, w: 1 }, { l: 'B', r: 4, c: 6, w: 1 }, { l: 'N', r: 4, c: 7, w: 1 }, { l: 'M', r: 4, c: 8, w: 1 },
			{ l: ',', r: 4, c: 9, w: 1 }, { l: '.', r: 4, c: 10, w: 1 }, { l: '/', r: 4, c: 11, w: 1 }, { l: 'SHIFT', r: 4, c: 13, w: 2.75 },
			{ gap: 1.40 }, { l: '\u25b2', r: 4, c: 15, w: 1 }, { gap: 1.05 },
		],
		[
			{ l: 'CTRL', r: 5, c: 0, w: 1.25 }, { l: 'WIN', r: 5, c: 1, w: 1.25 }, { l: 'ALT', r: 5, c: 2, w: 1.25 },
			{ l: 'SPACE', r: 5, c: 6, w: 6.25 },
			{ l: 'ALT', r: 5, c: 10, w: 1.25 }, { l: 'FN', r: 5, c: 11, w: 1.25 }, { l: 'MENU', r: 5, c: 12, w: 1.25 }, { l: 'CTRL', r: 5, c: 13, w: 1.25 },
			{ gap: 0.35 },
			{ l: '\u25c4', r: 5, c: 14, w: 1 }, { l: '\u25bc', r: 5, c: 15, w: 1 }, { l: '\u25ba', r: 5, c: 16, w: 1 },
		],
	];

	function hexToRgb(hex) {
		const s = String(hex || '#ff2a20').replace('#', '');
		if (s.length !== 6) return [255, 42, 32];
		return [parseInt(s.slice(0, 2), 16), parseInt(s.slice(2, 4), 16), parseInt(s.slice(4, 6), 16)];
	}

	function rgbCss(rgb, bright) {
		const f = Math.max(0.16, (bright / 100));
		const r = Math.round(rgb[0] * f), g = Math.round(rgb[1] * f), b = Math.round(rgb[2] * f);
		return 'rgb(' + r + ',' + g + ',' + b + ')';
	}

	function paletteSample(palette, t) {
		if (!palette || !palette.length) return [255, 72, 0];
		if (palette.length === 1) return hexToRgb(palette[0]);
		const pos = Math.max(0, Math.min(1, t)) * (palette.length - 1);
		const i = Math.min(palette.length - 2, Math.floor(pos));
		const f = pos - i;
		const a = hexToRgb(palette[i]), b = hexToRgb(palette[i + 1]);
		return [
			Math.round(a[0] * (1 - f) + b[0] * f),
			Math.round(a[1] * (1 - f) + b[1] * f),
			Math.round(a[2] * (1 - f) + b[2] * f),
		];
	}

	function keyColor(r, c, rgbState, activeProfile) {
		if (!rgbState) return '#ff4a3f';
		const painted = (rgbState.painted || []).find((k) => k.row === r && k.col === c);
		if (painted) return rgbCss(hexToRgb(painted.color), rgbState.brightness);

		const mode = rgbState.mode || 'profile';
		const br = rgbState.brightness ?? 100;
		const p = hexToRgb(rgbState.primary);
		const s = hexToRgb(rgbState.secondary);

		if (mode === 'stealth') return '#220706';
		if (mode === 'profile') {
			const ob = activeProfile && activeProfile.onboard_rgb;
			if (ob) {
				const obBr = Math.max(68, ob.brightness || 100);
				if (ob.palette && ob.palette.length >= 2) {
					const t = Math.max(0, Math.min(1, (c + r * 0.85) / 20));
					return rgbCss(paletteSample(ob.palette, t), obBr);
				}
				if (ob.rows && ob.rows[r] && ob.rows[r][c] && ob.rows[r][c] !== '#000000') {
					return rgbCss(hexToRgb(ob.rows[r][c]), obBr);
				}
				if (ob.accent) return rgbCss(hexToRgb(ob.accent), obBr);
			}
			return rgbCss(hexToRgb((activeProfile && activeProfile.color) || '#ff4800'), Math.max(72, br));
		}
		if (mode === 'solid') return rgbCss(p, br);
		if (mode === 'crimson') {
			const hi = [[0,0],[2,2],[3,1],[3,2],[3,3],[3,13],[4,15],[5,14],[5,15],[5,16]].some(([rr,cc]) => rr===r && cc===c);
			if (hi) return rgbCss([255, 236, 228], br);
			if (r === 0 && c >= 14) return rgbCss([255, 68, 56], br);
			return rgbCss([225, 28, 20], br);
		}
		if (mode === 'heatmap') {
			const wasd = [[2,2],[3,1],[3,2],[3,3]].some(([rr,cc]) => rr===r && cc===c);
			if (wasd) return rgbCss(p, br);
			const fps = [[0,0],[1,1],[1,2],[1,3],[1,4],[1,5],[2,1],[2,3],[2,4],[3,4],[4,0],[5,0],[5,6]].some(([rr,cc]) => rr===r && cc===c);
			if (fps) return rgbCss(s, br);
			return rgbCss([82, 12, 10], br);
		}
		if (mode === 'gradient') {
			const t = Math.max(0, Math.min(1, c / 16));
			return rgbCss([
				Math.round(p[0] * (1 - t) + s[0] * t),
				Math.round(p[1] * (1 - t) + s[1] * t),
				Math.round(p[2] * (1 - t) + s[2] * t),
			], br);
		}
		return rgbCss([56, 10, 8], br);
	}

	function renderHtml(rgbState, activeProfile, actuation) {
		const rtOn = !!(actuation && actuation.rapid_trigger);
		return '<div class="chassis">'
			+ '<div class="chassis-meta"><span>+ WOOTING 80HE // LEKKER V2 MAGNETIC ARRAY</span><span>HALL-EFFECT 8KHZ MATRIX +</span></div>'
			+ ROWS.map((row) =>
				'<div class="krow">' + row.map((k) => {
					if (k.gap) return '<span class="kgap" style="flex:' + k.gap + '"></span>';
					const col = keyColor(k.r, k.c, rgbState, activeProfile);
					if (k.bar) {
						return '<button class="ledbar" style="flex:' + k.w + ';--kc:' + col + '" data-do="zone" data-id="ledbar">'
							+ '<span class="bar-segs"><i></i><i></i><i></i><i></i><i></i><i></i></span>'
							+ '<span class="bar-lbl">80HE LED BAR</span></button>';
					}
					return '<button class="key' + (k.hot && rtOn ? ' rt-hot' : '') + '" style="flex:' + k.w + ';--kc:' + col + '" data-do="paint" data-r="' + k.r + '" data-c="' + k.c + '">'
						+ '<span class="kl">' + k.l + '</span></button>';
				}).join('') + '</div>'
			).join('')
			+ '</div>';
	}

	/* ---------- Animated Red-ASCII Wooting W-Crest Emblem ---------- */
	function crest(cv, t, moving) {
		if (!cv) return;
		const css = cv.offsetWidth;
		if (!css) return;
		const px = Math.round(css * Math.min(2, window.devicePixelRatio || 1));
		if (cv.width !== px) cv.width = cv.height = px;
		const g = cv.getContext('2d');
		g.clearRect(0, 0, px, px);
		if (!moving) t = 4;

		const n = 7, cell = px / n;
		const mask = [
			'1000001',
			'1000001',
			'1001001',
			'1011101',
			'1110111',
			'0100010',
			'0000000',
		];
		g.font = '700 ' + (cell * 1.18).toFixed(1) + 'px ' + FONT;
		g.textAlign = 'center';
		g.textBaseline = 'middle';
		for (let y = 0; y < n; y++) {
			for (let x = 0; x < n; x++) {
				if (mask[y][x] !== '1') continue;
				const r = noise(x, y, Math.floor(t / 4 + x + y));
				g.fillStyle = 'rgba(225, 42, 32, 0.72)';
				g.fillRect(x * cell, y * cell, cell + 0.5, cell + 0.5);
				g.fillStyle = r > 0.65 ? '#ffffff' : '#ffb8ae';
				g.fillText(CODE[Math.floor(r * CODE.length)], (x + 0.5) * cell, (y + 0.54) * cell);
			}
		}
		g.fillStyle = '#ff4a3f';
		g.fillRect(cell * 0.4, cell * 6.2, px - cell * 0.8, cell * 0.55);
	}

	/* ---------- Live Red-ASCII Hall-Effect Lekker Switch Cutaway ---------- */
	function switchCanvas(cv, act, t, moving) {
		if (!cv) return;
		const cw = cv.offsetWidth, ch = cv.offsetHeight;
		if (!cw || !ch) return;
		const dpr = Math.min(2, window.devicePixelRatio || 1);
		const pw = Math.round(cw * dpr), ph = Math.round(ch * dpr);
		if (cv.width !== pw || cv.height !== ph) { cv.width = pw; cv.height = ph; }

		const g = cv.getContext('2d');
		g.save();
		g.scale(dpr, dpr);
		g.clearRect(0, 0, cw, ch);

		const actMm = act ? Math.max(0.1, Math.min(4.0, act.actuation_mm || 1.0)) : 1.0;
		const rtOn = !!(act && act.rapid_trigger);
		const rtMm = act ? Math.max(0.1, Math.min(2.5, act.rt_sensitivity_mm || 0.35)) : 0.35;
		const contOn = !!(act && act.continuous_rt);
		const tachOn = !!(act && act.tachyon);

		// Layout geometry inside canvas
		const padL = 44, padR = 14, padT = 18, padB = 22;
		const trackTop = padT + 26;
		const trackBot = ch - padB - 24;
		const trackH = Math.max(52, trackBot - trackTop);
		const mmToY = (mm) => trackTop + (Math.max(0, Math.min(4.0, mm)) / 4.0) * trackH;

		const cx = padL + (cw - padL - padR) * 0.54;
		const boxW = Math.min(138, (cw - padL - padR) * 0.72);
		const leftX = cx - boxW / 2;

		// Subtle ASCII magnetic field background grid
		g.font = '600 10px ' + FONT;
		g.textAlign = 'center';
		g.textBaseline = 'middle';
		const phase = moving ? t * 0.28 : 1.2;
		// Smooth simulated key press travel cycling gently across the actuation point
		const pressWave = moving ? (0.5 - 0.5 * Math.cos(t * 0.16)) : 0.45;
		const travelMm = Math.min(3.85, Math.max(0.05, pressWave * Math.min(4.0, actMm + 1.35)));
		const isTriggered = travelMm >= actMm;

		// Draw magnetic flux ASCII particles around sensor
		for (let row = 0; row < 6; row++) {
			for (let col = 0; col < 10; col++) {
				const px = padL + 8 + (col / 9) * (cw - padL - padR - 16);
				const py = trackTop + (row / 5) * trackH;
				const n = noise(col, row, Math.floor(phase));
				if (n > 0.52) {
					g.fillStyle = isTriggered ? 'rgba(255, 92, 82, 0.26)' : 'rgba(180, 42, 34, 0.18)';
					g.fillText(n > 0.8 ? '▓' : n > 0.66 ? '▒' : '░', px, py);
				}
			}
		}

		// Left vertical millimeter ruler (0.0mm to 4.0mm)
		g.strokeStyle = 'rgba(255, 110, 98, 0.45)';
		g.lineWidth = 1;
		g.beginPath();
		g.moveTo(padL - 6, trackTop);
		g.lineTo(padL - 6, trackBot);
		g.stroke();

		g.font = '700 11px ' + FONT;
		g.textAlign = 'right';
		g.textBaseline = 'middle';
		for (let m = 0; m <= 4; m++) {
			const y = mmToY(m);
			g.strokeStyle = m === 0 || m === 4 ? '#ff695e' : 'rgba(255, 120, 108, 0.45)';
			g.beginPath();
			g.moveTo(padL - 12, y);
			g.lineTo(padL - 6, y);
			g.stroke();
			g.fillStyle = '#ffbcb2';
			g.fillText(m.toFixed(1), padL - 15, y);
		}

		// Switch housing walls (Lekker cutaway)
		g.strokeStyle = 'rgba(175, 58, 48, 0.78)';
		g.lineWidth = 1.5;
		g.strokeRect(leftX, trackTop - 4, boxW, trackH + 18);

		// Rapid Trigger active sensitivity band
		const actY = mmToY(actMm);
		if (rtOn) {
			const bandTop = contOn ? trackTop : actY;
			const bandH = contOn ? (trackBot - trackTop) : Math.max(8, mmToY(Math.min(4.0, actMm + rtMm)) - actY);
			g.fillStyle = 'rgba(255, 74, 63, 0.14)';
			g.fillRect(leftX + 2, bandTop, boxW - 4, bandH);
			// Diagonal hatch lines inside RT zone
			g.save();
			g.beginPath();
			g.rect(leftX + 2, bandTop, boxW - 4, bandH);
			g.clip();
			g.strokeStyle = 'rgba(255, 105, 92, 0.25)';
			g.lineWidth = 1;
			for (let hx = leftX - bandH; hx < leftX + boxW + bandH; hx += 9) {
				g.beginPath();
				g.moveTo(hx, bandTop);
				g.lineTo(hx + bandH, bandTop + bandH);
				g.stroke();
			}
			g.restore();
		}

		// Coiled spring below stem down to Hall sensor
		const stemY = mmToY(travelMm);
		const springTop = stemY + 14;
		const springBot = trackBot + 6;
		g.strokeStyle = isTriggered ? '#ff9d92' : '#9c3a32';
		g.lineWidth = 1.6;
		g.beginPath();
		const coils = 5;
		for (let i = 0; i <= coils * 2; i++) {
			const sy = springTop + (i / (coils * 2)) * Math.max(8, springBot - springTop);
			const sx = cx + (i % 2 === 0 ? -11 : 11);
			if (i === 0) g.moveTo(cx, springTop);
			else g.lineTo(sx, sy);
		}
		g.stroke();

		// Keycap + Lekker Stem + Magnet moving smoothly with travelMm
		const capW = boxW * 0.72;
		const capH = 18;
		const capTop = Math.max(4, stemY - 24);
		g.fillStyle = isTriggered ? '#3d0d0a' : '#210705';
		g.strokeStyle = isTriggered ? '#ff4a3f' : '#b84339';
		g.lineWidth = 1.8;
		g.fillRect(cx - capW / 2, capTop, capW, capH);
		g.strokeRect(cx - capW / 2, capTop, capW, capH);

		// Stem pillar
		g.fillStyle = isTriggered ? '#ff4a3f' : '#852822';
		g.fillRect(cx - 10, capTop + capH, 20, Math.max(8, stemY - (capTop + capH) + 6));

		// Permanent Magnet block at stem tip (N / S)
		const magY = stemY + 3;
		g.fillStyle = isTriggered ? '#ffffff' : '#ff8578';
		g.fillRect(cx - 16, magY, 32, 11);
		g.fillStyle = '#0a0101';
		g.font = '700 9px ' + FONT;
		g.textAlign = 'center';
		g.fillText('MAG', cx, magY + 6);

		// Bottom PCB Hall-Effect Sensor chip
		g.fillStyle = isTriggered ? '#ff4a3f' : '#4a1410';
		g.fillRect(cx - 24, trackBot + 7, 48, 9);
		g.fillStyle = '#ffe9e3';
		g.font = '700 9px ' + FONT;
		g.textAlign = 'center';
		g.fillText(tachOn ? 'HALL 8K' : 'HALL PCB', cx, trackBot + 24);

		// Glowing crimson Actuation Threshold Laser Line across full cutaway
		g.save();
		g.strokeStyle = '#ff4a3f';
		g.lineWidth = 2.2;
		g.shadowColor = '#ff4a3f';
		g.shadowBlur = 10;
		g.beginPath();
		g.moveTo(padL - 5, actY);
		g.lineTo(cw - padR, actY);
		g.stroke();
		g.restore();

		// Actuation threshold tag pill on right end of laser
		const lbl = actMm.toFixed(2) + 'mm';
		const tagW = 48, tagH = 17;
		const tagX = cw - padR - tagW;
		const tagY = Math.max(padT, Math.min(trackBot - tagH, actY - tagH - 3));
		g.fillStyle = '#ff4a3f';
		g.fillRect(tagX, tagY, tagW, tagH);
		g.fillStyle = '#0a0101';
		g.font = '700 11px ' + FONT;
		g.textAlign = 'center';
		g.textBaseline = 'middle';
		g.fillText(lbl, tagX + tagW / 2, tagY + tagH / 2 + 0.5);

		// Trigger status lamp top-left of housing
		g.font = '700 10px ' + FONT;
		g.textAlign = 'left';
		g.fillStyle = isTriggered ? '#ffffff' : '#ff8578';
		g.fillText(isTriggered ? '● ACTUATED' : '○ TRAVEL ' + travelMm.toFixed(1) + 'MM', padL + 2, 10);

		g.restore();
	}

	return { renderHtml, crest, switchCanvas };
})();
