// Fieldbook Private PTW Intelligence Workspace (progressive enhancement; strict CSP).
// Talks exclusively to same-origin /api/ptw/* (proxied by Worker to private Data Broker).

(() => {
  "use strict";

  const TABS = [
    { id: "hub", label: "Overview" },
    { id: "competitors", label: "Competitors" },
    { id: "prices", label: "Price Ledger" },
    { id: "opportunities", label: "Opportunities" },
    { id: "calibration", label: "Calibration" },
    { id: "search", label: "Search" },
  ];

  let activeTab = "hub";
  let currentRole = "reader";
  let drawerEl = null;
  let backdropEl = null;
  let bodyEl = null;
  let subEl = null;

  function el(tag, attrs, ...children) {
    const node = document.createElement(tag);
    if (attrs) {
      for (const [k, v] of Object.entries(attrs)) {
        if (v === null || v === undefined) continue;
        if (k === "className") node.className = v;
        else if (k.startsWith("on") && typeof v === "function") {
          node.addEventListener(k.slice(2).toLowerCase(), v);
        } else {
          node.setAttribute(k, String(v));
        }
      }
    }
    for (const child of children) {
      if (child === null || child === undefined) continue;
      if (typeof child === "string" || typeof child === "number") {
        node.appendChild(document.createTextNode(String(child)));
      } else {
        node.appendChild(child);
      }
    }
    return node;
  }

  async function api(path, opts = {}) {
    const headers = Object.assign({ Accept: "application/json" }, opts.headers || {});
    if (opts.method && opts.method !== "GET") {
      headers["Content-Type"] = "application/json";
      headers["X-Fieldbook-Edit"] = "1";
    }
    const resp = await fetch(path, {
      method: opts.method || "GET",
      headers,
      body: opts.body ? JSON.stringify(opts.body) : undefined,
      credentials: "same-origin",
    });
    const text = await resp.text();
    let data = null;
    try {
      data = JSON.parse(text);
    } catch {
      data = { error: text };
    }
    if (!resp.ok) {
      throw new Error((data && (data.detail || data.error)) || `HTTP ${resp.status}`);
    }
    return data;
  }

  function fmtUsd(val) {
    if (val === null || val === undefined || val === "") return "—";
    const num = Number(val);
    if (!Number.isFinite(num)) return String(val);
    return "$" + num.toLocaleString("en-US", { maximumFractionDigits: 2 });
  }

  function clear(node) {
    while (node.firstChild) node.removeChild(node.firstChild);
  }

  function setLoading(msg) {
    clear(bodyEl);
    bodyEl.appendChild(el("p", { className: "fb-ptw-sub" }, msg || "Loading..."));
  }

  function setError(err) {
    clear(bodyEl);
    bodyEl.appendChild(
      el("div", { className: "fb-ptw-card" }, el("strong", null, "Broker error: "), String(err.message || err))
    );
  }

  function renderTabs() {
    const tabsWrap = drawerEl.querySelector(".fb-ptw-tabs");
    clear(tabsWrap);
    for (const t of TABS) {
      tabsWrap.appendChild(
        el(
          "button",
          {
            type: "button",
            className: "fb-ptw-tab" + (activeTab === t.id ? " active" : ""),
            onClick: () => selectTab(t.id),
          },
          t.label
        )
      );
    }
  }

  function selectTab(tabId) {
    activeTab = tabId;
    renderTabs();
    if (tabId === "hub") loadHub();
    else if (tabId === "competitors") loadCompetitors();
    else if (tabId === "prices") loadPrices();
    else if (tabId === "opportunities") loadOpportunities();
    else if (tabId === "calibration") loadCalibration();
    else if (tabId === "search") renderSearch();
  }

  async function loadHub() {
    setLoading("Loading private PTW overview...");
    try {
      const data = await api("/api/ptw/hub");
      currentRole = data.role || "reader";
      subEl.textContent = `Private Data Broker · ${data.actor || ""} (${currentRole}) · RLS: ${(data.scope_tiers || []).join(", ")}`;
      clear(bodyEl);

      if (data.caveat) {
        bodyEl.appendChild(el("div", { className: "fb-ptw-note" }, data.caveat));
      }

      const kpis = [
        ["Price Ledger", data.counts.price_ledger],
        ["Claims", data.counts.claims],
        ["Sources", data.counts.sources],
        ["Competitors", data.counts.competitors],
        ["Opportunities", data.counts.opportunities],
        ["Open Calibration", data.open_calibration],
      ];
      const grid = el("div", { className: "fb-ptw-kpis" });
      for (const [lbl, val] of kpis) {
        grid.appendChild(
          el(
            "div",
            { className: "fb-ptw-kpi" },
            el("div", { className: "fb-ptw-kpi-val" }, Number(val || 0).toLocaleString("en-US")),
            el("div", { className: "fb-ptw-kpi-lbl" }, lbl)
          )
        );
      }
      bodyEl.appendChild(grid);

      // Caliber groups summary
      if (data.caliber_groups && data.caliber_groups.length) {
        bodyEl.appendChild(el("h3", null, "Unit-Price Coverage by Segment"));
        const tbl = el("table", { className: "fb-ptw-table" });
        tbl.appendChild(
          el(
            "thead",
            null,
            el(
              "tr",
              null,
              el("th", null, "Segment"),
              el("th", { className: "fb-ptw-num" }, "Observations"),
              el("th", { className: "fb-ptw-num" }, "Min Unit USD"),
              el("th", { className: "fb-ptw-num" }, "Max Unit USD")
            )
          )
        );
        const tb = el("tbody");
        for (const c of data.caliber_groups) {
          tb.appendChild(
            el(
              "tr",
              null,
              el(
                "td",
                null,
                el(
                  "button",
                  {
                    type: "button",
                    className: "fb-ptw-btn",
                    onClick: () => {
                      activeTab = "prices";
                      renderTabs();
                      loadPrices({ caliber_group: c.caliber_group });
                    },
                  },
                  c.caliber_group
                )
              ),
              el("td", { className: "fb-ptw-num" }, c.obs_count),
              el("td", { className: "fb-ptw-num" }, fmtUsd(c.min_unit_usd)),
              el("td", { className: "fb-ptw-num" }, fmtUsd(c.max_unit_usd))
            )
          );
        }
        tbl.appendChild(tb);
        bodyEl.appendChild(el("div", { className: "fb-ptw-table-wrap" }, tbl));
      }

      // Top competitors
      if (data.top_competitors && data.top_competitors.length) {
        bodyEl.appendChild(el("h3", null, "Top Tracked Competitors"));
        const tbl = el("table", { className: "fb-ptw-table" });
        tbl.appendChild(
          el(
            "thead",
            null,
            el(
              "tr",
              null,
              el("th", null, "Competitor"),
              el("th", null, "Tier"),
              el("th", null, "Families"),
              el("th", { className: "fb-ptw-num" }, "Claims")
            )
          )
        );
        const tb = el("tbody");
        for (const f of data.top_competitors) {
          tb.appendChild(
            el(
              "tr",
              null,
              el(
                "td",
                null,
                el(
                  "button",
                  {
                    type: "button",
                    className: "fb-ptw-btn",
                    onClick: () => loadCompetitorDossier(f.firm_id),
                  },
                  f.display_name
                )
              ),
              el("td", null, el("span", { className: "fb-ptw-pill" }, f.tier || "—")),
              el("td", null, f.families || "—"),
              el("td", { className: "fb-ptw-num" }, f.existing_claim_count || 0)
            )
          );
        }
        tbl.appendChild(tb);
        bodyEl.appendChild(el("div", { className: "fb-ptw-table-wrap" }, tbl));
      }
    } catch (err) {
      setError(err);
    }
  }

  async function loadCompetitors(q = "") {
    setLoading("Loading competitors...");
    try {
      const qs = q ? `?q=${encodeURIComponent(q)}` : "";
      const data = await api(`/api/ptw/competitors${qs}`);
      clear(bodyEl);

      const input = el("input", {
        type: "search",
        className: "fb-ptw-input",
        placeholder: "Filter competitors...",
        value: q,
      });
      bodyEl.appendChild(
        el(
          "div",
          { className: "fb-ptw-bar" },
          input,
          el("button", { type: "button", className: "fb-ptw-btn", onClick: () => loadCompetitors(input.value) }, "Filter")
        )
      );

      const tbl = el("table", { className: "fb-ptw-table" });
      tbl.appendChild(
        el(
          "thead",
          null,
          el(
            "tr",
            null,
            el("th", null, "Competitor"),
            el("th", null, "Parent"),
            el("th", null, "Tier"),
            el("th", null, "Families"),
            el("th", { className: "fb-ptw-num" }, "Claims")
          )
        )
      );
      const tb = el("tbody");
      for (const f of data.items || []) {
        tb.appendChild(
          el(
            "tr",
            null,
            el(
              "td",
              null,
              el(
                "button",
                { type: "button", className: "fb-ptw-btn", onClick: () => loadCompetitorDossier(f.firm_id) },
                f.display_name
              )
            ),
            el("td", null, f.parent || "—"),
            el("td", null, el("span", { className: "fb-ptw-pill" }, f.tier || "—")),
            el("td", null, f.families || "—"),
            el("td", { className: "fb-ptw-num" }, f.existing_claim_count || 0)
          )
        );
      }
      tbl.appendChild(tb);
      bodyEl.appendChild(el("div", { className: "fb-ptw-table-wrap" }, tbl));
    } catch (err) {
      setError(err);
    }
  }

  async function loadCompetitorDossier(firmId) {
    setLoading(`Loading dossier for ${firmId}...`);
    try {
      const data = await api(`/api/ptw/competitors/${encodeURIComponent(firmId)}`);
      const c = data.competitor;
      clear(bodyEl);

      bodyEl.appendChild(
        el(
          "div",
          { className: "fb-ptw-bar" },
          el("button", { type: "button", className: "fb-ptw-btn", onClick: () => loadCompetitors() }, "← All competitors")
        )
      );

      bodyEl.appendChild(
        el(
          "div",
          { className: "fb-ptw-card" },
          el("h3", { style: null }, c.display_name),
          el(
            "p",
            { className: "fb-ptw-sub" },
            `ID: ${c.firm_id} · Parent: ${c.parent || "—"} (${c.parent_country || "—"}) · Tier: ${c.tier || "—"} · Families: ${c.families || "—"}`
          ),
          c.notes ? el("p", null, c.notes) : null
        )
      );

      if (data.prices && data.prices.length) {
        bodyEl.appendChild(el("h4", null, `Unit-Price Observations (${data.prices.length})`));
        const tbl = el("table", { className: "fb-ptw-table" });
        tbl.appendChild(
          el(
            "thead",
            null,
            el(
              "tr",
              null,
              el("th", null, "FY"),
              el("th", null, "Segment"),
              el("th", null, "Model"),
              el("th", { className: "fb-ptw-num" }, "Unit USD"),
              el("th", { className: "fb-ptw-num" }, "Qty"),
              el("th", null, "Basis"),
              el("th", null, "Source")
            )
          )
        );
        const tb = el("tbody");
        for (const p of data.prices.slice(0, 30)) {
          tb.appendChild(
            el(
              "tr",
              null,
              el("td", null, p.fiscal_year || "—"),
              el("td", null, p.caliber_group || "—"),
              el("td", null, p.round_model || "—"),
              el("td", { className: "fb-ptw-num" }, fmtUsd(p.unit_cost_usd)),
              el("td", { className: "fb-ptw-num" }, p.quantity_each ?? "—"),
              el("td", null, el("span", { className: "fb-ptw-pill" }, p.money_basis || "—")),
              el(
                "td",
                null,
                p.source_id
                  ? el(
                      "button",
                      { type: "button", className: "fb-ptw-btn", onClick: () => loadSource(p.source_id) },
                      p.source_id
                    )
                  : "—"
              )
            )
          );
        }
        tbl.appendChild(tb);
        bodyEl.appendChild(el("div", { className: "fb-ptw-table-wrap" }, tbl));
      }

      if (data.claims && data.claims.length) {
        bodyEl.appendChild(el("h4", null, `Cited Claims (${data.claims.length})`));
        for (const cl of data.claims.slice(0, 20)) {
          const actions = [];
          if (cl.source_id) {
            actions.push(
              el("button", { type: "button", className: "fb-ptw-btn", onClick: () => loadSource(cl.source_id) }, `Source ${cl.source_id}`)
            );
          }
          if (currentRole === "owner" || currentRole === "lead") {
            actions.push(
              el(
                "button",
                {
                  type: "button",
                  className: "fb-ptw-btn",
                  onClick: async () => {
                    try {
                      await api("/api/ptw/claims/verify", {
                        method: "POST",
                        body: { claim_ids: [cl.claim_id], status: "verified", rationale: "Verified in PTW drawer" },
                      });
                      loadCompetitorDossier(firmId);
                    } catch (err) {
                      setError(err);
                    }
                  },
                },
                "Verify"
              ),
              el(
                "button",
                {
                  type: "button",
                  className: "fb-ptw-btn",
                  onClick: async () => {
                    try {
                      await api("/api/ptw/claims/verify", {
                        method: "POST",
                        body: { claim_ids: [cl.claim_id], status: "stale", rationale: "Flagged stale for refresh" },
                      });
                      loadCompetitorDossier(firmId);
                    } catch (err) {
                      setError(err);
                    }
                  },
                },
                "Flag stale"
              )
            );
          }
          bodyEl.appendChild(
            el(
              "div",
              { className: "fb-ptw-card" },
              el("div", null, el("strong", null, cl.claim_id), " ", el("span", { className: "fb-ptw-pill" }, cl.effective_status || "unchecked")),
              el("p", null, cl.claim_text),
              cl.quote ? el("p", { className: "fb-ptw-sub" }, `"${cl.quote}"`) : null,
              el("div", { className: "fb-ptw-bar" }, ...actions)
            )
          );
        }
      }

      // Analyst notes
      if (currentRole === "owner" || currentRole === "lead") {
        const noteInput = el("textarea", {
          className: "fb-ptw-textarea",
          placeholder: "Add private analyst note for this competitor...",
        });
        bodyEl.appendChild(
          el(
            "div",
            { className: "fb-ptw-card" },
            el("h4", null, "Private Analyst Notes"),
            ...(data.notes || []).map((n) =>
              el("p", null, el("strong", null, `${n.author}: `), n.body)
            ),
            noteInput,
            el(
              "div",
              { className: "fb-ptw-bar" },
              el(
                "button",
                {
                  type: "button",
                  className: "fb-ptw-btn fb-ptw-btn-primary",
                  onClick: async () => {
                    if (!noteInput.value.trim()) return;
                    try {
                      await api("/api/ptw/notes", {
                        method: "POST",
                        body: { entity_kind: "competitor", entity_id: firmId, body: noteInput.value.trim() },
                      });
                      loadCompetitorDossier(firmId);
                    } catch (err) {
                      setError(err);
                    }
                  },
                },
                "Save note"
              )
            )
          )
        );
      }
    } catch (err) {
      setError(err);
    }
  }

  async function loadPrices(filters = {}) {
    setLoading("Loading price ledger...");
    try {
      const qs = new URLSearchParams();
      if (filters.caliber_group) qs.set("caliber_group", filters.caliber_group);
      if (filters.contractor) qs.set("contractor", filters.contractor);
      if (filters.fiscal_year) qs.set("fiscal_year", filters.fiscal_year);
      if (filters.q) qs.set("q", filters.q);
      qs.set("limit", "100");
      const data = await api(`/api/ptw/price-ledger?${qs.toString()}`);
      clear(bodyEl);

      const calIn = el("input", { className: "fb-ptw-input", placeholder: "Segment / caliber", value: filters.caliber_group || "" });
      const conIn = el("input", { className: "fb-ptw-input", placeholder: "Contractor", value: filters.contractor || "" });
      const fyIn = el("input", { className: "fb-ptw-input", placeholder: "FY (e.g. 2026)", value: filters.fiscal_year || "" });
      const runFilter = () =>
        loadPrices({ caliber_group: calIn.value, contractor: conIn.value, fiscal_year: fyIn.value });

      const exportUrl = `/api/ptw/export/price-ledger.csv?${new URLSearchParams({
        caliber_group: calIn.value,
        contractor: conIn.value,
      }).toString()}`;

      bodyEl.appendChild(
        el(
          "div",
          { className: "fb-ptw-bar" },
          calIn,
          conIn,
          fyIn,
          el("button", { type: "button", className: "fb-ptw-btn fb-ptw-btn-primary", onClick: runFilter }, "Filter"),
          el("a", { className: "fb-ptw-btn", href: exportUrl, download: "ptw-price-ledger.csv" }, "Export CSV")
        )
      );
      bodyEl.appendChild(
        el("div", { className: "fb-ptw-note" }, `Showing ${data.items.length} of ${data.total} rows. ${data.basis_note || ""}`)
      );

      const tbl = el("table", { className: "fb-ptw-table" });
      tbl.appendChild(
        el(
          "thead",
          null,
          el(
            "tr",
            null,
            el("th", null, "FY"),
            el("th", null, "Segment"),
            el("th", null, "Item / Model"),
            el("th", null, "Contractor"),
            el("th", { className: "fb-ptw-num" }, "Unit USD"),
            el("th", { className: "fb-ptw-num" }, "Qty"),
            el("th", null, "Basis"),
            el("th", null, "Source")
          )
        )
      );
      const tb = el("tbody");
      for (const r of data.items || []) {
        tb.appendChild(
          el(
            "tr",
            null,
            el("td", null, r.fiscal_year || "—"),
            el("td", null, r.caliber_group || "—"),
            el("td", null, r.round_model || r.item_title || r.line_title || "—"),
            el("td", null, r.contractor_norm || (r.is_to_be_selected ? "To be selected" : "—")),
            el("td", { className: "fb-ptw-num" }, fmtUsd(r.unit_cost_usd)),
            el("td", { className: "fb-ptw-num" }, r.quantity_each ?? "—"),
            el("td", null, el("span", { className: "fb-ptw-pill" }, r.money_basis || "—")),
            el(
              "td",
              null,
              r.source_id
                ? el("button", { type: "button", className: "fb-ptw-btn", onClick: () => loadSource(r.source_id) }, r.source_id)
                : "—"
            )
          )
        );
      }
      tbl.appendChild(tb);
      bodyEl.appendChild(el("div", { className: "fb-ptw-table-wrap" }, tbl));
    } catch (err) {
      setError(err);
    }
  }

  async function loadOpportunities() {
    setLoading("Loading opportunities...");
    try {
      const data = await api("/api/ptw/opportunities");
      clear(bodyEl);
      const tbl = el("table", { className: "fb-ptw-table" });
      tbl.appendChild(
        el(
          "thead",
          null,
          el(
            "tr",
            null,
            el("th", null, "ID"),
            el("th", null, "Title"),
            el("th", null, "Family"),
            el("th", null, "Stage"),
            el("th", null, "Incumbent"),
            el("th", null, "Deadline")
          )
        )
      );
      const tb = el("tbody");
      for (const o of data.items || []) {
        tb.appendChild(
          el(
            "tr",
            null,
            el("td", null, o.opp_id || "—"),
            el("td", null, o.title || o.product || "—"),
            el("td", null, o.family || "—"),
            el("td", null, el("span", { className: "fb-ptw-pill" }, o.stage || "—")),
            el("td", null, o.incumbent || "—"),
            el("td", null, o.response_deadline || o.dates || "—")
          )
        );
      }
      tbl.appendChild(tb);
      bodyEl.appendChild(el("div", { className: "fb-ptw-table-wrap" }, tbl));
    } catch (err) {
      setError(err);
    }
  }

  async function loadCalibration() {
    setLoading("Loading private calibration questions...");
    try {
      const data = await api("/api/ptw/calibration");
      clear(bodyEl);
      bodyEl.appendChild(
        el("div", { className: "fb-ptw-note" }, "Answers save directly to the private Postgres database behind RLS and are never committed to public git.")
      );
      for (const q of data.items || []) {
        const ta = el("textarea", { className: "fb-ptw-textarea", placeholder: "Enter internal calibration answer..." });
        ta.value = q.answer || "";
        const statusMsg = el("span", { className: "fb-ptw-sub" }, q.answered_by ? `Last updated by ${q.answered_by}` : "");
        const card = el(
          "div",
          { className: "fb-ptw-card" },
          el("div", null, el("strong", null, `${q.question_id}: ${q.input_name}`), " ", el("span", { className: "fb-ptw-pill" }, q.status)),
          q.why_it_matters ? el("p", { className: "fb-ptw-sub" }, q.why_it_matters) : null,
          ta,
          el(
            "div",
            { className: "fb-ptw-bar" },
            currentRole === "owner" || currentRole === "lead"
              ? el(
                  "button",
                  {
                    type: "button",
                    className: "fb-ptw-btn fb-ptw-btn-primary",
                    onClick: async () => {
                      statusMsg.textContent = "Saving...";
                      try {
                        await api(`/api/ptw/calibration/${encodeURIComponent(q.question_id)}`, {
                          method: "PUT",
                          body: { status: ta.value.trim() ? "answered" : "open", answer: ta.value, notes: "" },
                        });
                        statusMsg.textContent = "Saved to private DB";
                      } catch (err) {
                        statusMsg.textContent = `Save failed: ${err && err.message ? err.message : err}`;
                      }
                    },
                  },
                  "Save privately"
                )
              : null,
            statusMsg
          )
        );
        bodyEl.appendChild(card);
      }
    } catch (err) {
      setError(err);
    }
  }

  function renderSearch() {
    clear(bodyEl);
    const input = el("input", {
      type: "search",
      className: "fb-ptw-input",
      placeholder: "Search private PTW competitors, unit prices, claims, opportunities...",
    });
    const resultsWrap = el("div");
    const run = async () => {
      if (input.value.trim().length < 2) return;
      clear(resultsWrap);
      resultsWrap.appendChild(el("p", { className: "fb-ptw-sub" }, "Searching..."));
      try {
        const data = await api(`/api/ptw/search?q=${encodeURIComponent(input.value.trim())}&limit=30`);
        clear(resultsWrap);
        if (!data.results.length) {
          resultsWrap.appendChild(el("p", { className: "fb-ptw-sub" }, "No matching PTW records."));
          return;
        }
        for (const r of data.results) {
          const btn =
            r.kind === "competitor"
              ? el("button", { type: "button", className: "fb-ptw-btn", onClick: () => loadCompetitorDossier(r.id) }, "Open dossier")
              : null;
          resultsWrap.appendChild(
            el(
              "div",
              { className: "fb-ptw-card" },
              el("div", null, el("span", { className: "fb-ptw-pill" }, r.kind), " ", el("strong", null, r.title)),
              el("p", { className: "fb-ptw-sub" }, `${r.id} · ${r.snippet}`),
              btn
            )
          );
        }
      } catch (err) {
        clear(resultsWrap);
        resultsWrap.appendChild(el("p", null, String(err.message || err)));
      }
    };
    input.addEventListener("keydown", (ev) => {
      if (ev.key === "Enter") run();
    });
    bodyEl.appendChild(
      el("div", { className: "fb-ptw-bar" }, input, el("button", { type: "button", className: "fb-ptw-btn fb-ptw-btn-primary", onClick: run }, "Search")),
      resultsWrap
    );
  }

  async function loadSource(sourceId, windowNum = 1) {
    setLoading(`Loading source ${sourceId}...`);
    try {
      const data = await api(`/api/ptw/sources/${encodeURIComponent(sourceId)}?window=${windowNum}`);
      const s = data.source;
      clear(bodyEl);
      bodyEl.appendChild(
        el(
          "div",
          { className: "fb-ptw-bar" },
          el("button", { type: "button", className: "fb-ptw-btn", onClick: () => selectTab(activeTab) }, "← Back")
        ),
        el(
          "div",
          { className: "fb-ptw-card" },
          el("h3", null, `${s.source_id}: ${s.title || ""}`),
          el("p", { className: "fb-ptw-sub" }, `Publisher: ${s.publisher || "—"} · Type: ${s.source_type || "—"} · Retrieved: ${s.retrieved_at || "—"} · SHA-256: ${(s.source_sha256 || "").slice(0, 16)}`)
        )
      );
      if (data.excerpt) {
        const ex = data.excerpt;
        bodyEl.appendChild(
          el(
            "div",
            { className: "fb-ptw-bar" },
            el("span", { className: "fb-ptw-sub" }, `Lines ${ex.start_line}–${ex.end_line} of ${ex.total_lines} (${ex.file})`),
            windowNum > 1
              ? el("button", { type: "button", className: "fb-ptw-btn", onClick: () => loadSource(sourceId, windowNum - 1) }, "Prev 50")
              : null,
            ex.end_line < ex.total_lines
              ? el("button", { type: "button", className: "fb-ptw-btn", onClick: () => loadSource(sourceId, windowNum + 1) }, "Next 50")
              : null
          ),
          el("pre", { className: "fb-ptw-pre" }, ex.text)
        );
      } else {
        bodyEl.appendChild(el("p", { className: "fb-ptw-sub" }, "No plain-text snapshot excerpt available for this source."));
      }
    } catch (err) {
      setError(err);
    }
  }

  function openDrawer() {
    backdropEl.classList.add("open");
    drawerEl.classList.add("open");
    selectTab(activeTab);
  }

  function closeDrawer() {
    backdropEl.classList.remove("open");
    drawerEl.classList.remove("open");
  }

  function init() {
    backdropEl = el("div", { className: "fb-ptw-backdrop", onClick: closeDrawer });
    subEl = el("div", { className: "fb-ptw-sub" }, "Private Data Broker (RLS + Vault)");
    bodyEl = el("div", { className: "fb-ptw-body" });

    drawerEl = el(
      "aside",
      { className: "fb-ptw-drawer", role: "dialog", "aria-label": "Private PTW Intelligence" },
      el(
        "div",
        { className: "fb-ptw-head" },
        el("div", null, el("h2", { className: "fb-ptw-title" }, "Private PTW Intelligence"), subEl),
        el("button", { type: "button", className: "fb-ptw-btn", onClick: closeDrawer }, "Close")
      ),
      el("div", { className: "fb-ptw-tabs" }),
      bodyEl
    );

    document.body.appendChild(backdropEl);
    document.body.appendChild(drawerEl);

    const trigger = el(
      "button",
      { type: "button", className: "fb-ptw-trigger", onClick: openDrawer },
      "PTW Intel"
    );
    const topBar = document.querySelector(".wk-top-actions, .wk-top, header");
    if (topBar) {
      topBar.appendChild(trigger);
    } else {
      document.body.appendChild(trigger);
    }

    document.addEventListener("keydown", (ev) => {
      if (ev.key === "Escape" && drawerEl.classList.contains("open")) {
        closeDrawer();
      }
    });
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
