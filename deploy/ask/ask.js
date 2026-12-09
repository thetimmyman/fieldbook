// Ask panel of the hosted Ask layer (ADR 0008). Talks only to this site's own /api/ask.
(function () {
  "use strict";
  var KEY = "fb-ask-thread", OPEN = "fb-ask-open";
  var thread = [];
  try { thread = JSON.parse(sessionStorage.getItem(KEY) || "[]"); } catch (e) { thread = []; }
  var busy = false;

  function esc(s) {
    return String(s).replace(/[&<>"]/g, function (c) {
      return { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c];
    });
  }
  // A link is shown only when it is a path of this site; anything else is dropped.
  function safeHref(h) {
    h = String(h || "");
    return /^[A-Za-z0-9._~\/#?=&%-]+$/.test(h) && !/^[A-Za-z][A-Za-z0-9+.-]*:/.test(h) && h.indexOf("//") !== 0 ? esc(h) : "";
  }
  var UNAVAILABLE = "Ask is not available right now.";
  function el(tag, cls, html) {
    var n = document.createElement(tag);
    if (cls) n.className = cls;
    if (html != null) n.innerHTML = html;
    return n;
  }

  function render(answer, blocks) {
    var order = [], byId = {}, missing = 0;
    blocks.forEach(function (b) { byId[b.id] = b; });
    var src = esc(answer).replace(/\[(@[^\]]+)\]/g, function (m, inner) {
      return inner.split(/[,;]\s*(?=@)/).map(function (x) { return "[" + x + "]"; }).join("");
    });
    var html = src.replace(/\s*\[@([A-Za-z0-9#._-]+)(?:,\s*([^\]]*))?\]/g, function (m, id) {
      var b = byId[id];
      if (!b) { missing++; return ""; }
      var n = order.indexOf(id);
      if (n < 0) { order.push(id); n = order.length - 1; }
      var tip = esc((b.fields.Title || id));
      var href = safeHref(b.href);
      return href
        ? '<a class="ask-cite" href="' + href + '" title="' + tip + '">' + (n + 1) + "</a>"
        : '<span class="ask-cite" title="' + tip + '">' + (n + 1) + "</span>";
    });
    html = html.replace(/\*\*(.+?)\*\*/g, "<b>$1</b>").replace(/`([^`]+)`/g, "<code>$1</code>");
    var out = [], list = null;
    html.split(/\n+/).forEach(function (line) {
      var h = line.match(/^\s*#{1,4}\s+(.*)/);
      var m = line.match(/^\s*(?:[-*]|\d+\.)\s+(.*)/);
      if (h) { list = null; out.push("<h4>" + h[1] + "</h4>"); }
      else if (m) { if (!list) { list = []; out.push(list); } list.push(m[1]); }
      else { list = null; if (line.trim()) out.push("<p>" + line.trim() + "</p>"); }
    });
    var body = out.map(function (x) {
      return Array.isArray(x) ? "<ul>" + x.map(function (i) { return "<li>" + i + "</li>"; }).join("") + "</ul>" : x;
    }).join("");
    var refs = "";
    if (order.length) {
      refs = '<details class="ask-refs"><summary>' + order.length + " source" + (order.length === 1 ? "" : "s") +
        "</summary><ol>" + order.map(function (id) {
          var b = byId[id], f = b.fields, quote = f.Quote || f.Text || "";
          var title = esc(f.Title || id), href = safeHref(b.href);
          return "<li>" + (href ? '<a href="' + href + '">' + title + "</a>" : title) +
            (quote ? "<blockquote>" + esc(quote) + "</blockquote>" : "") +
            (f.Source ? '<span class="ask-src">' + esc(f.Source) + "</span>" : "") + "</li>";
        }).join("") + "</ol></details>";
    }
    return body + refs;
  }

  // Panel
  var panel = el("aside", "ask-panel");
  panel.setAttribute("aria-label", "Ask the library");
  panel.hidden = true;
  panel.innerHTML =
    '<header class="ask-head"><b>Ask the library</b><span class="ask-grow"></span>' +
    '<button type="button" class="wk-btn ask-new" title="Start a new conversation">New</button>' +
    '<button type="button" class="wk-btn icon ask-close" aria-label="Close">✕</button></header>' +
    '<div class="ask-thread" aria-live="polite"></div>' +
    '<form class="ask-form"><textarea rows="2" placeholder="Ask a question in plain words" aria-label="Your question"></textarea>' +
    '<button class="wk-btn primary" type="submit">Ask</button></form>' +
    '<p class="ask-note">Public library only. Do not enter company information.</p>';
  var box = panel.querySelector(".ask-thread");
  var form = panel.querySelector(".ask-form");
  var input = form.querySelector("textarea");
  var send = form.querySelector("button");

  var STARTERS = [
    "When is certified cost or pricing data required, and what are the exceptions?",
    "What do the Cost Accounting Standards govern, and when do they apply?",
    "How does a provisional billing rate get set?",
    "How are final indirect cost rates settled?"
  ];

  function save() { try { sessionStorage.setItem(KEY, JSON.stringify(thread.slice(-12))); } catch (e) { /* full */ } }
  function draw() {
    box.innerHTML = "";
    if (!thread.length) {
      var intro = el("div", "ask-intro", "<p>Answers are written from this library's pages and cite them. Each number opens the passage it came from.</p>");
      var ul = el("ul", "ask-starters");
      STARTERS.forEach(function (s) {
        var li = el("li"), b = el("button", "wk-starter"); b.type = "button"; b.textContent = s;
        b.addEventListener("click", function () { ask(s); }); li.append(b); ul.append(li);
      });
      intro.append(ul); box.append(intro); return;
    }
    thread.forEach(function (t) {
      var turn = el("div", "ask-turn");
      turn.append(el("p", "ask-q", esc(t.q)));
      var a = el("div", "ask-a");
      if (t.error) a.innerHTML = '<p class="ask-err">' + esc(t.error) + "</p>";
      else if (t.a == null) a.innerHTML = '<p class="ask-wait"><span class="ask-dot"></span>Reading the library…</p>';
      else a.innerHTML = render(t.a, t.blocks || []);
      turn.append(a); box.append(turn);
    });
    box.scrollTop = box.scrollHeight;
  }
  function open(focus) {
    panel.hidden = false; document.documentElement.classList.add("ask-on");
    try { sessionStorage.setItem(OPEN, "1"); } catch (e) { /* ignore */ }
    draw(); if (focus !== false) input.focus();
  }
  function close() {
    panel.hidden = true; document.documentElement.classList.remove("ask-on");
    try { sessionStorage.removeItem(OPEN); } catch (e) { /* ignore */ }
  }
  function ask(q) {
    q = String(q || "").trim();
    if (!q || busy) return;
    open(false);
    var history = thread.filter(function (t) { return t.a; }).map(function (t) { return { q: t.q, a: t.a }; });
    var turn = { q: q, a: null };
    thread.push(turn); busy = true; send.disabled = true; input.value = ""; draw();
    fetch("/api/ask", { method: "POST", headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ question: q, history: history }) })
      .then(function (r) { if (!r.ok) throw new Error(UNAVAILABLE); return r.json(); })
      .then(function (d) {
        if (!d || typeof d.answer !== "string") throw new Error(UNAVAILABLE);
        turn.a = d.answer; turn.blocks = Array.isArray(d.blocks) ? d.blocks.filter(function (b) { return b && b.id && b.fields; }) : [];
      })
      .catch(function () { turn.error = UNAVAILABLE; })
      .then(function () { busy = false; send.disabled = false; save(); draw(); input.focus(); });
  }

  form.addEventListener("submit", function (e) { e.preventDefault(); ask(input.value); });
  input.addEventListener("keydown", function (e) {
    if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); ask(input.value); }
    if (e.key === "Escape") close();
  });
  panel.querySelector(".ask-close").addEventListener("click", close);
  panel.querySelector(".ask-new").addEventListener("click", function () { if (!busy) { thread = []; save(); draw(); input.focus(); } });

  function wire() {
    document.body.append(panel);
    // Top bar Ask button opens the panel on every page.
    document.querySelectorAll('.wk-top a.wk-btn.primary[href$="#ask"]').forEach(function (a) {
      a.addEventListener("click", function (e) { e.preventDefault(); if (panel.hidden) open(); else close(); });
    });
    // Home Ask box asks the model in place of running a search.
    var home = document.getElementById("ask");
    if (home && home.tagName === "FORM") {
      var note = home.querySelector(".wk-meta");
      if (note) note.textContent = "Answers are written from this library's pages and cite them.";
      var btn = home.querySelector('button[type="submit"]');
      if (btn) btn.textContent = "Ask";
      var ta = home.querySelector("textarea");
      home.addEventListener("submit", function (e) {
        e.preventDefault(); e.stopImmediatePropagation();
        if (ta) { ask(ta.value); ta.value = ""; }
      }, true);
      if (ta) ta.addEventListener("keydown", function (e) {
        if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); ask(ta.value); ta.value = ""; }
      });
      home.querySelectorAll("a.wk-starter").forEach(function (a) {
        a.addEventListener("click", function (e) { e.preventDefault(); e.stopImmediatePropagation(); ask(a.textContent); }, true);
      });
    }
    var wasOpen = false;
    try { wasOpen = sessionStorage.getItem(OPEN) === "1"; } catch (e) { /* ignore */ }
    if (wasOpen) open(false);
  }
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", wire); else wire();
})();
