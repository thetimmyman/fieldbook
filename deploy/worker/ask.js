// Hosted Ask layer, ADR docs/decisions/0008-hosted-ask.md. Plain module, no dependency, no build step.
//
// Two jobs, both only while the Worker holds ASK_UPSTREAM, ASK_CLIENT_ID and ASK_CLIENT_SECRET:
//   1. POST /api/ask forwards a question to the answer service the owner runs on the home side.
//   2. Each HTML page gains the Ask panel's stylesheet and script, and its policy allows its own origin.
// With a secret missing every request goes to the static files untouched and POST /api/ask is 404.
//
// The script holds no absolute URL, host name or address: the one outbound call reads its target from
// the secret ASK_UPSTREAM. A test reads this file (xtask/tests/hosted_ask.rs).

// The nine response headers of deploy/_headers, one constant. The static files get them from _headers
// (the assets service attaches them, also to a response read back through env.ASSETS); a response this
// script makes itself does not get them, so it sets them from here. A test pins this list equal to
// deploy/_headers, line for line.
const HEADERS = [
  ["Content-Security-Policy", "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'none'"],
  ["Strict-Transport-Security", "max-age=31536000"],
  ["X-Robots-Tag", "noindex, nofollow"],
  ["Cache-Control", "private, no-cache"],
  ["X-Content-Type-Options", "nosniff"],
  ["Referrer-Policy", "no-referrer"],
  ["X-Frame-Options", "DENY"],
  ["Permissions-Policy", "camera=(), microphone=(), geolocation=(), payment=(), usb=(), serial=(), accelerometer=(), gyroscope=(), magnetometer=(), midi=(), display-capture=()"],
  ["Cross-Origin-Opener-Policy", "same-origin"],
];

const MAX_BODY_BYTES = 200000;
const MAX_REPLY_BYTES = 1000000;
const MAX_QUESTION = 2000;
const MAX_ANSWER = 8000;
const MAX_TURNS = 6;
const UPSTREAM_TIMEOUT_MS = 90000;
const UNAVAILABLE = '{"error":"Ask is not available right now."}';

function askEnabled(env) {
  return Boolean(env.ASK_UPSTREAM && env.ASK_CLIENT_ID && env.ASK_CLIENT_SECRET);
}

// The page policy with its own origin allowed to be called; the connect-src directive is the only change.
function askPolicy() {
  const csp = HEADERS.find(([name]) => name === "Content-Security-Policy")[1];
  return csp.replace("connect-src 'none'", "connect-src 'self'");
}

function reply(status, body, contentType, extra) {
  const headers = new Headers(HEADERS);
  headers.set("Content-Type", contentType);
  if (extra) {
    for (const [name, value] of Object.entries(extra)) headers.set(name, value);
  }
  return new Response(body, { status, headers });
}

function jsonReply(status, text, extra) {
  return reply(status, text, "application/json; charset=utf-8", extra);
}

function unavailable() {
  return jsonReply(503, UNAVAILABLE, { "Cache-Control": "no-store" });
}

function sameOrigin(request, url) {
  const origin = request.headers.get("Origin");
  if (origin === null) return true;
  try {
    return new URL(origin).host === url.host;
  } catch {
    return false;
  }
}

function clean(value, max) {
  return String(value ?? "").slice(0, max);
}

async function handleAsk(request, env, url) {
  if (request.method !== "POST") {
    return jsonReply(405, '{"error":"Use POST."}', { Allow: "POST" });
  }
  if (!sameOrigin(request, url)) {
    return jsonReply(403, '{"error":"Not allowed from here."}');
  }
  const declared = Number(request.headers.get("Content-Length") || 0);
  if (declared > MAX_BODY_BYTES) {
    return jsonReply(413, '{"error":"Too large."}');
  }
  const raw = await request.arrayBuffer();
  if (raw.byteLength > MAX_BODY_BYTES) {
    return jsonReply(413, '{"error":"Too large."}');
  }

  let question;
  let history;
  try {
    const payload = JSON.parse(new TextDecoder().decode(raw));
    question = clean(payload.question, MAX_QUESTION + 1).trim().slice(0, MAX_QUESTION);
    const turns = Array.isArray(payload.history) ? payload.history.slice(-MAX_TURNS) : [];
    history = turns.map((turn) => ({ q: clean(turn.q, MAX_QUESTION), a: clean(turn.a, MAX_ANSWER) }));
  } catch {
    return jsonReply(400, '{"error":"Bad request."}');
  }
  if (!question) {
    return jsonReply(400, '{"error":"Bad request."}');
  }

  // Nothing of the reader goes upstream: no cookie, no Access token, no address. Only the two service headers.
  let text;
  try {
    const upstream = await fetch(env.ASK_UPSTREAM, {
      method: "POST",
      redirect: "manual",
      headers: {
        "Content-Type": "application/json",
        "CF-Access-Client-Id": env.ASK_CLIENT_ID,
        "CF-Access-Client-Secret": env.ASK_CLIENT_SECRET,
      },
      body: JSON.stringify({ question, history }),
      signal: AbortSignal.timeout(UPSTREAM_TIMEOUT_MS),
    });
    if (upstream.status !== 200) return unavailable();
    text = await upstream.text();
    if (text.length > MAX_REPLY_BYTES) return unavailable();
    const parsed = JSON.parse(text);
    if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) return unavailable();
  } catch {
    return unavailable();
  }
  return jsonReply(200, text, { "Cache-Control": "no-store" });
}

// Adds the panel to a page and lets the page call its own origin. Everything else is as the assets sent it.
function withPanel(response) {
  const rewritten = new HTMLRewriter()
    .on("head", {
      element(head) {
        head.append('<link rel="stylesheet" href="/_ask/ask.css"><script src="/_ask/ask.js" defer></script>', { html: true });
      },
    })
    .on('meta[http-equiv="Content-Security-Policy"]', {
      element(meta) {
        const content = meta.getAttribute("content");
        if (content !== null) meta.setAttribute("content", content.replace("connect-src 'none'", "connect-src 'self'"));
      },
    })
    .transform(response);
  const out = new Response(rewritten.body, { status: rewritten.status, headers: rewritten.headers });
  out.headers.set("Content-Security-Policy", askPolicy());
  // The body is no longer the stored file, so its tag and length no longer describe it.
  out.headers.delete("ETag");
  out.headers.delete("Content-Length");
  return out;
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);

    if (!askEnabled(env)) {
      if (url.pathname === "/api/ask") {
        return reply(404, "Not found", "text/plain; charset=utf-8");
      }
      return env.ASSETS.fetch(request);
    }

    if (url.pathname === "/api/ask") {
      return handleAsk(request, env, url);
    }

    // A stored tag would let a browser keep a copy made while the layer was off.
    const headers = new Headers(request.headers);
    headers.delete("If-None-Match");
    headers.delete("If-Modified-Since");
    const response = await env.ASSETS.fetch(new Request(request, { headers }));
    const type = response.headers.get("Content-Type") || "";
    if (response.status === 200 && request.method === "GET" && type.startsWith("text/html")) {
      return withPanel(response);
    }
    return response;
  },
};
