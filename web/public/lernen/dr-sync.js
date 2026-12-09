/* Lernplaner DS26a – Fortschritt eines Lernhefts mit DriveReloaded synchronisieren.
   Einbinden im <head> jedes Lernhefts:
   <script src="../dr-sync.js" data-pfx="la1." data-heft="la"></script>
   Gespeichert wird pro Benutzer unter Lernplaner/hefte/<heft>.json in der eigenen Ablage.
   Ohne DriveReloaded (Vorschau, offline) läuft das Heft normal mit localStorage weiter. */
(function () {
  'use strict';
  var me = document.currentScript;
  var PFX = me.getAttribute('data-pfx');
  var HEFT = me.getAttribute('data-heft');
  var API = '/api';
  var DIR = 'Lernplaner', SUB = 'Lernplaner/hefte', FILE = SUB + '/' + HEFT + '.json';
  var META = 'lernplaner.sync.' + HEFT; /* {updated, rev} – lokale Buchhaltung */
  var setItem = Storage.prototype.setItem;
  var state = 'off', rev = null, timer = null, busy = false, again = false;

  function meta() { try { return JSON.parse(localStorage.getItem(META)) || {}; } catch (e) { return {}; } }
  function setMeta(m) { try { setItem.call(localStorage, META, JSON.stringify(m)); } catch (e) {} }
  function snapshot() {
    var d = {};
    for (var i = 0; i < localStorage.length; i++) {
      var k = localStorage.key(i);
      if (k && k.indexOf(PFX) === 0) d[k.slice(PFX.length)] = localStorage.getItem(k);
    }
    return d;
  }
  /* Stand vom Server, darüber die lokal noch nicht gesicherten Änderungen. */
  function merge(remoteData) {
    var d = Object.assign({}, remoteData || {}), loc = snapshot(), dk = meta().dk || [];
    for (var i = 0; i < dk.length; i++) if (dk[i] in loc) d[dk[i]] = loc[dk[i]];
    return d;
  }
  function apply(data) {
    for (var k in data) if (Object.prototype.hasOwnProperty.call(data, k)) setItem.call(localStorage, PFX + k, data[k]);
  }

  /* Jede Änderung des Hefts mitbekommen (sset schreibt über localStorage.setItem). */
  Storage.prototype.setItem = function (k, v) {
    setItem.call(this, k, v);
    if (this === localStorage && typeof k === 'string' && k.indexOf(PFX) === 0) {
      var m = meta(), sk = k.slice(PFX.length);
      m.updated = Date.now(); m.dirty = true; m.dk = m.dk || [];
      if (m.dk.indexOf(sk) < 0) m.dk.push(sk);
      setMeta(m);
      schedule();
    }
  };

  function schedule() { if (state !== 'in') return; clearTimeout(timer); timer = setTimeout(push, 1200); }

  function req(method, url, body, extra) {
    var o = { method: method, credentials: 'same-origin', headers: {} };
    if (body !== undefined) { o.body = body; o.headers['Content-Type'] = 'application/octet-stream'; }
    if (extra) for (var k in extra) o[k] = extra[k];
    return fetch(API + url, o);
  }
  function q(p) { return encodeURIComponent(p); }

  async function remote() {
    var r = await req('GET', '/files/meta?path=' + q(FILE));
    if (r.status === 404) return null;
    if (!r.ok) throw r.status;
    var m = await r.json();
    var c = await req('GET', '/files/content?path=' + q(FILE));
    if (!c.ok) throw c.status;
    return { rev: m.rev, doc: await c.json() };
  }
  async function ensureDirs() {
    for (var p of [DIR, SUB]) {
      var r = await req('POST', '/folders', JSON.stringify({ path: p }), { headers: { 'Content-Type': 'application/json' } });
      if (!r.ok && r.status !== 409) throw r.status;
    }
  }

  async function push() {
    if (state !== 'in') return;
    if (busy) { again = true; return; }
    busy = true; badge('Speichere …');
    try {
      var m = meta();
      var doc = { version: 1, heft: HEFT, updated: m.updated || Date.now(), data: snapshot() };
      var body = JSON.stringify(doc);
      var r = await req('PUT', '/files?path=' + q(FILE) + (rev ? '&if_match=' + q(rev) : ''), body);
      if (r.status === 404) { await ensureDirs(); r = await req('PUT', '/files?path=' + q(FILE), body); }
      if (r.status === 409 || r.status === 412) {
        /* Auf einem anderen Gerät wurde inzwischen gespeichert: zusammenführen, lokale Werte gewinnen. */
        var rem = await remote();
        if (rem) { rev = rem.rev; var merged = merge(rem.doc.data); apply(merged); doc.data = merged; }
        r = await req('PUT', '/files?path=' + q(FILE) + (rev ? '&if_match=' + q(rev) : ''), JSON.stringify(doc));
      }
      if (!r.ok) throw r.status;
      try { var e = await r.json(); if (e && e.rev) rev = e.rev; } catch (x) { rev = null; }
      if (!rev) { var mm = await req('GET', '/files/meta?path=' + q(FILE)); if (mm.ok) rev = (await mm.json()).rev; }
      m = meta(); m.rev = rev;
      if (m.updated === doc.updated) { m.dirty = false; m.dk = []; } /* sonst kam inzwischen etwas Neues dazu */
      setMeta(m);
      badge('Synchronisiert', 'ok');
    } catch (e) {
      if (e === 401) { state = 'out'; badge('Nicht angemeldet', 'warn'); }
      else badge('Sync-Fehler, lokal gespeichert', 'warn');
    } finally {
      busy = false;
      if (again) { again = false; schedule(); }
    }
  }

  async function init() {
    try {
      var h = await fetch(API + '/health', { credentials: 'same-origin' });
      if (!h.ok) throw 0;
    } catch (e) { state = 'off'; badge('Nur auf diesem Gerät'); return; }
    try {
      var rem = await remote();
      state = 'in';
      var m = meta();
      if (rem) {
        rev = rem.rev;
        var before = snapshot(), merged = merge(rem.doc.data), changed = false;
        for (var k in merged) if (before[k] !== merged[k]) changed = true;
        apply(merged);
        m = meta(); m.rev = rev; m.updated = Math.max(m.updated || 0, rem.doc.updated || 0); setMeta(m);
        if (changed && !sessionStorage.getItem(META)) {
          /* Heft neu zeichnen, damit es den Stand vom Server zeigt (einmal pro Sitzung). */
          sessionStorage.setItem(META, '1');
          if (m.dirty) await push();
          location.reload(); return;
        }
        sessionStorage.removeItem(META);
        var differs = false; for (var k2 in merged) if ((rem.doc.data || {})[k2] !== merged[k2]) differs = true;
        if (m.dirty || differs) { push(); return; }
      } else if (Object.keys(snapshot()).length) { push(); return; }
      badge('Synchronisiert', 'ok');
    } catch (e) {
      if (e === 401 || e === 403) { state = 'out'; badge('Nicht angemeldet', 'warn'); }
      else { state = 'off'; badge('Nur auf diesem Gerät'); }
    }
  }

  /* Rücklink und Statusanzeige */
  var el;
  function badge(t, cls) {
    if (!el) return;
    el.textContent = t;
    el.className = 'drs ' + (cls || '');
    if (state === 'out') el.href = '/'; else el.removeAttribute('href');
    el.title = state === 'out' ? 'Bei DriveReloaded anmelden, dann wird dein Fortschritt gespeichert.' :
      state === 'in' ? 'Fortschritt wird in deinem DriveReloaded-Profil gespeichert.' :
      'Kein DriveReloaded erreichbar. Fortschritt bleibt in diesem Browser.';
  }
  /* Aussehen wie DriveReloaded: gewählten Modus (Schlüssel wie web/index.html) und Farben vor dem ersten Zeichnen setzen.
     Überschreibt die Variablen der Hefte, Werte aus web/src/styles/tokens.css. :root:root gewinnt gegen das spätere <style> im Heft. */
  try { var th = localStorage.getItem('theme'); if (th === 'light' || th === 'dark') document.documentElement.dataset.theme = th; } catch (e) {}
  var css = document.createElement('style');
  css.textContent =
    ':root:root{color-scheme:light;' +
    '--paper:#fff;--ink:#1a1d21;--muted:#5b6470;--line:#e3e6ea;--line-strong:#9aa3ad;--card:#fff;--panel:#f6f7f9;--hover:#eef1f4;' +
    '--blue:#1d4ed8;--blue-soft:rgb(29 78 216 / 12%);--on-blue:#fff;' +
    '--red:#a4442e;--red-soft:#fbefec;--green:#2f6b4a;--green-soft:#edf5f0;--amber:#7a3e00;--amber-soft:#fde7c7;' +
    '--s-an:#1f3f73;--s-la:#4f4a86;--s-db:#2c6670;--s-pr:#8a5a2b;--s-ex:#3f6b45;--s-ds:#7a3d5c;' +
    '--fd:Inter,system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;--fb:var(--fd);--fh:var(--fd);--fc:ui-monospace,Menlo,Consolas,monospace}' +
    '@supports (color:light-dark(#000,#fff)){:root:root{color-scheme:light dark;' +
    '--paper:light-dark(#fff,#1b1d21);--ink:light-dark(#1a1d21,#e6e8eb);--muted:light-dark(#5b6470,#a3abb5);--line:light-dark(#e3e6ea,#33373d);--line-strong:light-dark(#9aa3ad,#6b737d);--card:light-dark(#fff,#1b1d21);--panel:light-dark(#f6f7f9,#131417);--hover:light-dark(#eef1f4,#2a2e33);' +
    '--blue:light-dark(#1d4ed8,#8ab4f8);--blue-soft:light-dark(rgb(29 78 216 / 12%),rgb(138 180 248 / 16%));--on-blue:light-dark(#fff,#0b1d3a);' +
    '--red:light-dark(#a4442e,#f2a08c);--red-soft:light-dark(#fbefec,#3a2420);--green:light-dark(#2f6b4a,#7fcf9b);--green-soft:light-dark(#edf5f0,#1d3226);--amber:light-dark(#7a3e00,#fbd9a8);--amber-soft:light-dark(#fde7c7,#4a3212);' +
    '--s-an:light-dark(#1f3f73,#8ab4f8);--s-la:light-dark(#4f4a86,#b4aef2);--s-db:light-dark(#2c6670,#6fc3cf);--s-pr:light-dark(#8a5a2b,#dba76f);--s-ex:light-dark(#3f6b45,#8ecb95);--s-ds:light-dark(#7a3d5c,#e09cbd)}' +
    ':root[data-theme="dark"]{color-scheme:dark}}' +
    ':root[data-theme="light"]{color-scheme:light}' +
    /* Feste Farben der Hefte, die im dunklen Modus nicht passen, und die Radien von DriveReloaded */
    ':root{scroll-padding-top:56px}:root body{padding-top:76px}' +
    ':root .btn.pri,:root .tag{color:var(--on-blue)}:root .task.done{border-color:var(--green)}' +
    ':root .sv-grid{stroke:var(--line)}:root .sv-rect{fill:var(--panel);stroke:var(--muted)}' +
    ':root .card{border-radius:12px}:root .btn{border-radius:8px}' +
    '.drbar{position:fixed;inset:0 0 auto;z-index:50;height:48px;display:flex;align-items:center;gap:8px;padding:0 16px;' +
    'background:var(--card);border-bottom:1px solid var(--line);font:500 14px/1.4 var(--fb)}' +
    '.drbar a{display:flex;align-items:center;gap:8px;color:var(--ink);text-decoration:none}' +
    '.drbar a:focus-visible{outline:2px solid var(--ink);outline-offset:2px}' +
    '.drbar .drback{height:36px;padding:0 14px 0 8px;border-radius:18px}.drbar .drback:hover{background:var(--hover)}' +
    '.drbar .drs{margin-left:auto;font-size:13px;color:var(--muted)}.drbar .drs[href]{text-decoration:underline}' +
    '.drs::before{content:"";width:8px;height:8px;border-radius:50%;background:var(--line-strong)}' +
    '.drs.ok::before{background:var(--green)}.drs.warn::before{background:var(--amber)}' +
    '@media print{:root:root,:root[data-theme]{color-scheme:light}.drbar{display:none}:root body{padding-top:0}}';
  document.head.appendChild(css);
  function ui() {
    var bar = document.createElement('div'); bar.className = 'drbar';
    bar.innerHTML = '<a href="/" aria-label="DriveReloaded" title="Zur Ablage"><svg width="28" height="28" viewBox="0 0 48 48" aria-hidden="true">' +
      '<rect width="48" height="48" rx="11" fill="#1d4ed8"/><path d="M16 21v14h6a11 11 0 0 0 0-22h-1.5" fill="none" stroke="#fff" stroke-width="4.5"/>' +
      '<path d="M20.5 7.8 13.75 13 20.5 18.2Z" fill="#fff"/></svg></a>' +
      '<a class="drback" href="../index.html#plan"><svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" ' +
      'stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m15 6-6 6 6 6"/></svg>Lernplaner</a><a class="drs">…</a>';
    document.body.insertBefore(bar, document.body.firstChild);
    el = bar.querySelector('.drs');
    badge('Prüfe Verbindung …');
    init();
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', ui); else ui();
  document.addEventListener('visibilitychange', function () { if (document.visibilityState === 'hidden' && meta().dirty) push(); });
})();
