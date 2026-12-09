// Minimal GitHub REST API client for opening pull requests on public Corpus edits.
// Zero external dependencies; uses Web Crypto / TextEncoder for UTF-8 safe base64.

const DEFAULT_API_BASE = "https://api.github.com";

export function encodeBase64Utf8(text) {
  const bytes = new TextEncoder().encode(text);
  let binary = "";
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

export function decodeBase64Utf8(b64) {
  const clean = b64.replace(/\s+/g, "");
  const binary = atob(clean);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return new TextDecoder().decode(bytes);
}

function ghHeaders(token) {
  return {
    Authorization: `Bearer ${token}`,
    Accept: "application/vnd.github+json",
    "X-GitHub-Api-Version": "2022-11-28",
    "User-Agent": "fieldbook-hosted-edit",
    "Content-Type": "application/json",
  };
}

function apiBase(env) {
  return (env.GITHUB_API_BASE || DEFAULT_API_BASE).replace(/\/+$/, "");
}

function encodePath(path) {
  return path.split("/").map(encodeURIComponent).join("/");
}

async function ghJson(url, options, fetchImpl) {
  const resp = await fetchImpl(url, options);
  const text = await resp.text();
  let data = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = { message: text };
  }
  if (!resp.ok) {
    const msg = data && data.message ? data.message : `GitHub API error (${resp.status})`;
    const err = new Error(msg);
    err.status = resp.status;
    throw err;
  }
  return data;
}

export async function getFile(env, path, ref = "main", fetchImpl = fetch) {
  const url = `${apiBase(env)}/repos/${env.GITHUB_REPO}/contents/${encodePath(path)}?ref=${encodeURIComponent(ref)}`;
  const data = await ghJson(url, { method: "GET", headers: ghHeaders(env.GITHUB_TOKEN) }, fetchImpl);
  if (!data || typeof data.content !== "string") {
    throw new Error(`Unexpected file response for ${path}`);
  }
  return {
    path: data.path,
    sha: data.sha,
    content: decodeBase64Utf8(data.content),
  };
}

export async function openPrWithFileUpdate(
  env,
  { branch, path, content, sha, commitMessage, prTitle, prBody, base = "main" },
  fetchImpl = fetch
) {
  const baseUrl = `${apiBase(env)}/repos/${env.GITHUB_REPO}`;
  const headers = ghHeaders(env.GITHUB_TOKEN);

  // 1. Read base branch tip SHA.
  const refData = await ghJson(
    `${baseUrl}/git/ref/heads/${encodeURIComponent(base)}`,
    { method: "GET", headers },
    fetchImpl
  );
  const baseSha = refData.object.sha;

  // 2. Create new branch.
  await ghJson(
    `${baseUrl}/git/refs`,
    {
      method: "POST",
      headers,
      body: JSON.stringify({ ref: `refs/heads/${branch}`, sha: baseSha }),
    },
    fetchImpl
  );

  // 3. Commit updated file onto the new branch.
  await ghJson(
    `${baseUrl}/contents/${encodePath(path)}`,
    {
      method: "PUT",
      headers,
      body: JSON.stringify({
        message: commitMessage,
        content: encodeBase64Utf8(content),
        sha,
        branch,
      }),
    },
    fetchImpl
  );

  // 4. Open Pull Request against base branch.
  const pr = await ghJson(
    `${baseUrl}/pulls`,
    {
      method: "POST",
      headers,
      body: JSON.stringify({
        title: prTitle,
        body: prBody,
        head: branch,
        base,
      }),
    },
    fetchImpl
  );

  return {
    pr_number: pr.number,
    pr_url: pr.html_url,
    branch,
  };
}

export async function getPrStatus(env, prNumber, fetchImpl = fetch) {
  const url = `${apiBase(env)}/repos/${env.GITHUB_REPO}/pulls/${encodeURIComponent(String(prNumber))}`;
  const data = await ghJson(url, { method: "GET", headers: ghHeaders(env.GITHUB_TOKEN) }, fetchImpl);
  return {
    state: data.merged ? "merged" : data.state === "closed" ? "closed" : "pending",
    merged: Boolean(data.merged),
  };
}
