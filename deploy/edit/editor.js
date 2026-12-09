// Fieldbook Hosted Edit Layer client (ADR 0009).
// Progressive enhancement injected only on the hosted site when the Worker edit layer is active.
// Zero inline styles/scripts; all API calls are same-origin with X-Fieldbook-Edit: 1.

(function () {
  "use strict";

  const state = {
    loaded: false,
    actor: "",
    capabilities: { d1: false, github: false },
    answersById: new Map(),
    pendingEdits: [],
    pendingClaims: new Map(), // claim_id -> { pr_number, pr_url, verified_on }
  };

  function todayIso() {
    const d = new Date();
    const y = d.getFullYear();
    const m = String(d.getMonth() + 1).padStart(2, "0");
    const day = String(d.getDate()).padStart(2, "0");
    return `${y}-${m}-${day}`;
  }

  function el(tag, attrs, ...children) {
    const node = document.createElement(tag);
    if (attrs) {
      for (const [k, v] of Object.entries(attrs)) {
        if (v == null || v === false) continue;
        if (k === "class") node.className = v;
        else if (k === "text") node.textContent = v;
        else if (k.startsWith("on") && typeof v === "function") {
          node.addEventListener(k.slice(2).toLowerCase(), v);
        } else if (k === "checked" || k === "disabled" || k === "selected") {
          node[k] = Boolean(v);
        } else {
          node.setAttribute(k, String(v));
        }
      }
    }
    for (const child of children) {
      if (child == null || child === false) continue;
      node.append(typeof child === "string" ? document.createTextNode(child) : child);
    }
    return node;
  }

  let toastTimer = null;
  function showToast(msg) {
    let node = document.getElementById("fb-ed-toast");
    if (!node) {
      node = el("div", { id: "fb-ed-toast", class: "fb-ed-toast", role: "status", "aria-live": "polite" });
      document.body.appendChild(node);
    }
    node.textContent = msg;
    node.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      node.hidden = true;
    }, 3600);
  }

  async function apiFetch(path, options = {}) {
    const headers = Object.assign({ "X-Fieldbook-Edit": "1" }, options.headers || {});
    if (options.body && !headers["Content-Type"]) {
      headers["Content-Type"] = "application/json";
    }
    const resp = await fetch(path, {
      method: options.method || "GET",
      headers,
      body: options.body ? JSON.stringify(options.body) : undefined,
      credentials: "same-origin",
    });
    const data = await resp.json().catch(() => ({}));
    if (!resp.ok) {
      throw new Error(data.error || `Request failed (${resp.status})`);
    }
    return data;
  }

  function rebuildIndexes() {
    state.pendingClaims.clear();
    for (const edit of state.pendingEdits) {
      if (edit.status !== "pending") continue;
      if (edit.kind === "verify_claims" && edit.payload && Array.isArray(edit.payload.claim_ids)) {
        for (const cid of edit.payload.claim_ids) {
          state.pendingClaims.set(cid, {
            pr_number: edit.pr_number,
            pr_url: edit.pr_url,
            verified_on: edit.payload.verified_on || "",
          });
        }
      }
    }
  }

  async function loadState(refresh = false) {
    const data = await apiFetch(refresh ? "/api/state?refresh=1" : "/api/state");
    state.loaded = true;
    state.actor = data.actor || "";
    state.capabilities = data.capabilities || { d1: false, github: false };
    state.answersById.clear();
    for (const row of data.question_answers || []) {
      state.answersById.set(row.question_id, row);
    }
    state.pendingEdits = data.pending_edits || [];
    rebuildIndexes();
    renderDock();
  }

  // --- Shared slide-over drawer ---
  let activeScrim = null;
  function closeDrawer() {
    if (activeScrim) {
      activeScrim.remove();
      activeScrim = null;
    }
  }

  function openDrawer({ title, subtitle, wide = false, bodyNodes, footerLeft, footerRight }) {
    closeDrawer();
    const closeBtn = el("button", { type: "button", class: "fb-ed-btn", onClick: closeDrawer }, "Close");
    const drawer = el(
      "div",
      { class: wide ? "fb-ed-drawer fb-ed-drawer-wide" : "fb-ed-drawer", role: "dialog", "aria-modal": "true" },
      el(
        "div",
        { class: "fb-ed-drawer-head" },
        el(
          "div",
          null,
          el("h2", { text: title }),
          subtitle ? el("p", { class: "fb-ed-drawer-sub", text: subtitle }) : null
        ),
        closeBtn
      ),
      el("div", { class: "fb-ed-drawer-body" }, ...(bodyNodes || [])),
      el(
        "div",
        { class: "fb-ed-drawer-foot" },
        el("div", { class: "fb-ed-toolbar-group" }, ...(footerLeft || [])),
        el("div", { class: "fb-ed-toolbar-group" }, ...(footerRight || []))
      )
    );

    const scrim = el("div", {
      class: "fb-ed-scrim",
      onClick: (e) => {
        if (e.target === scrim) closeDrawer();
      },
    }, drawer);

    const onKey = (e) => {
      if (e.key === "Escape") {
        closeDrawer();
        window.removeEventListener("keydown", onKey);
      }
    };
    window.addEventListener("keydown", onKey);

    document.body.appendChild(scrim);
    activeScrim = scrim;
    return { drawer, close: closeDrawer };
  }

  // --- Global Dock & "My Changes" drawer ---
  function renderDock() {
    let dock = document.getElementById("fb-ed-dock");
    if (!dock) {
      dock = el("div", { id: "fb-ed-dock", class: "fb-ed-pill-dock" });
      document.body.appendChild(dock);
    }
    dock.innerHTML = "";
    const ansCount = Array.from(state.answersById.values()).filter((a) => a.status === "answered").length;
    const prCount = state.pendingEdits.filter((e) => e.status === "pending").length;
    const label = `Edit mode · ${ansCount} answered · ${prCount} pending PR${prCount === 1 ? "" : "s"}`;
    dock.appendChild(
      el(
        "button",
        { type: "button", class: "fb-ed-dock-btn", onClick: openChangesDrawer },
        el("span", { class: "fb-ed-dot" }),
        label
      )
    );
  }

  function openChangesDrawer() {
    const body = [];

    if (state.capabilities.d1) {
      const answered = Array.from(state.answersById.values()).filter((a) => a.status === "answered").length;
      body.push(
        el(
          "div",
          { class: "fb-ed-card" },
          el(
            "div",
            { class: "fb-ed-card-head" },
            el("strong", { text: "Private onboarding answers (D1)" }),
            el("span", { class: "fb-ed-pill fb-ed-pill-ok", text: `${answered} answered` })
          ),
          el("p", {
            class: "fb-ed-drawer-sub",
            text: "Stored privately in Cloudflare D1 behind your Access login. Never committed to the public Corpus repository.",
          }),
          el(
            "div",
            { class: "fb-ed-toolbar-group" },
            el("a", { class: "fb-ed-btn", href: "/api/questions/export?format=csv" }, "Export CSV"),
            el("a", { class: "fb-ed-btn", href: "/api/questions/export?format=json" }, "Export JSON")
          )
        )
      );
    }

    const pending = state.pendingEdits.filter((e) => e.status === "pending");
    const prHeader = el(
      "div",
      { class: "fb-ed-card-head" },
      el("strong", { text: `Pending GitHub PRs (${pending.length})` }),
      el(
        "button",
        {
          type: "button",
          class: "fb-ed-btn",
          onClick: async () => {
            await loadState(true);
            openChangesDrawer();
            showToast("PR statuses refreshed");
          },
        },
        "Refresh PRs"
      )
    );
    body.push(prHeader);

    if (pending.length === 0) {
      body.push(el("div", { class: "fb-ed-notice", text: "No pending GitHub pull requests." }));
    } else {
      for (const edit of pending) {
        body.push(
          el(
            "div",
            { class: "fb-ed-card" },
            el(
              "div",
              { class: "fb-ed-card-head" },
              el("strong", { text: edit.summary || edit.target_id }),
              el("span", { class: "fb-ed-pill fb-ed-pill-info", text: edit.pr_number ? `PR #${edit.pr_number}` : "Pending" })
            ),
            el("span", { class: "fb-ed-drawer-sub", text: `${edit.kind} · ${edit.created_at ? edit.created_at.slice(0, 10) : ""}` }),
            el(
              "div",
              { class: "fb-ed-toolbar-group" },
              edit.pr_url
                ? el("a", { class: "fb-ed-btn fb-ed-btn-primary", href: edit.pr_url, target: "_blank", rel: "noopener noreferrer" }, `Open PR #${edit.pr_number}`)
                : null,
              el(
                "button",
                {
                  type: "button",
                  class: "fb-ed-btn",
                  onClick: async () => {
                    await apiFetch(`/api/pending/${encodeURIComponent(edit.id)}`, { method: "DELETE" });
                    await loadState(false);
                    openChangesDrawer();
                    showToast("Dismissed pending item");
                  },
                },
                "Dismiss"
              )
            )
          )
        );
      }
    }

    openDrawer({
      title: "Hosted changes",
      subtitle: state.actor ? `Signed in as ${state.actor}` : "Authenticated session",
      bodyNodes: body,
      footerRight: [el("button", { type: "button", class: "fb-ed-btn", onClick: closeDrawer }, "Done")],
    });
  }

  // --- 1. Claim Certification on Review Pages (r/<page-id>.html) ---
  function enhanceReviewPage() {
    const view = document.querySelector(".review-view");
    if (!view) return;
    const match = window.location.pathname.match(/\/r\/([^/]+)\.html$/);
    if (!match) return;
    const pageId = decodeURIComponent(match[1]);

    const claimBoxes = Array.from(view.querySelectorAll(".rv-claim"));
    const checkboxes = [];

    for (const box of claimBoxes) {
      const idEl = box.querySelector(".rv-id");
      if (!idEl) continue;
      const claimId = idEl.textContent.trim();
      if (!/^CL-[A-Z]{3}-\d{4,}$/.test(claimId)) continue;

      const chips = box.querySelector(".chips");
      if (!chips) continue;

      const pending = state.pendingClaims.get(claimId);
      const alreadyVerified = box.textContent.includes("Verified ") && !pending;

      // Remove any previously injected elements before re-rendering.
      box.querySelectorAll(".fb-ed-check, .fb-ed-pending-badge").forEach((n) => n.remove());

      if (pending) {
        chips.appendChild(
          el(
            "a",
            {
              class: "fb-ed-pill fb-ed-pill-info fb-ed-pending-badge",
              href: pending.pr_url || "#",
              target: "_blank",
              rel: "noopener noreferrer",
            },
            `Verified (PR #${pending.pr_number} pending)`
          )
        );
      } else if (!alreadyVerified && state.capabilities.github) {
        const cb = el("input", { type: "checkbox", "data-claim-id": claimId });
        checkboxes.push(cb);
        chips.appendChild(el("label", { class: "fb-ed-check" }, cb, "Verify"));
      }
    }

    const rvBar = view.querySelector(".rv-bar");
    if (!rvBar || !state.capabilities.github) return;
    rvBar.querySelectorAll(".fb-ed-rv-controls").forEach((n) => n.remove());

    if (checkboxes.length === 0) return;

    const dateInput = el("input", {
      type: "date",
      class: "fb-ed-date",
      value: todayIso(),
      "aria-label": "Verified date",
    });

    const statusSpan = el("span", { class: "fb-ed-drawer-sub" });

    const verifySelectedBtn = el(
      "button",
      {
        type: "button",
        class: "fb-ed-btn fb-ed-btn-primary",
        disabled: true,
        onClick: async () => {
          const ids = checkboxes.filter((c) => c.checked).map((c) => c.getAttribute("data-claim-id"));
          if (ids.length === 0) return;
          await runVerify(ids, dateInput.value, pageId, statusSpan, [verifySelectedBtn, verifyAllBtn]);
        },
      },
      "Verify selected (0)"
    );

    const verifyAllBtn = el(
      "button",
      {
        type: "button",
        class: "fb-ed-btn",
        onClick: async () => {
          const ids = checkboxes.map((c) => c.getAttribute("data-claim-id"));
          await runVerify(ids, dateInput.value, pageId, statusSpan, [verifySelectedBtn, verifyAllBtn]);
        },
      },
      `Verify all ${checkboxes.length} unchecked on page`
    );

    const syncCount = () => {
      const count = checkboxes.filter((c) => c.checked).length;
      verifySelectedBtn.textContent = `Verify selected (${count})`;
      verifySelectedBtn.disabled = count === 0;
    };
    checkboxes.forEach((cb) => cb.addEventListener("change", syncCount));

    rvBar.appendChild(
      el(
        "div",
        { class: "fb-ed-rv-controls" },
        el("strong", { text: "Certify in browser:" }),
        dateInput,
        verifySelectedBtn,
        verifyAllBtn,
        statusSpan
      )
    );
  }

  async function runVerify(claimIds, verifiedOn, pageId, statusEl, buttons) {
    buttons.forEach((b) => (b.disabled = true));
    statusEl.textContent = "Opening GitHub PR…";
    try {
      const res = await apiFetch("/api/claims/verify", {
        method: "POST",
        body: {
          claim_ids: claimIds,
          verified_on: verifiedOn || todayIso(),
          verified_by_role: "owner",
          page_id: pageId,
        },
      });
      await loadState(false);
      enhanceReviewPage();
      showToast(`Opened PR #${res.pr_number} for ${claimIds.length} claim(s)`);
    } catch (err) {
      statusEl.textContent = `Error: ${err.message}`;
      buttons.forEach((b) => (b.disabled = false));
    }
  }

  // --- 2. Onboarding Questions Editor (questions.html) ---
  function enhanceQuestionsPage() {
    const view = document.querySelector('.register-view[data-register="questions"]');
    if (!view || !state.capabilities.d1) return;
    const table = document.getElementById("fb:registerTable");
    if (!table) return;

    // Toolbar above table
    let toolbar = view.querySelector(".fb-ed-questions-toolbar");
    if (!toolbar) {
      toolbar = el("div", { class: "fb-ed-toolbar fb-ed-questions-toolbar" });
      table.closest(".table-wrap").before(toolbar);
    }
    const rows = Array.from(table.querySelectorAll("tbody tr[id]"));
    const answeredCount = rows.filter((r) => {
      const a = state.answersById.get(r.id);
      return a && a.status === "answered";
    }).length;

    toolbar.innerHTML = "";
    toolbar.append(
      el(
        "div",
        { class: "fb-ed-toolbar-group" },
        el("span", { class: "fb-ed-pill fb-ed-pill-ok", text: `${answeredCount} / ${rows.length} answered` }),
        el("span", {
          class: "fb-ed-drawer-sub",
          text: "Answers save privately to Cloudflare D1 (never committed to the public Corpus).",
        })
      ),
      el(
        "div",
        { class: "fb-ed-toolbar-group" },
        el("a", { class: "fb-ed-btn", href: "/api/questions/export?format=csv" }, "Export CSV"),
        el("a", { class: "fb-ed-btn", href: "/api/questions/export?format=json" }, "Export JSON")
      )
    );

    // Ensure "Your answer" header column exists
    const headRow = table.querySelector("thead tr");
    if (headRow && !headRow.querySelector("th[data-ed-col]")) {
      headRow.appendChild(el("th", { scope: "col", "data-ed-col": "private-answer" }, "Your answer"));
    }

    for (const tr of rows) {
      const qid = tr.id;
      let cell = tr.querySelector("td[data-ed-cell]");
      if (!cell) {
        cell = el("td", { "data-ed-cell": "private-answer" });
        tr.appendChild(cell);
      }
      cell.innerHTML = "";

      const saved = state.answersById.get(qid);
      const status = saved ? saved.status : "open";
      const pillClass =
        status === "answered"
          ? "fb-ed-pill fb-ed-pill-ok"
          : status === "deferred"
          ? "fb-ed-pill fb-ed-pill-warn"
          : "fb-ed-pill fb-ed-pill-muted";

      const cells = Array.from(tr.querySelectorAll("td"));
      const qText = cells[2] ? cells[2].textContent.trim() : qid;
      const ownerRole = cells[3] ? cells[3].textContent.trim() : "";

      cell.append(
        el(
          "div",
          { class: "fb-ed-row-actions" },
          el("span", { class: pillClass, text: status }),
          el(
            "button",
            {
              type: "button",
              class: "fb-ed-btn",
              onClick: () => openQuestionDrawer(qid, qText, ownerRole, saved),
            },
            saved && saved.answer ? "Edit answer" : "Answer"
          )
        )
      );

      if (saved && saved.answer) {
        const preview = saved.answer.length > 140 ? `${saved.answer.slice(0, 140)}…` : saved.answer;
        cell.append(el("span", { class: "fb-ed-answer-preview", text: preview }));
      }
    }
  }

  function openQuestionDrawer(qid, qText, ownerRole, saved) {
    const statusSel = el(
      "select",
      { class: "fb-ed-select", id: "fb-ed-q-status" },
      el("option", { value: "answered", selected: !saved || saved.status === "answered" }, "Answered"),
      el("option", { value: "open", selected: saved && saved.status === "open" }, "Open"),
      el("option", { value: "deferred", selected: saved && saved.status === "deferred" }, "Deferred")
    );
    const answerArea = el("textarea", {
      class: "fb-ed-textarea",
      id: "fb-ed-q-answer",
      placeholder: "Record the company answer or decision here…",
    });
    answerArea.value = saved ? saved.answer : "";

    const dateInput = el("input", {
      type: "date",
      class: "fb-ed-input",
      id: "fb-ed-q-date",
      value: (saved && saved.answered_on) || todayIso(),
    });

    const adoptionSel = el(
      "select",
      { class: "fb-ed-select", id: "fb-ed-q-adoption" },
      el("option", { value: "", selected: !saved || !saved.adoption }, "(none)"),
      el("option", { value: "adopted", selected: saved && saved.adoption === "adopted" }, "Adopted"),
      el("option", { value: "proposed", selected: saved && saved.adoption === "proposed" }, "Proposed"),
      el("option", { value: "not_applicable", selected: saved && saved.adoption === "not_applicable" }, "Not applicable"),
      el("option", { value: "deferred", selected: saved && saved.adoption === "deferred" }, "Deferred")
    );

    const notesArea = el("textarea", {
      class: "fb-ed-textarea",
      id: "fb-ed-q-notes",
      placeholder: "Optional follow-up notes, contacts, or source references…",
    });
    notesArea.value = saved ? saved.notes : "";

    const msgBox = el("div", { class: "fb-ed-notice", hidden: true });

    const saveBtn = el(
      "button",
      {
        type: "button",
        class: "fb-ed-btn fb-ed-btn-primary",
        onClick: async () => {
          saveBtn.disabled = true;
          msgBox.hidden = true;
          try {
            await apiFetch(`/api/questions/${encodeURIComponent(qid)}`, {
              method: "PUT",
              body: {
                status: statusSel.value,
                answer: answerArea.value,
                answered_on: dateInput.value,
                adoption: adoptionSel.value,
                notes: notesArea.value,
              },
            });
            await loadState(false);
            enhanceQuestionsPage();
            closeDrawer();
            showToast(`Saved private answer for ${qid}`);
          } catch (err) {
            msgBox.className = "fb-ed-notice fb-ed-notice-bad";
            msgBox.textContent = err.message;
            msgBox.hidden = false;
            saveBtn.disabled = false;
          }
        },
      },
      "Save privately"
    );

    openDrawer({
      title: `Answer ${qid}`,
      subtitle: ownerRole ? `Owner role: ${ownerRole}` : "Onboarding question",
      bodyNodes: [
        el("div", { class: "fb-ed-notice", text: qText }),
        el("div", { class: "fb-ed-notice fb-ed-notice-ok", text: "Saved privately to your Cloudflare D1 database. Never committed to the public Corpus repository." }),
        el("div", { class: "fb-ed-field" }, el("label", { for: "fb-ed-q-status", text: "Status" }), statusSel),
        el("div", { class: "fb-ed-field" }, el("label", { for: "fb-ed-q-answer", text: "Answer" }), answerArea),
        el("div", { class: "fb-ed-field" }, el("label", { for: "fb-ed-q-date", text: "Answered on" }), dateInput),
        el("div", { class: "fb-ed-field" }, el("label", { for: "fb-ed-q-adoption", text: "Adoption" }), adoptionSel),
        el("div", { class: "fb-ed-field" }, el("label", { for: "fb-ed-q-notes", text: "Private notes" }), notesArea),
        msgBox,
      ],
      footerLeft: [
        saved && saved.updated_at
          ? el("span", { class: "fb-ed-drawer-sub", text: `Last saved ${saved.updated_at.slice(0, 10)}` })
          : null,
      ],
      footerRight: [
        el("button", { type: "button", class: "fb-ed-btn", onClick: closeDrawer }, "Cancel"),
        saveBtn,
      ],
    });
  }

  // --- 3. Markdown Page Editor (p/<page-id>.html) ---
  function enhanceCorpusPage() {
    if (!state.capabilities.github) return;
    const appEl = document.querySelector(".app[data-page-id]");
    const match = window.location.pathname.match(/\/p\/([^/]+)\.html$/);
    if (!match) return;
    const pageId = (appEl && appEl.getAttribute("data-page-id")) || decodeURIComponent(match[1]);
    if (document.querySelector(".fb-ed-page-actions")) return;

    const pending = state.pendingEdits.find(
      (e) => e.status === "pending" && e.kind === "edit_page" && e.target_id === pageId
    );

    const actions = el(
      "div",
      { class: "fb-ed-page-actions" },
      el(
        "button",
        {
          type: "button",
          class: "fb-ed-btn",
          onClick: () => openPageEditorDrawer(pageId),
        },
        "Edit page (PR)"
      ),
      pending && pending.pr_url
        ? el(
            "a",
            {
              class: "fb-ed-pill fb-ed-pill-info",
              href: pending.pr_url,
              target: "_blank",
              rel: "noopener noreferrer",
            },
            `Edit pending (PR #${pending.pr_number})`
          )
        : null
    );

    const h1 = document.querySelector("article.wk-text h1.wk-h1") || document.querySelector("main h1");
    const head = document.querySelector(".page-head");
    if (head) {
      head.appendChild(actions);
    } else if (h1) {
      h1.after(actions);
    }
  }

  async function openPageEditorDrawer(pageId) {
    const loadingNotice = el("div", { class: "fb-ed-notice", text: `Loading ${pageId} from main…` });
    const { drawer } = openDrawer({
      title: `Edit page: ${pageId}`,
      subtitle: "Opens a GitHub pull request validated by fieldbook check",
      wide: true,
      bodyNodes: [loadingNotice],
      footerRight: [el("button", { type: "button", class: "fb-ed-btn", onClick: closeDrawer }, "Close")],
    });

    try {
      const file = await apiFetch(`/api/page/${encodeURIComponent(pageId)}`);
      const editorArea = el("textarea", {
        class: "fb-ed-textarea fb-ed-textarea-code",
        id: "fb-ed-md-source",
        spellcheck: "false",
      });
      editorArea.value = file.content;

      const summaryInput = el("input", {
        type: "text",
        class: "fb-ed-input",
        id: "fb-ed-md-summary",
        placeholder: "Short summary of your change…",
      });

      const msgBox = el("div", { class: "fb-ed-notice", hidden: true });

      const submitBtn = el(
        "button",
        {
          type: "button",
          class: "fb-ed-btn fb-ed-btn-primary",
          onClick: async () => {
            submitBtn.disabled = true;
            msgBox.hidden = true;
            try {
              const res = await apiFetch(`/api/page/${encodeURIComponent(pageId)}`, {
                method: "POST",
                body: {
                  content: editorArea.value,
                  sha: file.sha,
                  summary: summaryInput.value,
                },
              });
              await loadState(false);
              closeDrawer();
              showToast(`Opened PR #${res.pr_number} for ${pageId}`);
            } catch (err) {
              msgBox.className = "fb-ed-notice fb-ed-notice-bad";
              msgBox.textContent = err.message;
              msgBox.hidden = false;
              submitBtn.disabled = false;
            }
          },
        },
        "Open GitHub PR"
      );

      const body = drawer.querySelector(".fb-ed-drawer-body");
      const foot = drawer.querySelector(".fb-ed-drawer-foot");
      body.innerHTML = "";
      body.append(
        el("div", { class: "fb-ed-notice", text: `Source file: ${file.path} (public Corpus — do not enter company or confidential data).` }),
        el("div", { class: "fb-ed-field" }, el("label", { for: "fb-ed-md-summary", text: "Change summary" }), summaryInput),
        el("div", { class: "fb-ed-field" }, el("label", { for: "fb-ed-md-source", text: "Markdown + TOML front matter" }), editorArea),
        msgBox
      );
      foot.innerHTML = "";
      foot.append(
        el("span", { class: "fb-ed-drawer-sub", text: `Base SHA: ${file.sha.slice(0, 7)}` }),
        el(
          "div",
          { class: "fb-ed-toolbar-group" },
          el("button", { type: "button", class: "fb-ed-btn", onClick: closeDrawer }, "Cancel"),
          submitBtn
        )
      );
    } catch (err) {
      loadingNotice.className = "fb-ed-notice fb-ed-notice-bad";
      loadingNotice.textContent = `Could not load page: ${err.message}`;
    }
  }

  // --- 4. Register Row Editor (conflicts, glossary, sources, claims parts, questions public row) ---
  function enhanceRegisterRows() {
    if (!state.capabilities.github) return;
    const view = document.querySelector(".register-view[data-register]");
    if (!view) return;
    const regName = view.getAttribute("data-register");
    if (!["claims", "questions", "conflicts", "glossary", "sources"].includes(regName)) return;

    // Table-based registers
    const table = document.getElementById("fb:registerTable");
    if (table) {
      const headRow = table.querySelector("thead tr");
      if (headRow && !headRow.querySelector("th[data-ed-col='pr-edit']")) {
        headRow.appendChild(el("th", { scope: "col", "data-ed-col": "pr-edit" }, "Corpus"));
      }
      for (const tr of table.querySelectorAll("tbody tr[id]")) {
        const rowId = tr.id;
        if (tr.querySelector("td[data-ed-cell='pr-edit']")) continue;
        tr.appendChild(
          el(
            "td",
            { "data-ed-cell": "pr-edit" },
            el(
              "button",
              {
                type: "button",
                class: "fb-ed-btn",
                onClick: () => openRegisterRowDrawer(regName, rowId),
              },
              "Edit (PR)"
            )
          )
        );
      }
    }

    // Glossary entries (<article class="gl-entry" id="...">)
    if (regName === "glossary") {
      for (const art of view.querySelectorAll("article.gl-entry[id]")) {
        if (art.querySelector(".fb-ed-gl-edit")) continue;
        const termId = art.id;
        art.appendChild(
          el(
            "p",
            { class: "fb-ed-gl-edit" },
            el(
              "button",
              {
                type: "button",
                class: "fb-ed-btn",
                onClick: () => openRegisterRowDrawer("glossary", termId),
              },
              "Edit term (PR)"
            )
          )
        );
      }
    }
  }

  async function openRegisterRowDrawer(regName, rowId) {
    const loadingNotice = el("div", { class: "fb-ed-notice", text: `Loading ${regName} row ${rowId}…` });
    const { drawer } = openDrawer({
      title: `Edit ${regName}: ${rowId}`,
      subtitle: "Opens a GitHub pull request validated by fieldbook check",
      wide: true,
      bodyNodes: [loadingNotice],
      footerRight: [el("button", { type: "button", class: "fb-ed-btn", onClick: closeDrawer }, "Close")],
    });

    try {
      const data = await apiFetch(`/api/register/${encodeURIComponent(regName)}?id=${encodeURIComponent(rowId)}`);
      const inputs = {};
      const fieldNodes = [
        el("div", {
          class: "fb-ed-notice",
          text: `Public Corpus register (corpus/registers/${regName}.csv). Only public or synthetic values belong here.`,
        }),
      ];

      const summaryInput = el("input", {
        type: "text",
        class: "fb-ed-input",
        id: "fb-ed-reg-summary",
        placeholder: `Update ${rowId}…`,
      });
      fieldNodes.push(
        el("div", { class: "fb-ed-field" }, el("label", { for: "fb-ed-reg-summary", text: "Change summary" }), summaryInput)
      );

      for (const col of data.headers) {
        if (col === data.key_col || (regName === "sources" && col === "version")) continue;
        const val = data.row[col] ?? "";
        const isLong = val.length > 80 || ["statement", "quote", "note", "definition", "question", "positions", "rationale"].includes(col);
        const input = isLong
          ? el("textarea", { class: "fb-ed-textarea", id: `fb-ed-col-${col}` })
          : el("input", { type: "text", class: "fb-ed-input", id: `fb-ed-col-${col}`, value: val });
        if (isLong) input.value = val;
        inputs[col] = input;
        fieldNodes.push(el("div", { class: "fb-ed-field" }, el("label", { for: `fb-ed-col-${col}`, text: col }), input));
      }

      const msgBox = el("div", { class: "fb-ed-notice", hidden: true });
      fieldNodes.push(msgBox);

      const submitBtn = el(
        "button",
        {
          type: "button",
          class: "fb-ed-btn fb-ed-btn-primary",
          onClick: async () => {
            submitBtn.disabled = true;
            msgBox.hidden = true;
            const fields = {};
            for (const [col, inp] of Object.entries(inputs)) {
              if (inp.value !== (data.row[col] ?? "")) {
                fields[col] = inp.value;
              }
            }
            if (Object.keys(fields).length === 0) {
              msgBox.className = "fb-ed-notice fb-ed-notice-bad";
              msgBox.textContent = "No fields changed.";
              msgBox.hidden = false;
              submitBtn.disabled = false;
              return;
            }
            try {
              const res = await apiFetch(`/api/register/${encodeURIComponent(regName)}`, {
                method: "POST",
                body: { row_id: rowId, fields, summary: summaryInput.value },
              });
              await loadState(false);
              closeDrawer();
              showToast(`Opened PR #${res.pr_number} for ${rowId}`);
            } catch (err) {
              msgBox.className = "fb-ed-notice fb-ed-notice-bad";
              msgBox.textContent = err.message;
              msgBox.hidden = false;
              submitBtn.disabled = false;
            }
          },
        },
        "Open GitHub PR"
      );

      const body = drawer.querySelector(".fb-ed-drawer-body");
      const foot = drawer.querySelector(".fb-ed-drawer-foot");
      body.innerHTML = "";
      body.append(...fieldNodes);
      foot.innerHTML = "";
      foot.append(
        el("span", { class: "fb-ed-drawer-sub", text: `Row: ${rowId}` }),
        el(
          "div",
          { class: "fb-ed-toolbar-group" },
          el("button", { type: "button", class: "fb-ed-btn", onClick: closeDrawer }, "Cancel"),
          submitBtn
        )
      );
    } catch (err) {
      loadingNotice.className = "fb-ed-notice fb-ed-notice-bad";
      loadingNotice.textContent = `Could not load row: ${err.message}`;
    }
  }

  // --- Bootstrap ---
  async function init() {
    try {
      await loadState(false);
    } catch {
      // If API is unavailable or unauthenticated, stay silent and let the static page work normally.
      return;
    }
    enhanceReviewPage();
    enhanceQuestionsPage();
    enhanceCorpusPage();
    enhanceRegisterRows();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
