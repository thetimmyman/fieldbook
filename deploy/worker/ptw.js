// Fieldbook optional private Data Broker proxy (zero employer or dataset coupling).
//
// Activates only when env.PTW_BROKER_URL and env.PTW_BROKER_TOKEN are configured.
// Proxies authenticated /api/ptw/* requests over Cloudflare Tunnel + Service Auth
// to the owner's private Data Broker with actor, role, and CSRF headers.

const ALLOWED_PTW_PATHS = [
  /^\/api\/ptw\/hub$/,
  /^\/api\/ptw\/competitors$/,
  /^\/api\/ptw\/competitors\/[A-Za-z0-9._-]+$/,
  /^\/api\/ptw\/price-ledger$/,
  /^\/api\/ptw\/opportunities$/,
  /^\/api\/ptw\/contracts$/,
  /^\/api\/ptw\/margins$/,
  /^\/api\/ptw\/facilities$/,
  /^\/api\/ptw\/contradictions$/,
  /^\/api\/ptw\/contradictions\/[A-Za-z0-9._-]+$/,
  /^\/api\/ptw\/calibration$/,
  /^\/api\/ptw\/calibration\/[A-Za-z0-9._-]+$/,
  /^\/api\/ptw\/sources\/[A-Za-z0-9._-]+$/,
  /^\/api\/ptw\/search$/,
  /^\/api\/ptw\/claims\/verify$/,
  /^\/api\/ptw\/notes$/,
  /^\/api\/ptw\/ask-context$/,
  /^\/api\/ptw\/export\/price-ledger\.csv$/,
  /^\/api\/ptw\/audit$/,
  /^\/api\/ptw\/analytics\/command$/,
  /^\/api\/ptw\/analytics\/price-curve$/,
  /^\/api\/ptw\/analytics\/compare$/,
  /^\/api\/ptw\/analytics\/landscape$/,
  /^\/api\/ptw\/bids$/,
  /^\/api\/ptw\/bids\/calibration-defaults$/,
  /^\/api\/ptw\/bids\/[A-Za-z0-9._-]+$/,
  /^\/api\/ptw\/ask-synthesize\/status$/,
  /^\/api\/ptw\/ask-synthesize$/,
  /^\/api\/ptw\/ingest\/status$/,
  /^\/api\/ptw\/ingest\/manual$/,
  /^\/api\/ptw\/ingest\/usaspending$/,
  /^\/api\/ptw\/ingest\/watchlist$/,
  /^\/api\/ptw\/ingest\/watchlist\/[A-Za-z0-9._-]+$/,
];

const MAX_PTW_BODY_BYTES = 64 * 1024;
const MAX_PTW_MANUAL_INGEST_BODY_BYTES = 512 * 1024;
const UPSTREAM_TIMEOUT_MS = 30_000;
const LONG_UPSTREAM_TIMEOUT_MS = 90_000;

export function maxBodyBytesForPath(pathname) {
  return pathname === "/api/ptw/ingest/manual"
    ? MAX_PTW_MANUAL_INGEST_BODY_BYTES
    : MAX_PTW_BODY_BYTES;
}

export function upstreamTimeoutMsForPath(pathname) {
  if (
    pathname === "/api/ptw/ask-synthesize" ||
    pathname === "/api/ptw/ingest/usaspending"
  ) {
    return LONG_UPSTREAM_TIMEOUT_MS;
  }
  return UPSTREAM_TIMEOUT_MS;
}

export function isPtwEnabled(env) {
  return Boolean(env && env.PTW_BROKER_URL && env.PTW_BROKER_TOKEN);
}

export function resolvePtwRole(actor, env) {
  const email = String(actor || "").trim().toLowerCase();
  if (!email) {
    return "reader";
  }
  const ownersRaw = String((env && env.PTW_OWNER_EMAILS) || "").trim();
  const leadsRaw = String((env && env.PTW_LEAD_EMAILS) || "").trim();
  if (!ownersRaw && !leadsRaw) {
    return "reader";
  }
  const owners = ownersRaw.split(",").map((s) => s.trim().toLowerCase()).filter(Boolean);
  if (owners.includes(email)) return "owner";
  const leads = leadsRaw.split(",").map((s) => s.trim().toLowerCase()).filter(Boolean);
  if (leads.includes(email)) return "lead";
  return "reader";
}

function isAllowedUpstreamContentType(ct) {
  const base = String(ct || "").split(";")[0].trim().toLowerCase();
  return base === "application/json" || base === "text/csv";
}

export function isAllowedPtwPath(pathname) {
  if (typeof pathname !== "string") return false;
  if (pathname.split("/").some((seg) => seg === "." || seg === "..")) {
    return false;
  }
  return ALLOWED_PTW_PATHS.some((re) => re.test(pathname));
}

export async function proxyPtwRequest(request, env, actor, securityHeaders, cspHeader, fetchImpl = fetch) {
  const errorJson = (status, message) =>
    new Response(JSON.stringify({ error: message }), {
      status,
      headers: {
        ...securityHeaders,
        "Content-Security-Policy": cspHeader,
        "Cache-Control": "private, no-store",
        "Content-Type": "application/json; charset=utf-8",
      },
    });

  if (!isPtwEnabled(env)) {
    return errorJson(404, "Private data broker is not configured");
  }

  const url = new URL(request.url);
  if (!isAllowedPtwPath(url.pathname)) {
    return errorJson(404, "Unknown private broker route");
  }

  const brokerPath = "/v1" + url.pathname.slice("/api".length);
  const baseUrl = String(env.PTW_BROKER_URL).replace(/\/+$/, "");
  const upstreamUrl = `${baseUrl}${brokerPath}${url.search}`;
  const role = resolvePtwRole(actor, env);

  const outHeaders = new Headers();
  outHeaders.set("Authorization", `Bearer ${env.PTW_BROKER_TOKEN}`);
  outHeaders.set("X-Fieldbook-Actor", actor);
  outHeaders.set("X-Fieldbook-Role", role);
  if (env.PTW_BROKER_CLIENT_ID && env.PTW_BROKER_CLIENT_SECRET) {
    outHeaders.set("CF-Access-Client-Id", env.PTW_BROKER_CLIENT_ID);
    outHeaders.set("CF-Access-Client-Secret", env.PTW_BROKER_CLIENT_SECRET);
  }
  const editHdr = request.headers.get("X-Fieldbook-Edit");
  if (editHdr) {
    outHeaders.set("X-Fieldbook-Edit", editHdr);
  }
  const ct = request.headers.get("Content-Type");
  if (ct) {
    outHeaders.set("Content-Type", ct);
  }

  const method = request.method.toUpperCase();
  const init = {
    method,
    headers: outHeaders,
    redirect: "manual",
  };
  const timeoutMs = upstreamTimeoutMsForPath(url.pathname);
  if (typeof AbortSignal !== "undefined" && typeof AbortSignal.timeout === "function") {
    init.signal = AbortSignal.timeout(timeoutMs);
  }
  if (method !== "GET" && method !== "HEAD") {
    const maxBodyBytes = maxBodyBytesForPath(url.pathname);
    const contentLength = request.headers.get("Content-Length");
    if (contentLength && Number(contentLength) > maxBodyBytes) {
      return errorJson(413, "Request body too large");
    }
    const bodyText = await request.text();
    if (new TextEncoder().encode(bodyText).length > maxBodyBytes) {
      return errorJson(413, "Request body too large");
    }
    if (bodyText.length > 0 || method !== "DELETE") {
      init.body = bodyText;
    }
  }

  let upstreamResp;
  try {
    upstreamResp = await fetchImpl(upstreamUrl, init);
  } catch {
    return errorJson(502, "Private data broker unavailable");
  }

  if (upstreamResp.status >= 300 && upstreamResp.status < 400) {
    return errorJson(502, "Private data broker returned unexpected redirect");
  }

  const upstreamCt = upstreamResp.headers.get("Content-Type") || "";
  if (upstreamCt && !isAllowedUpstreamContentType(upstreamCt)) {
    return errorJson(502, "Private data broker returned unexpected content type");
  }

  const respHeaders = new Headers(securityHeaders);
  respHeaders.set("Content-Security-Policy", cspHeader);
  respHeaders.set("Cache-Control", "private, no-store");
  respHeaders.set("Content-Type", upstreamCt || "application/json; charset=utf-8");
  const disp = upstreamResp.headers.get("Content-Disposition");
  if (disp) {
    respHeaders.set("Content-Disposition", disp);
  }

  return new Response(upstreamResp.body, {
    status: upstreamResp.status,
    headers: respHeaders,
  });
}

export function injectPtwAssets(html) {
  let out = html;
  if (!out.includes("/_ptw/ptw.css")) {
    out = out.replace("</head>", '<link rel="stylesheet" href="/_ptw/ptw.css">\n</head>');
  }
  if (!out.includes("/_ptw/ptw.js")) {
    out = out.replace("</body>", '<script src="/_ptw/ptw.js" defer></script>\n</body>');
  }
  return out;
}
