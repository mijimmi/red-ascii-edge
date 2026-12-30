// iCUE looks for this exact assignment, so it stays global and undeclared.
icueEvents = { onICUEInitialized: function () { MailBrief.settings(); }, onDataUpdated: function () { MailBrief.settings(); } };

var MailBrief = (function () {
	'use strict';
	const HELPER = window.MAILBRIEF.base, TOKEN = window.MAILBRIEF.token;
	const SLOTS = [[840, 344], [840, 696], [1688, 696], [2536, 696], [696, 416], [696, 840], [696, 1688], [696, 2536]];
	const DAY = 86400000, LATE = 26 * 3600000; // checks run at 8:00 and 20:00, so this means a whole day without one
	const root = document.getElementById('root'), app = document.getElementById('app'), over = document.getElementById('over');

	let state = null;          // last brief from the helper
	let link = 'start';        // start | nocode | offline | on
	let only = null;           // show just this account
	let tab = 'act';           // medium and small show one list at a time
	let open = null;           // id of the mail shown in full
	let toast = null, toastTimer = 0, held = false, dirty = false, scale = 1, VW = 0, VH = 0, size = '';
	let opts = { details: true, moving: true }, beat = 0;
	const still = window.matchMedia('(prefers-reduced-motion: reduce)'), lively = () => opts.moving && !still.matches;

	/* ---------- settings ---------- */
	function settings() {
		opts = {
			details: typeof showDetails === 'undefined' ? true : !!showDetails,
			moving: typeof movingBackground === 'undefined' ? true : !!movingBackground,
		};
		render();
	}

	/* ---------- helper connection ---------- */
	const nap = (ms) => new Promise((done) => setTimeout(done, ms));
	async function listen() {
		for (;;) {
			const mine = new AbortController();
			let dog = setTimeout(() => mine.abort(), 8000), next = 'offline';
			try {
				const res = await fetch(HELPER + '/events', { headers: { 'x-token': TOKEN }, signal: mine.signal, cache: 'no-store' });
				if (res.status === 401) next = 'nocode';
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
					if (last) { state = JSON.parse(last); link = 'on'; render(); }
				}
			} catch (e) { /* helper not running, or access denied */ }
			clearTimeout(dog);
			link = next; state = null; open = null; render();
			await nap(next === 'nocode' ? 15000 : 2500);
		}
	}
	async function act(type, id) {
		try {
			const res = await fetch(HELPER + '/action', { method: 'POST', headers: { 'x-token': TOKEN, 'Content-Type': 'application/json' }, body: JSON.stringify({ type, id }) });
			const out = await res.json();
			if (!out.ok) say(out.error || 'That did not work.');
			return out.ok;
		} catch (e) { say('Could not reach the helper.'); return false; }
	}
	function say(text, undo) { toast = { text, undo }; clearTimeout(toastTimer); toastTimer = setTimeout(() => { toast = null; render(); }, 6000); render(); }

	/* ---------- small pieces ---------- */
	const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => '&#' + c.charCodeAt(0) + ';');
	function ago(t) {
		const m = Math.max(0, Math.floor((Date.now() - t) / 60000));
		return !(t > 0) ? '' : m < 1 ? 'now' : m < 60 ? m + 'm' : m < 1440 ? Math.floor(m / 60) + 'h' : Math.floor(m / 1440) + 'd';
	}
	const midnight = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate());
	const days = (due) => { const [y, m, d] = due.split('-').map(Number); return Math.round((new Date(y, m - 1, d) - midnight(new Date())) / DAY); };
	function dueText(due) {
		const n = days(due), [y, m, d] = due.split('-').map(Number), date = new Date(y, m - 1, d);
		return n < 0 ? 'Overdue' : n === 0 ? 'Today' : n === 1 ? 'Tomorrow' : date.toLocaleDateString('en', n < 7 ? { weekday: 'long' } : { month: 'short', day: 'numeric' });
	}
	const hot = (i) => i.level === 'act' && !!i.due && days(i.due) <= 1;
	const when = (i) => Date.parse(i.received) || 0;
	// "sam@example.com" and "sam@example.org" both need telling apart, so names that repeat get their domain.
	function short(email) {
		const [name, host] = email.split('@');
		return state.accounts.filter((a) => a.email.split('@')[0] === name).length > 1 ? name + '@' + host.split('.')[0] : name;
	}
	const mine = (level) => state.items.filter((i) => i.level === level && (!only || i.account === only)).sort((a, b) => (a.due && level === 'act' ? days(a.due) : 1e6) - (b.due && level === 'act' ? days(b.due) : 1e6) || when(b) - when(a));
	const late = () => state.status === 'bad' || Date.now() - state.checked > LATE;
	const title = (i) => opts.details ? i.title : i.level === 'act' ? 'Something needs you' : 'New mail';
	const sender = (i) => opts.details ? i.from || i.account : 'Details hidden';
	const badge = (i) => '<canvas class="badge" data-who="' + esc(opts.details ? i.from || i.account : '?') + '" aria-hidden="true"></canvas>';
	const who = (i) => badge(i) + '<span class="who"><span class="cut">' + esc(sender(i)) + '</span>' + (state.accounts.length > 1 ? '<i class="cut">' + esc(short(i.account)) + '</i>' : '') + '</span>';
	const CHECK = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4.5 12.5l5 5 10-11" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="square"/></svg>';
	const TAIL = '<span class="tail" aria-hidden="true">&#9619;&#9618;&#9617;</span>';
	// Seven blocks, one more filled for each day the deadline gets closer.
	const meter = (i) => { if (!i.due) return ''; const on = Math.max(1, Math.min(7, 7 - days(i.due))); return '<span class="meter" aria-hidden="true">' + '<i class="on"></i>'.repeat(on) + '<i></i>'.repeat(7 - on) + '</span>'; };
	const time = (i) => '<time>' + ago(when(i)) + '</time>';
	const stamp = (i) => i.due ? '<span class="due' + (hot(i) ? ' hot' : '') + '">' + dueText(i.due) + '</span>' : i.level === 'act' ? '<span class="due no">No deadline</span>' : '';

	/* ---------- the parts of the screen ---------- */
	const card = (i) => '<article class="card' + (hot(i) ? ' hot' : '') + '" data-id="' + esc(i.id) + '"><button class="body" data-do="show" data-id="' + esc(i.id) + '"><span class="line">' + stamp(i) + meter(i) + time(i) + '</span><span class="top">' + esc(title(i)) + '</span>'
		+ (opts.details ? '<span class="sum">' + esc(i.summary) + '</span>' : '') + '</button><div class="foot">' + who(i) + '<button class="go" data-do="done" data-id="' + esc(i.id) + '">' + CHECK + 'Done</button></div></article>';
	const row = (i) => '<div class="row"><button class="body" data-do="show" data-id="' + esc(i.id) + '">' + badge(i) + '<span class="words"><span class="line"><span class="top">' + esc(title(i)) + '</span>' + time(i) + '</span>' + (opts.details ? '<span class="sum"><b>' + esc(sender(i)) + '</b>' + esc(i.summary) + '</span>' : '') + '</span></button>'
		+ '<button class="tick" data-do="done" data-id="' + esc(i.id) + '" aria-label="Done">' + CHECK + '</button></div>';
	// One block per account, so the address is said once instead of on every mail.
	const group = (a) => {
		const list = mine('know').filter((i) => i.account === a.email);
		return list.length ? '<section class="group">' + (state.accounts.length > 1 ? '<h3><span class="cut">' + esc(short(a.email)) + '</span>' + TAIL + '<b>' + list.length + '</b></h3>' : '') + '<div class="items">' + list.map(row).join('') + '</div></section>' : '';
	};
	const none = (t, s) => '<div class="none"><h1>' + t + '</h1><p class="meta">' + s + '</p></div>';
	const broken = () => state.accounts.filter((a) => a.error);
	const trouble = (a) => esc((a.email ? short(a.email) + ': ' : '') + a.error);
	const status = () => broken().length ? trouble(broken()[0]) : state.status === 'bad' ? 'Last check failed' : late() ? 'Last check ' + ago(state.checked) + ' ago. Is Antigravity open?' : 'Checked ' + (ago(state.checked) === 'now' ? 'just now' : ago(state.checked) + ' ago');
	const needs = () => { const n = mine('act').length; return n ? n === 1 ? 'needs you' : 'need you' : broken().length ? 'Not all checked' : 'All clear'; };
	const mood = () => state.status === 'bad' || broken().length ? 'bad' : mine('act').some(hot) ? 'hot' : mine('act').length ? 'act' : late() ? 'bad' : 'clear';
	const num = () => '<b class="num">' + mine('act').length + '</b>';
	const parts = {
		pal: () => '<canvas class="pal" data-pal="' + mood() + '" aria-hidden="true"></canvas>',
		hero: () => (mine('act').length ? num() : '') + '<p class="need">' + needs() + '</p>',
		count: () => (mine('act').length ? num() : '') + '<div><p class="need">' + needs() + '</p>' + parts.status() + '</div>',
		status: () => '<p class="stat cut' + (late() || broken().length ? ' late' : '') + '">' + status() + '</p>',
		accounts: () => state.accounts.map((a) => {
			const n = state.items.filter((i) => i.account === a.email && i.level === 'act').length, all = state.items.filter((i) => i.account === a.email).length;
			return '<button class="acc' + (only && only === a.email ? ' sel' : '') + '" data-do="only" data-id="' + esc(a.email) + '" aria-pressed="' + (only === a.email) + '"><span class="cut">' + esc(a.email ? short(a.email) : 'Gmail') + (a.error ? '<small class="cut">' + esc(a.error) + '</small>' : '') + '</span>' + (a.error ? '<span class="n on">!</span>' : n ? '<span class="n on">' + n + '</span>' : '<span class="n">' + all + '</span>') + '</button>';
		}).join(''),
		cards: () => mine('act').map(card).join(''),
		know: () => state.accounts.map(group).join('') || (broken().length ? none('Some mail not checked', trouble(broken()[0])) : none('Nothing new', 'No mail worth a look right now.')),
		acts: () => '<span class="tally">' + mine('act').length + '</span>',
		knows: () => '<span class="tally">' + mine('know').length + '</span>',
		skipped: () => state.skipped ? state.skipped + ' skipped' : '',
		tabs: () => [['act', 'Needs you'], ['know', 'Good to know']].map((t) => '<button class="tab' + (tab === t[0] ? ' sel' : '') + '" data-do="tab" data-id="' + t[0] + '" aria-pressed="' + (tab === t[0]) + '">' + t[1] + ' [' + mine(t[0]).length + ']</button>').join(''),
	};

	function notice() {
		if (link === 'start') return ['Starting', 'One moment.'];
		if (link === 'nocode') return ['Not paired', 'Run the Mail Brief install again and import the new widget file.'];
		if (link === 'offline') return ['Helper not found', 'Start the Mail Brief helper on this PC, and check this widget\'s permissions are allowed in iCUE.'];
		if (state.status === 'waiting') return ['No brief yet', 'In Antigravity, sign in to Gmail and turn on the Mail Brief automation.'];
		if (!state.items) return ['Brief not readable', 'The next check should fix this.'];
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
		if (el.shown === html) return;
		const top = el.scrollTop, left = el.scrollLeft;
		el.innerHTML = html; el.shown = html; el.scrollTop = top; el.scrollLeft = left;
	}
	const part = (name, cls) => '<div class="' + name + ' ' + (cls || '') + '" data-part="' + name + '"></div>';
	const actList = '<section class="panel need-you"><div class="head"><h2>Needs you</h2>' + part('acts') + TAIL + '</div>' + part('cards', 'scroll') + '</section>';
	const knowList = (alone) => '<section class="panel inbox' + (alone ? ' alone' : '') + '"><div class="head"><h2>Good to know</h2>' + part('knows') + TAIL + part('skipped') + '</div>' + part('know', 'scroll') + '</section>';

	function render() {
		if (held) { dirty = true; return; }
		dirty = false;
		measure();
		const says = notice(), full = !says && open && state.items.find((i) => i.id === open);
		if (says) {
			app.className = 'bare';
			put(app, '<section class="notice" role="status"><h1>' + esc(says[0]) + '</h1><p>' + esc(says[1]) + '</p></section>');
		} else {
			if (only && !state.accounts.some((a) => a.email === only)) only = null;
			const acts = mine('act').length, solo = !acts; // with nothing to do, good to know gets the whole screen
			app.className = size + (solo ? ' solo' : acts === 1 ? ' one' : '');
			const lists = solo ? knowList(true) : size === 'medium' || size === 'small' ? part('tabs') + '<section class="panel">' + part(tab === 'act' ? 'cards' : 'know', 'scroll') + '</section>' : actList + knowList();
			put(app, (size === 'wide' || size === 'xwide' ? '<section class="side">' + part('pal') + part('hero') + part('accounts', 'scroll') + part('status') + '</section>' : '<section class="strip">' + part('pal') + part('count') + part('accounts', 'scroll') + '</section>') + lists);
			for (const el of app.querySelectorAll('[data-part]')) put(el, parts[el.dataset.part]());
		}
		put(over, (full ? '<div class="veil" data-do="close"><section class="notice mail" role="dialog"><div class="line">' + who(full) + stamp(full) + meter(full) + time(full) + '</div><h1>' + esc(title(full)) + '</h1><p>' + esc(opts.details ? full.summary : 'Mail details are turned off in this widget\'s settings.') + '</p>' + '<div class="do"><button class="go main" data-do="done" data-id="' + esc(full.id) + '">' + CHECK + 'Done</button>' + (full.link ? '<button class="go" data-do="open" data-id="' + esc(full.id) + '">Open mail</button>' : '') + '<button class="go" data-do="close">Close</button></div></section></div>' : '')
			+ (toast ? '<div class="toast" role="status"><span class="cut">' + esc(toast.text) + '</span>' + (toast.undo ? '<button data-do="undo" data-id="' + esc(toast.undo) + '">Undo</button>' : '') + '</div>' : ''));
		Art.badges(root); Art.pal(app, beat, lively());
	}

	/* ---------- taps ---------- */
	async function tap(b) {
		const what = b.dataset.do, id = b.dataset.id;
		if (what === 'show') open = id;
		else if (what === 'close') open = null;
		else if (what === 'tab') tab = id;
		else if (what === 'only') only = !id || only === id ? null : id;
		else if (what === 'open') { if (await act('open', id)) { open = null; say('Opened in your browser.'); } }
		else if (what === 'done') { if (await act('done', id)) { open = null; say('Done. Hidden here, your mailbox is unchanged.', id); } }
		else if (what === 'undo') { if (await act('undo', id)) toast = null; }
		render();
	}
	root.addEventListener('click', (e) => { const b = e.target.closest('[data-do]'); if (b && !(b.classList.contains('veil') && e.target !== b)) tap(b); });
	// Hold redraws while a finger is down, or the button under it could be replaced mid-tap.
	const release = () => { if (held) { held = false; setTimeout(() => { if (dirty) render(); }, 0); } };
	root.addEventListener('pointerdown', () => { held = true; clearTimeout(release.t); release.t = setTimeout(release, 4000); });
	for (const e of ['pointerup', 'pointercancel']) window.addEventListener(e, release);

	/* ---------- go ---------- */
	setInterval(() => {
		if (document.hidden) return;
		const spots = new Map();
		for (const t of app.querySelectorAll('.card.hot')) { const b = t.getBoundingClientRect(); spots.set(t.dataset.id, [(b.left + b.width / 2) / scale, (b.top + b.height / 2) / scale, Math.max(b.width, b.height) / scale * .8]); }
		Field.draw(lively() ? .25 : 0, spots);
		if (lively()) Art.pal(app, ++beat, true);
	}, 250);
	setInterval(render, 30000); // keeps "2m ago" honest
	window.addEventListener('resize', render);
	setTimeout(() => { settings(); listen(); }, 0);
	return { settings };
})();

if (typeof iCUE_initialized !== 'undefined' && iCUE_initialized) MailBrief.settings();
