import test from "node:test";
import assert from "node:assert/strict";

import { parseCsv, updateCsvRows, rowsToCsv } from "./csv.js";
import { verifyAccessJwt, resetJwksCache } from "./auth.js";
import { encodeBase64Utf8, decodeBase64Utf8 } from "./github.js";
import { handleRequest, CSP_EDIT_HEADER } from "./index.js";

// --- In-memory D1 mock ---
function createMockD1() {
  const questionAnswers = new Map();
  const pendingEdits = new Map();
  const auditLog = [];

  return {
    questionAnswers,
    pendingEdits,
    auditLog,
    prepare(sql) {
      return {
        bind(...args) {
          return {
            async run() {
              if (sql.startsWith("INSERT INTO question_answers")) {
                const [question_id, status, answer, answered_on, adoption, notes, updated_by, updated_at] = args;
                questionAnswers.set(question_id, {
                  question_id, status, answer, answered_on, adoption, notes, updated_by, updated_at,
                });
                return { success: true };
              }
              if (sql.startsWith("INSERT INTO pending_edits")) {
                const [id, kind, target_id, summary, payload_json, pr_number, pr_url, branch_name, status, created_by, created_at, updated_at] = args;
                pendingEdits.set(id, {
                  id, kind, target_id, summary, payload_json, pr_number, pr_url, branch_name, status, created_by, created_at, updated_at,
                });
                return { success: true };
              }
              if (sql.startsWith("UPDATE pending_edits SET status")) {
                const [status, updated_at, id] = args;
                const row = pendingEdits.get(id);
                if (row) {
                  row.status = status;
                  row.updated_at = updated_at;
                }
                return { success: true };
              }
              if (sql.startsWith("INSERT INTO audit_log")) {
                const [action, target_id, actor, detail_json, created_at] = args;
                auditLog.push({ action, target_id, actor, detail_json, created_at });
                return { success: true };
              }
              throw new Error(`Unhandled mock D1 run SQL: ${sql}`);
            },
            async all() {
              throw new Error(`Unhandled mock D1 bind.all SQL: ${sql}`);
            },
          };
        },
        async all() {
          if (sql.includes("FROM question_answers")) {
            return { results: Array.from(questionAnswers.values()) };
          }
          if (sql.includes("FROM pending_edits")) {
            return {
              results: Array.from(pendingEdits.values()).filter((r) => r.status === "pending"),
            };
          }
          throw new Error(`Unhandled mock D1 all SQL: ${sql}`);
        },
      };
    },
  };
}

function createMockAssets(files = {}) {
  return {
    async fetch(req) {
      const path = new URL(req.url).pathname;
      const entry = files[path];
      if (!entry) return new Response("Not found", { status: 404 });
      return new Response(entry.body, {
        status: 200,
        headers: entry.headers || { "Content-Type": "text/html; charset=utf-8" },
      });
    },
  };
}

test("CSV surgical update preserves untouched rows byte-for-byte and handles quotes & Unicode", () => {
  const original = [
    "claim_id,statement,verification,verified_on,verified_by_role",
    'CL-CLS-0001,"Under § 52.245-1, ""title"" stays.",unchecked,,',
    'CL-CLS-0002,"Untouched row with, comma",unchecked,,',
    "",
  ].join("\n");

  const res = updateCsvRows(
    original,
    "claim_id",
    new Map([["CL-CLS-0001", { verification: "verified", verified_on: "2026-12-09", verified_by_role: "owner" }]])
  );

  assert.deepEqual(res.updatedKeys, ["CL-CLS-0001"]);
  assert.deepEqual(res.missingKeys, []);
  const lines = res.text.split("\n");
  assert.equal(lines[1], 'CL-CLS-0001,"Under § 52.245-1, ""title"" stays.",verified,2026-12-09,owner');
  assert.equal(lines[2], 'CL-CLS-0002,"Untouched row with, comma",unchecked,,');
});

test("UTF-8 base64 round-trips Unicode characters cleanly", () => {
  const text = "FAR § 52.245-1 — em-dash & quotes “hello”";
  assert.equal(decodeBase64Utf8(encodeBase64Utf8(text)), text);
});

test("Off is static: when no edit bindings exist, HTML is untouched and /api/* returns 404", async () => {
  const html = '<html><head><meta http-equiv="Content-Security-Policy" content="connect-src \'none\'"></head><body>Hi</body></html>';
  const env = { ASSETS: createMockAssets({ "/index.html": { body: html } }) };

  const pageResp = await handleRequest(new Request("https://site.example/index.html"), env);
  assert.equal(pageResp.status, 200);
  const body = await pageResp.text();
  assert.equal(body, html);
  assert.ok(!body.includes("/_edit/editor.js"));

  const apiResp = await handleRequest(new Request("https://site.example/api/state"), env);
  assert.equal(apiResp.status, 404);
});

test("HTML rewriting injects editor assets and updates CSP when edit layer is active", async () => {
  const html = '<html><head><meta http-equiv="Content-Security-Policy" content="default-src \'none\'; connect-src \'none\'"></head><body>Hi</body></html>';
  const env = {
    FIELDBOOK_DB: createMockD1(),
    ASSETS: createMockAssets({
      "/index.html": {
        body: html,
        headers: { "Content-Type": "text/html; charset=utf-8", ETag: '"abc"' },
      },
    }),
  };

  const resp = await handleRequest(new Request("https://site.example/index.html"), env);
  assert.equal(resp.status, 200);
  assert.equal(resp.headers.get("Content-Security-Policy"), CSP_EDIT_HEADER);
  assert.equal(resp.headers.get("ETag"), null);
  const out = await resp.text();
  assert.ok(out.includes("connect-src 'self'"));
  assert.ok(out.includes('/_edit/editor.css'));
  assert.ok(out.includes('/_edit/editor.js'));
});

test("CSRF rejects mutating requests with missing or mismatched Origin or edit header", async () => {
  const env = { FIELDBOOK_DB: createMockD1(), ALLOW_UNVERIFIED_DEV: "1" };

  const badOrigin = await handleRequest(
    new Request("https://site.example/api/questions/Q-001", {
      method: "PUT",
      headers: { Origin: "https://evil.example", "X-Fieldbook-Edit": "1", "Content-Type": "application/json" },
      body: JSON.stringify({ status: "answered", answer: "Yes" }),
    }),
    env
  );
  assert.equal(badOrigin.status, 403);

  const missingHeader = await handleRequest(
    new Request("https://site.example/api/questions/Q-001", {
      method: "PUT",
      headers: { Origin: "https://site.example", "Content-Type": "application/json" },
      body: JSON.stringify({ status: "answered", answer: "Yes" }),
    }),
    env
  );
  assert.equal(missingHeader.status, 403);
});

test("Private onboarding question save writes only to D1 and never invokes GitHub", async () => {
  const db = createMockD1();
  let githubCalled = false;
  const mockFetch = async () => {
    githubCalled = true;
    throw new Error("GitHub must not be called for private question answers");
  };
  const env = {
    FIELDBOOK_DB: db,
    GITHUB_TOKEN: "ghp_dummy",
    GITHUB_REPO: "example/fieldbook",
    ASSETS: createMockAssets(),
  };

  const resp = await handleRequest(
    new Request("https://site.example/api/questions/Q-001", {
      method: "PUT",
      headers: {
        Origin: "https://site.example",
        "X-Fieldbook-Edit": "1",
        "Cf-Access-Authenticated-User-Email": "owner-test-user",
        "Content-Type": "application/json",
      },
      body: JSON.stringify({
        status: "answered",
        answer: "Focus on indirect rate review and month-one close.",
        answered_on: "2026-12-09",
        adoption: "adopted",
        notes: "Confirmed in kickoff.",
      }),
    }),
    env,
    mockFetch
  );

  assert.equal(resp.status, 200);
  assert.equal(githubCalled, false);
  assert.equal(db.questionAnswers.get("Q-001").status, "answered");
  assert.equal(db.auditLog.length, 1);

  // Verify CSV export works
  const expResp = await handleRequest(
    new Request("https://site.example/api/questions/export?format=csv", {
      headers: { "Cf-Access-Authenticated-User-Email": "owner-test-user" },
    }),
    env,
    mockFetch
  );
  assert.equal(expResp.status, 200);
  const csvText = await expResp.text();
  assert.ok(csvText.includes("Q-001,answered,Focus on indirect rate review"));
});

test("Claim verification opens a GitHub PR and records a pending edit in D1", async () => {
  const db = createMockD1();
  const calls = [];
  const sampleCsv = "claim_id,verification,verified_on,verified_by_role\nCL-CLS-0001,unchecked,,\n";

  const mockFetch = async (url, opts) => {
    calls.push({ url, method: opts.method, body: opts.body ? JSON.parse(opts.body) : null });
    if (url.includes("/contents/corpus/registers/claims.csv") && opts.method === "GET") {
      return new Response(
        JSON.stringify({ path: "corpus/registers/claims.csv", sha: "sha123", content: encodeBase64Utf8(sampleCsv) }),
        { status: 200 }
      );
    }
    if (url.includes("/git/ref/heads/main")) {
      return new Response(JSON.stringify({ object: { sha: "mainsha" } }), { status: 200 });
    }
    if (url.includes("/git/refs") && opts.method === "POST") {
      return new Response(JSON.stringify({ ref: "refs/heads/hosted-edit/verify" }), { status: 201 });
    }
    if (url.includes("/contents/corpus/registers/claims.csv") && opts.method === "PUT") {
      return new Response(JSON.stringify({ content: { sha: "newsha" } }), { status: 200 });
    }
    if (url.includes("/pulls") && opts.method === "POST") {
      return new Response(JSON.stringify({ number: 540, html_url: "https://github.com/example/fieldbook/pull/540" }), { status: 201 });
    }
    throw new Error(`Unexpected fetch: ${opts.method} ${url}`);
  };

  const env = {
    FIELDBOOK_DB: db,
    GITHUB_TOKEN: "ghp_dummy",
    GITHUB_REPO: "example/fieldbook",
    ASSETS: createMockAssets(),
  };

  const resp = await handleRequest(
    new Request("https://site.example/api/claims/verify", {
      method: "POST",
      headers: {
        Origin: "https://site.example",
        "X-Fieldbook-Edit": "1",
        "Cf-Access-Authenticated-User-Email": "owner-test-user",
        "Content-Type": "application/json",
      },
      body: JSON.stringify({
        claim_ids: ["CL-CLS-0001"],
        verified_on: "2026-12-09",
        page_id: "cls-test-page",
      }),
    }),
    env,
    mockFetch
  );

  assert.equal(resp.status, 201);
  const data = await resp.json();
  assert.equal(data.pr_number, 540);
  assert.equal(db.pendingEdits.size, 1);

  const putCall = calls.find((c) => c.method === "PUT");
  const committedCsv = decodeBase64Utf8(putCall.body.content);
  assert.ok(committedCsv.includes("CL-CLS-0001,verified,2026-12-09,owner"));
});

test("Access JWT verification validates RS256 signatures and rejects wrong aud or expired tokens", async () => {
  resetJwksCache();
  const keyPair = await crypto.subtle.generateKey(
    { name: "RSASSA-PKCS1-v1_5", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" },
    true,
    ["sign", "verify"]
  );
  const pubJwk = await crypto.subtle.exportKey("jwk", keyPair.publicKey);
  pubJwk.kid = "test-kid-1";

  const b64u = (obj) =>
    Buffer.from(JSON.stringify(obj)).toString("base64url");

  async function signJwt(payload) {
    const head = b64u({ alg: "RS256", kid: "test-kid-1" });
    const body = b64u(payload);
    const sig = await crypto.subtle.sign(
      "RSASSA-PKCS1-v1_5",
      keyPair.privateKey,
      new TextEncoder().encode(`${head}.${body}`)
    );
    return `${head}.${body}.${Buffer.from(sig).toString("base64url")}`;
  }

  const mockFetch = async () =>
    new Response(JSON.stringify({ keys: [pubJwk] }), { status: 200 });

  const now = 1_800_000_000_000;
  const goodToken = await signJwt({ aud: ["aud-123"], email: "owner-test-user", exp: 1_800_003_600 });
  const ok = await verifyAccessJwt(goodToken, "team.example.invalid", "aud-123", mockFetch, now);
  assert.equal(ok.ok, true);
  assert.equal(ok.actor, "owner-test-user");

  const wrongAud = await verifyAccessJwt(goodToken, "team.example.invalid", "aud-other", mockFetch, now);
  assert.equal(wrongAud.ok, false);
  assert.equal(wrongAud.status, 403);

  const expiredToken = await signJwt({ aud: ["aud-123"], email: "owner-test-user", exp: 1_700_000_000 });
  const expRes = await verifyAccessJwt(expiredToken, "team.example.invalid", "aud-123", mockFetch, now);
  assert.equal(expRes.ok, false);
  assert.equal(expRes.status, 401);
});

test("parseCsv and rowsToCsv round-trip cleanly", () => {
  const csv = rowsToCsv(["a", "b"], [{ a: "1", b: "hello, world" }]);
  const parsed = parseCsv(csv);
  assert.deepEqual(parsed.headers, ["a", "b"]);
  assert.equal(parsed.rows[0].b, "hello, world");
});
