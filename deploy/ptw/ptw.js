// Fieldbook Private Intelligence — Native Inline Section Hydration & Workbench
// Progressive enhancement under strict CSP (no innerHTML, no inline scripts).
// Talks exclusively to same-origin /api/ptw/* (proxied by Worker to private Data Broker).

(() => {
  "use strict";

  const TABS = [
    { id: "hub", label: "Overview" },
    { id: "competitors", label: "Competitors" },
    { id: "prices", label: "Price Ledger" },
    { id: "opportunities", label: "Opportunities" },
    { id: "contracts", label: "Contracts" },
    { id: "facilities", label: "Facilities" },
    { id: "margins", label: "Margins" },
    { id: "calibration", label: "Calibration" },
    { id: "search", label: "Search" },
  ];

  // Maps Fieldbook Subject Area codes (corpus.toml) to the private intelligence panels
  // that belong natively inside that section.
  const AREA_PANELS = {
    mkt: {
      title: "Competitive Landscape & Market Intelligence",
      panels: [
        { id: "competitors", label: "Competitor Dossiers" },
        { id: "contradictions", label: "Market Contradictions" },
      ],
    },
    est: {
      title: "Price-to-Win Unit-Price Ledger & Calibration",
      panels: [
        { id: "prices", label: "Unit-Price Ledger" },
        { id: "calibration", label: "Calibration Questions" },
      ],
    },
    prg: {
      title: "Active Opportunities & Awarded Contracts",
      panels: [
        { id: "opportunities", label: "Opportunities Pipeline" },
        { id: "contracts", label: "Awarded Contracts" },
      ],
    },
    ctf: {
      title: "Awarded Contracts & Pricing Structure",
      panels: [
        { id: "contracts", label: "Awarded Contracts" },
        { id: "opportunities", label: "Opportunities Pipeline" },
      ],
    },
    ind: {
      title: "Competitor Facilities, Footprint & Capacity",
      panels: [{ id: "facilities", label: "Facilities & Capacity" }],
    },
    sup: {
      title: "Industrial Base Facilities & Suppliers",
      panels: [
        { id: "facilities", label: "Facilities & Capacity" },
        { id: "competitors", label: "Competitors" },
      ],
    },
    fpa: {
      title: "Parent Margin Benchmarks & Calibration",
      panels: [
        { id: "margins", label: "Parent Margins" },
        { id: "calibration", label: "Calibration Questions" },
      ],
    },
    mna: {
      title: "Parent Margins, Competitors & Contradictions",
      panels: [
        { id: "margins", label: "Parent Margins" },
        { id: "competitors", label: "Competitors" },
        { id: "contradictions", label: "Contradictions" },
      ],
    },
    rte: {
      title: "Parent & Segment Operating Margin Benchmarks",
      panels: [{ id: "margins", label: "Parent Margins" }],
    },
    fnd: {
      title: "Private Calibration Questions & Evidence Coverage",
      panels: [
        { id: "calibration", label: "Calibration Questions" },
        { id: "hub", label: "Dataset Coverage" },
      ],
    },
  };

  let activeTab = "hub";
  let currentRole = "reader";
  let cachedHub = null;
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

  function clear(node) {
    while (node.firstChild) node.removeChild(node.firstChild);
  }

  function fmtUsd(v) {
    if (v === null || v === undefined || Number.isNaN(Number(v))) return "—";
    const n = Number(v);
    if (Math.abs(n) >= 1_000_000) {
      return "$" + (n / 1_000_000).toLocaleString("en-US", { maximumFractionDigits: 2 }) + "M";
    }
    return "$" + n.toLocaleString("en-US", { maximumFractionDigits: 2 });
  }

  function fmtPct(v) {
    if (v === null || v === undefined || Number.isNaN(Number(v))) return "—";
    return Number(v).toFixed(1) + "%";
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
      data = text ? JSON.parse(text) : null;
    } catch {
      data = { raw: text };
    }
    if (!resp.ok) {
      const msg = (data && (data.detail || data.error)) || `HTTP ${resp.status}`;
      throw new Error(msg);
    }
    return data;
  }

  async function getHub() {
    if (cachedHub) return cachedHub;
    const data = await api("/api/ptw/hub");
    cachedHub = data;
    currentRole = data.role || "reader";
    if (subEl) {
      subEl.textContent = `Role: ${currentRole} · Scope: ${(data.scope_tiers || []).join(", ")}`;
    }
    return data;
  }

  function renderLoading(container, msg) {
    clear(container);
    container.appendChild(el("p", { className: "fb-ptw-sub" }, msg || "Loading private intelligence..."));
  }

  function renderError(container, err) {
    clear(container);
    container.appendChild(
      el(
        "div",
        { className: "fb-ptw-card" },
        el("strong", null, "Private intelligence unavailable: "),
        el("span", null, String((err && err.message) || err))
      )
    );
  }

  // Open the global drawer directly on a specific dossier, source excerpt, or tab.
  function openDrawerOn(action) {
    if (!drawerEl) return;
    backdropEl.classList.add("open");
    drawerEl.classList.add("open");
    if (typeof action === "function") {
      renderDrawerTabs();
      action(bodyEl);
    } else {
      selectTab(action || activeTab);
    }
  }

  // ---------------------------------------------------------------------------
  // Shared view renderers (used both inline in Fieldbook sections AND in drawer)
  // ---------------------------------------------------------------------------

  async function renderHubView(container) {
    renderLoading(container, "Loading private dataset coverage...");
    try {
      const data = await getHub();
      clear(container);
      const c = data.counts || {};
      const kpis = [
        ["Competitors", c.competitors],
        ["Unit Prices", c.price_ledger],
        ["Contracts", c.contracts],
        ["Opportunities", c.opportunities],
        ["Facilities", c.facilities],
        ["Parent Margins", c.parent_margins],
        ["Claims", c.claims],
        ["Sources", c.sources],
        ["Open Calibration", data.open_calibration],
      ];
      container.appendChild(
        el(
          "div",
          { className: "fb-ptw-kpis" },
          ...kpis.map(([lbl, val]) =>
            el(
              "div",
              { className: "fb-ptw-kpi" },
              el("div", { className: "fb-ptw-kpi-val" }, val ?? 0),
              el("div", { className: "fb-ptw-kpi-lbl" }, lbl)
            )
          )
        )
      );
      if (data.caveat) {
        container.appendChild(el("div", { className: "fb-ptw-note" }, data.caveat));
      }
      if (data.caliber_groups && data.caliber_groups.length) {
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
        for (const g of data.caliber_groups) {
          tb.appendChild(
            el(
              "tr",
              null,
              el("td", null, g.caliber_group),
              el("td", { className: "fb-ptw-num" }, g.obs_count),
              el("td", { className: "fb-ptw-num" }, fmtUsd(g.min_unit_usd)),
              el("td", { className: "fb-ptw-num" }, fmtUsd(g.max_unit_usd))
            )
          );
        }
        tbl.appendChild(tb);
        container.appendChild(el("div", { className: "fb-ptw-table-wrap" }, tbl));
      }
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderCompetitorsView(container, q = "") {
    renderLoading(container, "Loading competitor dossiers...");
    try {
      await getHub().catch(() => {});
      const qs = q ? `?q=${encodeURIComponent(q)}` : "";
      const data = await api(`/api/ptw/competitors${qs}`);
      clear(container);

      const input = el("input", {
        type: "search",
        className: "fb-ptw-input",
        placeholder: "Filter competitors...",
        value: q,
      });
      input.addEventListener("keydown", (ev) => {
        if (ev.key === "Enter") renderCompetitorsView(container, input.value);
      });
      container.appendChild(
        el(
          "div",
          { className: "fb-ptw-bar" },
          input,
          el(
            "button",
            { type: "button", className: "fb-ptw-btn", onClick: () => renderCompetitorsView(container, input.value) },
            "Filter"
          ),
          el("span", { className: "fb-ptw-sub" }, `${(data.items || []).length} competitors`)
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
                {
                  type: "button",
                  className: "fb-ptw-btn",
                  onClick: () => openDrawerOn((c) => renderCompetitorDossier(c, f.firm_id)),
                },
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
      container.appendChild(el("div", { className: "fb-ptw-table-wrap" }, tbl));
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderCompetitorDossier(container, firmId) {
    renderLoading(container, `Loading dossier for ${firmId}...`);
    try {
      await getHub().catch(() => {});
      const data = await api(`/api/ptw/competitors/${encodeURIComponent(firmId)}`);
      const c = data.competitor;
      clear(container);

      container.appendChild(
        el(
          "div",
          { className: "fb-ptw-bar" },
          el(
            "button",
            { type: "button", className: "fb-ptw-btn", onClick: () => renderCompetitorsView(container) },
            "← All competitors"
          )
        )
      );

      container.appendChild(
        el(
          "div",
          { className: "fb-ptw-card" },
          el("h3", { style: "margin:0 0 6px" }, c.display_name),
          el(
            "p",
            { className: "fb-ptw-sub" },
            `ID: ${c.firm_id} · Parent: ${c.parent || "—"} (${c.parent_country || "—"}) · Tier: ${c.tier || "—"} · Families: ${c.families || "—"}`
          ),
          c.notes ? el("p", null, c.notes) : null
        )
      );

      if (data.prices && data.prices.length) {
        container.appendChild(el("h4", null, `Unit-Price Observations (${data.prices.length})`));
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
                      { type: "button", className: "fb-ptw-btn", onClick: () => renderSourceView(container, p.source_id) },
                      p.source_id
                    )
                  : "—"
              )
            )
          );
        }
        tbl.appendChild(tb);
        container.appendChild(el("div", { className: "fb-ptw-table-wrap" }, tbl));
      }

      if (data.claims && data.claims.length) {
        container.appendChild(el("h4", null, `Cited Claims (${data.claims.length})`));
        for (const cl of data.claims.slice(0, 20)) {
          const actions = [];
          if (cl.source_id) {
            actions.push(
              el(
                "button",
                { type: "button", className: "fb-ptw-btn", onClick: () => renderSourceView(container, cl.source_id) },
                `Source ${cl.source_id}`
              )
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
                        body: { claim_ids: [cl.claim_id], status: "verified", rationale: "Verified in Fieldbook" },
                      });
                      renderCompetitorDossier(container, firmId);
                    } catch (err) {
                      renderError(container, err);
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
                      renderCompetitorDossier(container, firmId);
                    } catch (err) {
                      renderError(container, err);
                    }
                  },
                },
                "Flag stale"
              )
            );
          }
          container.appendChild(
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

      if (currentRole === "owner" || currentRole === "lead") {
        const noteInput = el("textarea", {
          className: "fb-ptw-textarea",
          placeholder: "Add private analyst note for this competitor...",
        });
        container.appendChild(
          el(
            "div",
            { className: "fb-ptw-card" },
            el("h4", { style: "margin:0 0 6px" }, "Private Analyst Notes"),
            ...(data.notes || []).map((n) => el("p", null, el("strong", null, `${n.author}: `), n.body)),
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
                      renderCompetitorDossier(container, firmId);
                    } catch (err) {
                      renderError(container, err);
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
      renderError(container, err);
    }
  }

  async function renderPricesView(container, filters = {}) {
    renderLoading(container, "Loading unit-price ledger...");
    try {
      const qs = new URLSearchParams();
      if (filters.q) qs.set("q", filters.q);
      if (filters.caliber_group) qs.set("caliber_group", filters.caliber_group);
      qs.set("limit", String(filters.limit || 60));
      const data = await api(`/api/ptw/price-ledger?${qs.toString()}`);
      clear(container);

      const qIn = el("input", {
        type: "search",
        className: "fb-ptw-input",
        placeholder: "Search model, contractor, notes...",
        value: filters.q || "",
      });
      const calIn = el("input", {
        type: "search",
        className: "fb-ptw-input",
        placeholder: "Segment filter...",
        value: filters.caliber_group || "",
      });
      const runFilter = () => renderPricesView(container, { q: qIn.value, caliber_group: calIn.value, limit: filters.limit });
      qIn.addEventListener("keydown", (ev) => { if (ev.key === "Enter") runFilter(); });
      calIn.addEventListener("keydown", (ev) => { if (ev.key === "Enter") runFilter(); });

      container.appendChild(
        el(
          "div",
          { className: "fb-ptw-bar" },
          qIn,
          calIn,
          el("button", { type: "button", className: "fb-ptw-btn", onClick: runFilter }, "Filter"),
          el(
            "a",
            {
              className: "fb-ptw-btn",
              href: `/api/ptw/export/price-ledger.csv${calIn.value ? `?caliber_group=${encodeURIComponent(calIn.value)}` : ""}`,
              download: "price-ledger.csv",
            },
            "Export CSV"
          ),
          el("span", { className: "fb-ptw-sub" }, `Showing ${(data.items || []).length} of ${data.total ?? 0}`)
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
            el("th", null, "FY"),
            el("th", null, "Segment"),
            el("th", null, "Model"),
            el("th", null, "Contractor"),
            el("th", { className: "fb-ptw-num" }, "Unit USD"),
            el("th", { className: "fb-ptw-num" }, "Qty"),
            el("th", null, "Basis"),
            el("th", null, "Source")
          )
        )
      );
      const tb = el("tbody");
      for (const p of data.items || []) {
        tb.appendChild(
          el(
            "tr",
            null,
            el("td", null, p.fiscal_year || "—"),
            el("td", null, p.caliber_group || "—"),
            el("td", null, p.round_model || "—"),
            el("td", null, p.contractor || "—"),
            el("td", { className: "fb-ptw-num" }, fmtUsd(p.unit_cost_usd)),
            el("td", { className: "fb-ptw-num" }, p.quantity_each ?? "—"),
            el("td", null, el("span", { className: "fb-ptw-pill" }, p.money_basis || "—")),
            el(
              "td",
              null,
              p.source_id
                ? el(
                    "button",
                    {
                      type: "button",
                      className: "fb-ptw-btn",
                      onClick: () => openDrawerOn((c) => renderSourceView(c, p.source_id)),
                    },
                    p.source_id
                  )
                : "—"
            )
          )
        );
      }
      tbl.appendChild(tb);
      container.appendChild(el("div", { className: "fb-ptw-table-wrap" }, tbl));
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderOpportunitiesView(container) {
    renderLoading(container, "Loading opportunities pipeline...");
    try {
      const data = await api("/api/ptw/opportunities");
      clear(container);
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
      container.appendChild(el("div", { className: "fb-ptw-table-wrap" }, tbl));
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderContractsView(container, q = "") {
    renderLoading(container, "Loading awarded contracts...");
    try {
      const qs = q ? `?q=${encodeURIComponent(q)}&limit=60` : "?limit=60";
      const data = await api(`/api/ptw/contracts${qs}`);
      clear(container);

      const input = el("input", {
        type: "search",
        className: "fb-ptw-input",
        placeholder: "Filter contractor, PIID, family...",
        value: q,
      });
      input.addEventListener("keydown", (ev) => {
        if (ev.key === "Enter") renderContractsView(container, input.value);
      });
      container.appendChild(
        el(
          "div",
          { className: "fb-ptw-bar" },
          input,
          el("button", { type: "button", className: "fb-ptw-btn", onClick: () => renderContractsView(container, input.value) }, "Filter"),
          el("span", { className: "fb-ptw-sub" }, `${(data.items || []).length} contracts`)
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
            el("th", null, "Signed"),
            el("th", null, "PIID"),
            el("th", null, "Contractor"),
            el("th", null, "Family"),
            el("th", null, "Pricing"),
            el("th", { className: "fb-ptw-num" }, "Obligated"),
            el("th", { className: "fb-ptw-num" }, "Potential"),
            el("th", null, "Competed")
          )
        )
      );
      const tb = el("tbody");
      for (const ct of data.items || []) {
        tb.appendChild(
          el(
            "tr",
            null,
            el("td", null, ct.date_signed || "—"),
            el("td", null, ct.piid || ct.contract_id || "—"),
            el("td", null, ct.contractor || "—"),
            el("td", null, ct.family || ct.caliber_class || "—"),
            el("td", null, el("span", { className: "fb-ptw-pill" }, ct.pricing_type || "—")),
            el("td", { className: "fb-ptw-num" }, fmtUsd(ct.obligated_usd)),
            el("td", { className: "fb-ptw-num" }, fmtUsd(ct.potential_value_usd)),
            el("td", null, ct.extent_competed || "—")
          )
        );
      }
      tbl.appendChild(tb);
      container.appendChild(el("div", { className: "fb-ptw-table-wrap" }, tbl));
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderFacilitiesView(container) {
    renderLoading(container, "Loading competitor facilities...");
    try {
      const data = await api("/api/ptw/facilities");
      clear(container);
      const tbl = el("table", { className: "fb-ptw-table" });
      tbl.appendChild(
        el(
          "thead",
          null,
          el(
            "tr",
            null,
            el("th", null, "Facility"),
            el("th", null, "Location"),
            el("th", null, "Type"),
            el("th", null, "Arrangement"),
            el("th", null, "Operator / Owner"),
            el("th", null, "Products"),
            el("th", null, "Status")
          )
        )
      );
      const tb = el("tbody");
      for (const f of data.items || []) {
        tb.appendChild(
          el(
            "tr",
            null,
            el("td", null, el("strong", null, f.facility_name || f.facility_id || "—")),
            el("td", null, f.location || "—"),
            el("td", null, f.facility_type || "—"),
            el("td", null, el("span", { className: "fb-ptw-pill" }, f.operating_arrangement || "—")),
            el("td", null, [f.operator, f.owner].filter(Boolean).join(" / ") || "—"),
            el("td", null, f.products || "—"),
            el("td", null, f.status || "—")
          )
        );
      }
      tbl.appendChild(tb);
      container.appendChild(el("div", { className: "fb-ptw-table-wrap" }, tbl));
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderMarginsView(container, q = "") {
    renderLoading(container, "Loading parent margin benchmarks...");
    try {
      const qs = q ? `?q=${encodeURIComponent(q)}` : "";
      const data = await api(`/api/ptw/margins${qs}`);
      clear(container);

      const input = el("input", {
        type: "search",
        className: "fb-ptw-input",
        placeholder: "Filter parent, segment, FY...",
        value: q,
      });
      input.addEventListener("keydown", (ev) => {
        if (ev.key === "Enter") renderMarginsView(container, input.value);
      });
      container.appendChild(
        el(
          "div",
          { className: "fb-ptw-bar" },
          input,
          el("button", { type: "button", className: "fb-ptw-btn", onClick: () => renderMarginsView(container, input.value) }, "Filter"),
          el("span", { className: "fb-ptw-sub" }, `${(data.items || []).length} observations`)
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
            el("th", null, "Parent"),
            el("th", null, "Segment"),
            el("th", null, "FY"),
            el("th", { className: "fb-ptw-num" }, "Sales"),
            el("th", { className: "fb-ptw-num" }, "Operating Income"),
            el("th", { className: "fb-ptw-num" }, "Margin"),
            el("th", null, "Measure")
          )
        )
      );
      const tb = el("tbody");
      for (const m of data.items || []) {
        const unit = [m.currency, m.unit].filter(Boolean).join(" ");
        tb.appendChild(
          el(
            "tr",
            null,
            el("td", null, el("strong", null, m.parent || "—")),
            el("td", null, m.segment || "—"),
            el("td", null, m.fiscal_year || "—"),
            el("td", { className: "fb-ptw-num" }, m.sales ? `${m.sales}${unit ? ` ${unit}` : ""}` : "—"),
            el("td", { className: "fb-ptw-num" }, m.operating_income || "—"),
            el("td", { className: "fb-ptw-num" }, fmtPct(m.margin_pct)),
            el("td", null, el("span", { className: "fb-ptw-pill" }, m.income_measure || "—"))
          )
        );
      }
      tbl.appendChild(tb);
      container.appendChild(el("div", { className: "fb-ptw-table-wrap" }, tbl));
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderContradictionsView(container) {
    renderLoading(container, "Loading active contradictions...");
    try {
      const data = await api("/api/ptw/contradictions");
      clear(container);
      const items = data.items || [];
      if (!items.length) {
        container.appendChild(el("p", { className: "fb-ptw-sub" }, "No active contradictions."));
        return;
      }
      for (const c of items.slice(0, 30)) {
        container.appendChild(
          el(
            "div",
            { className: "fb-ptw-card" },
            el(
              "div",
              null,
              el("strong", null, `${c.contradiction_id || "—"}: ${c.topic || ""}`),
              " ",
              el("span", { className: "fb-ptw-pill" }, c.status || "open")
            ),
            c.conflict_description ? el("p", null, c.conflict_description) : null,
            c.working_interpretation
              ? el("p", { className: "fb-ptw-sub" }, `Working interpretation: ${c.working_interpretation}`)
              : null,
            c.decision_impact ? el("p", { className: "fb-ptw-sub" }, `Decision impact: ${c.decision_impact}`) : null
          )
        );
      }
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderCalibrationView(container) {
    renderLoading(container, "Loading private calibration questions...");
    try {
      await getHub().catch(() => {});
      const data = await api("/api/ptw/calibration");
      clear(container);
      container.appendChild(
        el(
          "div",
          { className: "fb-ptw-note" },
          "Answers save directly to the private Postgres database behind RLS and are never committed to public git."
        )
      );
      for (const q of data.items || []) {
        const ta = el("textarea", {
          className: "fb-ptw-textarea",
          placeholder: "Enter internal calibration answer...",
        });
        ta.value = q.answer || "";
        const statusMsg = el(
          "span",
          { className: "fb-ptw-sub" },
          q.answered_by ? `Last updated by ${q.answered_by}` : ""
        );
        const card = el(
          "div",
          { className: "fb-ptw-card" },
          el(
            "div",
            null,
            el("strong", null, `${q.question_id}: ${q.input_name}`),
            " ",
            el("span", { className: "fb-ptw-pill" }, q.status)
          ),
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
                        statusMsg.textContent = `Save failed: ${(err && err.message) || err}`;
                      }
                    },
                  },
                  "Save privately"
                )
              : null,
            statusMsg
          )
        );
        container.appendChild(card);
      }
    } catch (err) {
      renderError(container, err);
    }
  }

  function renderSearchView(container, initialQ = "") {
    clear(container);
    const input = el("input", {
      type: "search",
      className: "fb-ptw-input",
      placeholder: "Search private competitors, unit prices, claims, opportunities...",
      value: initialQ,
    });
    const resultsWrap = el("div");
    const run = async () => {
      if (input.value.trim().length < 2) return;
      clear(resultsWrap);
      resultsWrap.appendChild(el("p", { className: "fb-ptw-sub" }, "Searching..."));
      try {
        const data = await api(`/api/ptw/search?q=${encodeURIComponent(input.value.trim())}&limit=30`);
        clear(resultsWrap);
        if (!data.results || !data.results.length) {
          resultsWrap.appendChild(el("p", { className: "fb-ptw-sub" }, "No matching private records."));
          return;
        }
        for (const r of data.results) {
          const btn =
            r.kind === "competitor"
              ? el(
                  "button",
                  {
                    type: "button",
                    className: "fb-ptw-btn",
                    onClick: () => openDrawerOn((c) => renderCompetitorDossier(c, r.id)),
                  },
                  "Open dossier"
                )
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
        resultsWrap.appendChild(el("p", null, String((err && err.message) || err)));
      }
    };
    input.addEventListener("keydown", (ev) => {
      if (ev.key === "Enter") run();
    });
    container.appendChild(
      el(
        "div",
        { className: "fb-ptw-bar" },
        input,
        el("button", { type: "button", className: "fb-ptw-btn fb-ptw-btn-primary", onClick: run }, "Search")
      ),
      resultsWrap
    );
    if (initialQ.trim().length >= 2) run();
  }

  async function renderSourceView(container, sourceId, windowNum = 1) {
    renderLoading(container, `Loading source ${sourceId}...`);
    try {
      const data = await api(`/api/ptw/sources/${encodeURIComponent(sourceId)}?window=${windowNum}`);
      const s = data.source;
      clear(container);
      container.appendChild(
        el(
          "div",
          { className: "fb-ptw-bar" },
          el("button", { type: "button", className: "fb-ptw-btn", onClick: () => selectTab(activeTab) }, "← Back")
        ),
        el(
          "div",
          { className: "fb-ptw-card" },
          el("h3", { style: "margin:0 0 6px" }, `${s.source_id}: ${s.title || ""}`),
          el(
            "p",
            { className: "fb-ptw-sub" },
            `Publisher: ${s.publisher || "—"} · Type: ${s.source_type || "—"} · Retrieved: ${s.retrieved_at || "—"} · SHA-256: ${(s.source_sha256 || "").slice(0, 16)}`
          )
        )
      );
      if (data.excerpt) {
        const ex = data.excerpt;
        container.appendChild(
          el(
            "div",
            { className: "fb-ptw-bar" },
            el("span", { className: "fb-ptw-sub" }, `Lines ${ex.start_line}–${ex.end_line} of ${ex.total_lines} (${ex.file})`),
            windowNum > 1
              ? el("button", { type: "button", className: "fb-ptw-btn", onClick: () => renderSourceView(container, sourceId, windowNum - 1) }, "Prev 50")
              : null,
            ex.end_line < ex.total_lines
              ? el("button", { type: "button", className: "fb-ptw-btn", onClick: () => renderSourceView(container, sourceId, windowNum + 1) }, "Next 50")
              : null
          ),
          el("pre", { className: "fb-ptw-pre" }, ex.text)
        );
      } else {
        container.appendChild(el("p", { className: "fb-ptw-sub" }, "No plain-text snapshot excerpt available for this source."));
      }
    } catch (err) {
      renderError(container, err);
    }
  }

  function renderPanelById(container, panelId) {
    if (panelId === "hub") return renderHubView(container);
    if (panelId === "competitors") return renderCompetitorsView(container);
    if (panelId === "prices") return renderPricesView(container);
    if (panelId === "opportunities") return renderOpportunitiesView(container);
    if (panelId === "contracts") return renderContractsView(container);
    if (panelId === "facilities") return renderFacilitiesView(container);
    if (panelId === "margins") return renderMarginsView(container);
    if (panelId === "contradictions") return renderContradictionsView(container);
    if (panelId === "calibration") return renderCalibrationView(container);
    if (panelId === "search") return renderSearchView(container);
  }

  // ---------------------------------------------------------------------------
  // Native Inline Hydration across Fieldbook surfaces
  // ---------------------------------------------------------------------------

  // 1. Home page: add live private-intelligence count badges onto Subject Area tiles.
  async function hydrateHomeTiles() {
    const tiles = document.querySelectorAll(".wk-areas .wk-tile[href]");
    if (!tiles.length) return;
    try {
      const hub = await getHub();
      const c = hub.counts || {};
      const badgeByArea = {
        mkt: c.competitors ? `${c.competitors} competitors · ${c.contradictions || 0} contradictions` : null,
        est: c.price_ledger ? `${c.price_ledger} unit prices · ${hub.open_calibration || 0} open Qs` : null,
        prg: c.opportunities ? `${c.opportunities} opportunities · ${c.contracts || 0} contracts` : null,
        ctf: c.contracts ? `${c.contracts} awarded contracts` : null,
        ind: c.facilities ? `${c.facilities} competitor facilities` : null,
        sup: c.facilities ? `${c.facilities} facilities · ${c.competitors || 0} firms` : null,
        fpa: c.parent_margins ? `${c.parent_margins} parent margin rows` : null,
        mna: c.parent_margins ? `${c.parent_margins} margins · ${c.competitors || 0} firms` : null,
        rte: c.parent_margins ? `${c.parent_margins} margin benchmarks` : null,
        fnd: c.calibration_questions ? `${hub.open_calibration || 0} open private Qs` : null,
      };
      for (const tile of tiles) {
        const href = tile.getAttribute("href") || "";
        const m = href.match(/(?:^|\/)a\/([a-z]{3})\.html$/);
        if (!m) continue;
        const label = badgeByArea[m[1]];
        if (label) {
          tile.appendChild(el("span", { className: "fb-ptw-tile-badge" }, `Private intel: ${label}`));
        }
      }
    } catch {
      // Unauthenticated or broker unavailable: keep static tiles untouched.
    }
  }

  // 2. Subject Area pages (.wk-area[data-area="..."]): weave live company/market intel inline.
  function hydrateAreaSection() {
    const areaEl = document.querySelector(".wk-area[data-area]");
    if (!areaEl) return;
    const code = (areaEl.getAttribute("data-area") || "").toLowerCase();
    const spec = AREA_PANELS[code];
    if (!spec) return;

    const panelBody = el("div");
    let currentPanel = spec.panels[0].id;
    const subtabsBar = el("div", { className: "fb-ptw-subtabs" });

    const renderSubtabs = () => {
      clear(subtabsBar);
      for (const p of spec.panels) {
        subtabsBar.appendChild(
          el(
            "button",
            {
              type: "button",
              className: `fb-ptw-subtab${p.id === currentPanel ? " active" : ""}`,
              onClick: () => {
                currentPanel = p.id;
                renderSubtabs();
                renderPanelById(panelBody, currentPanel);
              },
            },
            p.label
          )
        );
      }
    };

    const section = el(
      "section",
      { className: "fb-ptw-section", "aria-label": spec.title },
      el(
        "div",
        { className: "fb-ptw-section-head" },
        el(
          "h2",
          { className: "fb-ptw-section-title" },
          spec.title,
          el("span", { className: "fb-ptw-badge" }, "Live Private DB")
        ),
        el(
          "button",
          { type: "button", className: "fb-ptw-btn", onClick: () => openDrawerOn(currentPanel) },
          "Open full workbench"
        )
      ),
      spec.panels.length > 1 ? subtabsBar : null,
      panelBody
    );

    // Insert right after the jump nav or lead paragraph so live company data leads the section.
    const anchor = areaEl.querySelector(".wk-jump") || areaEl.querySelector(".wk-lead") || areaEl.querySelector(".wk-h1");
    if (anchor && anchor.nextSibling) {
      areaEl.insertBefore(section, anchor.nextSibling);
    } else {
      areaEl.appendChild(section);
    }

    if (spec.panels.length > 1) renderSubtabs();
    renderPanelById(panelBody, currentPanel);
  }

  // 3. Individual Article pages (.wk-art): add a contextual fold for live private intelligence.
  function hydrateArticleFold() {
    const artEl = document.querySelector(".wk-art .wk-text");
    if (!artEl) return;
    const pathMatch = window.location.pathname.match(/\/p\/([a-z]{3})-/);
    if (!pathMatch) return;
    const areaCode = pathMatch[1].toLowerCase();
    const spec = AREA_PANELS[areaCode];
    if (!spec) return;

    const heading = (artEl.querySelector(".wk-h1") && artEl.querySelector(".wk-h1").textContent || "").trim();
    const foldBody = el("div", { className: "fb-ptw-inline-fold-body" });
    let loaded = false;

    const fold = el(
      "details",
      { className: "fb-ptw-inline-fold" },
      el(
        "summary",
        null,
        el("span", null, `Company & Market Intelligence (${spec.panels[0].label})`),
        el("span", { className: "fb-ptw-badge" }, "Live Private DB")
      ),
      foldBody
    );

    fold.addEventListener("toggle", async () => {
      if (!fold.open || loaded) return;
      loaded = true;
      renderLoading(foldBody, "Loading related private intelligence...");
      try {
        // Extract significant query terms from the article title for contextual matching.
        const words = heading
          .replace(/[^A-Za-z0-9\s-]/g, " ")
          .split(/\s+/)
          .filter((w) => w.length >= 4)
          .slice(0, 3);
        const query = words.join(" ");
        let matches = [];
        if (query.length >= 4) {
          const searchRes = await api(`/api/ptw/search?q=${encodeURIComponent(query)}&limit=8`).catch(() => null);
          if (searchRes && Array.isArray(searchRes.results)) {
            matches = searchRes.results;
          }
        }
        clear(foldBody);
        if (matches.length) {
          foldBody.appendChild(
            el("p", { className: "fb-ptw-sub" }, `Private records matching "${query}":`)
          );
          for (const r of matches) {
            const btn =
              r.kind === "competitor"
                ? el(
                    "button",
                    {
                      type: "button",
                      className: "fb-ptw-btn",
                      onClick: () => openDrawerOn((c) => renderCompetitorDossier(c, r.id)),
                    },
                    "Open dossier"
                  )
                : null;
            foldBody.appendChild(
              el(
                "div",
                { className: "fb-ptw-card" },
                el("div", null, el("span", { className: "fb-ptw-pill" }, r.kind), " ", el("strong", null, r.title)),
                el("p", { className: "fb-ptw-sub" }, `${r.id} · ${r.snippet}`),
                btn
              )
            );
          }
        } else {
          renderPanelById(foldBody, spec.panels[0].id);
        }
        foldBody.appendChild(
          el(
            "div",
            { className: "fb-ptw-bar" },
            el(
              "button",
              { type: "button", className: "fb-ptw-btn", onClick: () => openDrawerOn(spec.panels[0].id) },
              `Open full ${spec.panels[0].label}`
            )
          )
        );
      } catch (err) {
        renderError(foldBody, err);
      }
    });

    const refs = artEl.querySelector(".wk-refs");
    if (refs) {
      artEl.insertBefore(fold, refs);
    } else {
      artEl.appendChild(fold);
    }
  }

  // 4. Search page (search.html): run private PTW search alongside static library search.
  function hydrateSearchPage() {
    const input = document.getElementById("fb:search-q");
    const out = document.getElementById("fb:search-out");
    if (!input || !out) return;

    const ptwBox = el("section", { className: "fb-ptw-search-section", hidden: "" });
    const ptwList = el("div");
    ptwBox.appendChild(
      el("h2", null, "Private Intelligence matches", el("span", { className: "fb-ptw-badge" }, "Live Private DB")),
      ptwList
    );
    out.insertBefore(ptwBox, out.firstChild);

    let timer = null;
    let seq = 0;

    const runSearch = async (rawQ) => {
      const q = String(rawQ || "").trim();
      if (q.length < 2) {
        ptwBox.setAttribute("hidden", "");
        return;
      }
      const mySeq = ++seq;
      ptwBox.removeAttribute("hidden");
      renderLoading(ptwList, `Searching private intelligence for "${q}"...`);
      try {
        const data = await api(`/api/ptw/search?q=${encodeURIComponent(q)}&limit=12`);
        if (mySeq !== seq) return;
        clear(ptwList);
        const results = (data && data.results) || [];
        if (!results.length) {
          ptwList.appendChild(el("p", { className: "fb-ptw-sub" }, "No matching private records."));
          return;
        }
        for (const r of results) {
          const btn =
            r.kind === "competitor"
              ? el(
                  "button",
                  {
                    type: "button",
                    className: "fb-ptw-btn",
                    onClick: () => openDrawerOn((c) => renderCompetitorDossier(c, r.id)),
                  },
                  "Open dossier"
                )
              : null;
          ptwList.appendChild(
            el(
              "div",
              { className: "fb-ptw-card" },
              el("div", null, el("span", { className: "fb-ptw-pill" }, r.kind), " ", el("strong", null, r.title)),
              el("p", { className: "fb-ptw-sub" }, `${r.id} · ${r.snippet}`),
              btn
            )
          );
        }
      } catch {
        if (mySeq !== seq) return;
        ptwBox.setAttribute("hidden", "");
      }
    };

    input.addEventListener("input", () => {
      clearTimeout(timer);
      timer = setTimeout(() => runSearch(input.value), 250);
    });

    const initial = new URLSearchParams(window.location.search).get("q") || input.value;
    if (initial && initial.trim().length >= 2) {
      runSearch(initial);
    }
  }

  // ---------------------------------------------------------------------------
  // Global Workbench Drawer
  // ---------------------------------------------------------------------------

  function renderDrawerTabs() {
    const bar = drawerEl.querySelector(".fb-ptw-tabs");
    clear(bar);
    for (const t of TABS) {
      bar.appendChild(
        el(
          "button",
          {
            type: "button",
            className: `fb-ptw-tab${t.id === activeTab ? " active" : ""}`,
            onClick: () => selectTab(t.id),
          },
          t.label
        )
      );
    }
  }

  function selectTab(tabId) {
    activeTab = tabId;
    renderDrawerTabs();
    renderPanelById(bodyEl, tabId);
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
      { className: "fb-ptw-drawer", role: "dialog", "aria-label": "Private Intelligence Workbench" },
      el(
        "div",
        { className: "fb-ptw-head" },
        el("div", null, el("h2", { className: "fb-ptw-title" }, "Private Intelligence Workbench"), subEl),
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

    // Hydrate native Fieldbook surfaces inline.
    hydrateHomeTiles();
    hydrateAreaSection();
    hydrateArticleFold();
    hydrateSearchPage();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
