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
  Object.defineProperty(window, 'studyDesk', { value: Object.freeze({ settings: Object.freeze(settings) }), enumerable: true });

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
