import test from "node:test";
import assert from "node:assert/strict";
import {
  isAllowedPtwPath,
  isPtwEnabled,
  maxBodyBytesForPath,
  proxyPtwRequest,
  resolvePtwRole,
  upstreamTimeoutMsForPath,
} from "./ptw.js";
import { authenticateRequest } from "./auth.js";
import { handleRequest } from "./index.js";

const SEC_HEADERS = { "X-Content-Type-Options": "nosniff" };
const CSP = "default-src 'none'";

test("resolvePtwRole fails closed to reader when PTW_OWNER_EMAILS is unset", () => {
  assert.equal(resolvePtwRole("actor-any", {}), "reader");
  assert.equal(resolvePtwRole("", {}), "reader");
  assert.equal(
    resolvePtwRole("actor-owner", { PTW_OWNER_EMAILS: "actor-owner" }),
    "owner"
  );
  assert.equal(
    resolvePtwRole("actor-lead", {
      PTW_OWNER_EMAILS: "actor-owner",
      PTW_LEAD_EMAILS: "actor-lead",
    }),
    "lead"
  );
  assert.equal(
    resolvePtwRole("actor-other", {
      PTW_OWNER_EMAILS: "actor-owner",
      PTW_LEAD_EMAILS: "actor-lead",
    }),
    "reader"
  );
});

test("isAllowedPtwPath allows canonical routes and rejects traversal or unknown paths", () => {
  assert.equal(isAllowedPtwPath("/api/ptw/hub"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/competitors/COMP-001"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/contracts"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/margins"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/contradictions/CTR-A1-0001"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/analytics/command"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/analytics/price-curve"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/analytics/compare"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/analytics/landscape"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/export/price-ledger.csv"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/audit"), true);
  // Phase 2 routes
  assert.equal(isAllowedPtwPath("/api/ptw/bids"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/bids/calibration-defaults"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/bids/BID-2026-001"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/bids/bid_alpha.v2"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/ask-synthesize/status"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/ask-synthesize"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/ingest/status"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/ingest/manual"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/ingest/usaspending"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/ingest/watchlist"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/ingest/watchlist/WL-001"), true);
  // Reject traversal, bad IDs, and unknown routes
  assert.equal(isAllowedPtwPath("/api/ptw/../state"), false);
  assert.equal(isAllowedPtwPath("/api/ptw/bids/.."), false);
  assert.equal(isAllowedPtwPath("/api/ptw/bids/."), false);
  assert.equal(isAllowedPtwPath("/api/ptw/bids/BID-1/revisions"), false);
  assert.equal(isAllowedPtwPath("/api/ptw/bids/bad%20id"), false);
  assert.equal(isAllowedPtwPath("/api/ptw/ingest/watchlist/.."), false);
  assert.equal(isAllowedPtwPath("/api/ptw/ingest/watchlist/a/b"), false);
  assert.equal(isAllowedPtwPath("/api/ptw/ingest/unknown"), false);
  assert.equal(isAllowedPtwPath("/api/ptw/ask-synthesize/extra"), false);
  assert.equal(isAllowedPtwPath("/api/ptw/competitors/a/b"), false);
  assert.equal(isAllowedPtwPath("/api/ptw/admin"), false);
});

test("Phase 2 body limits and timeout overrides apply strictly to designated routes", async () => {
  assert.equal(maxBodyBytesForPath("/api/ptw/ingest/manual"), 512 * 1024);
  assert.equal(maxBodyBytesForPath("/api/ptw/ingest/usaspending"), 64 * 1024);
  assert.equal(maxBodyBytesForPath("/api/ptw/bids"), 64 * 1024);
  assert.equal(maxBodyBytesForPath("/api/ptw/ask-synthesize"), 64 * 1024);

  assert.equal(upstreamTimeoutMsForPath("/api/ptw/ask-synthesize"), 90_000);
  assert.equal(upstreamTimeoutMsForPath("/api/ptw/ingest/usaspending"), 90_000);
  assert.equal(upstreamTimeoutMsForPath("/api/ptw/ingest/manual"), 30_000);
  assert.equal(upstreamTimeoutMsForPath("/api/ptw/bids"), 30_000);

  const env = {
    PTW_BROKER_URL: "https://broker.internal",
    PTW_BROKER_TOKEN: "secret-token",
    PTW_OWNER_EMAILS: "actor-owner",
    PTW_LEAD_EMAILS: "actor-lead",
  };

  // 1. 200 KiB payload succeeds on /api/ptw/ingest/manual with actor, role, and edit headers forwarded.
  let capturedUrl = "";
  let capturedHeaders = null;
  const mediumManual = new Request("https://fieldbook.example/api/ptw/ingest/manual", {
    method: "POST",
    headers: { "Content-Type": "application/json", "X-Fieldbook-Edit": "1" },
    body: JSON.stringify({ target: "price_ledger", format: "csv", source_title: "Batch", data: "a".repeat(200 * 1024), dry_run: true }),
  });
  const manualOk = await proxyPtwRequest(
    mediumManual,
    env,
    "actor-lead",
    SEC_HEADERS,
    CSP,
    async (u, init) => {
      capturedUrl = u;
      capturedHeaders = init.headers;
      return new Response(JSON.stringify({ dry_run: true, valid_rows: 10 }), {
        status: 200,
        headers: { "Content-Type": "application/json; charset=utf-8" },
      });
    }
  );
  assert.equal(manualOk.status, 200);
  assert.equal(capturedUrl, "https://broker.internal/v1/ptw/ingest/manual");
  assert.equal(capturedHeaders.get("X-Fieldbook-Actor"), "actor-lead");
  assert.equal(capturedHeaders.get("X-Fieldbook-Role"), "lead");
  assert.equal(capturedHeaders.get("X-Fieldbook-Edit"), "1");

  // 2. >512 KiB payload rejected 413 on /api/ptw/ingest/manual.
  let calledOversizeManual = false;
  const hugeManual = new Request("https://fieldbook.example/api/ptw/ingest/manual", {
    method: "POST",
    headers: { "Content-Type": "application/json", "X-Fieldbook-Edit": "1" },
    body: JSON.stringify({ payload: "b".repeat(520 * 1024) }),
  });
  const hugeManualResp = await proxyPtwRequest(
    hugeManual,
    env,
    "actor-owner",
    SEC_HEADERS,
    CSP,
    () => {
      calledOversizeManual = true;
      throw new Error("should not call upstream");
    }
  );
  assert.equal(hugeManualResp.status, 413);
  assert.equal(calledOversizeManual, false);

  // 3. 100 KiB payload rejected 413 on /api/ptw/bids (normal 64 KiB cap still enforced).
  let calledOversizeBids = false;
  const bigBids = new Request("https://fieldbook.example/api/ptw/bids", {
    method: "POST",
    headers: { "Content-Type": "application/json", "X-Fieldbook-Edit": "1" },
    body: JSON.stringify({ title: "x".repeat(100 * 1024) }),
  });
  const bigBidsResp = await proxyPtwRequest(
    bigBids,
    env,
    "actor-owner",
    SEC_HEADERS,
    CSP,
    () => {
      calledOversizeBids = true;
      throw new Error("should not call upstream");
    }
  );
  assert.equal(bigBidsResp.status, 413);
  assert.equal(calledOversizeBids, false);

  // 4. Bad ID / traversal returns 404 before touching upstream.
  let calledBadPath = false;
  const badPathResp = await proxyPtwRequest(
    new Request("https://fieldbook.example/api/ptw/bids/bad%20id/extra"),
    env,
    "actor-reader",
    SEC_HEADERS,
    CSP,
    () => {
      calledBadPath = true;
      throw new Error("should not call upstream");
    }
  );
  assert.equal(badPathResp.status, 404);
  assert.equal(calledBadPath, false);

  // 5. DELETE watchlist item forwards reader/owner headers without empty body failure.
  let deleteInit = null;
  const delResp = await proxyPtwRequest(
    new Request("https://fieldbook.example/api/ptw/ingest/watchlist/WL-009", {
      method: "DELETE",
      headers: { "X-Fieldbook-Edit": "1" },
    }),
    env,
    "actor-reader",
    SEC_HEADERS,
    CSP,
    async (u, init) => {
      deleteInit = { url: u, init };
      return new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      });
    }
  );
  assert.equal(delResp.status, 200);
  assert.equal(deleteInit.url, "https://broker.internal/v1/ptw/ingest/watchlist/WL-009");
  assert.equal(deleteInit.init.method, "DELETE");
  assert.equal(deleteInit.init.headers.get("X-Fieldbook-Role"), "reader");
  assert.equal(deleteInit.init.headers.get("X-Fieldbook-Edit"), "1");
  assert.equal(deleteInit.init.body, undefined);
});

test("authenticateRequest requires cryptographic Access JWT for /api/ptw/* when requireJwt is true", async () => {
  const req = new Request("https://fieldbook.example/api/ptw/hub", {
    headers: { "Cf-Access-Authenticated-User-Email": "actor-spoof" },
  });
  const res = await authenticateRequest(req, {}, fetch, Date.now(), { requireJwt: true });
  assert.equal(res.ok, false);
  assert.equal(res.status, 503);

  // Non-PTW routes still permit the Access header fallback when JWT vars are unset.
  const resNonPtw = await authenticateRequest(req, {}, fetch, Date.now(), { requireJwt: false });
  assert.equal(resNonPtw.ok, true);
  assert.equal(resNonPtw.actor, "actor-spoof");
});

test("proxyPtwRequest enforces 64KB body limit, manual redirects, and content-type allowlist", async () => {
  const env = {
    PTW_BROKER_URL: "https://broker.internal",
    PTW_BROKER_TOKEN: "secret-token",
    PTW_OWNER_EMAILS: "actor-owner",
  };
  assert.equal(isPtwEnabled(env), true);

  // 1. Oversized POST body rejected with 413 before reaching upstream.
  let called = false;
  const bigReq = new Request("https://fieldbook.example/api/ptw/notes", {
    method: "POST",
    headers: { "Content-Type": "application/json", "X-Fieldbook-Edit": "1" },
    body: JSON.stringify({ body: "x".repeat(70 * 1024) }),
  });
  const bigResp = await proxyPtwRequest(bigReq, env, "actor-owner", SEC_HEADERS, CSP, () => {
    called = true;
    throw new Error("should not call upstream");
  });
  assert.equal(bigResp.status, 413);
  assert.equal(called, false);

  // 2. Upstream 302 redirect (e.g. Access login redirect) converted to 502 and redirect:"manual" set.
  let seenInit = null;
  const redirReq = new Request("https://fieldbook.example/api/ptw/hub");
  const redirResp = await proxyPtwRequest(
    redirReq,
    env,
    "actor-owner",
    SEC_HEADERS,
    CSP,
    async (_url, init) => {
      seenInit = init;
      return new Response(null, { status: 302, headers: { Location: "https://login.example" } });
    }
  );
  assert.equal(seenInit.redirect, "manual");
  assert.equal(redirResp.status, 502);

  // 3. Upstream text/html error page rejected with 502 (not passed through as HTML).
  const htmlResp = await proxyPtwRequest(
    new Request("https://fieldbook.example/api/ptw/hub"),
    env,
    "actor-owner",
    SEC_HEADERS,
    CSP,
    async () => new Response("<html>Access Denied</html>", { status: 403, headers: { "Content-Type": "text/html" } })
  );
  assert.equal(htmlResp.status, 502);

  // 4. Positive: application/json response passes through with role + no-store headers.
  const okResp = await proxyPtwRequest(
    new Request("https://fieldbook.example/api/ptw/hub"),
    env,
    "actor-owner",
    SEC_HEADERS,
    CSP,
    async (_url, init) => {
      assert.equal(init.headers.get("X-Fieldbook-Role"), "owner");
      assert.equal(init.headers.get("X-Fieldbook-Actor"), "actor-owner");
      return new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers: { "Content-Type": "application/json; charset=utf-8" },
      });
    }
  );
  assert.equal(okResp.status, 200);
  assert.equal(okResp.headers.get("Cache-Control"), "private, no-store");
  assert.deepEqual(await okResp.json(), { ok: true });
});

test("handleRequest rewrites meta CSP and sets private no-cache when PTW is enabled without edit", async () => {
  const htmlIn =
    '<!doctype html><html><head><meta http-equiv="Content-Security-Policy" content="default-src \'none\'; connect-src \'none\'"></head><body>hi</body></html>';
  const env = {
    PTW_BROKER_URL: "https://broker.internal",
    PTW_BROKER_TOKEN: "tok",
    ASSETS: {
      fetch: async () =>
        new Response(htmlIn, {
          status: 200,
          headers: { "Content-Type": "text/html; charset=utf-8", "Cache-Control": "public, max-age=300" },
        }),
    },
  };
  const resp = await handleRequest(new Request("https://fieldbook.example/index.html"), env);
  assert.equal(resp.status, 200);
  assert.equal(resp.headers.get("Cache-Control"), "private, no-cache");
  const body = await resp.text();
  assert.ok(body.includes("connect-src 'self'"), "meta CSP must allow connect-src 'self'");
  assert.ok(body.includes("/_ptw/ptw.js"), "PTW script injected");
  assert.ok(body.includes("/_ptw/ptw.css"), "PTW stylesheet injected");
});
