'use strict';
const $ = (s) => document.querySelector(s);
const main = $('#main'), dialog = $('#dialog');

/* DOM builder: text only ever goes through text nodes, so names from the net cannot inject HTML. */
function h(tag, attrs, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k in el && k !== 'list') el[k] = v;
    else el.setAttribute(k, v);
  }
  el.append(...kids.flat().filter((c) => c != null && c !== false));
  return el;
}

const size = (n) => {
  n = Number(n) || 0;
  const u = ['B', 'KiB', 'MiB', 'GiB', 'TiB'];
  const i = n < 1 ? 0 : Math.min(4, Math.floor(Math.log(n) / Math.log(1024)));
  return `${(n / 1024 ** i).toFixed(i ? 1 : 0)} ${u[i]}`;
};
const rate = (n) => `${size(n)}/s`;
const eta = (s) => !isFinite(s) ? '' : s > 3600 ? `${Math.floor(s / 3600)}h ${Math.floor(s % 3600 / 60)}m` : s > 60 ? `${Math.floor(s / 60)}m ${Math.floor(s % 60)}s` : `${Math.ceil(s)}s`;
const when = (t) => t ? new Date(t).toLocaleString() : '';

async function api(path, method = 'GET', body) {
  const res = await fetch('/api' + path, {
    method, headers: { 'X-AriaDeck': '1', ...(body ? { 'Content-Type': 'application/json' } : {}) },
    body: body ? JSON.stringify(body) : undefined,
  });
  const data = await res.json().catch(() => ({}));
  if (res.status === 401 && path !== '/login') { showLogin(); }
  if (!res.ok) throw new Error(data.error || `Request failed (${res.status})`);
  return data;
}
function toast(message, kind = '') {
  const t = h('div', { className: `toast ${kind}` }, message);
  $('#toasts').append(t);
  setTimeout(() => t.remove(), 6000);
  while ($('#toasts').children.length > 4) $('#toasts').firstChild.remove();
}
const run = async (fn, done) => { try { const r = await fn(); if (done) toast(done); return r; } catch (e) { toast(e.message, 'error'); } };
const button = (label, onclick, cls = '') => h('button', { type: 'button', className: cls, onclick }, label);

/* Speed graph */
function draw(canvas, points, hover) {
  const dpr = devicePixelRatio || 1, W = canvas.clientWidth, H = canvas.clientHeight;
  if (!W) return;
  canvas.width = W * dpr; canvas.height = H * dpr;
  const g = canvas.getContext('2d'); g.scale(dpr, dpr);
  const css = getComputedStyle(document.documentElement), color = (n) => css.getPropertyValue(n).trim();
  const max = Math.max(1024, ...points.map((p) => Math.max(p.down, p.up))) * 1.15;
  const x = (i) => points.length < 2 ? 0 : i * W / (points.length - 1), y = (v) => H - v / max * H;
  const big = H > 100;
  if (big) {
    g.strokeStyle = color('--grid'); g.fillStyle = color('--mute'); g.font = '11px sans-serif';
    for (let i = 0; i < 4; i++) { g.beginPath(); g.moveTo(0, H * i / 4); g.lineTo(W, H * i / 4); g.stroke(); g.fillText(rate(max * (1 - i / 4)), 4, H * i / 4 + 12); }
    for (let px = W; px > 0; px -= 60) { g.beginPath(); g.moveTo(px, 0); g.lineTo(px, H); g.stroke(); }
  }
  for (const key of ['down', 'up']) {
    g.beginPath(); points.forEach((p, i) => g[i ? 'lineTo' : 'moveTo'](x(i), y(p[key])));
    g.strokeStyle = color('--' + key); g.lineWidth = big ? 2 : 1.5; g.stroke();
    g.lineTo(x(points.length - 1), H); g.lineTo(0, H); g.globalAlpha = .12; g.fillStyle = g.strokeStyle; g.fill(); g.globalAlpha = 1;
  }
  if (hover != null && points.length) {
    const i = Math.max(0, Math.min(points.length - 1, Math.round(hover / W * (points.length - 1))));
    const p = points[i], text = `${p.t ? new Date(p.t * 1000).toLocaleString() + '  ' : ''}↓ ${rate(p.down)}  ↑ ${rate(p.up)}`;
    g.strokeStyle = color('--ink'); g.beginPath(); g.moveTo(x(i), 0); g.lineTo(x(i), H); g.stroke();
    g.fillStyle = color('--ink'); g.textAlign = 'right'; g.fillText(text, W - 4, 12);
  }
}

const live = Array.from({ length: 180 }, () => ({ down: 0, up: 0 }));
const sparks = new Map(), rows = new Map();
let savedAt = 0, snap = { items: [], stat: {} }, range = 0, history_ = [], hover = null, source = null, view = '', filter = 'all';

/* Downloads */
function downloadsView() {
  rows.clear();
  const canvas = h('canvas', { className: 'graph', 'aria-label': 'Speed graph', onpointermove: (e) => { hover = e.offsetX; graph(); }, onpointerleave: () => { hover = null; graph(); } });
  const pick = h('select', { 'aria-label': 'Graph range', onchange: async (e) => { range = +e.target.value; if (range) history_ = await run(() => api(`/speed?minutes=${range}`)) || []; graph(); } },
    [[0, 'Live'], [60, 'Last hour'], [1440, 'Last 24 hours'], [10080, 'Last 7 days']].map(([v, l]) => h('option', { value: v, selected: v === range }, l)));
  const filterPick = h('select', { 'aria-label': 'Filter', onchange: (e) => { filter = e.target.value; renderList(); } },
    ['all', 'active', 'waiting', 'paused', 'complete', 'error'].map((v) => h('option', { value: v, selected: v === filter }, v)));
  const act = (a) => run(() => api(`/actions/${a}`, 'POST'));
  main.replaceChildren(
    h('section', { className: 'recorder' },
      h('div', { className: 'readout' }, h('span', { className: 'down' }, '↓ ', h('b', { id: 'sdown' }, '0 B/s')), h('span', { className: 'up' }, '↑ ', h('b', { id: 'sup' }, '0 B/s')), h('span', { className: 'meta grow', id: 'counts' }), pick),
      canvas),
    h('div', { className: 'bar' }, button('Add downloads', addDialog, 'primary'), button('Pause all', () => act('pause-all')), button('Resume all', () => act('resume-all')), button('Clear finished', () => act('purge')), filterPick),
    h('div', { id: 'list' }));
  update();
}
function graph() { const c = $('.graph'); if (c) draw(c, range ? history_ : live, hover); }

function makeRow(d) {
  const r = { name: h('div', { className: 'name' }), meta: h('div', { className: 'meta' }), bar: h('progress', { max: 1 }), spark: h('canvas', { className: 'spark' }), btns: h('div', { className: 'btns' }) };
  r.el = h('article', {}, h('div', {}, r.name, r.bar, r.meta), r.spark, r.btns);
  return r;
}
function fillButtons(r, d) {
  const id = d.gid, act = (a) => () => run(() => api(`/downloads/${id}/${a}`, 'POST'));
  r.btns.replaceChildren(...[
    ['active', 'waiting'].includes(d.status) && button('Pause', act('pause')),
    d.status === 'paused' && button('Resume', act('resume')),
    ['waiting', 'paused'].includes(d.status) && button('Move up', act('up')),
    ['waiting', 'paused'].includes(d.status) && button('Move down', act('down')),
    button('Details', () => detail(id)),
    button('Remove', () => confirm(`Remove “${d.name}” from the list? Downloaded files are kept.`) && run(() => api(`/downloads/${id}`, 'DELETE'))),
  ].filter(Boolean));
}
function renderList() {
  const list = $('#list');
  if (!list) return;
  const items = snap.items.filter((d) => filter === 'all' || d.status === filter);
  if (!items.length) { rows.clear(); list.replaceChildren(h('div', { className: 'empty' }, filter === 'all' ? 'The queue is empty. Add a link, magnet, torrent or metalink to start.' : `No ${filter} downloads.`)); return; }
  list.querySelector('.empty')?.remove();
  const seen = new Set();
  items.forEach((d, i) => {
    let r = rows.get(d.gid);
    if (!r) { r = makeRow(d); rows.set(d.gid, r); }
    seen.add(d.gid);
    const total = +d.totalLength, done = +d.completedLength, speed = +d.downloadSpeed;
    r.el.className = `row ${d.status}`;
    r.name.textContent = r.name.title = d.name;
    r.bar.value = total ? done / total : 0;
    r.meta.textContent = [d.status, total ? `${(done / total * 100).toFixed(1)}% of ${size(total)}` : size(done),
      d.status === 'active' && `↓ ${rate(speed)}`, +d.uploadSpeed > 0 && `↑ ${rate(d.uploadSpeed)}`,
      d.status === 'active' && speed && total && `${eta((total - done) / speed)} left`,
      d.status === 'active' && `${d.connections} connections`, d.errorMessage].filter(Boolean).join(',  ');
    if (r.status !== d.status) { r.status = d.status; fillButtons(r, d); }
    if (list.children[i] !== r.el) list.insertBefore(r.el, list.children[i] || null);
    draw(r.spark, sparks.get(d.gid) || []);
  });
  for (const [gid, r] of rows) if (!seen.has(gid)) { r.el.remove(); rows.delete(gid); }
}
function update() {
  if (!$('#list')) return;
  $('#sdown').textContent = rate(snap.stat?.downloadSpeed);
  $('#sup').textContent = rate(snap.stat?.uploadSpeed);
  $('#counts').textContent = `${snap.stat?.numActive || 0} active, ${snap.stat?.numWaiting || 0} queued or paused`;
  graph(); renderList();
}
function onSnapshot(s) {
  snap = s;
  $('#conn').textContent = s.connected ? 'aria2 connected' : 'aria2 offline';
  $('#conn').className = s.connected ? '' : 'bad';
  $('#conn').title = s.error || '';
  live.push({ down: +s.stat?.downloadSpeed || 0, up: +s.stat?.uploadSpeed || 0 }); live.shift();
  for (const d of s.items) {
    const a = sparks.get(d.gid) || Array.from({ length: 40 }, () => ({ down: 0, up: 0 }));
    a.push({ down: +d.downloadSpeed, up: +d.uploadSpeed }); a.shift(); sparks.set(d.gid, a);
  }
  update();
}

function openDialog(title, ...body) {
  dialog.replaceChildren(h('h2', {}, title), ...body, h('div', { className: 'bar' }, button('Close', () => dialog.close())));
  dialog.showModal();
}
async function detail(gid) {
  const d = await run(() => api(`/downloads/${gid}`));
  if (!d) return;
  openDialog('Download details',
    h('p', { className: 'meta' }, `GID ${d.gid} — ${d.status} — saved to ${d.dir}`),
    d.infoHash && h('p', { className: 'meta' }, `Info hash ${d.infoHash}, ${d.numSeeders || 0} seeders`),
    h('div', { className: 'scroll' }, h('table', {}, h('tr', {}, h('th', {}, 'File'), h('th', {}, 'Done')),
      d.files.slice(0, 500).map((f) => h('tr', {}, h('td', {}, f.path || f.uris[0]?.uri || ''), h('td', {}, `${size(f.completedLength)} / ${size(f.length)}`))))));
}
const lines = (s) => s.split('\n').map((x) => x.trim()).filter(Boolean);
function addDialog() {
  const uris = h('textarea', { placeholder: 'One link per line: http, https, ftp, sftp or magnet' });
  const file = h('input', { type: 'file', accept: '.torrent,.metalink,.meta4' });
  const dir = h('input', { placeholder: 'aria2 default' }), out = h('input', { placeholder: 'from link' }), limit = h('input', { placeholder: 'e.g. 500K, 2M' });
  const submit = async () => {
    const options = {};
    if (dir.value) options.dir = dir.value;
    if (out.value) options.out = out.value;
    if (limit.value) options['max-download-limit'] = limit.value;
    const body = { options }, f = file.files[0];
    if (f) {
      const b64 = await new Promise((ok, no) => { const r = new FileReader(); r.onload = () => ok(r.result.split(',')[1]); r.onerror = no; r.readAsDataURL(f); });
      body[f.name.endsWith('.torrent') ? 'torrent' : 'metalink'] = b64;
    } else body.uris = lines(uris.value);
    if (await run(() => api('/downloads', 'POST', body), 'Added to queue')) dialog.close();
  };
  openDialog('Add downloads', uris, h('label', {}, 'Or a torrent / metalink file', file), h('label', {}, 'Folder', dir), h('label', {}, 'File name', out), h('label', {}, 'Speed limit', limit),
    h('div', { className: 'bar' }, button('Add to queue', submit, 'primary')));
}

const table = (head, body, empty) => body.length ? h('div', { className: 'scroll' }, h('table', {}, h('tr', {}, head.map((t) => h('th', {}, t))), body)) : h('div', { className: 'empty' }, empty);

/* History */
async function historyView() {
  let page = 0, q = '';
  const out = h('div');
  const load = async () => {
    const list = await run(() => api(`/history?page=${page}&q=${encodeURIComponent(q)}`)) || [];
    out.replaceChildren(table(['Name', 'Status', 'Size', 'Finished', ''], list.map((d) => h('tr', {},
      h('td', { title: d.uris.join('\n') }, d.name, d.error && h('div', { className: 'bad' }, d.error)), h('td', {}, d.status), h('td', {}, size(d.total)), h('td', {}, when(d.finished_at)),
      h('td', {}, d.uris.length > 0 && button('Download again', () => run(() => api('/downloads', 'POST', { uris: [d.uris[0]], options: d.dir ? { dir: d.dir } : {} }), 'Added to queue'))))), 'No history here yet.'),
      h('div', { className: 'bar' }, page > 0 && button('Newer', () => { page--; load(); }), list.length === 50 && button('Older', () => { page++; load(); })));
  };
  main.replaceChildren(h('div', { className: 'bar' },
    h('input', { className: 'grow', type: 'search', placeholder: 'Search by name', oninput: (e) => { q = e.target.value; page = 0; load(); } }),
    button('Clear history', () => confirm('Delete all finished entries from history?') && run(() => api('/history', 'DELETE'), 'History cleared').then(load))), out);
  load();
}

/* Schedule */
async function scheduleView() {
  const name = h('input'), uris = h('textarea'), at = h('input', { type: 'datetime-local' });
  const repeat = h('select', {}, [['', 'Once'], [3600, 'Every hour'], [86400, 'Every day'], [604800, 'Every week']].map(([v, l]) => h('option', { value: v }, l)));
  const out = h('div');
  const load = async () => {
    const list = await run(() => api('/schedules')) || [];
    out.replaceChildren(table(['Name', 'Next run', 'Last run', ''], list.map((s) => h('tr', {},
      h('td', { title: s.uris.join('\n') }, s.name, s.last_error && h('div', { className: 'bad' }, s.last_error)),
      h('td', {}, s.enabled ? when(s.run_at) : 'done'), h('td', {}, when(s.last_run)),
      h('td', {}, button('Delete', () => run(() => api(`/schedules/${s.id}`, 'DELETE')).then(load))))), 'Nothing scheduled. Weekly bandwidth windows are under Settings.'));
  };
  const save = async () => {
    if (!at.value) return toast('Choose a start time', 'error');
    if (await run(() => api('/schedules', 'POST', { name: name.value, uris: lines(uris.value), run_at: new Date(at.value).toISOString(), repeat_secs: repeat.value ? +repeat.value : null }), 'Scheduled')) { uris.value = ''; load(); }
  };
  main.replaceChildren(h('fieldset', {}, h('legend', {}, 'Schedule a download'), h('label', {}, 'Name', name), h('label', {}, 'Start at', at), h('label', {}, 'Repeat', repeat),
    h('label', { className: 'wide' }, 'Links, one per line', uris), h('div', {}, button('Schedule', save, 'primary'))), out);
  load();
}

/* Settings */
async function settingsView() {
  const s = await run(() => api('/settings'));
  if (!s) return;
  const field = (obj, key, label, type = 'text') => {
    if (type === 'checkbox') return h('label', { className: 'check' }, h('input', { type, checked: obj[key], onchange: (e) => { obj[key] = e.target.checked; } }), label);
    return h('label', {}, label, h('input', { type, value: obj[key] ?? '', autocomplete: 'off', oninput: (e) => { obj[key] = type === 'number' ? +e.target.value : e.target.value; } }));
  };
  const group = (title, ...kids) => h('fieldset', {}, h('legend', {}, title), ...kids);
  const test = (ch) => h('div', {}, button('Send test', () => run(() => api(`/notifications/test/${ch}`, 'POST'), 'Test sent'))) ;
  const o = s.aria2_options;
  const options = h('textarea', { value: Object.entries(o).map(([k, v]) => `${k}=${v}`).join('\n') });
  const windows = h('div', { className: 'wide' });
  const days = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
  const drawWindows = () => windows.replaceChildren(...s.windows.map((w, i) => h('div', { className: 'bar' },
    field(w, 'name', 'Name'), field(w, 'start', 'From', 'time'), field(w, 'end', 'To', 'time'),
    h('label', {}, 'Action', h('select', { onchange: (e) => { w.action = e.target.value; } }, ['pause', 'limit'].map((a) => h('option', { selected: a === w.action }, a)))),
    field(w, 'limit', 'Limit (e.g. 500K)'),
    days.map((d, n) => h('label', { className: 'check' }, h('input', { type: 'checkbox', checked: w.days.includes(n), onchange: (e) => { w.days = e.target.checked ? [...w.days, n] : w.days.filter((x) => x !== n); } }), d)),
    button('Delete window', () => { s.windows.splice(i, 1); drawWindows(); }))));
  drawWindows();
  const save = async () => {
    s.aria2_options = Object.fromEntries(lines(options.value).filter((l) => l.includes('=')).map((l) => [l.slice(0, l.indexOf('=')).trim(), l.slice(l.indexOf('=') + 1).trim()]));
    savedAt = Date.now();
    const r = await run(() => api('/settings', 'PUT', s));
    if (r) toast(r.warning ? `Saved, but aria2 said: ${r.warning}` : 'Settings saved and applied', r.warning ? 'error' : '');
  };
  const pw = { current: '', new: '' }, log = h('div');
  run(() => api('/notifications')).then((list) => log.replaceChildren(table(['Time', 'Channel', 'Event', 'Result'], (list || []).map((n) => h('tr', {}, h('td', {}, when(n.at)), h('td', {}, n.channel), h('td', { title: n.message }, n.event), h('td', { className: n.ok ? '' : 'bad' }, n.ok ? 'sent' : n.error))), 'No notifications sent yet.')));
  main.replaceChildren(
    group('aria2 connection', field(s, 'rpc_url', 'RPC URL'), field(s, 'rpc_secret', 'RPC secret', 'password'),
      h('label', { className: 'wide' }, 'Global options, one key=value per line (max-concurrent-downloads sets the queue size)', options)),
    group('General', field(s, 'timezone', 'Timezone'), field(s, 'poll_ms', 'Refresh interval (ms)', 'number'), field(s, 'retention_days', 'Keep speed history (days)', 'number')),
    group('Weekly bandwidth windows', windows, h('div', {}, button('Add window', () => { s.windows.push({ name: 'Night', days: [0, 1, 2, 3, 4, 5, 6], start: '08:00', end: '17:00', action: 'limit', limit: '1M' }); drawWindows(); }))),
    group('Notify me when', Object.keys(s.events).map((k) => field(s.events, k, k.replace('_', ' '), 'checkbox'))),
    group('Growl (GNTP)', field(s.gntp, 'enabled', 'Enabled', 'checkbox'), field(s.gntp, 'host', 'Host'), field(s.gntp, 'port', 'Port', 'number'), field(s.gntp, 'password', 'Password', 'password'), test('gntp')),
    group('Telegram', field(s.telegram, 'enabled', 'Enabled', 'checkbox'), field(s.telegram, 'bot_token', 'Bot token', 'password'), field(s.telegram, 'chat_id', 'Chat ID'), test('telegram')),
    group('Email (Gmail: use an app password)', field(s.email, 'enabled', 'Enabled', 'checkbox'), field(s.email, 'host', 'SMTP host'), field(s.email, 'port', 'Port', 'number'), field(s.email, 'username', 'Username'), field(s.email, 'password', 'App password', 'password'), field(s.email, 'from', 'From'), field(s.email, 'to', 'To'), test('email')),
    group('Webhook', field(s.webhook, 'enabled', 'Enabled', 'checkbox'), field(s.webhook, 'url', 'URL', 'password'), test('webhook')),
    group('ntfy', field(s.ntfy, 'enabled', 'Enabled', 'checkbox'), field(s.ntfy, 'url', 'Topic URL'), field(s.ntfy, 'token', 'Token', 'password'), test('ntfy')),
    h('div', { className: 'bar' }, button('Save settings', save, 'primary'), h('span', { className: 'meta' }, 'Save before sending a test.')),
    group('Change password', field(pw, 'current', 'Current password', 'password'), field(pw, 'new', 'New password', 'password'),
      h('div', {}, button('Change password', async () => { if (await run(() => api('/password', 'POST', pw), 'Password changed, sign in again')) showLogin(); }))),
    h('h2', {}, 'Recent notifications'), log);
}

/* Session and routing */
const views = { downloads: downloadsView, history: historyView, schedule: scheduleView, settings: settingsView };
function route() {
  if (!source) return;
  view = views[location.hash.slice(1)] ? location.hash.slice(1) : 'downloads';
  document.querySelectorAll('nav a').forEach((a) => a.classList.toggle('on', a.hash === '#' + view));
  views[view]();
}
function connect() {
  source = new EventSource('/api/events');
  source.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.type === 'snapshot') onSnapshot(m);
    else if (m.type === 'toast') toast(`${m.event.replace('_', ' ')}: ${m.message}`, m.event);
    else if (view === 'settings' && Date.now() - savedAt > 5000) toast('Settings changed on the server. Reopen this page to see them.');
  };
  source.onerror = () => { $('#conn').textContent = 'reconnecting'; if (source?.readyState === EventSource.CLOSED) showLogin(); };
  $('#nav').hidden = $('#logout').hidden = false;
  route();
}
function showLogin() {
  source?.close(); source = null; dialog.close();
  $('#nav').hidden = $('#logout').hidden = true; $('#conn').textContent = '';
  const user = h('input', { autocomplete: 'username', required: true }), pass = h('input', { type: 'password', autocomplete: 'current-password', required: true });
  const error = h('p', { className: 'bad', role: 'alert' });
  main.replaceChildren(h('form', { className: 'login', onsubmit: async (e) => {
    e.preventDefault();
    try { await api('/login', 'POST', { username: user.value, password: pass.value }); connect(); } catch (x) { error.textContent = x.message; }
  } }, h('h2', {}, 'Sign in to AriaDeck'), h('label', {}, 'Username', user), h('label', {}, 'Password', pass), h('button', { className: 'primary' }, 'Sign in'), error));
}
const saved = localStorage.getItem('theme');
if (saved) document.documentElement.dataset.theme = saved;
$('#theme').onclick = () => {
  const dark = (document.documentElement.dataset.theme || (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light')) === 'dark';
  document.documentElement.dataset.theme = dark ? 'light' : 'dark';
  localStorage.setItem('theme', dark ? 'light' : 'dark'); graph();
};
$('#logout').onclick = () => run(() => api('/logout', 'POST')).then(showLogin);
addEventListener('hashchange', route);
addEventListener('resize', graph);
api('/settings').then(connect).catch(showLogin);
