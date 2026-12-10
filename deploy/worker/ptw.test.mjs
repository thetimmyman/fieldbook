import assert from "node:assert/strict";
import test from "node:test";
import { injectPtwAssets, isAllowedPtwPath, isPtwEnabled, proxyPtwRequest, resolvePtwRole } from "./ptw.js";

test("isPtwEnabled requires both URL and token", () => {
  assert.equal(isPtwEnabled({}), false);
  assert.equal(isPtwEnabled({ PTW_BROKER_URL: "https://broker.example" }), false);
  assert.equal(isPtwEnabled({ PTW_BROKER_URL: "https://broker.example", PTW_BROKER_TOKEN: "tok" }), true);
});

test("resolvePtwRole defaults to owner for single-user and enforces allowlists when set", () => {
  assert.equal(resolvePtwRole("actor-1", {}), "owner");
  const env = { PTW_OWNER_EMAILS: "owner-1", PTW_LEAD_EMAILS: "lead-1" };
  assert.equal(resolvePtwRole("owner-1", env), "owner");
  assert.equal(resolvePtwRole("lead-1", env), "lead");
  assert.equal(resolvePtwRole("viewer-1", env), "reader");
});

test("isAllowedPtwPath rejects unknown or traversal routes", () => {
  assert.equal(isAllowedPtwPath("/api/ptw/hub"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/competitors/FIRM-001"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/export/price-ledger.csv"), true);
  assert.equal(isAllowedPtwPath("/api/ptw/admin/drop"), false);
  assert.equal(isAllowedPtwPath("/api/ptw/competitors/../audit"), false);
});

test("proxyPtwRequest forwards Bearer, CF Service Auth, actor, role, and edit header", async () => {
  let seenUrl = "";
  let seenHeaders = null;
  const mockFetch = async (url, init) => {
    seenUrl = url;
    seenHeaders = init.headers;
    return new Response(JSON.stringify({ ok: true }), {
      status: 200,
      headers: { "Content-Type": "application/json" },
    });
  };
  const req = new Request("https://fieldbook.example/api/ptw/hub?foo=1", {
    method: "GET",
    headers: { "X-Fieldbook-Edit": "1" },
  });
  const env = {
    PTW_BROKER_URL: "https://broker.example/",
    PTW_BROKER_TOKEN: "secret-tok",
    PTW_BROKER_CLIENT_ID: "cid",
    PTW_BROKER_CLIENT_SECRET: "csec",
    PTW_OWNER_EMAILS: "owner-1",
  };
  const resp = await proxyPtwRequest(req, env, "owner-1", {}, "default-src 'none'", mockFetch);
  assert.equal(resp.status, 200);
  assert.equal(seenUrl, "https://broker.example/v1/ptw/hub?foo=1");
  assert.equal(seenHeaders.get("Authorization"), "Bearer secret-tok");
  assert.equal(seenHeaders.get("CF-Access-Client-Id"), "cid");
  assert.equal(seenHeaders.get("CF-Access-Client-Secret"), "csec");
  assert.equal(seenHeaders.get("X-Fieldbook-Actor"), "owner-1");
  assert.equal(seenHeaders.get("X-Fieldbook-Role"), "owner");
});

test("injectPtwAssets injects stylesheet and deferred script once", () => {
  const html = "<html><head><title>x</title></head><body><main></main></body></html>";
  const once = injectPtwAssets(html);
  assert.ok(once.includes('/_ptw/ptw.css'));
  assert.ok(once.includes('/_ptw/ptw.js'));
  assert.equal(injectPtwAssets(once), once);
});
