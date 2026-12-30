// iCUE looks for this exact assignment, so it stays global and undeclared.
icueEvents = { onICUEInitialized: function () { GameDeck.settings(); }, onDataUpdated: function () { GameDeck.settings(); } };

var GameDeck = (function () {
	'use strict';
	const HELPER = 'http://127.0.0.1:47870';
	const SLOTS = [[840, 344], [840, 696], [1688, 696], [2536, 696], [696, 416], [696, 840], [696, 1688], [696, 2536]];
	const DEMO = new URLSearchParams(window.location.search).get('demo');
	const root = document.getElementById('root'), app = document.getElementById('app'), over = document.getElementById('over');

	let state = null;
	let link = 'start';        // start | offline | on
	let filter = 'recent';     // recent | favs | hours | other | az
	let selectedId = null;     // appid currently featured in the Hero Stage
	let closeConfirm = false;
	let toast = null, toastTimer = 0;
	let held = false, dirty = false, scale = 1, VW = 0, VH = 0, size = '';
	let beat = 0, prevRunningId = null, rouletteTimer = 0;
	let opts = { art: 'ascii', utilities: false, moving: true, confirmClose: true };
	const still = window.matchMedia('(prefers-reduced-motion: reduce)');
	const lively = () => opts.moving && !still.matches;

	const ICO = {
		play: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 4.5l14 7.5-14 7.5z" fill="currentColor"/></svg>',
		focus: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="square"/></svg>',
		min: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 17h14M12 4v9m-4-4l4 4 4-4" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="square"/></svg>',
		close: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5.5 5.5l13 13M18.5 5.5l-13 13" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="square"/></svg>',
		starOn: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 2.5l3 6.2 6.8 1-4.9 4.8 1.2 6.8L12 18l-6.1 3.3 1.2-6.8-4.9-4.8 6.8-1z" fill="currentColor"/></svg>',
		starOff: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3.4l2.7 5.6 6.2.9-4.5 4.4 1.1 6.2-5.5-2.9-5.5 2.9 1.1-6.2-4.5-4.4 6.2-.9z" fill="none" stroke="currentColor" stroke-width="2.2"/></svg>',
		steam: '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="15" cy="9" r="4" fill="none" stroke="currentColor" stroke-width="2.4"/><circle cx="7.5" cy="16.5" r="3" fill="none" stroke="currentColor" stroke-width="2.4"/><path d="M10 14.5l3-3" stroke="currentColor" stroke-width="2.6"/></svg>',
		folder: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M3 6h7l2 2h9v11H3z" fill="none" stroke="currentColor" stroke-width="2.3" stroke-linejoin="miter"/></svg>',
		sync: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M19 8A7 7 0 0 0 6.5 6.5M5 16a7 7 0 0 0 12.5 1.5M19 4v4h-4M5 20v-4h4" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="square"/></svg>',
		dice: '<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="4" y="4" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2.3"/><circle cx="9" cy="9" r="1.5" fill="currentColor"/><circle cx="15" cy="15" r="1.5" fill="currentColor"/><circle cx="15" cy="9" r="1.5" fill="currentColor"/><circle cx="9" cy="15" r="1.5" fill="currentColor"/></svg>',
	};
	const TAIL = '<span class="tail" aria-hidden="true">&#9619;&#9618;&#9617;</span>';

	function settings() {
		const rawArt = typeof artStyle === 'undefined' ? 'ascii' : String(artStyle);
		opts = {
			art: rawArt === 'red' || rawArt === 'color' ? rawArt : 'ascii',
			utilities: typeof showUtilities === 'undefined' ? false : !!showUtilities,
			moving: typeof movingBackground === 'undefined' ? true : !!movingBackground,
			confirmClose: typeof confirmClose === 'undefined' ? true : !!confirmClose,
		};
		render();
	}

	const nap = (ms) => new Promise((done) => setTimeout(done, ms));

	function applyDemoOverride(s) {
		if (!s || DEMO !== 'playing' || s.running || !s.games || !s.games.length) return s;
		const g = s.games.find((x) => !x.utility) || s.games[0];
		const copy = Object.assign({}, s);
		copy.running = {
			appid: g.appid,
			name: g.name,
			pids: [99999],
			hwnd: 1,
			focused: true,
			minimized: false,
			started_at: Math.floor(Date.now() / 1000) - 2538,
			playtime_mins: g.playtime_mins,
			has_header: g.has_header,
			has_hero: g.has_hero,
			has_capsule: g.has_capsule,
			has_logo: g.has_logo,
		};
		copy.games = s.games.map((x) => x.appid === g.appid ? Object.assign({}, x, { running: true }) : x);
		return copy;
	}

	async function listen() {
		for (;;) {
			const mine = new AbortController();
			let dog = setTimeout(() => mine.abort(), 8000);
			try {
				const res = await fetch(HELPER + '/events', { signal: mine.signal, cache: 'no-store' });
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
						state = applyDemoOverride(JSON.parse(last));
						link = 'on';
						const curId = state.running ? state.running.appid : null;
						if (curId && curId !== prevRunningId) {
							selectedId = curId;
						} else if (!curId && prevRunningId) {
							closeConfirm = false;
						}
						prevRunningId = curId;
						render();
					}
				}
			} catch (e) { /* offline */ }
			clearTimeout(dog);
			link = 'offline';
			state = null;
			closeConfirm = false;
			render();
			await nap(2500);
		}
	}

	async function act(payload) {
		try {
			const res = await fetch(HELPER + '/action', {
				method: 'POST',
				headers: { 'Content-Type': 'application/json' },
				body: JSON.stringify(payload),
			});
			const out = await res.json();
			if (!out.ok) say(out.error || 'Action failed.');
			return out;
		} catch (e) {
			say('Helper offline.');
			return { ok: false };
		}
	}

	function say(text) {
		toast = text;
		clearTimeout(toastTimer);
		toastTimer = setTimeout(() => { toast = null; render(); }, 3200);
		render();
	}

	/* ---------- Formatters ---------- */
	const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => '&#' + c.charCodeAt(0) + ';');

	function fmtHours(mins) {
		if (!mins) return 'NEW';
		if (mins < 60) return mins + 'M';
		const h = mins / 60;
		return (h >= 100 ? Math.round(h) : h.toFixed(1)) + 'H';
	}

	function fmtAgo(sec) {
		if (!sec) return 'NEVER';
		const diff = Math.max(0, Math.floor(Date.now() / 1000) - sec);
		if (diff < 3600) return Math.max(1, Math.floor(diff / 60)) + 'M AGO';
		if (diff < 86400) return Math.floor(diff / 3600) + 'H AGO';
		const d = Math.floor(diff / 86400);
		if (d < 60) return d + 'D AGO';
		return Math.floor(d / 30) + 'MO AGO';
	}

	function fmtSize(bytes) {
		if (!bytes) return '--';
		const gb = bytes / (1024 * 1024 * 1024);
		return gb >= 1 ? gb.toFixed(1) + ' GB' : Math.round(bytes / (1024 * 1024)) + ' MB';
	}

	function fmtSession(startedSec) {
		const s = Math.max(0, Math.floor(Date.now() / 1000) - (startedSec || 0));
		const hh = Math.floor(s / 3600), mm = Math.floor((s % 3600) / 60), ss = s % 60;
		const p2 = (n) => (n < 10 ? '0' : '') + n;
		return hh > 0 ? p2(hh) + ':' + p2(mm) + ':' + p2(ss) : p2(mm) + ':' + p2(ss);
	}

	function visibleGames() {
		if (!state || !state.games) return [];
		return state.games.filter((g) => opts.utilities || !g.utility || g.running);
	}

	function fmtSource(src) {
		const s = String(src || 'steam').toLowerCase();
		if (s === 'riot') return 'RIOT';
		if (s === 'epic') return 'EPIC';
		if (s === 'minecraft') return 'MC';
		if (s === 'roblox') return 'ROBLOX';
		if (s === 'custom') return 'CUSTOM';
		return 'STEAM';
	}

	function filteredGames() {
		const all = visibleGames();
		let list = filter === 'favs'
			? all.filter((g) => g.favorite)
			: filter === 'other'
				? all.filter((g) => (g.source || 'steam') !== 'steam')
				: all.slice();
		if (filter === 'hours') {
			list.sort((a, b) => (b.running - a.running) || (b.playtime_mins - a.playtime_mins) || a.name.localeCompare(b.name));
		} else if (filter === 'az') {
			list.sort((a, b) => a.name.localeCompare(b.name));
		} else {
			// In RECENT, show running first, then recently played, then newly added non-Steam games before unplayed Steam games
			const rank = (g) => (g.running ? 3 : g.last_played ? 2 : (g.source && g.source !== 'steam') ? 1 : 0);
			list.sort((a, b) => (rank(b) - rank(a)) || (b.last_played - a.last_played) || (b.playtime_mins - a.playtime_mins) || a.name.localeCompare(b.name));
		}
		return list;
	}

	function maxPlaytime() {
		let m = 60;
		for (const g of visibleGames()) if (g.playtime_mins > m) m = g.playtime_mins;
		return m;
	}

	function resolveFeatured(list) {
		const all = visibleGames();
		if (selectedId) {
			const hit = all.find((g) => g.appid === selectedId);
			if (hit) return hit;
		}
		if (state.running) {
			const hit = all.find((g) => g.appid === state.running.appid);
			if (hit) { selectedId = hit.appid; return hit; }
		}
		if (state.launching) {
			const hit = all.find((g) => g.appid === state.launching.appid);
			if (hit) { selectedId = hit.appid; return hit; }
		}
		if (list.length) {
			selectedId = list[0].appid;
			return list[0];
		}
		if (all.length) {
			selectedId = all[0].appid;
			return all[0];
		}
		return null;
	}

	const ART_V = '?v=2';
	const heroUrl = (g) => {
		if (g.has_hero) return HELPER + '/art/' + g.appid + '/hero' + ART_V;
		if (g.has_header) return HELPER + '/art/' + g.appid + '/header' + ART_V;
		if (g.has_capsule) return HELPER + '/art/' + g.appid + '/capsule' + ART_V;
		return '';
	};
	const cartUrl = (g) => {
		if (g.has_capsule) return HELPER + '/art/' + g.appid + '/capsule' + ART_V;
		if (g.has_header) return HELPER + '/art/' + g.appid + '/header' + ART_V;
		if (g.has_hero) return HELPER + '/art/' + g.appid + '/hero' + ART_V;
		return '';
	};
	const logoUrl = (g) => g.has_logo ? HELPER + '/art/' + g.appid + '/logo' + ART_V : '';

	const mood = () => {
		if (link !== 'on' || !state || !state.steam_found) return 'bad';
		if (state.running) return 'playing';
		if (state.launching) return 'launching';
		return 'ready';
	};

	function eqBars() {
		let s = '<span class="eq" aria-hidden="true">';
		for (let i = 0; i < 8; i++) {
			const h = 4 + Math.round((Math.sin(beat * 1.1 + i * 1.3) * 0.5 + 0.5) * 14);
			s += '<i style="height:' + h + 'px"></i>';
		}
		return s + '</span>';
	}

	function ledBar(mins) {
		const ratio = Math.min(1, Math.sqrt((mins || 0) / Math.max(60, maxPlaytime())));
		const on = mins ? Math.max(1, Math.round(ratio * 7)) : 0;
		return '<span class="leds" aria-hidden="true">' + '<i class="on"></i>'.repeat(on) + '<i></i>'.repeat(7 - on) + '</span>';
	}

	/* ---------- Spotlight Hero Stage ---------- */
	function renderStage(featured) {
		const run = state.running;
		const launch = state.launching;
		const viewingRunning = !!(run && featured && run.appid === featured.appid);
		const viewingLaunching = !!(launch && featured && launch.appid === featured.appid && !viewingRunning);
		const otherRunning = !!(run && (!featured || run.appid !== featured.appid));

		const bayLabel = viewingRunning ? 'LIVE SESSION' : viewingLaunching ? 'BOOTING CART' : 'CARTRIDGE BAY';
		const header = '<div class="bay-head">'
			+ '<canvas class="bay-pal" data-pal="' + mood() + '" aria-hidden="true"></canvas>'
			+ '<span class="bay-kicker' + (viewingRunning || viewingLaunching ? ' live' : '') + ' cut">&gt; ' + bayLabel + '</span>'
			+ '<div class="bay-tools">'
			+ (otherRunning ? '<button class="tbtn hot-pill" data-do="select" data-id="' + run.appid + '"><span class="pill-dot"></span>LIVE</button>' : '')
			+ '<button class="tbtn" data-do="bigpic" aria-label="Steam Big Picture">' + ICO.steam + (size === 'small' ? '' : 'BIG PIC') + '</button>'
			+ '<button class="tbtn" data-do="rescan" aria-label="Rescan Steam">' + ICO.sync + '</button>'
			+ '</div></div>';

		if (!featured) {
			return '<section class="panel stage-pane">' + header
				+ '<div class="none"><h1>EMPTY BAY</h1><p>No Steam games installed in this filter.</p></div>'
				+ '<div></div></section>';
		}

		const hSrc = heroUrl(featured);
		const lSrc = logoUrl(featured);
		const srcTag = fmtSource(featured.source);
		const isSteam = (featured.source || 'steam') === 'steam';
		const topLeftPill = viewingRunning
			? (run.minimized ? '<span class="pill min">MINIMIZED</span>' : '<span class="pill live"><span class="pill-dot"></span>NOW PLAYING</span>')
			: viewingLaunching
				? '<span class="pill live"><span class="pill-dot"></span>LAUNCHING</span>'
				: isSteam
					? '<span class="pill">STEAM // ' + featured.appid + '</span>'
					: '<span class="pill src-pill">' + srcTag + ' // READY</span>';
		const topRight = viewingRunning || viewingLaunching
			? eqBars()
			: '<span class="pill">' + fmtHours(featured.playtime_mins) + '</span>';

		const logoHtml = lSrc
			? '<img class="hero-logo' + (opts.art === 'color' ? ' orig' : '') + '" src="' + esc(lSrc) + '" alt="' + esc(featured.name) + '" />'
			: '<div class="hero-title">' + esc(featured.name) + '</div>';

		const subRow = viewingRunning
			? '<div class="session-clock" data-session="' + run.started_at + '">' + fmtSession(run.started_at) + '</div>'
			: '<div class="hero-sub"><span class="cut"><b>' + esc(featured.name) + '</b></span><span>' + fmtAgo(featured.last_played) + '</span></div>';

		const liveRibbon = otherRunning
			? '<div class="live-ribbon"><span class="pill live">LIVE</span><span class="cut">' + esc(run.name) + '</span>'
				+ '<button class="tbtn" data-do="focus">FOCUS</button>'
				+ '<button class="tbtn hot-pill" data-do="askclose">CLOSE</button></div>'
			: '';

		const heroView = '<div class="hero-view">'
			+ '<canvas class="hero-bg" data-kind="hero" data-art="' + esc(hSrc) + '" data-title="' + esc(featured.name) + '"></canvas>'
			+ '<div class="reticle" aria-hidden="true"></div>'
			+ '<div class="hero-top">' + topLeftPill + topRight + '</div>'
			+ '<div class="hero-brand">' + logoHtml + subRow + '</div>'
			+ '</div>';

		const tele = '<div class="tele-row">'
			+ '<div class="tele"><span class="tele-k">PLAYTIME</span><span class="tele-v">' + fmtHours(featured.playtime_mins) + ledBar(featured.playtime_mins) + '</span></div>'
			+ '<div class="tele"><span class="tele-k">LAST PLAYED</span><span class="tele-v cut">' + fmtAgo(featured.last_played) + '</span></div>'
			+ '<div class="tele"><span class="tele-k">FOOTPRINT</span><span class="tele-v">' + fmtSize(featured.size_bytes) + '</span></div>'
			+ '</div>';

		const triggers = viewingRunning
			? '<div class="triggers live-3">'
				+ '<button class="go main" data-do="focus">' + ICO.focus + (run.minimized ? 'RESTORE' : 'FOCUS') + '</button>'
				+ '<button class="go ghost" data-do="minimize">' + ICO.min + 'MIN</button>'
				+ '<button class="go danger" data-do="askclose">' + ICO.close + 'CLOSE</button>'
				+ '</div>'
			: '<div class="triggers">'
				+ '<button class="go main" data-do="launch" data-id="' + featured.appid + '">' + ICO.play + (viewingLaunching ? 'STARTING...' : 'LAUNCH') + '</button>'
				+ '<button class="go ghost' + (featured.favorite ? ' on' : '') + '" data-do="fav" data-id="' + featured.appid + '" aria-label="Pin favorite">' + (featured.favorite ? ICO.starOn : ICO.starOff) + '</button>'
				+ '<button class="go ghost" data-do="steam" data-id="' + featured.appid + '" aria-label="' + (isSteam ? 'Open in Steam' : 'Open game folder') + '">' + (isSteam ? ICO.steam : ICO.folder) + '</button>'
				+ '</div>';

		return '<section class="panel stage-pane' + (viewingRunning ? ' live-mode hot' : '') + '">'
			+ header
			+ (otherRunning ? '<div style="display:grid;grid-template-rows:auto minmax(0,1fr);min-height:0">' + liveRibbon + heroView + '</div>' : heroView)
			+ '<div class="cmd-deck">' + tele + triggers + '</div>'
			+ '</section>';
	}

	/* ---------- Portrait Cartridge Shelf ---------- */
	function renderCart(g, idx, isSel) {
		const num = (idx + 1 < 10 ? '0' : '') + (idx + 1);
		const isRun = !!g.running;
		const src = cartUrl(g);
		const srcTag = fmtSource(g.source);
		const isSteam = (g.source || 'steam') === 'steam';
		const topTag = isRun ? '● LIVE' : isSel ? 'LOADED' : isSteam ? '::::' : srcTag;
		const rightStat = g.size_bytes ? fmtSize(g.size_bytes) : srcTag;

		return '<article class="cart' + (isRun ? ' hot' : '') + (isSel ? ' sel' : '') + '" data-cart="' + g.appid + '">'
			+ '<div class="cart-top"><span>' + num + '</span><span class="cart-grip">' + topTag + '</span></div>'
			+ '<div class="cart-cover">'
			+ '<canvas data-kind="cart" data-art="' + esc(src) + '" data-title="' + esc(g.name) + '"></canvas>'
			+ '<div class="cart-info"><span class="cart-name">' + esc(g.name) + '</span>'
			+ '<span class="cart-hrs"><span>' + fmtHours(g.playtime_mins) + '</span><span>' + rightStat + '</span></span></div>'
			+ '</div>'
			+ '<button class="cart-hit" data-do="' + (isSel && !isRun ? 'launch' : 'select') + '" data-id="' + g.appid + '" aria-label="' + esc(g.name) + '"></button>'
			+ (isSel && !isRun ? '<button class="cart-play" data-do="launch" data-id="' + g.appid + '">' + ICO.play + 'PLAY</button>' : '')
			+ '<button class="cart-fav' + (g.favorite ? ' on' : '') + '" data-do="fav" data-id="' + g.appid + '" aria-label="Favorite">'
			+ (g.favorite ? ICO.starOn : ICO.starOff) + '</button>'
			+ '</article>';
	}

	function renderShelf(list, featured) {
		const all = visibleGames();
		const favN = all.filter((g) => g.favorite).length;
		const otherN = all.filter((g) => (g.source || 'steam') !== 'steam').length;
		const filters = [
			['recent', 'RECENT'],
			['favs', favN ? '★ ' + favN : '★ FAVS'],
			...(otherN ? [['other', 'NON-STEAM']] : []),
			['hours', 'TOP HRS'],
			['az', 'A-Z'],
		];
		const tabs = filters.map(([k, lbl]) =>
			'<button class="ftab' + (filter === k ? ' sel' : '') + '" data-do="filter" data-id="' + k + '">' + lbl + '</button>'
		).join('');

		const head = '<div class="shelf-head">'
			+ '<div class="ftabs">' + tabs + '</div>'
			+ '<button class="ftab rand" data-do="random" aria-label="Pick random game">' + ICO.dice + (size === 'small' ? '' : 'RAND') + '</button>'
			+ '<span class="tally">' + list.length + '</span>' + TAIL
			+ '</div>';

		const body = list.length
			? '<div class="carts">' + list.map((g, i) => renderCart(g, i, featured && featured.appid === g.appid)).join('') + '</div>'
			: '<div class="none"><h1>' + (filter === 'favs' ? 'NO PINNED CARTS' : 'NO GAMES FOUND') + '</h1>'
				+ '<p>' + (filter === 'favs' ? 'Tap ★ on any cartridge to pin it here.' : 'Install games in Steam and tap Rescan.') + '</p></div>';

		return '<section class="panel shelf-pane">' + head
			+ '<div class="shelf-scroll scroll" data-part="shelf">' + body + '</div></section>';
	}

	function renderNotice() {
		if (link === 'start') return ['BOOTING DECK', 'Connecting to Game Deck Helper on this PC.'];
		if (link === 'offline') return ['HELPER OFFLINE', 'Start Game Deck Helper on this PC and allow local permissions for this widget in iCUE.'];
		if (!state || !state.steam_found) return ['STEAM NOT FOUND', 'Install Steam or open it once so Game Deck can scan your library folders.'];
		return null;
	}

	/* ---------- Measure & Render ---------- */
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

	function put(el, html) {
		if (el.shown === html) return;
		const shelf = el.querySelector('.shelf-scroll');
		const top = shelf ? shelf.scrollTop : 0, left = shelf ? shelf.scrollLeft : 0;
		el.innerHTML = html;
		el.shown = html;
		const nextShelf = el.querySelector('.shelf-scroll');
		if (nextShelf) { nextShelf.scrollTop = top; nextShelf.scrollLeft = left; }
	}

	function renderOverlay() {
		let html = '';
		if (closeConfirm && state && state.running) {
			const r = state.running;
			html += '<div class="veil" data-do="cancel"><section class="notice" role="dialog">'
				+ '<h1>EJECT // CLOSE GAME</h1>'
				+ '<p>Close <b>' + esc(r.name) + '</b>? Unsaved progress may be lost. Use Force Kill if the game is unresponsive.</p>'
				+ '<div class="do">'
				+ '<button class="go main" data-do="close">' + ICO.close + 'CLOSE GAME</button>'
				+ '<button class="go danger" data-do="kill">' + ICO.close + 'FORCE KILL</button>'
				+ '<button class="go ghost" data-do="cancel">CANCEL</button>'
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

	function render() {
		if (held) { dirty = true; return; }
		dirty = false;
		measure();

		const says = renderNotice();
		if (says) {
			app.className = 'bare';
			put(app, '<section class="notice" role="status"><h1>' + esc(says[0]) + '</h1><p>' + esc(says[1]) + '</p></section>');
			renderOverlay();
			return;
		}

		const list = filteredGames();
		const featured = resolveFeatured(list);
		app.className = size;
		put(app, renderStage(featured) + renderShelf(list, featured));
		renderOverlay();

		Art.pal(app, beat, lively());
		Art.covers(root, opts.art, () => Art.covers(root, opts.art, () => {}));
	}

	/* ---------- Roulette Surprise Pick ---------- */
	function spinRoulette() {
		const list = filteredGames();
		if (list.length < 2) return;
		clearInterval(rouletteTimer);
		let ticks = 0;
		const total = 7;
		rouletteTimer = setInterval(() => {
			ticks++;
			const pick = list[Math.floor(Math.random() * list.length)];
			selectedId = pick.appid;
			render();
			if (ticks >= total) {
				clearInterval(rouletteTimer);
				const card = app.querySelector('[data-cart="' + pick.appid + '"]');
				if (card) card.scrollIntoView({ behavior: 'smooth', block: 'nearest', inline: 'center' });
				say('LOCKED ON: ' + pick.name);
			}
		}, 95);
	}

	/* ---------- Tap Handling ---------- */
	async function tap(b) {
		const what = b.dataset.do;
		const id = b.dataset.id ? Number(b.dataset.id) : 0;

		if (what === 'select') {
			selectedId = id;
		} else if (what === 'filter') {
			filter = b.dataset.id;
			const nextList = filteredGames();
			if (nextList.length && !nextList.some((g) => g.appid === selectedId)) {
				selectedId = nextList[0].appid;
			}
		} else if (what === 'random') {
			spinRoulette();
			return;
		} else if (what === 'cancel') {
			closeConfirm = false;
		} else if (what === 'launch') {
			selectedId = id;
			const out = await act({ type: 'launch', appid: id });
			if (out.ok) say('Launching ' + (out.name || 'game') + '...');
		} else if (what === 'focus') {
			const out = await act({ type: 'focus' });
			if (out.ok) say('Switched to game.');
		} else if (what === 'minimize') {
			const out = await act({ type: 'minimize' });
			if (out.ok) say('Game minimized.');
		} else if (what === 'askclose') {
			if (opts.confirmClose) {
				closeConfirm = true;
			} else {
				const out = await act({ type: 'close', force: false });
				if (out.ok) say('Closing game...');
			}
		} else if (what === 'close') {
			closeConfirm = false;
			const out = await act({ type: 'close', force: false });
			if (out.ok) say('Closing game...');
		} else if (what === 'kill') {
			closeConfirm = false;
			const out = await act({ type: 'close', force: true });
			if (out.ok) say('Game terminated.');
		} else if (what === 'fav') {
			const out = await act({ type: 'favorite', appid: id });
			if (out.ok) say(out.favorite ? 'Pinned cartridge.' : 'Unpinned cartridge.');
		} else if (what === 'steam') {
			const out = await act({ type: 'open_steam', target: 'details', appid: id });
			if (out.ok) say('Opened in Steam.');
		} else if (what === 'bigpic') {
			const out = await act({ type: 'open_steam', target: 'bigpicture' });
			if (out.ok) say('Opening Big Picture...');
		} else if (what === 'rescan') {
			const out = await act({ type: 'rescan' });
			if (out.ok) say('Game library rescanned.');
		}
		render();
	}

	root.addEventListener('click', (e) => {
		const b = e.target.closest('[data-do]');
		if (b && !(b.classList.contains('veil') && e.target !== b)) tap(b);
	});

	const release = () => {
		if (held) {
			held = false;
			setTimeout(() => { if (dirty) render(); }, 0);
		}
	};
	root.addEventListener('pointerdown', () => {
		held = true;
		clearTimeout(release.t);
		release.t = setTimeout(release, 4000);
	});
	for (const ev of ['pointerup', 'pointercancel']) window.addEventListener(ev, release);

	/* ---------- Continuous Minimal Animation Loop (no idle pause) ---------- */
	setInterval(() => {
		if (document.hidden) return;
		const isPlaying = !!(state && state.running);
		Field.draw(lively() ? 0.25 : 0, isPlaying);
		if (lively()) {
			beat++;
			Art.pal(app, beat, true);
			const eq = app.querySelector('.eq');
			if (eq) {
				const bars = eq.children;
				for (let i = 0; i < bars.length; i++) {
					bars[i].style.height = (4 + Math.round((Math.sin(beat * 1.1 + i * 1.3) * 0.5 + 0.5) * 14)) + 'px';
				}
			}
		}
		if (state && state.running) {
			for (const el of app.querySelectorAll('[data-session]')) {
				const txt = fmtSession(Number(el.dataset.session));
				if (el.textContent !== txt) el.textContent = txt;
			}
		}
	}, 250);

	window.addEventListener('resize', render);
	setTimeout(() => { settings(); listen(); }, 0);
	return { settings };
})();

if (typeof iCUE_initialized !== 'undefined' && iCUE_initialized) GameDeck.settings();
