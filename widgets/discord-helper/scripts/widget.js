// iCUE looks for this exact assignment, so it stays global and undeclared.
icueEvents = { onICUEInitialized: function () { DiscordHelper.settings(); }, onDataUpdated: function () { DiscordHelper.settings(); } };

var DiscordHelper = (function () {
	'use strict';
	const HELPER = 'http://127.0.0.1:47831';
	const SLOTS = [[840, 344], [840, 696], [1688, 696], [2536, 696], [696, 416], [696, 840], [696, 1688], [696, 2536]];
	const I = {
		mic: '<path d="M12 14.5a3.5 3.5 0 0 0 3.5-3.5V5.500a3.500 3.500 0 1 0-7 0V11a3.500 3.500 0 0 0 3.500 3.500Z"/><path d="M5.500 11a6.500 6.500 0 0 0 13 0M12 17.500V21" fill="none" stroke="currentColor" stroke-width="2.200" stroke-linecap="round"/>',
		ear: '<path d="M4.200 14v-2a7.800 7.800 0 0 1 15.600 0v2" fill="none" stroke="currentColor" stroke-width="2.200"/><rect x="3" y="12.800" width="5.800" height="8.200" rx="2.200"/><rect x="15.200" y="12.800" width="5.800" height="8.200" rx="2.200"/>',
		end: '<path d="M12 8.500c-4.200 0-7.700 1.400-10.100 3.900a1.500 1.500 0 0 0 0 2.100l1.900 1.900c.5.500 1.300.6 1.900.2l2.300-1.500c.4-.3.7-.8.7-1.300v-1.700a12.500 12.500 0 0 1 6.600 0v1.700c0 .5.3 1 .7 1.300l2.300 1.500c.6.400 1.400.3 1.900-.2l1.900-1.900a1.500 1.500 0 0 0 0-2.100C19.700 9.900 16.200 8.500 12 8.500Z"/>',
		voice: '<path d="M3.500 9.800v4.400c0 .6.400 1 1 1h2.700l4 3.600c.6.500 1.500.1 1.500-.7V5.900c0-.8-.9-1.200-1.500-.7l-4 3.600H4.500c-.6 0-1 .4-1 1Z"/><path d="M16 9a4.200 4.200 0 0 1 0 6M18.600 6.400a8 8 0 0 1 0 11.200" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>',
		text: '<path d="M9.700 4.500 7.900 19.500M16.200 4.500l-1.800 15M4.700 9.300h15.200M4.100 14.700h15.200" fill="none" stroke="currentColor" stroke-width="2.100" stroke-linecap="round"/>',
		chev: '<path d="m7 10 5 5 5-5" fill="none" stroke="currentColor" stroke-width="2.400" stroke-linecap="round" stroke-linejoin="round"/>',
	};
	const LOGO = [
		'    ##@@@@###      ###@@@@##    ',
		'   ##@@@@@@@@@@##@@@@@@@@@@##   ',
		'   #@@@@@@@@@@@@@@@@@@@@@@@@#   ',
		'  #@@@@@@   #@@@@@@#   @@@@@@#  ',
		' #@@@@@@     @@@@@@     @@@@@@# ',
		' #@@@@@@     @@@@@@     @@@@@@# ',
		' #@@@@@@#   #@@@@@@#   #@@@@@@# ',
		'##@@@@@@@@@@@######@@@@@@@@@@@##',
		' #@@@@@@@@##        ##@@@@@@@@# ',
		'  ####                    ####  ',
	].join('\n');
	const root = document.getElementById('root'), app = document.getElementById('app'), over = document.getElementById('over');

	let state = null;          // last state from the helper
	let link = 'start';        // start | nocode | badcode | offline | on
	let picking = false;       // small layouts: server picker open during a call
	let want = null;           // server just tapped, until the helper answers
	let ask = null;            // channel waiting for "leave this call?"
	let toast = '', toastTimer = 0, held = false, dirty = false, scale = 1, VW = 0, VH = 0, size = '';
	let opts = { code: '', text: true, moving: true }, wake = null, stream = null;

	/* ---------- settings ---------- */
	function settings() {
		const next = {
			code: typeof pairingCode === 'undefined' ? '' : String(pairingCode || '').trim(),
			text: typeof showPingText === 'undefined' ? true : !!showPingText,
			moving: typeof movingBackground === 'undefined' ? true : !!movingBackground,
		};
		const changed = next.code !== opts.code;
		opts = next;
		if (changed && stream) stream.abort();
		if (changed && wake) wake();
		render();
	}

	/* ---------- helper connection ---------- */
	const nap = (ms) => new Promise((done) => { const t = setTimeout(done, ms); wake = () => { clearTimeout(t); done(); }; });
	function status(s) { if (link !== s) { link = s; if (s !== 'on') { state = null; ask = null; want = null; } render(); } }

	async function listen() {
		for (;;) {
			if (!opts.code) { status('nocode'); await nap(3600e3); continue; }
			const mine = stream = new AbortController();
			let dog = setTimeout(() => mine.abort(), 8000);
			try {
				const res = await fetch(HELPER + '/events', { headers: { Authorization: 'Bearer ' + opts.code }, signal: mine.signal, cache: 'no-store' });
				if (res.status === 401) { clearTimeout(dog); status('badcode'); await nap(15000); continue; }
				if (!res.ok) throw new Error('HTTP ' + res.status);
				const reader = res.body.getReader(), text = new TextDecoder();
				let rest = '';
				for (;;) {
					clearTimeout(dog); dog = setTimeout(() => mine.abort(), 25000); // the helper sends a beat every 8 s
					const { done, value } = await reader.read();
					if (done) break;
					const lines = (rest + text.decode(value, { stream: true })).split('\n');
					rest = lines.pop();
					const last = lines.filter(Boolean).pop();
					if (last) { state = JSON.parse(last); link = 'on'; if (state.server && state.server.id === want) want = null; render(); }
				}
			} catch (e) { /* helper not running, access denied, or settings changed */ }
			clearTimeout(dog);
			if (mine === stream && opts.code) status('offline');
			await nap(2500);
		}
	}

	async function act(type, more) {
		try {
			const res = await fetch(HELPER + '/action', { method: 'POST', headers: { Authorization: 'Bearer ' + opts.code, 'Content-Type': 'application/json' }, body: JSON.stringify(Object.assign({ type }, more)) });
			const out = await res.json();
			if (out.ok) return out;
			if (type === 'join' && out.code === 5003) return out;
			say(out.error || 'That did not work.');
			return out;
		} catch (e) { say('Could not reach the helper.'); return { ok: false }; }
	}
	function say(t) { toast = t; clearTimeout(toastTimer); toastTimer = setTimeout(() => { toast = ''; render(); }, 5000); render(); }

	/* ---------- small pieces ---------- */
	const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => '&#' + c.charCodeAt(0) + ';');
	const icon = (n, off) => {
		const id = 'm' + n; // same mask for every copy of an icon keeps the markup stable
		return '<svg viewBox="0 0 24 24" aria-hidden="true">' + (off ? '<mask id="' + id + '"><rect width="24" height="24" fill="#fff"/><path d="M4.500 2.500l17 17" stroke="#000" stroke-width="2.600"/></mask><g mask="url(#' + id + ')">' + I[n] + '</g><path d="M3.500 3.500l17 17" stroke="currentColor" stroke-width="2.200" stroke-linecap="round"/>' : I[n]) + '</svg>';
	};
	const initials = (name) => String(name || '?').split(/[\s_-]+/).filter(Boolean).slice(0, 2).map((w) => [...w][0]).join('').toUpperCase() || '?';
	const art = (url, name, s) => '<span class="art" style="width:' + s + 'px;height:' + s + 'px">' + esc(initials(name)) + (url ? '<canvas data-pic="' + esc(url) + '" data-size="' + s + '"></canvas>' : '') + '</span>';
	function ago(t) {
		const m = Math.max(0, Math.floor((Date.now() - t) / 60000));
		return m < 1 ? 'now' : m < 60 ? m + 'm' : m < 1440 ? Math.floor(m / 60) + 'h' : Math.floor(m / 1440) + 'd';
	}
	const shown = () => want || (state.server && state.server.id);
	const srv = (g) => '<button class="srv ' + (g.id === shown() ? 'sel ' : '') + (g.n ? 'new' : '') + '" data-server="' + esc(g.id) + '" aria-label="' + esc(g.name) + '">' + art(g.icon, g.name, 62) + (g.n ? '<span class="n">' + (g.n > 9 ? '9+' : g.n) + '</span>' : '') + '</button>';
	const chan = (c, cls) => {
		const here = state.call && state.call.id === c.id;
		const all = !here && c.people || [], some = all.slice(0, cls === 'opt' ? 3 : 6), more = here ? 0 : c.count - some.length;
		const go = ' data-do="' + (c.kind === 'voice' ? 'join' : 'open') + '" data-id="' + esc(c.id) + '" data-name="' + esc(c.name) + '">';
		const faces = !some.length ? '' : cls === 'opt' ? '<span class="faces">' + some.map((p) => art(p.avatar, p.name, 30)).join('') + '<span class="meta cut">' + (more > 0 ? '+' + more : esc(some.map((p) => p.name).join(', '))) + '</span></span>'
			: '<button class="who"' + go + some.map((p) => '<span class="in">' + art(p.avatar, p.name, 34) + '<span class="cut">' + esc(p.name) + '</span></span>').join('') + (more > 0 ? '<span class="in meta">+' + more + ' more</span>' : '') + '</button>';
		return '<button class="' + cls + (here ? ' here' : '') + (c.n ? ' new' : '') + '"' + go + icon(c.kind) + '<span class="cut">' + esc(c.name) + '</span>'
			+ (c.n ? '<span class="end n">' + (c.n > 9 ? '9+' : c.n) + '</span>' : c.count ? '<span class="end">[' + c.count + ']</span>' : '') + (cls === 'opt' ? faces + '</button>' : '</button>' + faces);
	};
	const serverName = () => { const g = state.guilds.find((x) => x.id === shown()); return g ? g.name : ''; };
	// Channels with people in them come first.
	const list = (cls) => state.server && !want ? state.server.channels.slice().sort((a, b) => !!b.count - !!a.count).map((c) => chan(c, cls)).join('') : '';

	/* ---------- the parts of the screen ---------- */
	const muted = () => state.mute || state.deaf;
	const parts = {
		rail: () => state.guilds.map(srv).join(''),
		list: () => '<h2><span class="cut">' + esc(serverName()) + '</span></h2><div class="scroll" data-keep>' + list('chan') + '</div>',
		strip: () => '<div class="row" data-keep>' + state.guilds.map(srv).join('') + '</div><h1 class="cut">' + esc(serverName()) + '</h1>' + (picking && state.call ? '<button class="shut" data-do="close">Back to call</button>' : ''),
		opts: () => list('opt'),
		head: () => {
			const g = state.guilds.find((x) => x.id === state.call.guildId) || state.guilds.find((x) => x.id === shown());
			return (size === 'small' || size === 'medium' ? '<button class="swap" data-do="pick" aria-label="Choose a server">' + (g ? art(g.icon, g.name, 40) : '') + icon('chev') + '</button>' : '')
				+ '<div class="names"><h1 class="cut">' + esc(state.call.name) + '</h1><span class="meta cut">' + esc(state.call.guild) + '</span></div>'
				+ (state.call.ping == null ? '' : '<span class="ms">' + state.call.ping + ' ms</span>');
		},
		tiles: (el) => {
			const all = state.call.people, g = grid(all.length, el.clientWidth, el.clientHeight);
			if (!g) return '';
			const some = g.n < all.length ? all.slice(0, g.n - 1) : all, dim = 'width:' + g.w + 'px;height:' + g.h + 'px', av = Math.round(Math.min(g.h - 60, g.w * .7, 170));
			return some.map((p) => '<div class="tile" data-id="' + esc(p.id) + '" style="' + dim + '">' + art(p.avatar, p.name, av) + '<div class="name">' + ((p.me ? muted() : p.muted || p.deaf) ? icon(p.me ? (state.deaf ? 'ear' : 'mic') : p.deaf ? 'ear' : 'mic', 1) : '') + '<span class="cut">' + (p.me ? 'you' : esc(p.name)) + '</span></div></div>').join('')
				+ (some.length < all.length ? '<div class="tile rest" data-rest="' + some.length + '" style="' + dim + '"><span>+' + (all.length - some.length) + '</span></div>' : '');
		},
		keys: () => key('mute', 'mic', muted(), muted() ? 'Muted' : 'Mute') + key('deafen', 'ear', state.deaf, state.deaf ? 'Deafened' : 'Deafen') + (state.call ? '<button class="key end" data-do="leave"><pre></pre>' + icon('end') + '<span>End call</span></button>' : ''),
		pings: () => '<div class="head"><h2>Pings</h2>' + (state.pings.length ? '<button class="clear" data-do="clear">Clear</button>' : '') + '</div><div class="scroll" data-keep>'
			+ (state.pings.map((p) => '<button class="msg ' + (p.at ? 'at' : '') + '" data-do="open" data-id="' + esc(p.channelId) + '">' + art(p.avatar, p.name, 52) + '<div class="cut"><div class="line"><b class="cut">' + esc(p.name) + '</b><span class="meta cut">' + esc(p.where) + '</span><time class="meta">' + ago(p.time) + '</time></div><div class="cut">'
				+ (opts.text ? p.parts.map((x) => x.me ? '<mark>' + esc(x.t) + '</mark>' : esc(x.t)).join('') : 'New message') + '</div></div></button>').join('') || '<p class="quiet">No pings. New ones show up here.</p>') + '</div>',
	};
	const key = (act, ic, on, label) => '<button class="key ' + (on ? 'on' : '') + '" data-do="' + act + '" aria-pressed="' + !!on + '"><pre></pre>' + icon(ic, on) + '<span>' + label + '</span></button>';

	// Pick the grid with the biggest tiles; if they would be tiny, fold the rest into "+N".
	function grid(count, W, H) {
		for (let n = count; n > 0; n--) {
			let best = { a: 0 };
			for (let c = 1; c <= n; c++) {
				const r = Math.ceil(n / c), w0 = (W - (c - 1) * 12) / c, h0 = (H - (r - 1) * 12) / r;
				const w = Math.floor(Math.min(w0, h0 * 1.95)), h = Math.floor(Math.min(h0, w * 1.05));
				if (Math.min(w * .8, h) > best.a) best = { a: Math.min(w * .8, h), w, h, n };
			}
			if (best.w >= 124 && best.h >= 104) return best;
		}
		return null;
	}

	// Button texture: characters thin out towards the label and never touch it.
	function texture() {
		for (const pre of app.querySelectorAll('.key pre')) {
			const btn = pre.parentElement, w = btn.clientWidth, h = btn.clientHeight, cols = Math.floor(w / 8.79), rows = Math.floor(h / 17), reach = cols * .17;
			const kids = [...btn.querySelectorAll('svg, span')].map((e) => e.getBoundingClientRect()), box = btn.getBoundingClientRect();
			const side = Math.min(...kids.map((b) => Math.min(b.left - box.left, box.right - b.right))) / scale, free = Math.floor((side - 44) / 8.79);
			const top = Math.min(...kids.map((b) => b.top - box.top)) / scale - 14, bottom = Math.max(...kids.map((b) => b.bottom - box.top)) / scale + 14;
			let out = '';
			for (let y = 0; y < rows; y++) {
				const at = (y + .5) * 17 + (h - rows * 17) / 2, half = [];
				for (let x = 0; x < cols / 2; x++) {
					const noise = Math.sin(x * 12.99 + y * 78.2) * 43758.5;
					half.push(at > top && at < bottom && x >= free ? ' ' : Picture.RAMP[Math.max(0, Math.min(8, Math.round((1 - x / reach) * 7 + (noise - Math.floor(noise) - .5) * 2)))]);
				}
				out += half.join('') + half.slice().reverse().slice(cols % 2).join('') + (y < rows - 1 ? '\n' : '');
			}
			if (pre.textContent !== out) pre.textContent = out;
		}
	}

	/* ---------- messages that take over the screen ---------- */
	function notice() {
		if (link === 'start') return ['Starting', 'One moment.'];
		if (link === 'nocode') return ['Pairing code needed', 'Run the helper setup on this PC, then paste its code into this widget\'s settings in iCUE.'];
		if (link === 'badcode') return ['Wrong pairing code', 'Check the code in this widget\'s settings in iCUE. Running the helper setup again shows it.'];
		if (link === 'offline') return ['Helper not found', 'Start the Discord Helper on this PC, and check this widget\'s permissions are allowed in iCUE.'];
		if (state.status === 'closed') return ['Discord is closed', 'Open Discord and this connects by itself.', '', true];
		if (state.status === 'connect') return ['Connect Discord', state.note || 'Discord will ask you to approve this widget.', 'connect'];
		if (state.status === 'waiting') return ['Check Discord', 'Approve the request in the Discord window.'];
		if (state.status === 'error') return ['Something went wrong', state.note];
		return null;
	}

	/* ---------- drawing ---------- */
	function measure() {
		const W = window.innerWidth, H = window.innerHeight;
		scale = 1;
		// iCUE's own preview is smaller than the real slot: lay out at slot size and shrink it.
		if (W < 600 || H < 320) {
			const s = SLOTS.reduce((a, b) => Math.abs(Math.log(W / H * b[1] / b[0])) < Math.abs(Math.log(W / H * a[1] / a[0])) ? b : a);
			scale = Math.min(W / s[0], H / s[1]) || 1;
		}
		VW = W / scale; VH = H / scale;
		root.style.width = VW + 'px'; root.style.height = VH + 'px'; root.style.transform = scale === 1 ? '' : 'scale(' + scale + ')';
		Field.size(VW, VH);
		size = VH < 560 ? 'small' : VH > 1200 ? 'tall' : VW > 2200 ? 'xwide' : VW > 1400 ? 'wide' : 'medium';
	}

	// Only touch the page where something changed, so taps and scrolling are never interrupted.
	function put(el, html) {
		if (el.shown === html) return false;
		const keep = [...el.querySelectorAll('[data-keep]')].concat(el).map((x) => [x.scrollTop, x.scrollLeft]);
		el.innerHTML = html; el.shown = html;
		[...el.querySelectorAll('[data-keep]')].concat(el).forEach((x, i) => { if (keep[i]) { x.scrollTop = keep[i][0]; x.scrollLeft = keep[i][1]; } });
		return true;
	}
	const part = (name, tag, cls) => '<' + tag + ' class="' + cls + '" data-part="' + name + '"></' + tag + '>';
	const pick = '<section class="pick">' + part('strip', 'div', 'strip') + part('opts', 'div', 'opts') + '</section>';

	function render() {
		if (held) { dirty = true; return; }
		dirty = false;
		measure();
		const says = notice();
		if (says) {
			app.className = 'bare';
			put(app, '<section class="notice" role="status">' + (says[3] ? '<pre class="logo" aria-hidden="true">' + LOGO + '</pre>' : '') + '<h1>' + esc(says[0]) + '</h1><p>' + esc(says[1]) + '</p>' + (says[2] ? '<div class="do"><button class="go main" data-do="' + says[2] + '">Connect</button></div>' : '') + '</section>');
		} else {
			const side = size === 'wide' || size === 'xwide', choose = !side && size !== 'tall' && (!state.call || picking);
			const keys = part('keys', 'div', 'keys');
			const stage = choose ? '<section class="stage picking">' + pick + keys + '</section>'
				: '<section class="stage">' + (state.call ? part('head', 'div', 'head') + part('tiles', 'div', 'tiles') : '<div></div><div class="empty"><h1>You\'re not in a call</h1><p class="meta">Pick a voice channel to join.</p></div>') + keys + '</section>';
			const inbox = part('pings', 'section', 'pings');
			app.className = size + (VW < 760 ? ' narrow' : '');
			put(app, side ? part('rail', 'nav', 'rail scroll') + part('list', 'section', 'list') + stage + inbox : size === 'small' ? stage : size === 'medium' ? stage + inbox : stage + pick + inbox);
			for (const el of app.querySelectorAll('[data-part]')) put(el, parts[el.dataset.part](el));
			for (const row of app.querySelectorAll('.row')) row.classList.toggle('more', row.scrollWidth - row.clientWidth - row.scrollLeft > 4);
			const loud = state.call ? state.call.people.filter((p) => p.speaking).map((p) => p.id) : [];
			for (const t of app.querySelectorAll('.tile')) t.classList.toggle('talking', t.dataset.rest ? state.call.people.slice(+t.dataset.rest).some((p) => p.speaking) : loud.includes(t.dataset.id));
			texture();
		}
		put(over, (ask && !says ? '<div class="veil"><section class="notice" role="dialog"><h1>Leave this call?</h1><p>You\'ll move to ' + esc(ask.name) + '.</p><div class="do"><button class="go main" data-do="switch">Switch</button><button class="go" data-do="stay">Stay</button></div></section></div>' : '')
			+ (toast ? '<div class="toast cut" role="alert">' + esc(toast) + '</div>' : ''));
		Picture.paint(app, soon);
	}
	let pending = 0;
	function soon() { if (!pending) pending = setTimeout(() => { pending = 0; render(); }, 30); }

	/* ---------- taps ---------- */
	async function tap(b) {
		const d = b.dataset, act2 = d.do;
		if (d.server) { want = d.server; render(); const out = await act('browse', { guild: d.server }); if (!out.ok || want === d.server) { want = null; render(); } }
		else if (act2 === 'pick') { picking = true; render(); }
		else if (act2 === 'close') { picking = false; render(); }
		else if (act2 === 'stay') { ask = null; render(); }
		else if (act2 === 'switch') { const c = ask; ask = null; picking = false; render(); act('join', { channel: c.id, force: true }); }
		else if (act2 === 'join') {
			if (state.call && state.call.id === d.id) { picking = false; return render(); }
			const out = await act('join', { channel: d.id });
			if (out.ok) picking = false; else if (out.code === 5003) ask = { id: d.id, name: d.name };
			render();
		} else if (act2 === 'open') act('open', { channel: d.id });
		else if (act2 === 'leave') { picking = false; act('leave'); }
		else if (act2) act(act2);
	}
	root.addEventListener('click', (e) => { const b = e.target.closest('button'); if (b) tap(b); });
	// Hold redraws while a finger is down, or the button under it could be replaced mid-tap.
	const release = () => { if (held) { held = false; setTimeout(() => { if (dirty) render(); }, 0); } };
	root.addEventListener('pointerdown', () => { held = true; clearTimeout(release.t); release.t = setTimeout(release, 4000); });
	for (const e of ['pointerup', 'pointercancel']) window.addEventListener(e, release);
	root.addEventListener('scroll', (e) => { if (e.target.classList && e.target.classList.contains('row')) e.target.classList.toggle('more', e.target.scrollWidth - e.target.clientWidth - e.target.scrollLeft > 4); }, true);

	/* ---------- go ---------- */
	const still = window.matchMedia('(prefers-reduced-motion: reduce)');
	setInterval(() => {
		if (document.hidden) return;
		const spots = new Map();
		for (const t of app.querySelectorAll('.talking')) { const b = t.getBoundingClientRect(); spots.set(t.dataset.id || 'rest', [(b.left + b.width / 2) / scale, (b.top + b.height / 2) / scale, Math.max(b.width, b.height) / scale * .95]); }
		Field.draw(opts.moving && !still.matches ? .25 : 0, spots);
	}, 250);
	setInterval(render, 30000); // keeps "2m ago" honest
	window.addEventListener('resize', render);
	setTimeout(() => { settings(); listen(); }, 0);
	return { settings };
})();

if (typeof iCUE_initialized !== 'undefined' && iCUE_initialized) DiscordHelper.settings();
