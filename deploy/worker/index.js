// Fieldbook hosted Worker (ADR 0009, coexisting with ADR 0007 and ADR 0008).
//
// When neither the hosted edit layer nor the hosted Ask layer is configured,
// every request is forwarded to static assets untouched and /api/* returns 404.

import askWorker from "./ask.js";
import { authenticateRequest, checkCsrf } from "./auth.js";
import { parseCsv, rowsToCsv, updateCsvRows } from "./csv.js";
import { getFile, getPrStatus, openPrWithFileUpdate } from "./github.js";
import { injectPtwAssets, isPtwEnabled, proxyPtwRequest } from "./ptw.js";

export const CSP_STATIC_HEADER =
  "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'none'";

export const CSP_EDIT_HEADER =
  "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; form-action 'none'; base-uri 'none'; frame-ancestors 'none'";

const BASE_SECURITY_HEADERS = {
  "Strict-Transport-Security": "max-age=31536000",
  "X-Robots-Tag": "noindex, nofollow",
  "X-Content-Type-Options": "nosniff",
  "Referrer-Policy": "no-referrer",
  "X-Frame-Options": "DENY",
  "Permissions-Policy":
    "camera=(), microphone=(), geolocation=(), payment=(), usb=(), serial=(), accelerometer=(), gyroscope=(), magnetometer=(), midi=(), display-capture=()",
  "Cross-Origin-Opener-Policy": "same-origin",
};

const REGISTER_KEYS = {
  claims: { file: "corpus/registers/claims.csv", keyCol: "claim_id" },
  questions: { file: "corpus/registers/questions.csv", keyCol: "question_id" },
  conflicts: { file: "corpus/registers/conflicts.csv", keyCol: "conflict_id" },
  glossary: { file: "corpus/registers/glossary.csv", keyCol: "term_id" },
  sources: { file: "corpus/registers/sources.csv", keyCol: "source_id", versionCol: "version" },
};

const QUESTION_ID_RE = /^Q-\d{3,}$/;
const CLAIM_ID_RE = /^CL-[A-Z]{3}-\d{4,}$/;
const DATE_RE = /^\d{4}-\d{2}-\d{2}$/;
const PAGE_ID_RE = /^[a-z0-9][a-z0-9-]{1,120}$/;
const ALLOWED_Q_STATUS = new Set(["open", "answered", "deferred"]);
const ALLOWED_ADOPTION = new Set(["", "proposed", "adopted", "not_applicable", "deferred"]);

const MAX_BODY_SMALL = 64 * 1024;
const MAX_BODY_PAGE = 512 * 1024;

export function isEditEnabled(env) {
  return Boolean(env && (env.FIELDBOOK_DB || (env.GITHUB_TOKEN && env.GITHUB_REPO)));
}

export function isGithubEnabled(env) {
  return Boolean(env && env.GITHUB_TOKEN && env.GITHUB_REPO);
}

function jsonResponse(body, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      ...BASE_SECURITY_HEADERS,
      "Content-Security-Policy": CSP_STATIC_HEADER,
      "Cache-Control": "private, no-store",
      "Content-Type": "application/json; charset=utf-8",
    },
  });
}

function errorResponse(status, message) {
  return jsonResponse({ error: message }, status);
}

async function readJsonBody(request, maxBytes) {
  const lenHeader = request.headers.get("Content-Length");
  if (lenHeader && Number(lenHeader) > maxBytes) {
    throw Object.assign(new Error("Request body too large"), { status: 413 });
  }
  const text = await request.text();
  if (new TextEncoder().encode(text).length > maxBytes) {
    throw Object.assign(new Error("Request body too large"), { status: 413 });
  }
  try {
    return JSON.parse(text);
  } catch {
    throw Object.assign(new Error("Invalid JSON body"), { status: 400 });
  }
}

function makeBranchSlug(prefix, label) {
  const clean = String(label || "edit")
    .toLowerCase()
    .replace(/[^a-z0-9-]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 40);
  const stamp = new Date().toISOString().replace(/[-:TZ.]/g, "").slice(0, 14);
  const rand = Math.random().toString(36).slice(2, 6);
  return `hosted-edit/${prefix}-${clean || "item"}-${stamp}-${rand}`;
}

function makeEditId() {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `ed-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

async function recordAudit(env, action, targetId, actor, detail) {
  if (!env.FIELDBOOK_DB) return;
  await env.FIELDBOOK_DB.prepare(
    "INSERT INTO audit_log (action, target_id, actor, detail_json, created_at) VALUES (?, ?, ?, ?, ?)"
  )
    .bind(action, targetId, actor, JSON.stringify(detail), new Date().toISOString())
    .run();
}

async function recordPendingEdit(env, edit) {
  if (!env.FIELDBOOK_DB) return;
  await env.FIELDBOOK_DB.prepare(
    `INSERT INTO pending_edits
      (id, kind, target_id, summary, payload_json, pr_number, pr_url, branch_name, status, created_by, created_at, updated_at)
     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`
  )
    .bind(
      edit.id,
      edit.kind,
      edit.target_id,
      edit.summary,
      JSON.stringify(edit.payload),
      edit.pr_number ?? null,
      edit.pr_url ?? null,
      edit.branch_name ?? null,
      edit.status,
      edit.created_by,
      edit.created_at,
      edit.updated_at
    )
    .run();
}

async function loadPageMap(request, env) {
  const mapUrl = new URL("/_edit/page-map.json", request.url);
  const resp = await env.ASSETS.fetch(new Request(mapUrl.toString(), { method: "GET" }));
  if (!resp.ok) {
    throw Object.assign(new Error("Page map asset unavailable"), { status: 503 });
  }
  return resp.json();
}

function rewriteHtmlResponse(resp) {
  const headers = new Headers(resp.headers);
  headers.set("Content-Security-Policy", CSP_EDIT_HEADER);
  headers.delete("ETag");
  headers.delete("Content-Length");
  headers.set("Cache-Control", "private, no-cache");

  if (typeof HTMLRewriter !== "undefined") {
    const rewritten = new HTMLRewriter()
      .on('meta[http-equiv="Content-Security-Policy"]', {
        element(el) {
          const content = el.getAttribute("content") || "";
          el.setAttribute(
            "content",
            content.replace("connect-src 'none'", "connect-src 'self'")
          );
        },
      })
      .on("head", {
        element(el) {
          el.append(
            '<link rel="stylesheet" href="/_edit/editor.css"><script src="/_edit/editor.js" defer></script>',
            { html: true }
          );
        },
      })
      .transform(new Response(resp.body, { status: resp.status, headers }));
    return rewritten;
  }

  // Fallback for Node unit tests where HTMLRewriter is not a global.
  return resp.text().then((html) => {
    const updated = html
      .replace("connect-src 'none'", "connect-src 'self'")
      .replace(
        "</head>",
        '<link rel="stylesheet" href="/_edit/editor.css"><script src="/_edit/editor.js" defer></script></head>'
      );
    return new Response(updated, { status: resp.status, headers });
  });
}

async function handleGetState(request, env, actor, fetchImpl) {
  const url = new URL(request.url);
  const refresh = url.searchParams.get("refresh") === "1";

  let questionAnswers = [];
  let pendingEdits = [];

  if (env.FIELDBOOK_DB) {
    const qaRes = await env.FIELDBOOK_DB.prepare(
      "SELECT question_id, status, answer, answered_on, adoption, notes, updated_by, updated_at FROM question_answers ORDER BY question_id ASC"
    ).all();
    questionAnswers = qaRes.results || [];

    const peRes = await env.FIELDBOOK_DB.prepare(
      "SELECT id, kind, target_id, summary, payload_json, pr_number, pr_url, branch_name, status, created_by, created_at, updated_at FROM pending_edits WHERE status = 'pending' ORDER BY created_at DESC LIMIT 50"
    ).all();
    pendingEdits = (peRes.results || []).map((row) => ({
      ...row,
      payload: safeJsonParse(row.payload_json, {}),
    }));

    if (refresh && isGithubEnabled(env) && pendingEdits.length > 0) {
      const nowIso = new Date().toISOString();
      const stillPending = [];
      for (const edit of pendingEdits) {
        if (!edit.pr_number) {
          stillPending.push(edit);
          continue;
        }
        try {
          const prState = await getPrStatus(env, edit.pr_number, fetchImpl);
          if (prState.state !== "pending") {
            await env.FIELDBOOK_DB.prepare(
              "UPDATE pending_edits SET status = ?, updated_at = ? WHERE id = ?"
            )
              .bind(prState.state, nowIso, edit.id)
              .run();
          } else {
            stillPending.push(edit);
          }
        } catch {
          stillPending.push(edit);
        }
      }
      pendingEdits = stillPending;
    }
  }

  return jsonResponse({
    actor,
    capabilities: {
      d1: Boolean(env.FIELDBOOK_DB),
      github: isGithubEnabled(env),
    },
    question_answers: questionAnswers,
    pending_edits: pendingEdits,
  });
}

function safeJsonParse(str, fallback) {
  try {
    return JSON.parse(str);
  } catch {
    return fallback;
  }
}

async function handlePutQuestion(request, env, actor, questionId) {
  if (!env.FIELDBOOK_DB) {
    return errorResponse(503, "Private answer store (D1) is not configured");
  }
  if (!QUESTION_ID_RE.test(questionId)) {
    return errorResponse(400, "Invalid question_id format");
  }

  const body = await readJsonBody(request, MAX_BODY_SMALL);
  const status = String(body.status ?? "answered").trim();
  if (!ALLOWED_Q_STATUS.has(status)) {
    return errorResponse(400, "Invalid status; expected open, answered, or deferred");
  }
  const answer = String(body.answer ?? "").trim();
  const answeredOn = String(body.answered_on ?? "").trim();
  if (answeredOn && !DATE_RE.test(answeredOn)) {
    return errorResponse(400, "Invalid answered_on date; expected YYYY-MM-DD");
  }
  const adoption = String(body.adoption ?? "").trim();
  if (!ALLOWED_ADOPTION.has(adoption)) {
    return errorResponse(400, "Invalid adoption value");
  }
  const notes = String(body.notes ?? "").trim();
  const nowIso = new Date().toISOString();

  await env.FIELDBOOK_DB.prepare(
    `INSERT INTO question_answers (question_id, status, answer, answered_on, adoption, notes, updated_by, updated_at)
     VALUES (?, ?, ?, ?, ?, ?, ?, ?)
     ON CONFLICT(question_id) DO UPDATE SET
       status = excluded.status,
       answer = excluded.answer,
       answered_on = excluded.answered_on,
       adoption = excluded.adoption,
       notes = excluded.notes,
       updated_by = excluded.updated_by,
       updated_at = excluded.updated_at`
  )
    .bind(questionId, status, answer, answeredOn, adoption, notes, actor, nowIso)
    .run();

  await recordAudit(env, "question.save_private", questionId, actor, {
    status,
    answered_on: answeredOn,
    adoption,
    has_answer: answer.length > 0,
  });

  return jsonResponse({
    question_id: questionId,
    status,
    answer,
    answered_on: answeredOn,
    adoption,
    notes,
    updated_by: actor,
    updated_at: nowIso,
  });
}

async function handleExportQuestions(request, env) {
  if (!env.FIELDBOOK_DB) {
    return errorResponse(503, "Private answer store (D1) is not configured");
  }
  const url = new URL(request.url);
  const format = (url.searchParams.get("format") || "json").toLowerCase();
  const res = await env.FIELDBOOK_DB.prepare(
    "SELECT question_id, status, answer, answered_on, adoption, notes, updated_by, updated_at FROM question_answers ORDER BY question_id ASC"
  ).all();
  const rows = res.results || [];

  if (format === "csv") {
    const csv = rowsToCsv(
      ["question_id", "status", "answer", "answered_on", "adoption", "notes", "updated_by", "updated_at"],
      rows
    );
    return new Response(csv, {
      status: 200,
      headers: {
        ...BASE_SECURITY_HEADERS,
        "Content-Security-Policy": CSP_STATIC_HEADER,
        "Cache-Control": "private, no-store",
        "Content-Type": "text/csv; charset=utf-8",
        "Content-Disposition": 'attachment; filename="fieldbook-question-answers.csv"',
      },
    });
  }

  return new Response(JSON.stringify({ exported_at: new Date().toISOString(), answers: rows }, null, 2), {
    status: 200,
    headers: {
      ...BASE_SECURITY_HEADERS,
      "Content-Security-Policy": CSP_STATIC_HEADER,
      "Cache-Control": "private, no-store",
      "Content-Type": "application/json; charset=utf-8",
      "Content-Disposition": 'attachment; filename="fieldbook-question-answers.json"',
    },
  });
}

async function handleVerifyClaims(request, env, actor, fetchImpl) {
  if (!isGithubEnabled(env)) {
    return errorResponse(503, "GitHub write-back is not configured");
  }
  const body = await readJsonBody(request, MAX_BODY_SMALL);
  const claimIds = Array.isArray(body.claim_ids)
    ? [...new Set(body.claim_ids.map((c) => String(c).trim()))]
    : [];
  if (claimIds.length === 0 || claimIds.length > 200) {
    return errorResponse(400, "Provide between 1 and 200 claim_ids");
  }
  for (const id of claimIds) {
    if (!CLAIM_ID_RE.test(id)) {
      return errorResponse(400, `Invalid claim_id: ${id}`);
    }
  }
  const verifiedOn = String(body.verified_on ?? new Date().toISOString().slice(0, 10)).trim();
  if (!DATE_RE.test(verifiedOn)) {
    return errorResponse(400, "Invalid verified_on date; expected YYYY-MM-DD");
  }
  const verifiedByRole = String(body.verified_by_role ?? "owner").trim();
  if (verifiedByRole !== "owner" && verifiedByRole !== "lead") {
    return errorResponse(400, "verified_by_role must be owner or lead");
  }
  const pageId = body.page_id ? String(body.page_id).trim() : "";

  const file = await getFile(env, "corpus/registers/claims.csv", "main", fetchImpl);
  const updates = new Map();
  for (const id of claimIds) {
    updates.set(id, {
      verification: "verified",
      verified_on: verifiedOn,
      verified_by_role: verifiedByRole,
    });
  }
  const updated = updateCsvRows(file.content, "claim_id", updates);
  if (updated.missingKeys.length > 0) {
    return errorResponse(404, `Unknown claim_id(s): ${updated.missingKeys.join(", ")}`);
  }

  const label = pageId || (claimIds.length === 1 ? claimIds[0] : `${claimIds.length}-claims`);
  const branch = makeBranchSlug("verify", label);
  const prTitle = pageId
    ? `Verify ${claimIds.length} claim(s) on ${pageId}`
    : `Verify ${claimIds.length} claim(s): ${claimIds.slice(0, 3).join(", ")}${claimIds.length > 3 ? "…" : ""}`;
  const prBody = [
    `Verified by ${verifiedByRole} on \`${verifiedOn}\` from the Fieldbook hosted review interface.`,
    "",
    pageId ? `Page: \`${pageId}\`` : "",
    `Claims (${claimIds.length}): ${claimIds.map((c) => `\`${c}\``).join(", ")}`,
  ]
    .filter(Boolean)
    .join("\n");

  const pr = await openPrWithFileUpdate(
    env,
    {
      branch,
      path: "corpus/registers/claims.csv",
      content: updated.text,
      sha: file.sha,
      commitMessage: prTitle,
      prTitle,
      prBody,
    },
    fetchImpl
  );

  const nowIso = new Date().toISOString();
  const edit = {
    id: makeEditId(),
    kind: "verify_claims",
    target_id: pageId || claimIds[0],
    summary: prTitle,
    payload: { claim_ids: claimIds, verified_on: verifiedOn, verified_by_role: verifiedByRole, page_id: pageId },
    pr_number: pr.pr_number,
    pr_url: pr.pr_url,
    branch_name: pr.branch,
    status: "pending",
    created_by: actor,
    created_at: nowIso,
    updated_at: nowIso,
  };
  await recordPendingEdit(env, edit);
  await recordAudit(env, "claims.verify_pr", edit.target_id, actor, {
    claim_ids: claimIds,
    verified_on: verifiedOn,
    pr_number: pr.pr_number,
  });

  return jsonResponse({ edit, pr_number: pr.pr_number, pr_url: pr.pr_url }, 201);
}

async function handleGetPage(request, env, pageId, fetchImpl) {
  if (!isGithubEnabled(env)) {
    return errorResponse(503, "GitHub write-back is not configured");
  }
  if (!PAGE_ID_RE.test(pageId)) {
    return errorResponse(400, "Invalid page_id");
  }
  const pageMap = await loadPageMap(request, env);
  const path = pageMap[pageId];
  if (!path || !path.startsWith("corpus/pages/") || !path.endsWith(".md")) {
    return errorResponse(404, `Page not found: ${pageId}`);
  }
  const file = await getFile(env, path, "main", fetchImpl);
  return jsonResponse({
    page_id: pageId,
    path: file.path,
    sha: file.sha,
    content: file.content,
  });
}

async function handlePostPage(request, env, actor, pageId, fetchImpl) {
  if (!isGithubEnabled(env)) {
    return errorResponse(503, "GitHub write-back is not configured");
  }
  if (!PAGE_ID_RE.test(pageId)) {
    return errorResponse(400, "Invalid page_id");
  }
  const body = await readJsonBody(request, MAX_BODY_PAGE);
  if (typeof body.content !== "string" || body.content.trim().length === 0) {
    return errorResponse(400, "Page content is required");
  }
  if (typeof body.sha !== "string" || body.sha.trim().length === 0) {
    return errorResponse(400, "Base file sha is required");
  }
  const summary = String(body.summary ?? "").trim() || `Update page ${pageId}`;
  const pageMap = await loadPageMap(request, env);
  const path = pageMap[pageId];
  if (!path || !path.startsWith("corpus/pages/") || !path.endsWith(".md")) {
    return errorResponse(404, `Page not found: ${pageId}`);
  }

  const branch = makeBranchSlug("page", pageId);
  const prTitle = `${pageId}: ${summary}`.slice(0, 120);
  const prBody = `Updated \`${path}\` from the Fieldbook hosted editor.\n\nSummary: ${summary}`;

  const pr = await openPrWithFileUpdate(
    env,
    {
      branch,
      path,
      content: body.content.endsWith("\n") ? body.content : `${body.content}\n`,
      sha: body.sha.trim(),
      commitMessage: prTitle,
      prTitle,
      prBody,
    },
    fetchImpl
  );

  const nowIso = new Date().toISOString();
  const edit = {
    id: makeEditId(),
    kind: "edit_page",
    target_id: pageId,
    summary: prTitle,
    payload: { page_id: pageId, path, summary },
    pr_number: pr.pr_number,
    pr_url: pr.pr_url,
    branch_name: pr.branch,
    status: "pending",
    created_by: actor,
    created_at: nowIso,
    updated_at: nowIso,
  };
  await recordPendingEdit(env, edit);
  await recordAudit(env, "page.edit_pr", pageId, actor, { path, pr_number: pr.pr_number });

  return jsonResponse({ edit, pr_number: pr.pr_number, pr_url: pr.pr_url }, 201);
}

async function handleGetRegister(request, env, regName, fetchImpl) {
  if (!isGithubEnabled(env)) {
    return errorResponse(503, "GitHub write-back is not configured");
  }
  const spec = REGISTER_KEYS[regName];
  if (!spec) {
    return errorResponse(404, `Unknown register: ${regName}`);
  }
  const url = new URL(request.url);
  const rowId = (url.searchParams.get("id") || "").trim();
  if (!rowId) {
    return errorResponse(400, "Query parameter id is required");
  }

  const file = await getFile(env, spec.file, "main", fetchImpl);
  const parsed = parseCsv(file.content);

  let row;
  if (spec.versionCol) {
    const match = rowId.match(/^(.+)-v(\d+)$/);
    if (match) {
      row = parsed.rows.find(
        (r) => r[spec.keyCol] === match[1] && r[spec.versionCol] === match[2]
      );
    } else {
      row = parsed.rows.find((r) => r[spec.keyCol] === rowId);
    }
  } else {
    row = parsed.rows.find((r) => r[spec.keyCol] === rowId);
  }

  if (!row) {
    return errorResponse(404, `Row not found in ${regName}: ${rowId}`);
  }

  return jsonResponse({
    register: regName,
    key_col: spec.keyCol,
    row_id: rowId,
    sha: file.sha,
    headers: parsed.headers,
    row,
  });
}

async function handlePostRegister(request, env, actor, regName, fetchImpl) {
  if (!isGithubEnabled(env)) {
    return errorResponse(503, "GitHub write-back is not configured");
  }
  const spec = REGISTER_KEYS[regName];
  if (!spec) {
    return errorResponse(404, `Unknown register: ${regName}`);
  }
  const body = await readJsonBody(request, MAX_BODY_SMALL);
  const rowId = String(body.row_id ?? "").trim();
  if (!rowId) {
    return errorResponse(400, "row_id is required");
  }
  if (!body.fields || typeof body.fields !== "object") {
    return errorResponse(400, "fields object is required");
  }
  const summary = String(body.summary ?? "").trim() || `Update ${regName} row ${rowId}`;

  const file = await getFile(env, spec.file, "main", fetchImpl);
  const patch = { ...body.fields };
  delete patch[spec.keyCol];
  if (spec.versionCol) delete patch[spec.versionCol];

  let nextText;
  if (spec.versionCol && /-v\d+$/.test(rowId)) {
    const match = rowId.match(/^(.+)-v(\d+)$/);
    const parsed = parseCsv(file.content);
    let found = false;
    const nextRows = parsed.rows.map((r) => {
      if (r[spec.keyCol] === match[1] && r[spec.versionCol] === match[2]) {
        found = true;
        return { ...r, ...patch };
      }
      return r;
    });
    if (!found) {
      return errorResponse(404, `Row not found in ${regName}: ${rowId}`);
    }
    nextText = rowsToCsv(parsed.headers, nextRows);
  } else {
    const updates = new Map([[rowId, patch]]);
    const updated = updateCsvRows(file.content, spec.keyCol, updates);
    if (updated.missingKeys.length > 0) {
      return errorResponse(404, `Row not found in ${regName}: ${rowId}`);
    }
    nextText = updated.text;
  }

  const branch = makeBranchSlug("reg", `${regName}-${rowId}`);
  const prTitle = `${regName} (${rowId}): ${summary}`.slice(0, 120);
  const prBody = `Updated \`${spec.file}\` row \`${rowId}\` from the Fieldbook hosted editor.\n\nSummary: ${summary}`;

  const pr = await openPrWithFileUpdate(
    env,
    {
      branch,
      path: spec.file,
      content: nextText,
      sha: file.sha,
      commitMessage: prTitle,
      prTitle,
      prBody,
    },
    fetchImpl
  );

  const nowIso = new Date().toISOString();
  const edit = {
    id: makeEditId(),
    kind: "edit_register",
    target_id: `${regName}:${rowId}`,
    summary: prTitle,
    payload: { register: regName, row_id: rowId, fields: patch },
    pr_number: pr.pr_number,
    pr_url: pr.pr_url,
    branch_name: pr.branch,
    status: "pending",
    created_by: actor,
    created_at: nowIso,
    updated_at: nowIso,
  };
  await recordPendingEdit(env, edit);
  await recordAudit(env, "register.edit_pr", `${regName}:${rowId}`, actor, {
    pr_number: pr.pr_number,
  });

  return jsonResponse({ edit, pr_number: pr.pr_number, pr_url: pr.pr_url }, 201);
}

async function handleDeletePending(env, actor, editId) {
  if (!env.FIELDBOOK_DB) {
    return errorResponse(503, "D1 store is not configured");
  }
  await env.FIELDBOOK_DB.prepare(
    "UPDATE pending_edits SET status = 'dismissed', updated_at = ? WHERE id = ?"
  )
    .bind(new Date().toISOString(), editId)
    .run();
  await recordAudit(env, "pending.dismiss", editId, actor, {});
  return jsonResponse({ ok: true, id: editId });
}

export async function handleRequest(request, env, fetchImpl = fetch) {
  const url = new URL(request.url);
  const editOn = isEditEnabled(env);
  const ptwOn = isPtwEnabled(env);

  // Delegate /api/ask to the ADR 0008 Ask layer verbatim.
  if (url.pathname === "/api/ask") {
    return askWorker.fetch(request, env);
  }

  // Off means ADR 0007 (or ADR 0008 Ask only if its secrets are set).
  if (!editOn && !ptwOn) {
    if (url.pathname.startsWith("/api/")) {
      return errorResponse(404, "Not found");
    }
    return askWorker.fetch(request, env);
  }

  // API routes
  if (url.pathname.startsWith("/api/")) {
    const csrf = checkCsrf(request);
    if (!csrf.ok) {
      return errorResponse(csrf.status, csrf.error);
    }
    const isPtwRoute = url.pathname.startsWith("/api/ptw/");
    const auth = await authenticateRequest(request, env, fetchImpl, Date.now(), {
      requireJwt: isPtwRoute,
    });
    if (!auth.ok) {
      return errorResponse(auth.status, auth.error);
    }

    if (isPtwRoute) {
      return await proxyPtwRequest(
        request,
        env,
        auth.actor,
        BASE_SECURITY_HEADERS,
        CSP_STATIC_HEADER,
        fetchImpl
      );
    }
    if (!editOn) {
      return errorResponse(404, "Not found");
    }

    try {
      const { pathname } = url;
      const method = request.method.toUpperCase();

      if (method === "GET" && pathname === "/api/state") {
        return await handleGetState(request, env, auth.actor, fetchImpl);
      }
      if (method === "GET" && pathname === "/api/questions/export") {
        return await handleExportQuestions(request, env);
      }
      const qMatch = pathname.match(/^\/api\/questions\/([^/]+)$/);
      if (method === "PUT" && qMatch) {
        return await handlePutQuestion(request, env, auth.actor, decodeURIComponent(qMatch[1]));
      }
      if (method === "POST" && pathname === "/api/claims/verify") {
        return await handleVerifyClaims(request, env, auth.actor, fetchImpl);
      }
      const pMatch = pathname.match(/^\/api\/page\/([^/]+)$/);
      if (pMatch) {
        const pageId = decodeURIComponent(pMatch[1]);
        if (method === "GET") return await handleGetPage(request, env, pageId, fetchImpl);
        if (method === "POST") return await handlePostPage(request, env, auth.actor, pageId, fetchImpl);
      }
      const rMatch = pathname.match(/^\/api\/register\/([^/]+)$/);
      if (rMatch) {
        const regName = decodeURIComponent(rMatch[1]);
        if (method === "GET") return await handleGetRegister(request, env, regName, fetchImpl);
        if (method === "POST") return await handlePostRegister(request, env, auth.actor, regName, fetchImpl);
      }
      const dMatch = pathname.match(/^\/api\/pending\/([^/]+)$/);
      if (method === "DELETE" && dMatch) {
        return await handleDeletePending(env, auth.actor, decodeURIComponent(dMatch[1]));
      }
      return errorResponse(404, "Unknown API route");
    } catch (err) {
      const status = err && typeof err.status === "number" ? err.status : 500;
      return errorResponse(status, err && err.message ? err.message : "Internal error");
    }
  }

  // Static assets: strip conditional headers on likely HTML paths so we never serve a stale 304 without editor injection.
  const isHtmlCandidate =
    url.pathname === "/" || url.pathname.endsWith("/") || url.pathname.endsWith(".html");
  let assetReq = request;
  if (isHtmlCandidate) {
    const cleanHeaders = new Headers(request.headers);
    cleanHeaders.delete("If-None-Match");
    cleanHeaders.delete("If-Modified-Since");
    assetReq = new Request(request.url, { method: request.method, headers: cleanHeaders });
  }

  const assetResp = await askWorker.fetch(assetReq, env);
  const contentType = assetResp.headers.get("Content-Type") || "";
  if (assetResp.ok && contentType.includes("text/html")) {
    let resp = editOn ? await rewriteHtmlResponse(assetResp) : assetResp;
    if (ptwOn) {
      const html = injectPtwAssets(
        (await resp.text()).replace("connect-src 'none'", "connect-src 'self'")
      );
      const headers = new Headers(resp.headers);
      headers.set("Content-Security-Policy", CSP_EDIT_HEADER);
      headers.set("Cache-Control", "private, no-cache");
      headers.delete("Content-Length");
      headers.delete("ETag");
      resp = new Response(html, { status: resp.status, headers });
    }
    return resp;
  }
  return assetResp;
}

export default {
  fetch(request, env) {
    return handleRequest(request, env);
  },
};
