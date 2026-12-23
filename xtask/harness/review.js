// The claim-review-script cases of the browser harness (revision 28). review.html loads app.css,
// strings.js and this script, deferred. Each case rebuilds a synthetic review page or review index
// fixture, injects a fixed Date clock, loads the site's app.js afresh and checks DOM state,
// focus retention, emitted verify commands, index selection and zero storage writes.
(function () {
  'use strict';

  var out = document.getElementById('harness-results');
  var summary = document.getElementById('harness-summary');
  var counts = { run: 0, failed: 0 };
  var RealDate = window.Date;
  var storageDescriptor = Object.getOwnPropertyDescriptor(window, 'localStorage');
  var runs = 0;

  var finished = false;
  var holdUntil = Date.now() + 30000;
  function hold() {
    if (finished || Date.now() > holdUntil) {
      return;
    }
    var s = document.createElement('script');
    s.onload = s.onerror = function () {
      s.remove();
      hold();
    };
    s.setAttribute('src', 'hold.js');
    document.body.appendChild(s);
  }

  function $(id) {
    return document.getElementById(id);
  }

  function report(id, problems) {
    var li = document.createElement('li');
    counts.run += 1;
    if (problems.length) {
      counts.failed += 1;
    }
    li.setAttribute('data-case', id);
    li.setAttribute('data-ok', problems.length ? 'false' : 'true');
    li.textContent = id + ' (' + id.replace(/_/g, ' ') + ')' +
      (problems.length ? ': ' + problems.join('; ') : ': ok');
    out.appendChild(li);
  }

  function restore() {
    window.Date = RealDate;
    Object.defineProperty(window, 'localStorage', storageDescriptor);
  }

  function clockAt(y, m, d) {
    var now = new RealDate(y, m - 1, d, 12).getTime();
    function FakeDate() {
      var args = [].slice.call(arguments);
      return args.length
        ? new (Function.prototype.bind.apply(RealDate, [null].concat(args)))()
        : new RealDate(now);
    }
    FakeDate.prototype = RealDate.prototype;
    FakeDate.parse = RealDate.parse;
    FakeDate.UTC = RealDate.UTC;
    FakeDate.now = function () { return now; };
    window.Date = FakeDate;
  }

  function callMarkup(id, def) {
    var sup = def === 'supported' ? 'true' : 'false';
    var leave = def === 'supported' ? 'false' : 'true';
    return '<div class="rv-claim"><div class="seg rv-call" role="group" aria-label="Your call on ' +
      id + '" data-rv-claim="' + id + '" data-rv-default="' + def + '" hidden>' +
      '<button type="button" data-rv-choice="supported" aria-pressed="' + sup + '">Supported</button>' +
      '<button type="button" data-rv-choice="leave" aria-pressed="' + leave + '">Leave unchecked</button>' +
      '<button type="button" data-rv-choice="contradicted" aria-pressed="false">Contradicted</button>' +
      '</div></div>';
  }

  var COPY_SVG = '<svg class="ic" viewBox="0 0 16 16" aria-hidden="true">' +
    '<rect x="5.5" y="5.5" width="8" height="8" rx="1"/>' +
    '<path d="M10.5 5.5V3.5a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2"/></svg>';

  function pageFixture() {
    return '<div class="review-view page-w">' +
      callMarkup('CL-0001', 'supported') +
      callMarkup('CL-0002', 'supported') +
      callMarkup('CL-0003', 'leave') +
      '<div class="rv-bar" data-rv-bar="p-demo" role="region" aria-label="Record this review">' +
      '<b>Record this review.</b> <span class="muted" data-rv-status>3 unchecked.</span>' +
      '<div class="rv-cmds" data-rv-cmds><span class="cmd" role="group">' +
      '<span class="cmd-tag">At home</span><code>fieldbook verify --page p-demo --on YYYY-MM-DD</code>' +
      '<button type="button" class="btn ghost sm" data-copy-chip="command">' + COPY_SVG + 'Copy</button>' +
      '</span></div></div></div>';
  }

  function indexFixture(allDone) {
    var openRows = allDone ? '' :
      '<tr><td class="rv-pick-col" hidden><input type="checkbox" class="rv-pick" data-rv-pick="p-alpha" aria-label="Select Alpha"></td><td><a href="r/p-alpha.html">Alpha</a></td></tr>' +
      '<tr><td class="rv-pick-col" hidden><input type="checkbox" class="rv-pick" data-rv-pick="p-beta" aria-label="Select Beta"></td><td><a href="r/p-beta.html">Beta</a></td></tr>';
    return '<div class="review-view page-w"><section class="panel"><div class="table-wrap">' +
      '<table class="reg-table"><thead><tr>' +
      '<th scope="col" class="rv-pick-col" hidden><span class="sr-only">Select</span></th>' +
      '<th scope="col">Page</th></tr></thead><tbody>' + openRows +
      '<tr><td class="rv-pick-col" hidden>✓</td><td><a href="r/p-done.html">Done</a> <span class="rv-done-inline">✓</span></td></tr>' +
      '</tbody></table></div>' +
      '<div class="rv-bar" data-rv-index-bar role="region" aria-label="Record the selected pages" hidden>' +
      '<b data-rv-head>Record whole pages.</b> <span class="muted">Selecting a page records every unchecked claim on it as supported.</span>' +
      '<span data-rv-copy-icon hidden>' + COPY_SVG + '</span>' +
      '<div class="rv-cmds" data-rv-cmds></div></div></section></div>';
  }

  function cmdsOf(root) {
    return Array.prototype.map.call(root.querySelectorAll('.rv-bar .cmd code'), function (c) {
      return c.textContent;
    });
  }

  function pressCall(claimId, choice) {
    var btn = document.querySelector('[data-rv-claim="' + claimId + '"] [data-rv-choice="' + choice + '"]');
    btn.focus();
    btn.click();
    return btn;
  }

  async function runApp(html, throwsStorage) {
    $('stage').innerHTML = html;
    restore();
    if (throwsStorage) {
      Object.defineProperty(window, 'localStorage', {
        configurable: true,
        get: function () { throw new Error('storage blocked by the harness'); }
      });
    }
    clockAt(2026, 4, 5);
    await new Promise(function (resolve, reject) {
      var s = document.createElement('script');
      runs += 1;
      s.src = 'assets/app.js?run=' + runs;
      s.onload = function () { s.remove(); resolve(); };
      s.onerror = function () { s.remove(); reject(new Error('failed to load app.js')); };
      document.head.appendChild(s);
    });
  }

  async function guarded(id, fn) {
    var problems = [];
    var check = function (ok, what) {
      if (!ok) {
        problems.push(what);
      }
    };
    try {
      await fn(check);
    } catch (e) {
      problems.push('threw ' + e);
    } finally {
      restore();
    }
    report(id, problems);
  }

  async function main() {
    hold();

    await guarded('no_js_hides_calls_and_index_selection_and_keeps_static_command', async function (check) {
      $('stage').innerHTML = pageFixture();
      var calls = document.querySelectorAll('.rv-call');
      check(calls.length === 3, 'three call groups in markup');
      Array.prototype.forEach.call(calls, function (el) {
        check(el.hidden === true, 'call group starts hidden');
        check(getComputedStyle(el).display === 'none', 'call group is not displayed without script');
      });
      check(
        cmdsOf($('stage')).join('|') === 'fieldbook verify --page p-demo --on YYYY-MM-DD',
        'static YYYY-MM-DD command stays intact'
      );

      $('stage').innerHTML = indexFixture();
      var cols = document.querySelectorAll('.rv-pick-col');
      check(cols.length === 4, 'pick column cells present');
      Array.prototype.forEach.call(cols, function (el) {
        check(getComputedStyle(el).display === 'none', 'pick column hidden without script');
      });
      check(
        getComputedStyle(document.querySelector('[data-rv-index-bar]')).display === 'none',
        'index bar hidden without script'
      );
    });

    await guarded('quote_found_defaults_to_supported_and_stamps_local_date', async function (check) {
      await runApp(pageFixture(), false);
      var calls = document.querySelectorAll('.rv-call');
      Array.prototype.forEach.call(calls, function (el) {
        check(el.hidden === false, 'call group revealed by script');
      });
      check(
        document.querySelector('[data-rv-claim="CL-0001"] [data-rv-choice="supported"]').getAttribute('aria-pressed') === 'true',
        'CL-0001 defaults to Supported'
      );
      check(
        document.querySelector('[data-rv-claim="CL-0003"] [data-rv-choice="leave"]').getAttribute('aria-pressed') === 'true',
        'CL-0003 defaults to Leave unchecked'
      );
      check(
        cmdsOf($('stage')).join('|') === 'fieldbook verify --page p-demo --except CL-0003 --on 2026-04-05',
        'initial command uses --except with local date, got ' + cmdsOf($('stage')).join('|')
      );
      check(
        Boolean(document.querySelector('.rv-bar .cmd [data-copy-chip] svg.ic')),
        'generated page chip preserves copy icon'
      );
    });

    await guarded('all_supported_emits_whole_page_command', async function (check) {
      await runApp(pageFixture(), false);
      var btn = pressCall('CL-0003', 'supported');
      check(document.activeElement === btn, 'focus stays on pressed Supported button');
      check(
        cmdsOf($('stage')).join('|') === 'fieldbook verify --page p-demo --on 2026-04-05',
        'all supported emits --page without --except, got ' + cmdsOf($('stage')).join('|')
      );
      check(
        document.querySelector('[data-rv-status]').textContent.indexOf('3 supported · 0 contradicted · 0 left unchecked.') === 0,
        'status counts updated'
      );
    });

    await guarded('few_supported_emits_explicit_id_list', async function (check) {
      await runApp(pageFixture(), false);
      pressCall('CL-0002', 'leave');
      check(
        cmdsOf($('stage')).join('|') === 'fieldbook verify CL-0001 --on 2026-04-05',
        '1 of 3 supported emits explicit id list, got ' + cmdsOf($('stage')).join('|')
      );
    });

    await guarded('contradicted_claim_emits_contradicted_chip_and_keeps_focus', async function (check) {
      await runApp(pageFixture(), false);
      pressCall('CL-0003', 'supported');
      var btn = pressCall('CL-0002', 'contradicted');
      check(document.activeElement === btn, 'focus stays on pressed Contradicted button');
      check(btn.getAttribute('aria-pressed') === 'true', 'Contradicted marked pressed');
      check(
        document.querySelector('[data-rv-claim="CL-0002"] [data-rv-choice="supported"]').getAttribute('aria-pressed') === 'false',
        'previous choice cleared'
      );
      var cmds = cmdsOf($('stage'));
      check(cmds.length === 2, 'two command chips emitted, got ' + cmds.length);
      check(
        cmds[0] === 'fieldbook verify --page p-demo --except CL-0002 --on 2026-04-05',
        'supported chip excludes contradicted claim, got ' + cmds[0]
      );
      check(
        cmds[1] === 'fieldbook verify CL-0002 --contradicted --on 2026-04-05',
        'contradicted chip matches CLI syntax, got ' + cmds[1]
      );
    });

    await guarded('all_left_unchecked_shows_nothing_to_record', async function (check) {
      await runApp(pageFixture(), false);
      pressCall('CL-0001', 'leave');
      pressCall('CL-0002', 'leave');
      check(cmdsOf($('stage')).length === 0, 'no command chips when all left unchecked');
      check(
        document.querySelector('[data-rv-cmds]').textContent.indexOf('Nothing to record') >= 0,
        'shows Nothing to record note'
      );
    });

    await guarded('index_page_selection_builds_multi_page_command', async function (check) {
      await runApp(indexFixture(), false);
      var bar = document.querySelector('[data-rv-index-bar]');
      check(bar.hidden === false, 'index bar revealed by script');
      check(document.querySelector('.rv-done-inline').hidden === true, 'inline done mark hidden when pick column shown');
      check(cmdsOf($('stage')).length === 0, 'no chip before any page ticked');

      var a = document.querySelector('[data-rv-pick="p-alpha"]');
      var b = document.querySelector('[data-rv-pick="p-beta"]');
      a.checked = true;
      a.dispatchEvent(new Event('change', { bubbles: true }));
      check(document.querySelector('[data-rv-head]').textContent === '1 page selected.', 'singular count');
      check(
        cmdsOf($('stage')).join('|') === 'fieldbook verify --page p-alpha --on 2026-04-05',
        'single selected page command'
      );
      check(
        Boolean(document.querySelector('.rv-bar .cmd [data-copy-chip] svg.ic')),
        'generated index chip preserves copy icon'
      );

      b.checked = true;
      b.dispatchEvent(new Event('change', { bubbles: true }));
      check(document.querySelector('[data-rv-head]').textContent === '2 pages selected.', 'plural count');
      check(
        cmdsOf($('stage')).join('|') === 'fieldbook verify --page p-alpha --page p-beta --on 2026-04-05',
        'multi-page command'
      );

      a.checked = false;
      b.checked = false;
      b.dispatchEvent(new Event('change', { bubbles: true }));
      check(document.querySelector('[data-rv-head]').textContent === 'Record whole pages.', 'empty heading restored');
      check(cmdsOf($('stage')).length === 0, 'command removed when cleared');

      await runApp(indexFixture(true), false);
      check(document.querySelector('[data-rv-index-bar]').hidden === true, 'all-checked index keeps bar hidden');
      check(document.querySelector('.rv-pick-col').hidden === true, 'all-checked index keeps pick column hidden');
      check(document.querySelector('.rv-done-inline').hidden === false, 'all-checked index keeps inline done mark visible');
    });

    await guarded('review_writes_no_local_storage_and_survives_throwing_storage', async function (check) {
      await runApp(pageFixture(), true);
      var btn = pressCall('CL-0001', 'contradicted');
      check(document.activeElement === btn, 'focus preserved under throwing storage');
      var cmds = cmdsOf($('stage'));
      check(
        cmds.join('|') === 'fieldbook verify CL-0002 --on 2026-04-05|fieldbook verify CL-0001 --contradicted --on 2026-04-05',
        'commands work with throwing storage, got ' + cmds.join('|')
      );
    });

    summary.setAttribute('data-run', String(counts.run));
    summary.setAttribute('data-failed', String(counts.failed));
    summary.setAttribute('data-done', 'true');
    summary.textContent = counts.run + ' cases, ' + counts.failed + ' failed';
    finished = true;
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', main);
  } else {
    main();
  }
})();
