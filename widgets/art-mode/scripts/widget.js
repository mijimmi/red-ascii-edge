// iCUE looks for this exact assignment, so it stays global and undeclared.
icueEvents = { onICUEInitialized: function () { ArtMode.settings(); }, onDataUpdated: function () { ArtMode.settings(); } };

var ArtMode = (function () {
	'use strict';
	const HELPER = 'http://127.0.0.1:47865';
	const SLOTS = [[840, 344], [840, 696], [1688, 696], [2536, 696], [696, 416], [696, 840], [696, 1688], [696, 2536]];
	const PARAMS = new URLSearchParams(window.location.search);
	const PREVIEW = PARAMS.get('preview') === '1';
	const INIT_PRESET = PARAMS.get('preset');
	const root = document.getElementById('root'), app = document.getElementById('app'), over = document.getElementById('over');

	let state = PREVIEW ? {
		detected_preset: INIT_PRESET === 'moko' ? 'moko' : 'csp',
		active_app: INIT_PRESET === 'moko' ? 'Moko.exe' : 'CLIPStudioPaint.exe',
		target_app: INIT_PRESET === 'moko' ? 'Moko.exe' : 'CLIPStudioPaint.exe',
		csp: { installed: true, running: INIT_PRESET !== 'moko', path: '' },
		moko: { installed: true, running: INIT_PRESET === 'moko', path: '' },
		held_keys: [],
		overrides: {},
		last_sent: { combo: 'CTRL+Z', target: INIT_PRESET === 'moko' ? 'Moko.exe' : 'CLIPStudioPaint.exe', at: Date.now() },
	} : null;

	let link = PREVIEW ? 'on' : 'start';
	let presetId = INIT_PRESET === 'moko' ? 'moko' : 'csp';
	let manualLock = !!INIT_PRESET;
	let dialMode = 'brush';   // brush | zoom | opacity
	let keyTab = 'tools';     // tools | actions | mods
	let activeToolId = INIT_PRESET === 'moko' ? 'brush' : 'pen';
	let latchMode = false;
	let editMode = false;
	let editingItem = null;
	let editMods = { Ctrl: false, Shift: false, Alt: false };
	let editMain = 'H';

	let brushVal = 36;
	let zoomVal = 100;
	let opacityVal = 100;
	let dialAngle = 0.8;
	let dialFlash = 0;

	let sprintOn = false;
	let sprintPhase = 'work';
	let sprintSec = 25 * 60;

	let toast = null, toastTimer = 0;
	let firedId = '', firedTimer = 0;
	let repeatTimer = 0, repeatDelay = 0;
	let scale = 1, VW = 0, VH = 0, size = '', beat = 0;
	let opts = { defaultPreset: 'csp', autoSwitch: true, moving: true };
	const still = window.matchMedia('(prefers-reduced-motion: reduce)');
	const lively = () => opts.moving && !still.matches;

	/* ---------- Dual-Tone Silkscreened Studio SVG Icons (crimson accent + rose-white line) ---------- */
	const ICO = {
		undo: '<svg viewBox="0 0 24 24"><path d="M9 7L4 12l5 5" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="square"/><path d="M5 12h10a5 5 0 1 1 0 10h-2" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="square"/></svg>',
		redo: '<svg viewBox="0 0 24 24"><path d="M15 7l5 5-5 5" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="square"/><path d="M19 12H9a5 5 0 1 0 0 10h2" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="square"/></svg>',
		pen: '<svg viewBox="0 0 24 24"><path d="M4 20l1.5-5L16 4.5l3.5 3.5L9 18.5z" fill="rgba(255,74,63,.28)" stroke="currentColor" stroke-width="2"/><path d="M13.5 7l3.5 3.5M4 20l4-1.2" stroke="#ff4a3f" stroke-width="2.2"/></svg>',
		brush: '<svg viewBox="0 0 24 24"><path d="M18.5 3.5l2 2-9 9-2-2z" fill="rgba(255,74,63,.35)" stroke="currentColor" stroke-width="1.9"/><path d="M9.5 12.5c-2.6 0-4.2 1.6-4.2 4 0 1.4-1 2.2-2 2.5 2 1.2 4.8 1.2 7-.5 1.5-1.1 2-2.8 1.3-4.3" fill="rgba(255,74,63,.24)" stroke="currentColor" stroke-width="2"/></svg>',
		eraser: '<svg viewBox="0 0 24 24"><path d="M4 14.5l8.5-8.5 7 7-5.5 5.5H8.5z" fill="rgba(255,74,63,.24)" stroke="currentColor" stroke-width="2"/><path d="M9.5 9l7 7" stroke="#ff4a3f" stroke-width="2.2"/><path d="M4 19.5h16" stroke="currentColor" stroke-width="2"/></svg>',
		transp: '<svg viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2"/><rect x="4" y="4" width="8" height="8" fill="#ff4a3f" opacity=".68"/><rect x="12" y="12" width="8" height="8" fill="#ff4a3f" opacity=".68"/><path d="M4 12h16M12 4v16" stroke="currentColor" stroke-width="1.4"/></svg>',
		blend: '<svg viewBox="0 0 24 24"><path d="M12 3c4.2 5.2 7 8.4 7 12a7 7 0 1 1-14 0c0-3.6 2.8-6.8 7-12z" fill="rgba(255,74,63,.28)" stroke="currentColor" stroke-width="2"/><path d="M8.8 15.2a3.3 3.3 0 0 0 3.2 3.2" fill="none" stroke="#ff4a3f" stroke-width="2.2"/></svg>',
		fill: '<svg viewBox="0 0 24 24"><path d="M3.5 13l7.5-7.5 7.5 7.5-7.5 7.5z" fill="rgba(255,74,63,.25)" stroke="currentColor" stroke-width="2"/><path d="M19 14c1.6 2 2.5 3.3 2.5 4.4a2.5 2.5 0 0 1-5 0c0-1.1.9-2.4 2.5-4.4z" fill="#ff4a3f"/></svg>',
		lasso: '<svg viewBox="0 0 24 24"><ellipse cx="12" cy="10" rx="8" ry="5.8" fill="rgba(255,74,63,.16)" stroke="currentColor" stroke-width="2" stroke-dasharray="4 2.5"/><circle cx="8.5" cy="15.5" r="2.2" fill="#ff4a3f"/><path d="M8.5 17.5c0 2 1.8 3 4 3" fill="none" stroke="currentColor" stroke-width="2"/></svg>',
		picker: '<svg viewBox="0 0 24 24"><path d="M19 4.5a2.4 2.4 0 0 0-3.4 0L12.5 7.6l3.9 3.9 3.1-3.1a2.4 2.4 0 0 0-.5-3.9z" fill="#ff4a3f" opacity=".8"/><path d="M13.2 8.3l-7.5 7.5L4 20l4.2-1.7 7.5-7.5" fill="none" stroke="currentColor" stroke-width="2"/></svg>',
		move: '<svg viewBox="0 0 24 24"><path d="M12 3v18M3 12h18" stroke="#ff4a3f" stroke-width="2.2"/><path d="M9 6l3-3 3 3M9 18l3 3 3-3M6 9l-3 3 3 3M18 9l3 3-3 3" fill="none" stroke="currentColor" stroke-width="2.1"/></svg>',
		shape: '<svg viewBox="0 0 24 24"><rect x="3.5" y="3.5" width="11" height="11" fill="rgba(255,74,63,.24)" stroke="currentColor" stroke-width="2"/><circle cx="15.5" cy="15.5" r="5" fill="rgba(255,74,63,.42)" stroke="currentColor" stroke-width="2"/></svg>',
		object: '<svg viewBox="0 0 24 24"><path d="M5 3.5l14 7.5-6.2 2.2-2.2 6.3z" fill="rgba(255,74,63,.35)" stroke="currentColor" stroke-width="2"/></svg>',
		hand: '<svg viewBox="0 0 24 24"><path d="M8 12V6a1.5 1.5 0 0 1 3 0v5m0-6a1.5 1.5 0 0 1 3 0v6m0-5a1.5 1.5 0 0 1 3 0v6c0 4.5-2.5 7-6 7-3 0-5-2-6-5l-1-3a1.5 1.5 0 0 1 2.6-1.2L8 12z" fill="rgba(255,74,63,.22)" stroke="currentColor" stroke-width="1.9"/></svg>',
		layer: '<svg viewBox="0 0 24 24"><path d="M12 3.5l9 5-9 5-9-5z" fill="rgba(255,74,63,.35)" stroke="currentColor" stroke-width="2"/><path d="M3 13.5l9 5 9-5M3 17.5l9 5 9-5" fill="none" stroke="currentColor" stroke-width="2"/></svg>',
		transform: '<svg viewBox="0 0 24 24"><rect x="5.5" y="5.5" width="13" height="13" fill="rgba(255,74,63,.16)" stroke="currentColor" stroke-width="1.9" stroke-dasharray="3 2"/><rect x="3" y="3" width="4.5" height="4.5" fill="#ff4a3f"/><rect x="16.5" y="3" width="4.5" height="4.5" fill="#ff4a3f"/><rect x="3" y="16.5" width="4.5" height="4.5" fill="#ff4a3f"/><rect x="16.5" y="16.5" width="4.5" height="4.5" fill="#ff4a3f"/></svg>',
		desel: '<svg viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.9" stroke-dasharray="3 3"/><path d="M8 8l8 8M16 8l-8 8" stroke="#ff4a3f" stroke-width="2.4"/></svg>',
		trash: '<svg viewBox="0 0 24 24"><path d="M4 7h16M9 7V4h6v3" stroke="currentColor" stroke-width="2"/><path d="M7 7l1 13h8l1-13" fill="rgba(255,74,63,.25)" stroke="currentColor" stroke-width="2"/></svg>',
		swap: '<svg viewBox="0 0 24 24"><rect x="3.5" y="3.5" width="10" height="10" fill="#ff4a3f" stroke="currentColor" stroke-width="1.8"/><rect x="10.5" y="10.5" width="10" height="10" fill="#0b0202" stroke="currentColor" stroke-width="2"/></svg>',
		fit: '<svg viewBox="0 0 24 24"><path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5" fill="none" stroke="currentColor" stroke-width="2.4"/><rect x="8.5" y="8.5" width="7" height="7" fill="rgba(255,74,63,.35)" stroke="#ff4a3f" stroke-width="1.6"/></svg>',
		merge: '<svg viewBox="0 0 24 24"><path d="M4 6.5h16M4 17.5h16" stroke="currentColor" stroke-width="2.2"/><path d="M12 9.5v5.5m-3.2-2.5L12 15.8l3.2-3.3" fill="none" stroke="#ff4a3f" stroke-width="2.4"/></svg>',
		ui: '<svg viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" fill="rgba(255,74,63,.16)" stroke="currentColor" stroke-width="2"/><path d="M9 4v16" stroke="#ff4a3f" stroke-width="2.4"/></svg>',
		copy: '<svg viewBox="0 0 24 24"><rect x="8" y="8" width="12" height="12" fill="rgba(255,74,63,.26)" stroke="currentColor" stroke-width="2"/><path d="M16 8V4H4v12h4" fill="none" stroke="currentColor" stroke-width="2"/></svg>',
		paste: '<svg viewBox="0 0 24 24"><rect x="6" y="6" width="12" height="15" fill="rgba(255,74,63,.24)" stroke="currentColor" stroke-width="2"/><path d="M9 6V3h6v3" fill="#ff4a3f" stroke="currentColor" stroke-width="1.8"/></svg>',
		invert: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" stroke-width="2"/><path d="M12 4a8 8 0 0 1 0 16z" fill="#ff4a3f"/></svg>',
		save: '<svg viewBox="0 0 24 24"><path d="M5 4h11l3 3v13H5z" fill="rgba(255,74,63,.22)" stroke="currentColor" stroke-width="2"/><path d="M8 4v6h7V4M8 20v-6h8v6" fill="none" stroke="currentColor" stroke-width="2"/></svg>',
		flip: '<svg viewBox="0 0 24 24"><path d="M12 3v18" stroke="#ff4a3f" stroke-width="2.4"/><path d="M4 17.5l5-11v11H4z" fill="rgba(255,74,63,.35)" stroke="currentColor" stroke-width="1.9"/><path d="M20 17.5l-5-11v11h5z" fill="none" stroke="currentColor" stroke-width="1.9"/></svg>',
		rot: '<svg viewBox="0 0 24 24"><path d="M19 10a7 7 0 1 0-1.5 7.5M19 4v6h-6" fill="none" stroke="currentColor" stroke-width="2.2"/></svg>',
		rotL: '<svg viewBox="0 0 24 24"><path d="M5 10a7 7 0 1 1 1.5 7.5M5 4v6h6" fill="none" stroke="currentColor" stroke-width="2.2"/></svg>',
		line: '<svg viewBox="0 0 24 24"><path d="M4 19L20 5" stroke="currentColor" stroke-width="2.4"/><circle cx="5" cy="18" r="2.2" fill="#ff4a3f"/><circle cx="19" cy="6" r="2.2" fill="#ff4a3f"/></svg>',
	};

	const TAIL = '<span class="tail" aria-hidden="true">&#9619;&#9618;&#9617;</span>';

	function settings() {
		opts = {
			defaultPreset: typeof defaultPreset === 'undefined' ? 'csp' : String(defaultPreset),
			autoSwitch: typeof autoSwitch === 'undefined' ? true : !!autoSwitch,
			moving: typeof movingBackground === 'undefined' ? true : !!movingBackground,
		};
		if (!manualLock && !INIT_PRESET) {
			presetId = opts.defaultPreset === 'moko' ? 'moko' : 'csp';
		}
		render();
	}

	const nap = (ms) => new Promise((done) => setTimeout(done, ms));

	async function listen() {
		if (PREVIEW) return;
		for (;;) {
			const mine = new AbortController();
			let dog = setTimeout(() => mine.abort(), 8000);
			try {
				const res = await fetch(HELPER + '/api/art/events', { signal: mine.signal, cache: 'no-store' });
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
						if (opts.autoSwitch && state.detected_preset && !manualLock) {
							presetId = state.detected_preset;
						}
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

	async function sendAction(payload) {
		Field.ping();
		if (PREVIEW) {
			if (payload.type === 'tap') {
				state.last_sent = { combo: payload.combo.toUpperCase(), target: presetId === 'moko' ? 'Moko.exe' : 'CLIPStudioPaint.exe', at: Date.now() };
			} else if (payload.type === 'hold') {
				const k = payload.key.toUpperCase();
				if (payload.down && !state.held_keys.includes(k)) state.held_keys.push(k);
				if (!payload.down) state.held_keys = state.held_keys.filter((x) => x !== k);
			} else if (payload.type === 'release_all') {
				state.held_keys = [];
			} else if (payload.type === 'rebind') {
				state.overrides[payload.preset] = state.overrides[payload.preset] || {};
				if (payload.combo) state.overrides[payload.preset][payload.action_id] = payload.combo;
				else delete state.overrides[payload.preset][payload.action_id];
			}
			render();
			return { ok: true };
		}
		try {
			const res = await fetch(HELPER + '/api/art/action', {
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
		toastTimer = setTimeout(() => { toast = null; render(); }, 2800);
		render();
	}

	function flashKey(id) {
		firedId = id;
		clearTimeout(firedTimer);
		firedTimer = setTimeout(() => { firedId = ''; render(); }, 160);
		render();
	}

	const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => '&#' + c.charCodeAt(0) + ';');
	const curPreset = () => Presets.get(presetId);
	const keyOf = (item) => Presets.resolveKey(presetId, item.id, item.key, state && state.overrides);
	const isHeld = (keyName) => !!(state && state.held_keys && state.held_keys.includes(keyName.toUpperCase()));

	function shortKey(k) {
		return String(k).replace(/Ctrl\+/gi, 'C+').replace(/Shift\+/gi, 'S+').replace(/Alt\+/gi, 'A+').replace(/Delete/i, 'DEL');
	}

	function modIcon(id) {
		if (id === 'mod_space') return ICO.hand;
		if (id === 'mod_alt') return ICO.picker;
		if (id === 'mod_shift') return ICO.line;
		if (id === 'mod_e') return ICO.eraser;
		return ICO.move;
	}

	/* ---------- Dial Logic ---------- */
	function dialMetrics() {
		if (dialMode === 'brush') return { value: brushVal, norm: (brushVal - 1) / 99 };
		if (dialMode === 'zoom') return { value: zoomVal, norm: Math.max(0, Math.min(1, (zoomVal - 25) / 375)) };
		return { value: opacityVal, norm: opacityVal / 100 };
	}

	function stepDial(dir, mult) {
		const p = curPreset();
		const rep = mult || 1;
		dialAngle += dir * 0.24 * Math.min(3, rep);
		dialFlash = 1;
		if (dialMode === 'brush') {
			brushVal = Math.max(1, Math.min(100, brushVal + dir * 4 * rep));
			const item = dir > 0 ? p.brushUp : p.brushDown;
			sendAction({ type: 'tap', combo: keyOf(item), repeat: rep, preset: presetId });
		} else if (dialMode === 'zoom') {
			zoomVal = Math.max(25, Math.min(400, zoomVal + dir * 15 * rep));
			const item = dir > 0 ? p.zoomIn : p.zoomOut;
			sendAction({ type: 'tap', combo: keyOf(item), repeat: rep, preset: presetId });
		} else {
			opacityVal = Math.max(10, Math.min(100, opacityVal + dir * 10));
			const keyDigit = opacityVal >= 100 ? '0' : String(Math.floor(opacityVal / 10));
			sendAction({ type: 'tap', combo: keyDigit, repeat: 1, preset: presetId });
		}
		drawDialNow();
	}

	function jumpBrushSize(levelIdx) {
		const targets = [8, 22, 44, 72, 96];
		const target = targets[levelIdx] || 44;
		const diff = target - brushVal;
		const steps = Math.max(1, Math.min(8, Math.round(Math.abs(diff) / 8)));
		const dir = diff >= 0 ? 1 : -1;
		brushVal = target;
		dialMode = 'brush';
		dialAngle += dir * 0.45;
		dialFlash = 1;
		const p = curPreset();
		const item = dir > 0 ? p.brushUp : p.brushDown;
		sendAction({ type: 'tap', combo: keyOf(item), repeat: steps, preset: presetId });
		render();
	}

	function centerTapDial() {
		const p = curPreset();
		dialFlash = 1;
		if (dialMode === 'zoom') {
			zoomVal = 100;
			sendAction({ type: 'tap', combo: keyOf(p.fitView), repeat: 1, preset: presetId });
			say('FIT CANVAS');
		} else if (dialMode === 'opacity') {
			opacityVal = 100;
			sendAction({ type: 'tap', combo: '0', repeat: 1, preset: presetId });
			say('OPACITY 100%');
		} else {
			brushVal = 36;
			say('BRUSH GAUGE RESET');
		}
		render();
	}

	function drawDialNow() {
		const cv = app.querySelector('canvas#dial');
		if (cv) {
			const m = dialMetrics();
			Dial.draw(cv, { mode: dialMode, value: m.value, norm: m.norm, angle: dialAngle, flash: dialFlash, beat });
		}
		const nc = app.querySelector('canvas.nib-crest');
		if (nc) Dial.nib(nc, beat, lively());
	}

	function openEditor(item) {
		const current = keyOf(item);
		editingItem = { id: item.id, label: item.label, defaultKey: item.key };
		const parts = current.split('+').map((s) => s.trim());
		editMods = {
			Ctrl: parts.some((x) => x.toLowerCase() === 'ctrl'),
			Shift: parts.some((x) => x.toLowerCase() === 'shift'),
			Alt: parts.some((x) => x.toLowerCase() === 'alt'),
		};
		const last = parts[parts.length - 1] || 'H';
		editMain = last.toUpperCase();
		renderOverlay();
	}

	function builtCombo() {
		const arr = [];
		if (editMods.Ctrl) arr.push('Ctrl');
		if (editMods.Shift) arr.push('Shift');
		if (editMods.Alt) arr.push('Alt');
		arr.push(editMain);
		return arr.join('+');
	}

	function fmtSprint() {
		const mm = Math.floor(sprintSec / 60), ss = sprintSec % 60;
		return (mm < 10 ? '0' : '') + mm + ':' + (ss < 10 ? '0' : '') + ss;
	}

	function renderPresetTabs(compact) {
		const cspRun = !!(state && state.csp && state.csp.running);
		const mokoRun = !!(state && state.moko && state.moko.running);
		return '<button class="ptab' + (presetId === 'csp' ? ' sel' : '') + '" data-do="preset" data-id="csp">'
			+ (cspRun ? '<span class="dot"></span>' : '') + (compact ? 'CSP' : 'CLIP STUDIO') + '</button>'
			+ '<button class="ptab' + (presetId === 'moko' ? ' sel' : '') + '" data-do="preset" data-id="moko">'
			+ (mokoRun ? '<span class="dot"></span>' : '') + (compact ? 'MOKO' : 'MOKO PAINT') + '</button>';
	}

	function renderKeycap(item, isTool) {
		const k = keyOf(item);
		const isActiveTool = isTool && activeToolId === item.id;
		return '<button class="keycap'
			+ (isActiveTool ? ' active-tool' : (item.accent ? ' accent' : ''))
			+ (firedId === item.id ? ' fired' : '')
			+ '" data-do="key" data-tool="' + (isTool ? '1' : '0') + '" data-id="' + esc(item.id) + '" data-key="' + esc(k) + '" data-lbl="' + esc(item.label) + '" data-def="' + esc(item.key) + '">'
			+ '<span class="kcap">' + esc(shortKey(k)) + '</span>'
			+ (ICO[item.ico] || ICO.brush)
			+ '<span class="klbl cut">' + esc(item.label) + '</span></button>';
	}

	function renderModKey(m) {
		const active = isHeld(m.key);
		return '<button class="mod-key' + (active ? ' held' : '') + '" data-mod="' + esc(m.key) + '">'
			+ modIcon(m.id)
			+ '<span class="mk-info"><span class="mk-lbl">' + esc(m.label) + '</span><span class="mk-sub">' + esc(m.sub) + '</span></span>'
			+ '<span class="mk-state">' + (active ? 'HELD' : (latchMode ? 'LOCK' : 'HOLD')) + '</span></button>';
	}

	function renderLeftPane(p) {
		const heldN = (state && state.held_keys) ? state.held_keys.length : 0;
		const undoK = keyOf(p.undo), redoK = keyOf(p.redo), saveK = keyOf(p.save), flipK = keyOf(p.flipH);

		return '<section class="panel left-pane">'
			+ '<div class="phead"><canvas class="nib-crest" aria-hidden="true"></canvas><h2>STUDIO</h2>' + TAIL
			+ '<div class="phead-r">'
			+ (heldN ? '<button class="chip on" data-do="relall">CLR ' + heldN + '</button>' : '')
			+ '<button class="chip' + (latchMode ? ' on' : '') + '" data-do="latch">' + (latchMode ? 'LATCH' : 'HOLD') + '</button>'
			+ '</div></div>'
			+ '<div class="undo-pair">'
			+ '<button class="paddle primary' + (firedId === p.undo.id ? ' fired' : '') + '" data-repeat="1" data-do="key" data-id="' + p.undo.id + '" data-key="' + esc(undoK) + '" data-lbl="UNDO" data-def="' + esc(p.undo.key) + '">'
			+ '<div class="paddle-top">' + ICO.undo + '<span class="kcap">' + esc(shortKey(undoK)) + '</span></div>'
			+ '<span class="paddle-lbl">UNDO</span></button>'
			+ '<button class="paddle' + (firedId === p.redo.id ? ' fired' : '') + '" data-repeat="1" data-do="key" data-id="' + p.redo.id + '" data-key="' + esc(redoK) + '" data-lbl="REDO" data-def="' + esc(p.redo.key) + '">'
			+ '<div class="paddle-top">' + ICO.redo + '<span class="kcap">' + esc(shortKey(redoK)) + '</span></div>'
			+ '<span class="paddle-lbl">REDO</span></button>'
			+ '</div>'
			+ '<div class="mod-section">'
			+ '<div class="mod-bar"><span>MODIFIER ROCKERS</span><span>' + (latchMode ? 'TAP LOCK' : 'PRESS HOLD') + '</span></div>'
			+ '<div class="mod-stack">' + p.mods.map(renderModKey).join('') + '</div>'
			+ '</div>'
			+ '<div class="left-foot">'
			+ '<button class="qbtn' + (firedId === p.save.id ? ' fired' : '') + '" data-do="key" data-id="' + p.save.id + '" data-key="' + esc(saveK) + '" data-lbl="SAVE" data-def="' + esc(p.save.key) + '">' + ICO.save + 'SAVE</button>'
			+ '<button class="qbtn' + (firedId === p.flipH.id ? ' fired' : '') + '" data-do="key" data-id="' + p.flipH.id + '" data-key="' + esc(flipK) + '" data-lbl="FLIP H" data-def="' + esc(p.flipH.key) + '">' + ICO.flip + 'FLIP</button>'
			+ '<button class="qbtn' + (firedId === 'swap_quick' ? ' fired' : '') + '" data-do="key" data-id="swap_quick" data-key="X" data-lbl="SWAP" data-def="X">' + ICO.swap + 'SWAP</button>'
			+ '</div></section>';
	}

	function renderDialPane(p, compactHeader) {
		const appInfo = state && (presetId === 'moko' ? state.moko : state.csp);
		const appRun = !!(appInfo && appInfo.running);
		const lastSent = state && state.last_sent
			? ('<b>&gt;&gt;</b> ' + esc(state.last_sent.combo) + ' // ' + esc(state.last_sent.target.replace(/\.exe$/i, '')))
			: ('<b>&gt;&gt;</b> READY // ' + esc(p.name));

		const head = compactHeader ? '' : '<div class="preset-bar">'
			+ '<div class="pseg">' + renderPresetTabs(false) + '</div>'
			+ '<button class="chip' + (appRun ? ' live' : '') + '" data-do="launch">'
			+ (appRun ? '<span class="dot"></span>FOCUS' : 'LAUNCH') + '</button></div>';

		const modes = '<div class="mode-bar">'
			+ [['brush', 'BRUSH'], ['zoom', 'ZOOM'], ['opacity', 'OPACITY']].map(([k, l]) =>
				'<button class="mtab' + (dialMode === k ? ' sel' : '') + '" data-do="dmode" data-id="' + k + '">' + l + '</button>'
			).join('') + '</div>';

		const decTag = dialMode === 'brush' ? '[' : dialMode === 'zoom' ? 'C-' : '-';
		const incTag = dialMode === 'brush' ? ']' : dialMode === 'zoom' ? 'C+' : '+';
		const stage = '<div class="dial-stage">'
			+ '<button class="step-btn" data-step="-1" aria-label="Decrease"><b>&minus;</b><small>' + decTag + '</small></button>'
			+ '<div class="dial-wrap"><canvas id="dial"></canvas></div>'
			+ '<button class="step-btn" data-step="1" aria-label="Increase"><b>+</b><small>' + incTag + '</small></button>'
			+ '</div>';

		const szDefs = [['XS', 5], ['S', 8], ['M', 12], ['L', 16], ['XL', 20]];
		const curSzIdx = brushVal <= 14 ? 0 : brushVal <= 32 ? 1 : brushVal <= 58 ? 2 : brushVal <= 84 ? 3 : 4;

		const controls = size === 'small'
			? '<div class="small-sz">' + szDefs.slice(1).map(([l, px], idx) =>
				'<button class="sz-btn' + (curSzIdx === idx + 1 ? ' on' : '') + '" data-do="sz" data-id="' + (idx + 1) + '">'
				+ '<span class="sz-dot" style="width:' + Math.round(px * 0.72) + 'px;height:' + Math.round(px * 0.72) + 'px"></span>' + l + '</button>'
			).join('') + '</div>'
			: '<div class="dial-controls">'
				+ '<div class="sz-row">' + szDefs.map(([l, px], idx) =>
					'<button class="sz-btn' + (dialMode === 'brush' && curSzIdx === idx ? ' on' : '') + '" data-do="sz" data-id="' + idx + '">'
					+ '<span class="sz-dot" style="width:' + px + 'px;height:' + px + 'px"></span>' + l + '</button>'
				).join('') + '</div>'
				+ '<div class="canvas-row">'
				+ '<button class="cbtn" data-do="key" data-id="' + p.rotL.id + '" data-key="' + esc(keyOf(p.rotL)) + '" data-lbl="' + esc(p.rotL.label) + '" data-def="' + esc(p.rotL.key) + '">' + ICO.rotL + esc(p.rotL.label) + '</button>'
				+ '<button class="cbtn" data-do="key" data-id="' + p.rotReset.id + '" data-key="' + esc(keyOf(p.rotReset)) + '" data-lbl="' + esc(p.rotReset.label) + '" data-def="' + esc(p.rotReset.key) + '">' + esc(p.rotReset.label) + '</button>'
				+ '<button class="cbtn" data-do="key" data-id="' + p.rotR.id + '" data-key="' + esc(keyOf(p.rotR)) + '" data-lbl="' + esc(p.rotR.label) + '" data-def="' + esc(p.rotR.key) + '">' + ICO.rot + esc(p.rotR.label) + '</button>'
				+ '<button class="cbtn" data-do="key" data-id="' + p.fitView.id + '" data-key="' + esc(keyOf(p.fitView)) + '" data-lbl="FIT" data-def="' + esc(p.fitView.key) + '">' + ICO.fit + 'FIT</button>'
				+ '</div></div>';

		const foot = size === 'small' ? '' : '<div class="tele-foot">'
			+ '<span class="echo cut">' + lastSent + '</span>'
			+ '<button class="sprint-btn' + (sprintOn ? (sprintPhase === 'break' ? ' break' : ' on') : '') + '" data-do="sprint">'
			+ (sprintPhase === 'break' ? 'BREAK ' : 'SPRINT ') + fmtSprint() + '</button></div>';

		return '<section class="panel dial-pane">' + head + modes + stage + controls + foot + '</section>';
	}

	function renderKeysPane(p, includeModsTab) {
		const isTool = keyTab === 'tools';
		let list = keyTab === 'actions' ? p.actions : p.tools;
		if (size === 'small' && keyTab !== 'mods') {
			list = list.slice(0, 9); // Exact 3x3 fit on Small with zero clipping!
		}
		const head = '<div class="phead">'
			+ '<button class="chip' + (keyTab === 'tools' ? ' on' : '') + '" data-do="ktab" data-id="tools">TOOLS</button>'
			+ '<button class="chip' + (keyTab === 'actions' ? ' on' : '') + '" data-do="ktab" data-id="actions">LAYERS</button>'
			+ (includeModsTab ? '<button class="chip' + (keyTab === 'mods' ? ' on' : '') + '" data-do="ktab" data-id="mods">MODS</button>' : '')
			+ '<div class="phead-r">'
			+ '<button class="chip' + (editMode ? ' on' : '') + '" data-do="edit">' + (editMode ? 'DONE' : 'KEYS') + '</button>'
			+ '</div></div>';

		const body = keyTab === 'mods'
			? '<div class="mod-section" style="height:100%">'
				+ '<div class="mod-bar"><span>' + (latchMode ? 'TAP LOCK' : 'PRESS HOLD') + '</span>'
				+ '<button class="chip' + (latchMode ? ' on' : '') + '" data-do="latch">' + (latchMode ? 'LATCH' : 'HOLD') + '</button></div>'
				+ '<div class="mod-stack">' + p.mods.map(renderModKey).join('') + '</div></div>'
			: '<div class="kgrid-wrap scroll"><div class="kgrid">' + list.map((it) => renderKeycap(it, isTool)).join('') + '</div></div>';

		return '<section class="panel keys-pane">' + head + body + '</section>';
	}

	function renderOverlay() {
		let html = '';
		if (editingItem) {
			const keys = ['A','B','C','D','E','F','G','H','I','J','K','L','M','N','O','P','Q','R','S','T','U','V','W','X','Y','Z','[',']','-','=','0','Tab','Delete','Space'];
			html += '<div class="veil" data-do="closeedit"><section class="modal" role="dialog">'
				+ '<h1>REBIND // ' + esc(editingItem.label) + ' (' + esc(curPreset().tag) + ')</h1>'
				+ '<div class="bind-preview">' + esc(builtCombo()) + '</div>'
				+ '<div class="bind-row">'
				+ ['Ctrl', 'Shift', 'Alt'].map((m) =>
					'<button class="bind-key' + (editMods[m] ? ' on' : '') + '" data-do="emod" data-id="' + m + '">' + m.toUpperCase() + '</button>'
				).join('') + '</div>'
				+ '<div class="bind-row">'
				+ keys.map((k) =>
					'<button class="bind-key' + (editMain === k.toUpperCase() ? ' on' : '') + '" data-do="ekey" data-id="' + esc(k) + '">' + esc(k.toUpperCase()) + '</button>'
				).join('') + '</div>'
				+ '<div class="do">'
				+ '<button class="go ghost" data-do="resetbind">DEFAULT (' + esc(editingItem.defaultKey) + ')</button>'
				+ '<button class="go ghost" data-do="closeedit">CANCEL</button>'
				+ '<button class="go main" data-do="savebind">SAVE KEY</button>'
				+ '</div></section></div>';
		}
		if (toast) {
			html += '<div class="toast" role="status"><span class="cut">' + esc(toast) + '</span></div>';
		}
		if (over.shown !== html) {
			over.innerHTML = html;
			over.shown = html;
		}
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

	function render() {
		measure();
		const p = curPreset();
		app.className = size + (editMode ? ' editing' : '');

		let html = '';
		if (size === 'wide' || size === 'xwide') {
			if (keyTab === 'mods') keyTab = 'tools';
			html = renderLeftPane(p) + renderDialPane(p, false) + renderKeysPane(p, false);
		} else if (size === 'medium' || size === 'tall') {
			const undoK = keyOf(p.undo), redoK = keyOf(p.redo), flipK = keyOf(p.flipH);
			const topStrip = '<section class="panel top-strip">'
				+ '<div class="pseg">' + renderPresetTabs(false) + '</div>'
				+ '<button class="paddle primary' + (firedId === p.undo.id ? ' fired' : '') + '" data-repeat="1" data-do="key" data-id="' + p.undo.id + '" data-key="' + esc(undoK) + '" data-lbl="UNDO" data-def="' + esc(p.undo.key) + '">'
				+ '<div class="paddle-top">' + ICO.undo + '<span class="kcap">' + esc(shortKey(undoK)) + '</span></div><span class="paddle-lbl">UNDO</span></button>'
				+ '<button class="paddle' + (firedId === p.redo.id ? ' fired' : '') + '" data-repeat="1" data-do="key" data-id="' + p.redo.id + '" data-key="' + esc(redoK) + '" data-lbl="REDO" data-def="' + esc(p.redo.key) + '">'
				+ '<div class="paddle-top">' + ICO.redo + '<span class="kcap">' + esc(shortKey(redoK)) + '</span></div><span class="paddle-lbl">REDO</span></button>'
				+ (size === 'medium' ? '<button class="qbtn" style="height:66px;width:62px" data-do="key" data-id="' + p.flipH.id + '" data-key="' + esc(flipK) + '" data-lbl="FLIP H" data-def="' + esc(p.flipH.key) + '">' + ICO.flip + '</button>' : '')
				+ '</section>';
			html = topStrip + renderDialPane(p, true) + renderKeysPane(p, true);
		} else {
			const undoK = keyOf(p.undo), redoK = keyOf(p.redo), saveK = keyOf(p.save), flipK = keyOf(p.flipH);
			const smallLeft = '<section class="panel small-left">'
				+ '<div class="small-pbar">' + renderPresetTabs(true) + '</div>'
				+ '<div class="small-undo">'
				+ '<button class="paddle primary' + (firedId === p.undo.id ? ' fired' : '') + '" data-repeat="1" data-do="key" data-id="' + p.undo.id + '" data-key="' + esc(undoK) + '" data-lbl="UNDO" data-def="' + esc(p.undo.key) + '">'
				+ '<div class="paddle-top">' + ICO.undo + '<span class="kcap">' + esc(shortKey(undoK)) + '</span></div><span class="paddle-lbl">UNDO</span></button>'
				+ '<button class="paddle' + (firedId === p.redo.id ? ' fired' : '') + '" data-repeat="1" data-do="key" data-id="' + p.redo.id + '" data-key="' + esc(redoK) + '" data-lbl="REDO" data-def="' + esc(p.redo.key) + '">'
				+ '<div class="paddle-top">' + ICO.redo + '<span class="kcap">' + esc(shortKey(redoK)) + '</span></div><span class="paddle-lbl">REDO</span></button>'
				+ '</div>'
				+ '<div class="small-foot">'
				+ '<button class="qbtn" data-do="key" data-id="' + p.save.id + '" data-key="' + esc(saveK) + '" data-lbl="SAVE" data-def="' + esc(p.save.key) + '">' + ICO.save + 'SAVE</button>'
				+ '<button class="qbtn" data-do="key" data-id="' + p.flipH.id + '" data-key="' + esc(flipK) + '" data-lbl="FLIP H" data-def="' + esc(p.flipH.key) + '">' + ICO.flip + 'FLIP</button>'
				+ '</div></section>';
			html = smallLeft + renderDialPane(p, true) + renderKeysPane(p, true);
		}

		if (app.shown !== html) {
			const sc = app.querySelector('.kgrid-wrap');
			const top = sc ? sc.scrollTop : 0;
			app.innerHTML = html;
			app.shown = html;
			const nextSc = app.querySelector('.kgrid-wrap');
			if (nextSc) nextSc.scrollTop = top;
		}
		renderOverlay();
		drawDialNow();
	}

	function clearRepeat() {
		clearTimeout(repeatDelay);
		clearInterval(repeatTimer);
	}

	root.addEventListener('pointerdown', (e) => {
		const mk = e.target.closest('[data-mod]');
		if (mk) {
			const keyName = mk.dataset.mod;
			if (latchMode) {
				const currently = isHeld(keyName);
				sendAction({ type: 'hold', key: keyName, down: !currently, preset: presetId });
			} else {
				mk.setPointerCapture(e.pointerId);
				sendAction({ type: 'hold', key: keyName, down: true, preset: presetId });
			}
			return;
		}
		const sb = e.target.closest('[data-step]');
		if (sb) {
			const dir = Number(sb.dataset.step);
			stepDial(dir, 1);
			clearRepeat();
			repeatDelay = setTimeout(() => {
				repeatTimer = setInterval(() => stepDial(dir, 1), 110);
			}, 340);
			return;
		}
		const rep = e.target.closest('[data-repeat="1"]');
		if (rep && !editMode) {
			clearRepeat();
			const combo = rep.dataset.key;
			repeatDelay = setTimeout(() => {
				repeatTimer = setInterval(() => {
					sendAction({ type: 'tap', combo, repeat: 1, preset: presetId });
					flashKey(rep.dataset.id);
				}, 140);
			}, 420);
		}
	});

	function releaseHeldPointer(e) {
		clearRepeat();
		const mk = e.target && e.target.closest ? e.target.closest('[data-mod]') : null;
		if (mk && !latchMode) {
			sendAction({ type: 'hold', key: mk.dataset.mod, down: false, preset: presetId });
		}
	}
	root.addEventListener('pointerup', releaseHeldPointer);
	root.addEventListener('pointercancel', releaseHeldPointer);

	root.addEventListener('click', async (e) => {
		const b = e.target.closest('[data-do]');
		if (!b || (b.classList.contains('veil') && e.target !== b)) return;
		const what = b.dataset.do, id = b.dataset.id;

		if (what === 'preset') {
			presetId = id;
			manualLock = true;
			activeToolId = id === 'moko' ? 'brush' : 'pen';
			say('PRESET: ' + curPreset().name);
		} else if (what === 'dmode') {
			dialMode = id;
		} else if (what === 'ktab') {
			keyTab = id;
		} else if (what === 'latch') {
			latchMode = !latchMode;
			if (!latchMode) sendAction({ type: 'release_all' });
		} else if (what === 'relall') {
			sendAction({ type: 'release_all' });
			say('RELEASED ALL KEYS');
		} else if (what === 'sz') {
			jumpBrushSize(Number(id));
			return;
		} else if (what === 'edit') {
			editMode = !editMode;
			say(editMode ? 'TAP ANY KEY TO REBIND' : 'KEYBIND EDIT OFF');
		} else if (what === 'launch') {
			const out = await sendAction({ type: 'launch', app: presetId });
			if (out.msg) say(out.msg);
		} else if (what === 'sprint') {
			if (!sprintOn) {
				sprintOn = true;
			} else {
				sprintOn = false;
				sprintPhase = 'work';
				sprintSec = 25 * 60;
			}
		} else if (what === 'key') {
			if (editMode) {
				openEditor({ id, label: b.dataset.lbl || id, key: b.dataset.def || b.dataset.key });
				return;
			}
			if (b.dataset.tool === '1') activeToolId = id;
			const combo = b.dataset.key;
			flashKey(id);
			sendAction({ type: 'tap', combo, repeat: 1, preset: presetId });
		} else if (what === 'emod') {
			editMods[id] = !editMods[id];
			renderOverlay();
			return;
		} else if (what === 'ekey') {
			editMain = id.toUpperCase();
			renderOverlay();
			return;
		} else if (what === 'closeedit') {
			editingItem = null;
		} else if (what === 'resetbind' && editingItem) {
			await sendAction({ type: 'rebind', preset: presetId, action_id: editingItem.id, combo: '' });
			say('RESTORED DEFAULT KEY');
			editingItem = null;
		} else if (what === 'savebind' && editingItem) {
			const combo = builtCombo();
			const out = await sendAction({ type: 'rebind', preset: presetId, action_id: editingItem.id, combo });
			if (out.ok) say('BOUND ' + editingItem.label + ' -> ' + combo);
			editingItem = null;
		}
		render();
	});

	Dial.attach(root, {
		onStep: (dir) => stepDial(dir, 1),
		onCenterTap: centerTapDial,
	});

	let secAccum = 0;
	setInterval(() => {
		if (document.hidden) return;
		beat++;
		if (dialFlash > 0) dialFlash = Math.max(0, dialFlash - 0.35);
		Field.draw(lively() ? 0.25 : 0);
		drawDialNow();

		secAccum++;
		if (secAccum >= 4) {
			secAccum = 0;
			if (sprintOn) {
				sprintSec--;
				if (sprintSec <= 0) {
					if (sprintPhase === 'work') {
						sprintPhase = 'break';
						sprintSec = 5 * 60;
						say('WRIST BREAK! STRETCH FOR 5M');
					} else {
						sprintPhase = 'work';
						sprintSec = 25 * 60;
						say('BACK TO CANVAS!');
					}
				}
				const sb = app.querySelector('.sprint-btn');
				if (sb) sb.textContent = (sprintPhase === 'break' ? 'BREAK ' : 'SPRINT ') + fmtSprint();
			}
		}
	}, 250);

	window.addEventListener('resize', render);
	setTimeout(() => { settings(); listen(); }, 0);
	return { settings };
})();

if (typeof iCUE_initialized !== 'undefined' && iCUE_initialized) ArtMode.settings();
