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
    el.title = state === 'out' ? 'Bei DriveReloaded anmelden, dann wird dein Fortschritt gespeichert.' :
      state === 'in' ? 'Fortschritt wird in deinem DriveReloaded-Profil gespeichert.' :
      'Kein DriveReloaded erreichbar. Fortschritt bleibt in diesem Browser.';
  }
  function ui() {
    var s = document.createElement('style');
    s.textContent = '.drbar{position:sticky;top:0;z-index:50;display:flex;justify-content:space-between;align-items:center;gap:12px;' +
      'padding:6px 16px;background:#fff;border-bottom:1px solid #d9dde3;font:500 13px/1.4 "IBM Plex Sans",system-ui,sans-serif}' +
      '.drbar a{color:#1f4e8c;text-decoration:none}.drbar a:hover{text-decoration:underline}' +
      '.drs{color:#5b6472}.drs.ok{color:#2e6b3f}.drs.warn{color:#8a5a00}.drs.warn a{color:inherit}' +
      '@media print{.drbar{display:none}}';
    document.head.appendChild(s);
    var bar = document.createElement('div'); bar.className = 'drbar';
    bar.innerHTML = '<a href="../index.html#plan">← Lernplaner</a><span class="drs">…</span>';
    document.body.insertBefore(bar, document.body.firstChild);
    el = bar.querySelector('.drs');
    el.addEventListener('click', function () { if (state === 'out') location.href = '/'; });
    badge('Prüfe Verbindung …');
    init();
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', ui); else ui();
  document.addEventListener('visibilitychange', function () { if (document.visibilityState === 'hidden' && meta().dirty) push(); });
})();
