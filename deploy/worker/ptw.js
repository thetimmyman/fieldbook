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
  /^\/api\/ptw\/facilities$/,
  /^\/api\/ptw\/contradictions$/,
  /^\/api\/ptw\/calibration$/,
  /^\/api\/ptw\/calibration\/[A-Za-z0-9._-]+$/,
  /^\/api\/ptw\/sources\/[A-Za-z0-9._-]+$/,
  /^\/api\/ptw\/search$/,
  /^\/api\/ptw\/claims\/verify$/,
  /^\/api\/ptw\/notes$/,
  /^\/api\/ptw\/ask-context$/,
  /^\/api\/ptw\/export\/price-ledger\.csv$/,
  /^\/api\/ptw\/audit$/,
];

export function isPtwEnabled(env) {
  return Boolean(env && env.PTW_BROKER_URL && env.PTW_BROKER_TOKEN);
}

export function resolvePtwRole(actor, env) {
  const email = String(actor || "").trim().toLowerCase();
  const ownersRaw = String((env && env.PTW_OWNER_EMAILS) || "").trim();
  const leadsRaw = String((env && env.PTW_LEAD_EMAILS) || "").trim();
  if (!ownersRaw && !leadsRaw) {
    return "owner";
  }
  const owners = ownersRaw.split(",").map((s) => s.trim().toLowerCase()).filter(Boolean);
  if (owners.includes(email)) return "owner";
  const leads = leadsRaw.split(",").map((s) => s.trim().toLowerCase()).filter(Boolean);
  if (leads.includes(email)) return "lead";
  return "reader";
}

export function isAllowedPtwPath(pathname) {
  return ALLOWED_PTW_PATHS.some((re) => re.test(pathname));
}

export async function proxyPtwRequest(request, env, actor, securityHeaders, cspHeader, fetchImpl = fetch) {
  if (!isPtwEnabled(env)) {
    return new Response(JSON.stringify({ error: "Private data broker is not configured" }), {
      status: 404,
      headers: {
        ...securityHeaders,
        "Content-Security-Policy": cspHeader,
        "Cache-Control": "private, no-store",
        "Content-Type": "application/json; charset=utf-8",
      },
    });
  }

  const url = new URL(request.url);
  if (!isAllowedPtwPath(url.pathname)) {
    return new Response(JSON.stringify({ error: "Unknown private broker route" }), {
      status: 404,
      headers: {
        ...securityHeaders,
        "Content-Security-Policy": cspHeader,
        "Cache-Control": "private, no-store",
        "Content-Type": "application/json; charset=utf-8",
      },
    });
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
  const init = { method, headers: outHeaders };
  if (method !== "GET" && method !== "HEAD") {
    init.body = await request.text();
  }

  let upstreamResp;
  try {
    upstreamResp = await fetchImpl(upstreamUrl, init);
  } catch {
    return new Response(JSON.stringify({ error: "Private data broker unavailable" }), {
      status: 502,
      headers: {
        ...securityHeaders,
        "Content-Security-Policy": cspHeader,
        "Cache-Control": "private, no-store",
        "Content-Type": "application/json; charset=utf-8",
      },
    });
  }

  const respHeaders = new Headers(securityHeaders);
  respHeaders.set("Content-Security-Policy", cspHeader);
  respHeaders.set("Cache-Control", "private, no-store");
  const upstreamCt = upstreamResp.headers.get("Content-Type") || "application/json; charset=utf-8";
  respHeaders.set("Content-Type", upstreamCt);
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
