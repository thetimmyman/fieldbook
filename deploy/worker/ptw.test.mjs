import test from "node:test";
import assert from "node:assert/strict";
import {
  isAllowedPtwPath,
  isPtwEnabled,
  proxyPtwRequest,
  resolvePtwRole,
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
  assert.equal(isAllowedPtwPath("/api/ptw/../state"), false);
  assert.equal(isAllowedPtwPath("/api/ptw/competitors/a/b"), false);
  assert.equal(isAllowedPtwPath("/api/ptw/admin"), false);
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
