// iCUE looks for this exact assignment, so it stays global and undeclared.
icueEvents = { onICUEInitialized: function () { WootDeck.settings(); }, onDataUpdated: function () { WootDeck.settings(); } };

var WootDeck = (function () {
	'use strict';
	const HELPER = 'http://127.0.0.1:47865';
	const SLOTS = [[840, 344], [840, 696], [1688, 696], [2536, 696], [696, 416], [696, 840], [696, 1688], [696, 2536]];
	const root = document.getElementById('root'), app = document.getElementById('app'), over = document.getElementById('over');

	const SWATCHES = [
		{ name: 'Crimson', hex: '#ff2a20' },
		{ name: 'Rose White', hex: '#ffe9e3' },
		{ name: 'Woot Yellow', hex: '#ffbb00' },
		{ name: 'Amber', hex: '#ff6600' },
		{ name: 'Cyber Cyan', hex: '#00e5ff' },
		{ name: 'Ice Blue', hex: '#2e7bff' },
		{ name: 'Violet', hex: '#b83bff' },
		{ name: 'Toxic Lime', hex: '#39ff14' },
	];

	const MODES = [
		{ id: 'profile', label: 'PROFILE RGB' },
		{ id: 'crimson', label: 'CRIMSON' },
		{ id: 'solid', label: 'SOLID' },
		{ id: 'heatmap', label: 'FPS HEAT' },
		{ id: 'gradient', label: 'GRADIENT' },
		{ id: 'stealth', label: 'STEALTH' },
	];

	const ACT_PRESETS = [
		{ id: 'hair', title: 'HAIR 0.1', sub: 'RT 0.15 · 8K', actuation_mm: 0.1, rapid_trigger: true, rt_sensitivity_mm: 0.15, continuous_rt: true, tachyon: true },
		{ id: 'comp', title: 'COMP 0.4', sub: 'RT 0.35 · 8K', actuation_mm: 0.4, rapid_trigger: true, rt_sensitivity_mm: 0.35, continuous_rt: false, tachyon: true },
		{ id: 'type', title: 'TYPE 1.5', sub: 'RT OFF · STD', actuation_mm: 1.5, rapid_trigger: false, rt_sensitivity_mm: 0.8, continuous_rt: false, tachyon: false },
	];

	const ICO = {
		sync: '<svg viewBox="0 0 24 24"><path d="M19 8A7 7 0 0 0 6.5 6.5M5 16a7 7 0 0 0 12.5 1.5M19 4v4h-4M5 20v-4h4" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="square"/></svg>',
		web: '<svg viewBox="0 0 24 24"><path d="M14 4h6v6M10 14L20 4M19 13v6H5V5h6" fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="square"/></svg>',
		bolt: '<svg viewBox="0 0 24 24"><path d="M13 2L4 14h7l-1 8 10-12h-7z" fill="currentColor"/></svg>',
		led: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="4" fill="currentColor"/><path d="M12 2v3M12 19v3M4.9 4.9l2.2 2.2M16.9 16.9l2.2 2.2M2 12h3M19 12h3M4.9 19.1l2.2-2.2M16.9 7.1l2.2-2.2" stroke="currentColor" stroke-width="2.2" stroke-linecap="square"/></svg>',
	};
	const TAIL = '<span class="tail" aria-hidden="true">&#9619;&#9618;&#9617;</span>';

	let state = null;
	let link = 'start';
	let rightTab = 'actuation'; // actuation | lighting
	let colorTarget = 'primary'; // primary | secondary
	let toast = null, toastTimer = 0;
	let scale = 1, VW = 0, VH = 0, size = '', beat = 0;
	let opts = { moving: true };
	const still = window.matchMedia('(prefers-reduced-motion: reduce)');
	const lively = () => opts.moving && !still.matches;

	function settings() {
		opts = { moving: typeof movingBackground === 'undefined' ? true : !!movingBackground };
		render();
	}

	const nap = (ms) => new Promise((done) => setTimeout(done, ms));

	async function listen() {
		for (;;) {
			const mine = new AbortController();
			let dog = setTimeout(() => mine.abort(), 8000);
			try {
				const res = await fetch(HELPER + '/api/wooting/events', { signal: mine.signal, cache: 'no-store' });
				if (!res.ok) throw new Error('HTTP ' + res.status);
				const reader = res.body.getReader(), dec = new TextDecoder();
				let rest = '';
				for (;;) {
					clearTimeout(dog);
					dog = setTimeout(() => mine.abort(), 25000);
					const { done, value } = await reader.read();
					if (done) break;
					const lines = (rest + dec.decode(value, { stream: true })).split('\n');
					rest = lines.pop();
					const last = lines.filter(Boolean).pop();
					if (last) {
						state = JSON.parse(last);
						link = 'on';
						render();
					}
				}
			} catch (e) { /* offline */ }
			clearTimeout(dog);
			link = 'offline';
			render();
			await nap(2500);
		}
	}

	async function act(payload) {
		Field.ping();
		try {
			const res = await fetch(HELPER + '/api/wooting/action', {
				method: 'POST',
				headers: { 'Content-Type': 'application/json' },
				body: JSON.stringify(payload),
			});
			const out = await res.json();
			if (!out.ok && out.error) say(out.error);
			return out;
		} catch (e) {
			say('Helper offline.');
			return { ok: false };
		}
	}

	function say(text) {
		toast = text;
		clearTimeout(toastTimer);
		toastTimer = setTimeout(() => { toast = null; renderOverlay(); }, 2600);
		renderOverlay();
	}

	const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => '&#' + c.charCodeAt(0) + ';');
	const fmtMm = (v) => Number(v || 0).toFixed(2);

	function activeProfile() {
		if (!state || !state.profiles) return null;
		return state.profiles.find((p) => p.active) || state.profiles[0] || null;
	}

	function curActuation() {
		return (state && state.actuation) || {
			actuation_mm: 1.0,
			rapid_trigger: false,
			rt_sensitivity_mm: 0.35,
			continuous_rt: false,
			tachyon: false,
			high_res: false,
		};
	}

	function renderProfileCard(p) {
		const num = '0' + (p.slot + 1);
		const pa = p.actuation;
		const themeTag = p.onboard_rgb && p.onboard_rgb.theme && p.onboard_rgb.theme !== 'CUSTOM'
			? '<span class="ptag">' + esc(p.onboard_rgb.theme) + '</span>'
			: '';
		const tags = pa
			? '<span class="ptag">' + fmtMm(pa.actuation_mm) + 'MM</span>'
				+ (pa.rapid_trigger ? '<span class="ptag hi">RT ' + fmtMm(pa.rt_sensitivity_mm) + '</span>' : '<span class="ptag">STD</span>')
				+ (pa.tachyon ? '<span class="ptag hi">8K</span>' : themeTag)
			: '<span class="ptag">ONBOARD</span>';

		return '<button class="pcard' + (p.active ? ' active' : '') + '" style="--pc:' + esc(p.color) + '" data-do="profile" data-slot="' + p.slot + '">'
			+ '<div class="pcard-top"><span class="pslot">SLOT ' + num + '</span>'
			+ '<span class="pbadge">' + (p.active ? 'ACTIVE' : 'LOAD') + '</span></div>'
			+ '<span class="pname cut">' + esc(p.name) + '</span>'
			+ '<div class="pmeta">' + tags + '</div>'
			+ '</button>';
	}

	function renderProfilesPane() {
		const a = curActuation();
		const list = (state && state.profiles && state.profiles.length)
			? state.profiles.map(renderProfileCard).join('')
			: '<div class="pcard"><span class="pname">No profiles read</span></div>';

		const switchBay = '<div class="switch-bay">'
			+ '<div class="sb-head"><span>LEKKER HALL SENSOR</span><span>' + fmtMm(a.actuation_mm) + ' MM' + (a.rapid_trigger ? ' // RT' : '') + '</span></div>'
			+ '<canvas class="switch-cv" aria-hidden="true"></canvas>'
			+ '</div>';

		return '<section class="panel prof-pane">'
			+ '<div class="phead"><canvas class="wcrest" aria-hidden="true"></canvas><h2>80HE DECK</h2>' + TAIL
			+ '<div class="phead-r">' + (state.firmware ? '<span class="chip live">' + esc(state.firmware) + '</span>' : '') + '</div></div>'
			+ '<div class="prof-list scroll">' + list + '</div>'
			+ switchBay
			+ '<div class="prof-foot">'
			+ '<button class="go" data-do="wootility">' + ICO.web + 'WOOTILITY.IO</button>'
			+ '<button class="go" data-do="refresh" aria-label="Refresh">' + ICO.sync + '</button>'
			+ '</div></section>';
	}

	function renderKbdPane() {
		const ap = activeProfile();
		const a = curActuation();
		const modeLabel = (state.rgb && state.rgb.mode ? state.rgb.mode : 'profile').toUpperCase();
		const paintedCount = state.rgb && state.rgb.painted ? state.rgb.painted.length : 0;

		const teleStrip = '<div class="tele-strip">'
			+ '<div class="tele-cell"><span class="tele-k">ACTUATION</span><span class="tele-v on">' + fmtMm(a.actuation_mm) + ' MM</span></div>'
			+ '<div class="tele-cell"><span class="tele-k">RAPID TRIGGER</span><span class="tele-v' + (a.rapid_trigger ? ' on' : '') + '">' + (a.rapid_trigger ? fmtMm(a.rt_sensitivity_mm) + ' MM' : 'OFF') + '</span></div>'
			+ '<div class="tele-cell"><span class="tele-k">TACHYON</span><span class="tele-v' + (a.tachyon ? ' on' : '') + '">' + (a.tachyon ? '8KHZ ON' : 'STD') + '</span></div>'
			+ '<div class="tele-cell"><span class="tele-k">ACTIVE SLOT</span><span class="tele-v cut">' + esc(ap ? ap.name.toUpperCase() : 'SLOT 1') + '</span></div>'
			+ '</div>';

		return '<section class="panel kbd-pane">'
			+ '<div class="phead"><h2>' + esc(state.model || 'WOOTING 80HE') + '</h2>' + TAIL
			+ '<div class="phead-r">'
			+ '<span class="chip live"><span class="dot"></span>' + esc(modeLabel) + '</span>'
			+ (paintedCount ? '<span class="chip">' + paintedCount + ' KEYS</span>' : '')
			+ '</div></div>'
			+ teleStrip
			+ '<div class="kbd-stage">' + Kbd80.renderHtml(state.rgb, ap, a) + '</div>'
			+ '<div class="zone-bar">'
			+ '<span class="zone-lbl">PAINT:</span>'
			+ '<button class="zbtn" data-do="zone" data-id="wasd">WASD</button>'
			+ '<button class="zbtn" data-do="zone" data-id="arrows">ARROWS</button>'
			+ '<button class="zbtn" data-do="zone" data-id="frow">F-ROW</button>'
			+ '<button class="zbtn" data-do="zone" data-id="nums">1-0</button>'
			+ '<button class="zbtn" data-do="zone" data-id="ledbar">LED BAR</button>'
			+ '<button class="zbtn clear" data-do="clearpaint">CLEAR</button>'
			+ '</div></section>';
	}

	function renderActuationStudio(isMedium) {
		const a = curActuation();
		const segIdx = Math.max(0, Math.min(19, Math.round((a.actuation_mm / 4.0) * 19)));
		const ruler = '<div class="ruler">' + Array.from({ length: 20 }, (_, i) => {
			const mm = Math.max(0.1, Number(((i + 1) * 0.2).toFixed(1)));
			const cls = i === segIdx ? 'rseg cur' : i < segIdx ? 'rseg on' : 'rseg';
			return '<button class="' + cls + '" data-do="setmm" data-mm="' + mm + '" aria-label="' + mm + 'mm"></button>';
		}).join('') + '</div>';

		const hero = '<div class="act-hero">'
			+ '<div class="act-top"><span class="act-label">ACTUATION POINT</span><div class="act-readout"><span class="act-num">' + fmtMm(a.actuation_mm) + '</span><span class="act-unit">MM</span></div></div>'
			+ '<div class="step-row">'
			+ '<button class="sbtn" data-do="stepmm" data-delta="-0.1">-0.1</button>'
			+ ruler
			+ '<button class="sbtn" data-do="stepmm" data-delta="0.1">+0.1</button>'
			+ '</div>'
			+ '<div class="mm-pills">' + [0.1, 0.4, 1.0, 2.0, 3.0].map((v) =>
				'<button class="mpill' + (Math.abs(a.actuation_mm - v) < 0.06 ? ' on' : '') + '" data-do="setmm" data-mm="' + v + '">' + v.toFixed(1) + '</button>'
			).join('') + '</div></div>';

		const rtCard = '<div class="rt-card">'
			+ '<div class="rt-row">'
			+ '<button class="rocker' + (a.rapid_trigger ? ' on' : '') + '" data-do="togrt"><span>RAPID TRIG</span><span class="rstate">' + (a.rapid_trigger ? 'ON' : 'OFF') + '</span></button>'
			+ '<button class="rocker' + (a.tachyon ? ' on' : '') + '" data-do="togtach"><span>TACHYON</span><span class="rstate">' + (a.tachyon ? '8K' : 'OFF') + '</span></button>'
			+ '</div>'
			+ '<div class="rt-sens">'
			+ '<span class="rt-sens-lbl">RT SENS</span>'
			+ '<div class="rt-sens-pills">' + [0.15, 0.35, 0.60, 1.00].map((v) =>
				'<button class="mpill' + (Math.abs(a.rt_sensitivity_mm - v) < 0.05 ? ' on' : '') + '" data-do="setrt" data-mm="' + v + '">' + v.toFixed(2) + '</button>'
			).join('') + '</div>'
			+ '<span class="rt-sens-val">' + fmtMm(a.rt_sensitivity_mm) + '</span>'
			+ '</div>'
			+ '<button class="rocker' + (a.continuous_rt ? ' on' : '') + '" data-do="togcont"><span>CONTINUOUS RAPID TRIGGER</span><span class="rstate">' + (a.continuous_rt ? 'ON' : 'OFF') + '</span></button>'
			+ '</div>';

		const presets = '<div class="preset-box">'
			+ '<span class="preset-lbl">1-TAP HARDWARE TUNING PRESETS</span>'
			+ '<div class="preset-row">' + ACT_PRESETS.map((p) =>
				'<button class="prbtn" data-do="actpreset" data-id="' + p.id + '"><strong>' + p.title + '</strong><span>' + p.sub + '</span></button>'
			).join('') + '</div></div>';

		if (isMedium) {
			return '<div class="act-body">' + hero + '<div class="med-right">' + rtCard + presets + '</div></div>';
		}
		return '<div class="act-body">' + hero + rtCard + presets + '</div>';
	}

	function renderLightingStudio(isMedium) {
		const rgb = state.rgb || { mode: 'profile', primary: '#ff2a20', secondary: '#ffe9e3', brightness: 100 };
		const activeColor = colorTarget === 'secondary' ? rgb.secondary : rgb.primary;
		const litBars = Math.round((rgb.brightness || 0) / 10);

		const modesHtml = '<div class="modes-grid">' + MODES.map((m) =>
			'<button class="mbtn' + (rgb.mode === m.id ? ' on' : '') + '" data-do="mode" data-id="' + m.id + '">'
			+ '<span class="cut">' + m.label + '</span><span class="mpip"></span></button>'
		).join('') + '</div>';

		const swatchesHtml = '<div class="swatch-box">'
			+ '<div class="sw-head"><span>COLOR PALETTE</span><div class="sw-target">'
			+ '<button class="sw-tbtn' + (colorTarget === 'primary' ? ' on' : '') + '" data-do="ctarget" data-id="primary"><i style="background:' + esc(rgb.primary) + '"></i>PRI</button>'
			+ '<button class="sw-tbtn' + (colorTarget === 'secondary' ? ' on' : '') + '" data-do="ctarget" data-id="secondary"><i style="background:' + esc(rgb.secondary) + '"></i>ACC</button>'
			+ '</div></div>'
			+ '<div class="swatches">' + SWATCHES.map((s) =>
				'<button class="sw' + (activeColor.toLowerCase() === s.hex ? ' on' : '') + '" style="--sw:' + s.hex + '" data-do="color" data-hex="' + s.hex + '" aria-label="' + s.name + '"></button>'
			).join('') + '</div></div>';

		const brightBtns = '<div class="br-btns">' + [0, 25, 50, 75, 100].map((v) =>
			'<button class="br-step' + (rgb.brightness === v ? ' on' : '') + '" data-do="bright" data-val="' + v + '">' + (v === 0 ? 'OFF' : v + '%') + '</button>'
		).join('') + '</div>';

		if (isMedium) {
			return '<div class="rgb-body-col">' + modesHtml + '<div style="display:flex;flex-direction:column;justify-content:space-between;gap:8px">' + swatchesHtml + brightBtns + '</div></div>';
		}

		const brightHtml = '<div class="bright-box">'
			+ '<div class="br-top"><span class="br-lbl">LED BRIGHTNESS</span><span class="br-val">' + rgb.brightness + '%</span></div>'
			+ '<div class="br-leds">' + Array.from({ length: 10 }, (_, i) => '<i' + (i < litBars ? ' class="on"' : '') + '></i>').join('') + '</div>'
			+ brightBtns + '</div>';

		return '<div class="rgb-body-col">' + modesHtml + swatchesHtml + brightHtml + '</div>';
	}

	function renderControlPane(isMedium) {
		const tabs = '<div class="tab-bar">'
			+ '<button class="tbtn' + (rightTab === 'actuation' ? ' on' : '') + '" data-do="tab" data-id="actuation">' + ICO.bolt + 'ACTUATION</button>'
			+ '<button class="tbtn' + (rightTab === 'lighting' ? ' on' : '') + '" data-do="tab" data-id="lighting">' + ICO.led + 'LIGHTING</button>'
			+ '</div>';
		const content = rightTab === 'actuation' ? renderActuationStudio(isMedium) : renderLightingStudio(isMedium);
		return '<section class="panel ctrl-pane">' + tabs + content + '</section>';
	}

	function renderOverlay() {
		const html = toast ? '<div class="toast" role="status"><span class="cut">' + esc(toast) + '</span></div>' : '';
		if (over.shown !== html) { over.innerHTML = html; over.shown = html; }
	}

	function measure() {
		const W = window.innerWidth, H = window.innerHeight;
		scale = 1;
		if (W < 600 || H < 320) {
			const s = SLOTS.reduce((a, b) => Math.abs(Math.log(W / H * b[1] / b[0])) < Math.abs(Math.log(W / H * a[1] / a[0])) ? b : a);
			scale = Math.min(W / s[0], H / s[1]) || 1;
		}
		VW = W / scale; VH = H / scale;
		root.style.width = VW + 'px';
		root.style.height = VH + 'px';
		root.style.transform = scale === 1 ? '' : 'scale(' + scale + ')';
		Field.size(VW, VH);
		size = VH < 560 ? 'small' : VH > 1200 ? 'tall' : VW > 2200 ? 'xwide' : VW > 1400 ? 'wide' : 'medium';
	}

	function drawCanvases() {
		const wc = app.querySelector('canvas.wcrest');
		if (wc) Kbd80.crest(wc, beat, lively());
		const sc = app.querySelector('canvas.switch-cv');
		if (sc) Kbd80.switchCanvas(sc, curActuation(), beat, lively());
	}

	function render() {
		measure();
		if (link === 'start') {
			app.className = 'bare';
			app.innerHTML = '<section class="notice"><h1>CONNECTING 80HE</h1><p>Reading onboard profiles and Hall-Effect actuation from your Wooting 80HE...</p></section>';
			return;
		}
		if (link === 'offline') {
			app.className = 'bare';
			app.innerHTML = '<section class="notice"><h1>HELPER OFFLINE</h1><p>Start App Dock Helper on this PC and allow local permissions for this widget in iCUE.</p></section>';
			return;
		}
		if (!state || !state.connected) {
			app.className = 'bare';
			app.innerHTML = '<section class="notice"><h1>WOOTING 80HE NOT FOUND</h1><p>Plug in your Wooting 80HE over USB and tap Retry. Make sure Wootility Web is not locking the HID port.</p><div style="margin-top:20px"><button class="go main" data-do="refresh">RETRY</button></div></section>';
			return;
		}

		app.className = size;
		let html = '';
		if (size === 'wide' || size === 'xwide') {
			html = renderProfilesPane() + renderKbdPane() + renderControlPane(false);
		} else if (size === 'medium' || size === 'tall') {
			const strip = '<section class="panel prof-strip">'
				+ '<canvas class="wcrest" aria-hidden="true"></canvas>'
				+ '<div class="prof-pills">' + (state.profiles || []).map(renderProfileCard).join('') + '</div>'
				+ '<button class="go" style="height:56px" data-do="wootility">' + ICO.web + '</button>'
				+ '</section>';
			html = strip + renderKbdPane() + renderControlPane(size === 'medium');
		} else {
			html = renderProfilesPane() + renderControlPane(false);
		}

		if (app.shown !== html) {
			app.innerHTML = html;
			app.shown = html;
		}
		renderOverlay();
		drawCanvases();
	}

	root.addEventListener('click', async (e) => {
		const b = e.target.closest('[data-do]');
		if (!b) return;
		const what = b.dataset.do;
		const a = curActuation();

		if (what === 'tab') {
			rightTab = b.dataset.id;
			render();
		} else if (what === 'profile') {
			const slot = Number(b.dataset.slot);
			const out = await act({ type: 'profile', slot });
			if (out.ok) say('SWITCHED -> ' + (out.name || ('PROFILE ' + (slot + 1))));
		} else if (what === 'setmm') {
			const mm = Math.max(0.1, Math.min(4.0, Number(b.dataset.mm)));
			const out = await act({ type: 'actuation', actuation_mm: mm });
			if (out.ok) say('ACTUATION -> ' + fmtMm(mm) + ' MM');
		} else if (what === 'stepmm') {
			const delta = Number(b.dataset.delta);
			const mm = Math.max(0.1, Math.min(4.0, Math.round((a.actuation_mm + delta) * 10) / 10));
			const out = await act({ type: 'actuation', actuation_mm: mm });
			if (out.ok) say('ACTUATION -> ' + fmtMm(mm) + ' MM');
		} else if (what === 'togrt') {
			const next = !a.rapid_trigger;
			const out = await act({ type: 'actuation', rapid_trigger: next });
			if (out.ok) say('RAPID TRIGGER -> ' + (next ? 'ON' : 'OFF'));
		} else if (what === 'setrt') {
			const mm = Number(b.dataset.mm);
			const out = await act({ type: 'actuation', rapid_trigger: true, rt_sensitivity_mm: mm });
			if (out.ok) say('RT SENSITIVITY -> ' + fmtMm(mm) + ' MM');
		} else if (what === 'togcont') {
			const next = !a.continuous_rt;
			const out = await act({ type: 'actuation', rapid_trigger: true, continuous_rt: next });
			if (out.ok) say('CONTINUOUS RT -> ' + (next ? 'ON' : 'OFF'));
		} else if (what === 'togtach') {
			const next = !a.tachyon;
			const out = await act({ type: 'actuation', tachyon: next });
			if (out.ok) say('TACHYON 8KHZ -> ' + (next ? 'ON' : 'OFF'));
		} else if (what === 'actpreset') {
			const p = ACT_PRESETS.find((x) => x.id === b.dataset.id);
			if (p) {
				const out = await act({
					type: 'actuation',
					actuation_mm: p.actuation_mm,
					rapid_trigger: p.rapid_trigger,
					rt_sensitivity_mm: p.rt_sensitivity_mm,
					continuous_rt: p.continuous_rt,
					tachyon: p.tachyon,
				});
				if (out.ok) say('TUNED -> ' + p.title + ' (' + p.sub + ')');
			}
		} else if (what === 'mode') {
			const id = b.dataset.id;
			if (id === 'profile') {
				const out = await act({ type: 'reset_rgb' });
				if (out.ok) say('RESTORED ONBOARD PROFILE RGB');
			} else {
				const out = await act({ type: 'rgb', mode: id });
				if (out.ok) say('LIGHTING -> ' + id.toUpperCase());
			}
		} else if (what === 'ctarget') {
			colorTarget = b.dataset.id;
			render();
		} else if (what === 'color') {
			const hex = b.dataset.hex;
			const curMode = state && state.rgb ? state.rgb.mode : 'profile';
			const nextMode = (curMode === 'profile' || curMode === 'stealth') ? 'solid' : curMode;
			const payload = { type: 'rgb', mode: nextMode };
			payload[colorTarget] = hex;
			const out = await act(payload);
			if (out.ok) say((colorTarget === 'secondary' ? 'ACCENT ' : 'COLOR ') + hex.toUpperCase());
		} else if (what === 'bright') {
			const val = Number(b.dataset.val);
			const curMode = state && state.rgb ? state.rgb.mode : 'profile';
			const nextMode = val === 0 ? 'stealth' : (curMode === 'profile' || curMode === 'stealth') ? 'crimson' : curMode;
			const out = await act({ type: 'rgb', mode: nextMode, brightness: val });
			if (out.ok) say(val === 0 ? 'STEALTH OFF' : 'BRIGHTNESS ' + val + '%');
		} else if (what === 'paint') {
			const r = Number(b.dataset.r), c = Number(b.dataset.c);
			const col = state && state.rgb ? (colorTarget === 'secondary' ? state.rgb.secondary : state.rgb.primary) : '#ff2a20';
			await act({ type: 'paint_key', row: r, col: c, color: col });
		} else if (what === 'zone') {
			const col = state && state.rgb ? (colorTarget === 'secondary' ? state.rgb.secondary : state.rgb.primary) : '#ff2a20';
			const out = await act({ type: 'paint_zone', zone: b.dataset.id, color: col });
			if (out.ok) say('PAINTED ZONE: ' + b.dataset.id.toUpperCase());
		} else if (what === 'clearpaint') {
			const out = await act({ type: 'clear_paint' });
			if (out.ok) say('CLEARED PAINTED KEYS');
		} else if (what === 'resetrgb') {
			const out = await act({ type: 'reset_rgb' });
			if (out.ok) say('RESTORED ONBOARD PROFILE RGB');
		} else if (what === 'wootility') {
			const out = await act({ type: 'open_wootility' });
			if (out.ok) say('OPENING WOOTILITY.IO...');
		} else if (what === 'refresh') {
			const out = await act({ type: 'refresh' });
			if (out.ok) say('SYNCED WOOTING 80HE');
		}
	});

	setInterval(() => {
		if (document.hidden) return;
		beat++;
		Field.draw(lively() ? 0.25 : 0);
		if (lively()) drawCanvases();
	}, 250);

	window.addEventListener('resize', render);
	setTimeout(() => { settings(); listen(); }, 0);
	return { settings };
})();

if (typeof iCUE_initialized !== 'undefined' && iCUE_initialized) WootDeck.settings();
