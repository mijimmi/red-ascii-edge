'use strict';
// A pretend Discord app: same named-pipe protocol, invented people. Also serves pictures and the sign-in endpoint.
const net = require('net'), http = require('http'), fs = require('fs'), path = require('path'), crypto = require('crypto');

const ID = { Sam: '100000000000000001', Maya: '100000000000000002', Tobias: '100000000000000003', Rin: '100000000000000004', Okafor: '100000000000000005', Lucia: '100000000000000006', Dex: '100000000000000007' };
const user = (n) => ({ id: ID[n], username: n.toLowerCase(), global_name: n, avatar: n.toLowerCase(), discriminator: '0', bot: false });
const vs = (n, o = {}) => ({ nick: n, volume: 100, mute: false, user: user(n), voice_state: { mute: false, deaf: false, self_mute: false, self_deaf: false, suppress: false, ...o } });

function createFake({ pipe, pics, people = 5, badId = false }) {
  const guilds = ['Night Shift', '❣ Pixel Club With A Long Name ❣', 'Co-op Corner', 'Movie Club', 'Book Swap', 'Trail Runners', 'Synth Lab'].map((name, i) => ({ id: String(200 + i), name }));
  const C = (id, guild_id, name, type) => ({ id, guild_id, name, type });
  const channels = [C('300', '200', 'general', 0), C('301', '200', 'Raid Night', 2), C('302', '200', 'Lounge', 2), C('303', '200', 'raid-plans', 0), C('304', '200', 'clips', 0), C('305', '200', 'setup-help', 0), C('309', '200', 'News', 4),
    C('314', '201', '🎶 Music 1 - An Extremely Long Voice Name', 2), C('310', '201', 'Studio', 2), C('311', '201', 'showcase', 0), C('312', '201', 'feedback', 0), C('313', '201', 'resources', 0),
    C('320', '202', 'Squad 1', 2), C('321', '202', 'Squad 2', 2), C('322', '202', 'looking-for-group', 0), C('323', '202', 'patch-notes', 0), C('400', null, '', 1)];
  const inVoice = { 301: ['Sam', 'Maya', 'Tobias', 'Rin', 'Okafor', 'Lucia', 'Dex'].slice(0, people).map((n) => vs(n, { self_mute: n === 'Rin' || n === 'Dex' })), 302: [vs('Lucia'), vs('Dex')], 310: [vs('Lucia')], 320: [vs('Dex'), vs('Rin')] };
  const fake = { calls: [], subs: new Set(), selected: '301', mute: false, deaf: false, denyAuth: false, challenge: null, sockets: new Set(), tokenCalls: [] };
  const full = (id) => { const c = channels.find((x) => x.id === id); return c && { ...c, voice_states: inVoice[id] || [] }; };
  const key = (evt, args) => evt + (args?.channel_id ? ':' + args.channel_id : '');

  fake.send = (sock, op, body) => { const j = Buffer.from(JSON.stringify(body)), h = Buffer.alloc(8); h.writeUInt32LE(op, 0); h.writeUInt32LE(j.length, 4); const all = Buffer.concat([h, j]);
    sock.write(all.subarray(0, 5)); sock.write(all.subarray(5)); }; // split on purpose, to test reassembly
  fake.emit = (evt, data, channel) => { if (!fake.subs.has(key(evt, { channel_id: channel }))) return false; for (const s of fake.sockets) fake.send(s, 1, { cmd: 'DISPATCH', evt, data, nonce: null }); return true; };
  fake.select = (id) => { fake.selected = id; fake.emit('VOICE_CHANNEL_SELECT', { channel_id: id, guild_id: id ? full(id).guild_id : null }); };
  fake.notify = (n, channel_id, content, mins = 0, mentions = []) => fake.emit('NOTIFICATION_CREATE', { channel_id, title: n, body: content, message: { id: crypto.randomUUID(), content, mentions, timestamp: new Date(Date.now() - mins * 60000).toISOString(), author: user(n) } });

  function answer(m) {
    const a = m.args || {}, err = (code, message) => ({ evt: 'ERROR', data: { code, message } });
    if (m.cmd === 'AUTHORIZE') { if (fake.denyAuth) return err(4007, 'User denied access'); fake.challenge = a.code_challenge; return { data: { code: 'the-code' } }; }
    if (m.cmd === 'AUTHENTICATE') { if (!/^access-/.test(a.access_token)) return err(4009, 'Invalid token'); fake.authed = true; return { data: { user: user('Sam'), scopes: [] } }; }
    if (!fake.authed) return err(4006, 'Not authenticated');
    if (m.cmd === 'SUBSCRIBE') { fake.subs.add(key(m.evt, a)); return { evt: null, data: { evt: m.evt } }; }
    if (m.cmd === 'UNSUBSCRIBE') { fake.subs.delete(key(m.evt, a)); return { evt: null, data: { evt: m.evt } }; }
    if (m.cmd === 'GET_VOICE_SETTINGS') return { data: { mute: fake.mute, deaf: fake.deaf } };
    if (m.cmd === 'SET_VOICE_SETTINGS') { if ('mute' in a) fake.mute = a.mute; if ('deaf' in a) fake.deaf = a.deaf; return { data: { mute: fake.mute, deaf: fake.deaf } }; }
    if (m.cmd === 'GET_GUILDS') return { data: { guilds } };
    if (m.cmd === 'GET_GUILD') return { data: { ...guilds.find((g) => g.id === a.guild_id), icon_url: +a.guild_id < 204 ? `${fake.web}/icons/${a.guild_id}.png` : null } };
    if (m.cmd === 'GET_CHANNELS') return { data: { channels: channels.filter((c) => c.guild_id === a.guild_id).map(({ id, name, type }) => ({ id, name, type })) } };
    if (m.cmd === 'GET_CHANNEL') return full(a.channel_id) ? { data: full(a.channel_id) } : err(4005, 'Invalid channel');
    if (m.cmd === 'GET_SELECTED_VOICE_CHANNEL') return { data: fake.selected ? full(fake.selected) : null };
    if (m.cmd === 'SELECT_VOICE_CHANNEL') {
      if (a.channel_id && fake.selected && !a.force) return err(5003, 'User is already joined to a voice channel');
      setTimeout(() => fake.select(a.channel_id), 5); return { data: a.channel_id ? full(a.channel_id) : null };
    }
    if (m.cmd === 'SELECT_TEXT_CHANNEL') return { data: full(a.channel_id) };
    return err(4002, 'Invalid command: ' + m.cmd);
  }

  const app = net.createServer((sock) => {
    let buf = Buffer.alloc(0);
    fake.sockets.add(sock); fake.authed = false; fake.subs.clear();
    sock.on('close', () => fake.sockets.delete(sock)); sock.on('error', () => {});
    sock.on('data', (d) => {
      buf = Buffer.concat([buf, d]);
      while (buf.length >= 8 && buf.length >= 8 + buf.readUInt32LE(4)) {
        const op = buf.readUInt32LE(0), len = buf.readUInt32LE(4), msg = JSON.parse(buf.subarray(8, 8 + len)); buf = buf.subarray(8 + len);
        if (op === 0) { if (badId) { fake.send(sock, 2, { code: 4000, message: 'Invalid Client ID' }); return; } fake.send(sock, 1, { cmd: 'DISPATCH', evt: 'READY', data: { v: 1, user: user('Sam') } }); }
        else if (op === 4) fake.ponged = true;
        else if (op === 1) { fake.calls.push(msg); fake.send(sock, 1, { cmd: msg.cmd, nonce: msg.nonce, evt: null, ...answer(msg) }); }
      }
    });
  });
  const web = http.createServer(async (req, res) => {
    res.setHeader('Access-Control-Allow-Origin', '*');
    if (req.url === '/api/oauth2/token') {
      let raw = ''; for await (const c of req) raw += c;
      const p = Object.fromEntries(new URLSearchParams(raw)); fake.tokenCalls.push(p);
      const ok = p.grant_type === 'refresh_token' ? p.refresh_token === 'refresh-1' && !fake.denyRefresh : p.code === 'the-code' && crypto.createHash('sha256').update(p.code_verifier).digest('base64url') === fake.challenge;
      if (ok && fake.wantRedirect && !p.redirect_uri) { res.statusCode = 400; return res.end('{"error":"invalid_request","error_description":"Missing \\"redirect_uri\\" in request."}'); }
      res.statusCode = ok ? 200 : 400;
      return res.end(JSON.stringify(ok ? { access_token: 'access-' + fake.tokenCalls.length, refresh_token: 'refresh-1', expires_in: 604800 } : { error: 'invalid_grant' }));
    }
    const m = /^\/(?:avatars\/\d+|icons)\/(\w+)\.png/.exec(req.url), file = m && pics && path.join(pics, m[1] + '.png');
    if (file && fs.existsSync(file)) { res.setHeader('Content-Type', 'image/png'); return fs.createReadStream(file).pipe(res); }
    res.statusCode = 404; res.end();
  });
  fake.pingClient = () => { for (const s of fake.sockets) fake.send(s, 3, { hi: 1 }); };
  fake.stop = () => { for (const s of fake.sockets) s.destroy(); app.close(); web.close(); web.closeAllConnections(); };
  return new Promise((done) => web.listen(0, '127.0.0.1', () => { fake.web = `http://127.0.0.1:${web.address().port}`; app.listen(pipe, () => done(fake)); }));
}
module.exports = { createFake };
