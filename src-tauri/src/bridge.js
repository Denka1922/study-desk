// Runs in the page before the page's own scripts. It gives the page the same small object the Electron version did,
// window.studyDesk, so app/index.html does not change. A feature that is not listed here is simply not offered by the
// page (it looks for each one), so only what has been ported to Rust is exposed.
(function () {
  'use strict';
  if (window.studyDesk) return;
  var T = window.__TAURI_INTERNALS__;
  if (!T || typeof T.invoke !== 'function') return;

  var SETTINGS_FAILED = 'Settings could not read that.';
  function settingsCall(name, arg) {
    return T.invoke('settings_call', { name: name, arg: arg === undefined ? null : arg }).then(null, function (e) {
      return Promise.reject({ kind: 'bad', message: e && typeof e.message === 'string' ? e.message : SETTINGS_FAILED });
    });
  }

  var settings = {
    version: 1,
    storage: function () { return settingsCall('storage:usage'); },
    removeStorage: function (a) { return settingsCall('storage:remove', a); },
    meters: function () { return settingsCall('meters:read'); },
    filesInfo: function () { return settingsCall('files:info'); },
    openFolder: function (a) { return settingsCall('files:open', a); }
  };
  // Sync with the phone. The page keeps the data and does the merging; this side only carries sealed messages (see SYNC.md).
  var SYNC_FAILED = 'Sync did not work.';
  function syncCall(name, arg) {
    return T.invoke('sync_call', { name: name, arg: arg === undefined ? null : arg }).then(null, function (e) {
      return Promise.reject({ message: e && typeof e.message === 'string' ? e.message : SYNC_FAILED });
    });
  }
  // Listens to an event from the Rust side. Returns a function that stops listening (usable at once, even before the listener is ready).
  function onEvent(name, cb) {
    var events = window.__TAURI__ && window.__TAURI__.event;
    if (!events) return function () {};
    var stop = null, stopped = false;
    events.listen(name, function (e) { cb(e.payload); }).then(function (un) { if (stopped) un(); else stop = un; }, function () {});
    return function () { stopped = true; if (stop) { stop(); stop = null; } };
  }
  var sync = {
    version: 1,
    start: function (a) { return syncCall('start', a); },
    stop: function () { return syncCall('stop'); },
    forget: function () { return syncCall('forget'); },
    publish: function (a) { return syncCall('publish', a); },
    status: function () { return syncCall('status'); },
    // cb(msg) must return a promise of {rev, doc}; the answer is sent back to the program.
    onRequest: function (cb) {
      if (typeof cb !== 'function') throw new TypeError('onRequest needs a function');
      return onEvent('study-desk:sync:request', function (p) {
        if (!p || !Number.isInteger(p.id)) return;
        Promise.resolve().then(function () { return cb(p.msg); }).then(
          function (v) { return syncCall('reply', { id: p.id, ok: true, value: v }).then(null, function () {}); },
          function () { return syncCall('reply', { id: p.id, ok: false }).then(null, function () {}); });
      });
    },
    onStatus: function (cb) {
      if (typeof cb !== 'function') throw new TypeError('onStatus needs a function');
      return onEvent('study-desk:sync:status:event', cb);
    }
  };

  // The AI Tutor. Errors reach the page as {kind, message, suggestion?}, never as anything else.
  var AI_FAILED = 'Something went wrong with the AI.';
  function aiCall(name, arg) {
    return T.invoke('ai_call', { name: name, arg: arg === undefined ? null : arg }).then(null, function (e) {
      var out = { kind: e && typeof e.kind === 'string' ? e.kind : 'bad', message: e && typeof e.message === 'string' ? e.message : AI_FAILED };
      if (e && e.suggestion && typeof e.suggestion === 'object') out.suggestion = e.suggestion;
      return Promise.reject(out);
    });
  }
  var ai = {
    version: 1,
    getHardware: function () { return aiCall('getHardware'); },
    recommend: function (a) { return aiCall('recommend', a); },
    local: {
      status: function () { return aiCall('local:status'); },
      install: function (a) { return aiCall('local:install', a); },
      cancel: function () { return aiCall('local:cancel'); },
      remove: function (a) { return aiCall('local:remove', a); },
      removeAll: function () { return aiCall('local:removeAll'); },
      start: function (a) { return aiCall('local:start', a); },
      stop: function () { return aiCall('local:stop'); },
      onProgress: function (cb) {
        if (typeof cb !== 'function') throw new TypeError('onProgress needs a function');
        return onEvent('study-desk:ai:progress', cb);
      }
    },
    cli: { detect: function () { return aiCall('cli:detect'); } },
    chat: function (a) { return aiCall('chat', a); },
    cancelChat: function () { return aiCall('cancelChat'); }
  };
  // Voice: spoken lessons and speech input. Errors are {kind, message}. The sound travels as raw bytes.
  var VOICE_FAILED = 'The voice did not work. Try again.';
  function voiceFail(e) {
    return Promise.reject({ kind: e && typeof e.kind === 'string' ? e.kind : 'bad', message: e && typeof e.message === 'string' ? e.message : VOICE_FAILED });
  }
  function voiceCall(name, arg) {
    return T.invoke('voice_call', { name: name, arg: arg === undefined ? null : arg }).then(null, voiceFail);
  }
  var voice = {
    version: 1,
    status: function () { return voiceCall('status'); },
    refreshStudio: function () { return voiceCall('refreshStudio'); },
    install: function (a) { return voiceCall('install', a); },
    cancel: function () { return voiceCall('cancel'); },
    remove: function (a) { return voiceCall('remove', a); },
    removeAll: function () { return voiceCall('removeAll'); },
    // the answer is [1 byte: from the cache?][WAV file]; the page gets {wav, cached} like before
    speak: function (a) {
      return T.invoke('voice_speak', { arg: a === undefined ? null : a }).then(function (buf) {
        var all = buf instanceof ArrayBuffer ? buf : (buf && buf.buffer instanceof ArrayBuffer ? buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength) : null);
        if (!all || all.byteLength < 2) return Promise.reject({ kind: 'engine', message: 'The voice sent no sound.' });
        return { wav: all.slice(1), cached: new Uint8Array(all, 0, 1)[0] === 1 };
      }, voiceFail);
    },
    cancelSpeak: function () { return voiceCall('cancelSpeak'); },
    listenInstall: function (a) { return voiceCall('listenInstall', a); },
    listenRemove: function (a) { return voiceCall('listenRemove', a); },
    // the recording goes as the raw bytes of the Float32Array; the model and language travel as headers
    hear: function (a) {
      if (!a || typeof a.packId !== 'string' || typeof a.lang !== 'string' || !(a.samples instanceof Float32Array)) {
        return Promise.reject({ kind: 'bad', message: 'The request was not valid.' });
      }
      var bytes = new Uint8Array(a.samples.buffer, a.samples.byteOffset, a.samples.byteLength);
      return T.invoke('voice_hear', bytes, { headers: { 'x-pack-id': a.packId, 'x-lang': a.lang } }).then(null, voiceFail);
    },
    cancelHear: function () { return voiceCall('cancelHear'); },
    onProgress: function (cb) {
      if (typeof cb !== 'function') throw new TypeError('onProgress needs a function');
      return onEvent('study-desk:voice:progress', cb);
    }
  };

  // Update check: asks GitHub (from Rust, the page's own rules block it) for a newer release. Never rejects.
  var updates = {
    version: 1,
    check: function () {
      return T.invoke('update_check').then(function (r) {
        return r && r.available === true && typeof r.latest === 'string' && typeof r.url === 'string'
          ? { available: true, current: String(r.current || ''), latest: r.latest, url: r.url, notes: typeof r.notes === 'string' ? r.notes : '' }
          : { available: false };
      }, function () { return { available: false }; });
    }
  };

  ai.local = Object.freeze(ai.local); ai.cli = Object.freeze(ai.cli);

  Object.defineProperty(window, 'studyDesk', { value: Object.freeze({ ai: Object.freeze(ai), settings: Object.freeze(settings), sync: Object.freeze(sync), voice: Object.freeze(voice), updates: Object.freeze(updates) }), enumerable: true });

  // Links to other sites open in the user's browser (the Shortcuts screen). The Rust side checks every address again.
  function openOutside(url) { T.invoke('open_external', { url: String(url) }).then(null, function () {}); }
  document.addEventListener('click', function (ev) {
    var el = ev.target && ev.target.closest ? ev.target.closest('a[href]') : null;
    if (!el || ev.defaultPrevented) return;
    var href = el.href;
    if (typeof href === 'string' && /^https:/i.test(href)) { ev.preventDefault(); openOutside(href); }
  }, true);
  window.open = function (url) {
    if (typeof url === 'string' && /^https:/i.test(url)) openOutside(url);
    return null;
  };
})();
