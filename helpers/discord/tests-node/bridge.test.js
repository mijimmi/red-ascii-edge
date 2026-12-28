'use strict';
const test = require('node:test'), assert = require('node:assert/strict'), fs = require('fs'), os = require('os'), path = require('path'), http = require('http');
const { createBridge, writeConfig } = require('./bridge.js'), { createFake } = require('./fake-discord.js');

const CODE = 'ABCD-EFGH-JKMN';
let count = 0;
async function rig(t, { tokens, fake: f = {}, discord = true } = {}) {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'dh-')), pipe = `\\\\?\\pipe\\dh-test-${process.pid}-${count++}`;
  writeConfig(home, { clientId: '123456789012345678', pairingCode: CODE, tokens });
  let fake = discord ? await createFake({ pipe, ...f }) : null;
  const web = fake?.web || 'http://127.0.0.1:1';
  const bridge = await createBridge({ home, port: 0, pipes: [pipe + '-none', pipe], api: web + '/api', cdn: web, retry: 60 });
  const base = `http://127.0.0.1:${bridge.port}`, auth = { Authorization: `Bearer ${CODE}` };
  const act = async (type, more) => (await fetch(base + '/action', { method: 'POST', headers: auth, body: JSON.stringify({ type, ...more }) })).json();
  const seen = async () => { const c = new AbortController(), r = await fetch(base + '/events', { headers: auth, signal: c.signal }); const { value } = await r.body.getReader().read(); c.abort(); return JSON.parse(Buffer.from(value).toString().split('\n')[0]); };
  const until = async (ok, what) => { for (let i = 0; i < 150; i++) { const s = await seen(); if (ok(s)) return s; await new Promise((r) => setTimeout(r, 20)); } assert.fail('never happened: ' + what); };
  t.after(() => { bridge.stop(); fake?.stop(); fs.rmSync(home, { recursive: true, force: true }); });
  return { home, pipe, fake, bridge, base, auth, act, seen, until, config: () => JSON.parse(fs.readFileSync(path.join(home, 'config.json'))) };
}
const good = { access: 'access-0', refresh: 'refresh-1', expires: Date.now() + 5 * 864e5 };
const ready = (s) => s.status === 'ready' && s.call && s.server?.channels.length && s.guilds[3]?.icon;

test('first connect: asks only when told to, signs in, then remembers', async (t) => {
  const r = await rig(t);
  await r.until((s) => s.status === 'connect', 'connect');
  assert.ok(!r.fake.calls.some((c) => c.cmd === 'AUTHORIZE'), 'must not pop up the prompt by itself');
  await r.act('connect');
  await r.until(ready, 'ready');
  assert.equal(r.config().tokens.refresh, 'refresh-1');
  assert.ok(!('client_secret' in r.fake.tokenCalls[0]));
});
test('sign-in retries with the redirect address when Discord wants one', async (t) => {
  const r = await rig(t); r.fake.wantRedirect = true;
  await r.until((s) => s.status === 'connect', 'connect'); await r.act('connect'); await r.until(ready, 'ready');
  assert.equal(r.fake.tokenCalls[1].redirect_uri, 'http://localhost');
});
test('saying no leaves the connect button with the reason', async (t) => {
  const r = await rig(t); r.fake.denyAuth = true;
  await r.until((s) => s.status === 'connect', 'connect'); await r.act('connect');
  assert.match((await r.until((s) => s.note, 'note')).note, /denied/);
});
test('old tokens are refreshed; refused ones ask again', async (t) => {
  const a = await rig(t, { tokens: { ...good, expires: Date.now() - 1 } }); await a.until(ready, 'ready');
  assert.equal(a.fake.tokenCalls[0].grant_type, 'refresh_token');
  const b = await rig(t, { tokens: { ...good, refresh: 'nope', expires: Date.now() - 1 } });
  await b.until((s) => s.status === 'connect', 'connect'); assert.equal(b.config().tokens, undefined);
});
test('state: people, servers, channels, counts', async (t) => {
  const r = await rig(t, { tokens: good }), s = await r.until((s) => ready(s) && s.server.channels[0].count, 'all');
  assert.equal(s.call.name, 'Raid Night'); assert.equal(s.call.guild, 'Night Shift');
  assert.deepEqual(s.call.people.map((p) => p.name), ['Sam', 'Maya', 'Tobias', 'Rin', 'Okafor']);
  assert.ok(s.call.people[0].me && s.call.people[3].muted && !s.call.people[1].muted);
  assert.match(s.call.people[1].avatar, /\/avatars\/100000000000000002\/maya\.png/);
  assert.deepEqual(s.server.channels.map((c) => c.name), ['Raid Night', 'Lounge', 'general', 'raid-plans', 'clips', 'setup-help']);
  assert.equal(s.server.channels[0].count, 5);
});
test('live events: talking, muting elsewhere, joining, leaving, ping time', async (t) => {
  const r = await rig(t, { tokens: good }); await r.until(ready, 'ready');
  await r.until(() => r.fake.subs.has('SPEAKING_START:301'), 'subscribed');
  r.fake.emit('SPEAKING_START', { user_id: '100000000000000002' }, '301');
  await r.until((s) => s.call.people[1].speaking, 'speaking');
  r.fake.emit('VOICE_STATE_UPDATE', { nick: 'Maya', user: { id: '100000000000000002', username: 'maya', avatar: null }, voice_state: { self_mute: true } }, '301');
  const m = (await r.until((s) => s.call.people[1].muted, 'muted')).call.people[1];
  assert.ok(m.speaking); assert.match(m.avatar, /embed\/avatars\/\d\.png/);
  r.fake.emit('VOICE_STATE_DELETE', { user: { id: '100000000000000003' } }, '301');
  await r.until((s) => s.call.people.length === 4, 'left');
  r.fake.emit('VOICE_CONNECTION_STATUS', { state: 'VOICE_CONNECTED', last_ping: 23.6 });
  await r.until((s) => s.call.ping === 24, 'ping');
  r.fake.emit('VOICE_SETTINGS_UPDATE', { mute: true, deaf: false }); await r.until((s) => s.mute, 'mute from Discord');
  r.fake.pingClient(); await r.until(() => r.fake.ponged, 'pong');
});
test('mute, deafen, hang up, and switching calls only after asking', async (t) => {
  const r = await rig(t, { tokens: good }); await r.until(ready, 'ready');
  await r.act('mute'); assert.equal(r.fake.mute, true);
  await r.act('deafen'); assert.equal(r.fake.deaf, true);
  await r.act('mute'); assert.deepEqual([r.fake.mute, r.fake.deaf], [false, false]);
  const no = await r.act('join', { channel: '302' }); assert.equal(no.code, 5003); assert.equal(r.fake.selected, '301');
  await r.act('join', { channel: '302', force: true }); await r.until((s) => s.call?.name === 'Lounge', 'moved');
  assert.ok(!r.fake.subs.has('SPEAKING_START:301') && r.fake.subs.has('SPEAKING_START:302'));
  await r.act('leave'); await r.until((s) => s.call === null, 'left');
  assert.equal((await r.act('join', { channel: '310' })).ok, true); await r.until((s) => s.call?.guild.includes('Pixel Club'), 'joined');
});
test('pings: mentions, unread counts, opening and clearing', async (t) => {
  const r = await rig(t, { tokens: good }); await r.until(ready, 'ready');
  r.fake.notify('Rin', '300', '<@100000000000000001> look <:pog:55> <#303> <b>x</b>');
  r.fake.notify('Dex', '400', 'hey'); r.fake.notify('Dex', '322', 'one more');
  const s = await r.until((s) => s.pings.length === 3, 'three'), rin = s.pings.find((p) => p.name === 'Rin');
  assert.ok(rin.at); assert.deepEqual(rin.parts[0], { t: '@Sam', me: true });
  assert.equal(rin.parts.slice(1).map((p) => p.t).join(''), ' look :pog: #channel <b>x</b>'); assert.equal(rin.where, '#general');
  assert.equal(s.pings.find((p) => p.channelId === '400').where, 'Direct message');
  assert.equal(s.guilds[0].n, 1); assert.equal(s.guilds[2].n, 1); assert.equal(s.server.channels.find((c) => c.id === '300').n, 1);
  await r.act('open', { channel: '300' }); assert.equal((await r.until((s) => s.pings.length === 2, 'opened')).guilds[0].n, 0);
  for (let i = 0; i < 30; i++) r.fake.notify('Dex', '400', 'spam ' + i);
  await r.until((s) => s.pings.length === 20, 'capped');
  await r.act('clear'); await r.until((s) => !s.pings.length, 'cleared');
});
test('browsing servers', async (t) => {
  const r = await rig(t, { tokens: good }); await r.until(ready, 'ready');
  await r.act('browse', { guild: '202' });
  const s = await r.until((s) => s.server.name === 'Co-op Corner' && s.server.channels[0].count === 2, 'browse'); assert.equal(s.call.name, 'Raid Night');
  assert.equal((await r.act('browse', { guild: '999' })).ok, false);
});
test('Discord closing and coming back', async (t) => {
  const r = await rig(t, { tokens: good }); await r.until(ready, 'ready');
  r.fake.stop(); const s = await r.until((s) => s.status === 'closed', 'closed'); assert.equal(s.call, null);
  assert.equal((await r.act('mute')).ok, false);
  const again = await createFake({ pipe: r.pipe }); t.after(() => again.stop());
  await r.until((s) => s.status === 'ready' && s.call, 'back');
});
test('unknown Application ID says so', async (t) => {
  const r = await rig(t, { fake: { badId: true } }); assert.match((await r.until((s) => s.status === 'error', 'error')).note, /Application ID/);
});
test('only the paired widget gets in', async (t) => {
  const r = await rig(t, { tokens: good }), get = (h, p = '/events') => fetch(r.base + p, { headers: h });
  assert.equal((await get({})).status, 401); assert.equal((await get({ Authorization: 'Bearer WRONG' })).status, 401);
  assert.equal((await fetch(r.base + '/action', { method: 'POST', body: '{"type":"mute"}' })).status, 401);
  assert.equal((await fetch(r.base + '/quit', { method: 'POST' })).status, 401);
  const bad = await new Promise((done) => http.get(r.base + '/events', { headers: { ...r.auth, Host: 'evil.example' } }, (x) => { x.resume(); done(x.statusCode); })); assert.equal(bad, 403);
  const pre = await fetch(r.base + '/events', { method: 'OPTIONS' }); assert.equal(pre.status, 204); assert.match(pre.headers.get('access-control-allow-headers'), /Authorization/);
  for (const type of ['constructor', '__proto__', 'nope']) assert.equal((await fetch(r.base + '/action', { method: 'POST', headers: r.auth, body: JSON.stringify({ type }) })).status, 400);
  assert.equal((await fetch(r.base + '/action', { method: 'POST', headers: r.auth, body: 'x'.repeat(9000) })).status, 413);
  assert.equal((await r.act('join', { channel: '../1' })).ok, false);
});

test('who is inside other voice channels', async (t) => {
  const r = await rig(t, { tokens: good }), s = await r.until((s) => s.server?.channels[1]?.count === 2, 'counted');
  assert.deepEqual(s.server.channels[1].people.map((p) => p.name), ['Lucia', 'Dex']);
  assert.match(s.server.channels[1].people[0].avatar, /\/avatars\//);
});
