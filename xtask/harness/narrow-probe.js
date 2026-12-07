// Narrow-width probe (card narrow-width-check). Injected into the framed page;
// measures the page and top bar at load and posts the measures to the parent.
(function () {
  'use strict';

  window.addEventListener('load', function () {
    window.setTimeout(function () {
      var result;
      try {
        var header = document.querySelector('header.wk-top');
        var topbar = header ? {
          scrollWidth: header.scrollWidth,
          clientWidth: header.clientWidth
        } : null;
        var nodes = document.querySelectorAll('header.wk-top button, header.wk-top a, header.wk-top label, header.wk-top input');
        var controls = [];
        for (var i = 0; i < nodes.length; i++) {
          var el = nodes[i];
          if (!el.getClientRects().length) {
            continue;
          }
          var rect = el.getBoundingClientRect();
          var name = el.id || el.getAttribute('aria-label');
          if (!name) {
            var text = (el.textContent || '').trim();
            if (text) {
              name = text.length > 40 ? text.slice(0, 40) : text;
            }
          }
          if (!name) {
            name = el.getAttribute('class') || '';
          }
          controls.push({
            name: name,
            tag: el.tagName.toLowerCase(),
            icon: el.classList.contains('icon') || el.classList.contains('wk-menu'),
            // a link around a chip has the design's 24px --target-min floor, every other control 32px.
            floor: (el.tagName === 'A' && !!el.querySelector('.chip')) ? 24 : 32,
            width: Math.round(rect.width * 100) / 100,
            height: Math.round(rect.height * 100) / 100
          });
        }
        result = {
          narrow: 1,
          innerWidth: window.innerWidth,
          clientWidth: document.documentElement.clientWidth,
          pageScrollWidth: document.documentElement.scrollWidth,
          topbar: topbar,
          controls: controls
        };
      } catch (e) {
        result = {
          narrow: 1,
          error: String(e)
        };
      }
      window.parent.postMessage(JSON.stringify(result), '*');
    }, 50);
  });
}());
