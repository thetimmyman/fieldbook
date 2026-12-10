// Cloudflare Access JWT verification and same-origin CSRF enforcement.

const JWKS_TTL_MS = 5 * 60 * 1000;
let cachedJwks = null;

function base64UrlToUint8Array(input) {
  const padded = input.replace(/-/g, "+").replace(/_/g, "/") +
    "=".repeat((4 - (input.length % 4)) % 4);
  const binary = atob(padded);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

function decodeJsonSegment(segment) {
  const bytes = base64UrlToUint8Array(segment);
  return JSON.parse(new TextDecoder().decode(bytes));
}

async function fetchJwks(teamDomain, fetchImpl, nowMs) {
  if (
    cachedJwks &&
    cachedJwks.teamDomain === teamDomain &&
    nowMs - cachedJwks.fetchedAt < JWKS_TTL_MS
  ) {
    return cachedJwks.keys;
  }
  const cleanDomain = teamDomain.replace(/^https?:\/\//, "").replace(/\/+$/, "");
  const url = `https://${cleanDomain}/cdn-cgi/access/certs`;
  const resp = await fetchImpl(url, { method: "GET" });
  if (!resp.ok) {
    throw new Error(`Failed to fetch Access certs (${resp.status})`);
  }
  const data = await resp.json();
  const keys = Array.isArray(data.keys) ? data.keys : [];
  cachedJwks = { teamDomain, fetchedAt: nowMs, keys };
  return keys;
}

export function resetJwksCache() {
  cachedJwks = null;
}

export async function verifyAccessJwt(token, teamDomain, expectedAud, fetchImpl = fetch, nowMs = Date.now()) {
  if (!token || typeof token !== "string") {
    return { ok: false, status: 401, error: "Missing Access JWT" };
  }
  const parts = token.split(".");
  if (parts.length !== 3) {
    return { ok: false, status: 401, error: "Malformed Access JWT" };
  }

  let header;
  let payload;
  try {
    header = decodeJsonSegment(parts[0]);
    payload = decodeJsonSegment(parts[1]);
  } catch {
    return { ok: false, status: 401, error: "Unreadable Access JWT" };
  }

  if (header.alg !== "RS256" || !header.kid) {
    return { ok: false, status: 401, error: "Unsupported JWT algorithm" };
  }

  const nowSec = Math.floor(nowMs / 1000);
  if (typeof payload.exp !== "number" || payload.exp <= nowSec) {
    return { ok: false, status: 401, error: "Access JWT expired" };
  }
  if (typeof payload.nbf === "number" && payload.nbf > nowSec + 60) {
    return { ok: false, status: 401, error: "Access JWT not yet valid" };
  }

  const audList = Array.isArray(payload.aud) ? payload.aud : [payload.aud];
  if (!audList.includes(expectedAud)) {
    return { ok: false, status: 403, error: "Access JWT audience mismatch" };
  }

  let keys;
  try {
    keys = await fetchJwks(teamDomain, fetchImpl, nowMs);
  } catch {
    return { ok: false, status: 503, error: "Access key verification unavailable" };
  }

  const jwk = keys.find((k) => k.kid === header.kid);
  if (!jwk) {
    return { ok: false, status: 401, error: "Unknown Access signing key" };
  }

  try {
    const cryptoKey = await crypto.subtle.importKey(
      "jwk",
      jwk,
      { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" },
      false,
      ["verify"]
    );
    const data = new TextEncoder().encode(`${parts[0]}.${parts[1]}`);
    const sig = base64UrlToUint8Array(parts[2]);
    const valid = await crypto.subtle.verify("RSASSA-PKCS1-v1_5", cryptoKey, sig, data);
    if (!valid) {
      return { ok: false, status: 401, error: "Invalid Access JWT signature" };
    }
  } catch {
    return { ok: false, status: 401, error: "Access JWT verification failed" };
  }

  const actor = String(payload.email || payload.sub || "").trim();
  if (!actor) {
    return { ok: false, status: 401, error: "Access JWT missing subject" };
  }

  return {
    ok: true,
    actor,
  };
}

export async function authenticateRequest(
  request,
  env,
  fetchImpl = fetch,
  nowMs = Date.now(),
  options = {}
) {
  if (env.CF_ACCESS_TEAM_DOMAIN && env.CF_ACCESS_AUD) {
    const token = request.headers.get("Cf-Access-Jwt-Assertion");
    return verifyAccessJwt(
      token,
      env.CF_ACCESS_TEAM_DOMAIN,
      env.CF_ACCESS_AUD,
      fetchImpl,
      nowMs
    );
  }

  if (options && options.requireJwt) {
    if (env.ALLOW_UNVERIFIED_DEV === "1") {
      return { ok: true, actor: "local-dev" };
    }
    return {
      ok: false,
      status: 503,
      error: "Access JWT verification is required for private broker routes",
    };
  }

  // Fallback when Access sits in front of the custom domain and JWT env vars
  // are not yet configured: require the Access-injected identity header.
  const accessEmail = request.headers.get("Cf-Access-Authenticated-User-Email");
  if (accessEmail && accessEmail.trim()) {
    return { ok: true, actor: accessEmail.trim() };
  }

  if (env.ALLOW_UNVERIFIED_DEV === "1") {
    return { ok: true, actor: "local-dev" };
  }

  return { ok: false, status: 401, error: "Authentication required" };
}

export function checkCsrf(request) {
  const method = request.method.toUpperCase();
  if (method === "GET" || method === "HEAD" || method === "OPTIONS") {
    return { ok: true };
  }
  const reqOrigin = new URL(request.url).origin;
  const origin = request.headers.get("Origin");
  if (!origin || origin !== reqOrigin) {
    return { ok: false, status: 403, error: "Origin mismatch" };
  }
  if (request.headers.get("X-Fieldbook-Edit") !== "1") {
    return { ok: false, status: 403, error: "Missing edit header" };
  }
  return { ok: true };
}
