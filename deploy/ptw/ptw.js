// Fieldbook Private Intelligence OS — Executive Command Center, PTW Modeler,
// Competitive Comparator, Pipeline Radar, and Native Section Hydration.
// Progressive enhancement under strict CSP (pure DOM builders, zero external resources).
// Talks exclusively to same-origin /api/ptw/* (proxied by Worker to private Data Broker).

(() => {
  "use strict";

  const SVG_NS = "http://www.w3.org/2000/svg";

  // First-class workspace routes injected into Fieldbook's sidebar and accessible via #intel/<route>
  const WORKSPACE_ROUTES = [
    { id: "command", label: "Command Center", countKey: null },
    { id: "modeler", label: "PTW Bid Modeler", countKey: "price_ledger" },
    { id: "bids", label: "Bid Workspaces", countKey: "bids" },
    { id: "competitors", label: "Competitors & Compare", countKey: "competitors" },
    { id: "pipeline", label: "Pipeline & Awards", countKey: "opportunities" },
    { id: "facilities", label: "Industrial Base", countKey: "facilities" },
    { id: "margins", label: "Peer Margins", countKey: "parent_margins" },
    { id: "calibration", label: "Calibration & Conflicts", countKey: "open_calibration" },
    { id: "ingest", label: "Data Freshness & Ingest", countKey: null },
  ];

  // Fieldbook regulatory pages linked directly from live analytical contexts
  const REG_GUIDES = {
    tina: { title: "Certified Cost or Pricing Data Threshold (TINA)", href: "/p/est-brief-certified-data-threshold.html" },
    tinaExceptions: { title: "Certified Data Exceptions (Adequate Price Competition / Commercial)", href: "/p/est-certified-data-exceptions.html" },
    fpepa: { title: "Economic Price Adjustment (FPEPA) Overview", href: "/p/est-overview-economic-price-adjustment.html" },
    ffp: { title: "Firm-Fixed-Price (FFP) Contracts", href: "/p/est-firm-fixed-price-contracts.html" },
    cas410: { title: "CAS 410 — Allocation of G&A Expenses", href: "/p/est-cas-410-ga-allocation-purpose.html" },
    contractTypes: { title: "Contract Type Definitions (FFP / FPEPA / CPFF / FPI)", href: "/p/est-contract-type-definitions.html" },
  };

  // Native area-to-module mapping so every Fieldbook section leads with live company/market intelligence
  const AREA_PANELS = {
    mkt: {
      title: "Competitive Landscape & Market Intelligence",
      workspace: "competitors",
      panels: [
        { id: "landscape", label: "Coverage Matrix" },
        { id: "compare", label: "Head-to-Head Compare" },
        { id: "contradictions", label: "Market Contradictions" },
      ],
    },
    est: {
      title: "Price-to-Win Modeler & Unit-Price Intelligence",
      workspace: "modeler",
      panels: [
        { id: "modeler", label: "PTW Bid Modeler & Curves" },
        { id: "prices", label: "Unit-Price Ledger" },
        { id: "calibration", label: "Calibration Inputs" },
      ],
    },
    prg: {
      title: "Active Opportunities & Awarded Contracts",
      workspace: "pipeline",
      panels: [
        { id: "pipeline", label: "Pipeline & Awards Radar" },
        { id: "opportunities", label: "Opportunities Table" },
        { id: "contracts", label: "Awarded Contracts" },
      ],
    },
    ctf: {
      title: "Awarded Contracts & Pricing-Type Mix",
      workspace: "pipeline",
      panels: [
        { id: "contracts", label: "Awarded Contracts" },
        { id: "pipeline", label: "Pricing & Competition Mix" },
      ],
    },
    ind: {
      title: "Industrial Base Footprint & Capacity",
      workspace: "facilities",
      panels: [{ id: "facilities", label: "Facilities & Arrangements" }],
    },
    sup: {
      title: "Industrial Base Facilities & Supplier Landscape",
      workspace: "facilities",
      panels: [
        { id: "facilities", label: "Facilities & Capacity" },
        { id: "landscape", label: "Competitor Coverage" },
      ],
    },
    fpa: {
      title: "Peer Operating Margin Benchmarks & Calibration",
      workspace: "margins",
      panels: [
        { id: "margins", label: "Peer Margins Chart" },
        { id: "calibration", label: "Calibration Inputs" },
      ],
    },
    mna: {
      title: "Peer Margins, Competitors & Strategic Conflicts",
      workspace: "margins",
      panels: [
        { id: "margins", label: "Peer Margins Chart" },
        { id: "compare", label: "Head-to-Head Compare" },
        { id: "contradictions", label: "Contradictions" },
      ],
    },
    rte: {
      title: "Peer Operating Margin Benchmarks",
      workspace: "margins",
      panels: [{ id: "margins", label: "Peer Margins Chart" }],
    },
    fnd: {
      title: "Company Calibration Readiness & Evidence Base",
      workspace: "calibration",
      panels: [
        { id: "calibration", label: "Calibration Readiness" },
        { id: "contradictions", label: "Contradictions Queue" },
      ],
    },
  };

  let currentRole = "reader";
  let cachedCommand = null;
  let cachedOpportunities = null;
  let selectedCompareIds = [];
  let selectedBidId = null;
  let modelerSkipAutoSeed = false;
  let modelerState = {
    caliberGroup: "artillery",
    roundModel: "",
    qty: 10000,
    directMaterial: 180,
    directLabor: 65,
    fringePct: 32,
    overheadPct: 35,
    gaPct: 12,
    comPct: 1.5,
    targetFeePct: 14,
    walkAwayPct: 8,
  };
  let modelerProvenance = {
    qty: "estimate",
    directMaterial: "estimate",
    directLabor: "estimate",
    fringePct: "estimate",
    overheadPct: "estimate",
    gaPct: "estimate",
    comPct: "estimate",
    targetFeePct: "estimate",
    walkAwayPct: "estimate",
  };

  let drawerEl = null;
  let backdropEl = null;
  let bodyEl = null;
  let subEl = null;
  let activeDrawerTab = "command";
  let mainWorkspaceHost = null;
  let staticMainChildren = [];
  const sidebarCountEls = {};

  function updateSidebarCount(countKey, value) {
    const em = sidebarCountEls[countKey];
    if (!em || !em.isConnected) return;
    if (value === null || value === undefined || value === "") {
      em.textContent = "";
    } else if (typeof value === "number") {
      em.textContent = fmtInt(value);
    } else {
      em.textContent = String(value);
    }
  }

  function refreshBidsSidebarCount() {
    return api("/api/ptw/bids")
      .then((bRes) => {
        const n = bRes && (bRes.count ?? (Array.isArray(bRes.items) ? bRes.items.length : null));
        if (n != null) updateSidebarCount("bids", Number(n));
      })
      .catch(() => {});
  }

  // ---------------------------------------------------------------------------
  // Safe DOM & SVG Builders (pure DOM nodes, zero HTML string injection)
  // ---------------------------------------------------------------------------

  function el(tag, attrs, ...children) {
    const node = document.createElement(tag);
    if (attrs) {
      for (const [k, v] of Object.entries(attrs)) {
        if (v === null || v === undefined) continue;
        if (k === "className") node.className = v;
        else if (k === "value") node.value = String(v);
        else if (k === "checked") node.checked = Boolean(v);
        else if (k === "disabled") node.disabled = Boolean(v);
        else if (k.startsWith("on") && typeof v === "function") {
          node.addEventListener(k.slice(2).toLowerCase(), v);
        } else {
          node.setAttribute(k, String(v));
        }
      }
    }
    for (const child of children) {
      if (child === null || child === undefined || child === false) continue;
      if (Array.isArray(child)) {
        for (const c of child) {
          if (c !== null && c !== undefined && c !== false) {
            node.append(typeof c === "string" || typeof c === "number" ? document.createTextNode(String(c)) : c);
          }
        }
      } else if (typeof child === "string" || typeof child === "number") {
        node.append(document.createTextNode(String(child)));
      } else {
        node.append(child);
      }
    }
    return node;
  }

  function svgEl(tag, attrs, ...children) {
    const node = document.createElementNS(SVG_NS, tag);
    if (attrs) {
      for (const [k, v] of Object.entries(attrs)) {
        if (v !== null && v !== undefined) node.setAttribute(k, String(v));
      }
    }
    for (const child of children) {
      if (child === null || child === undefined) continue;
      if (typeof child === "string" || typeof child === "number") {
        node.append(document.createTextNode(String(child)));
      } else {
        node.append(child);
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
    const abs = Math.abs(n);
    if (abs >= 1_000_000_000) return "$" + (n / 1_000_000_000).toLocaleString("en-US", { maximumFractionDigits: 2 }) + "B";
    if (abs >= 1_000_000) return "$" + (n / 1_000_000).toLocaleString("en-US", { maximumFractionDigits: 2 }) + "M";
    if (abs >= 1_000) return "$" + n.toLocaleString("en-US", { maximumFractionDigits: 0 });
    return "$" + n.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  }

  function fmtExactUsd(v) {
    if (v === null || v === undefined || Number.isNaN(Number(v))) return "—";
    return "$" + Number(v).toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  }

  function fmtInt(v) {
    if (v === null || v === undefined || Number.isNaN(Number(v))) return "—";
    return Math.round(Number(v)).toLocaleString("en-US");
  }

  function fmtPct(v) {
    if (v === null || v === undefined || Number.isNaN(Number(v))) return "—";
    return Number(v).toFixed(1) + "%";
  }

  function capFirst(s) {
    const str = String(s || "");
    return str ? str.charAt(0).toUpperCase() + str.slice(1) : "";
  }

  function safeExternalHref(url) {
    const s = String(url || "").trim();
    return /^https:\/\/[A-Za-z0-9._~:/?#[\]@!$&'()*+,;=%-]+$/.test(s) ? s : null;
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
      let detail = data && (data.detail ?? data.error);
      if (Array.isArray(detail)) {
        detail = detail
          .map((d) => (typeof d === "string" ? d : (d && (d.msg || d.message)) || JSON.stringify(d)))
          .join("; ");
      } else if (detail && typeof detail === "object") {
        detail = detail.msg || detail.message || JSON.stringify(detail);
      }
      const msg = detail ? String(detail) : `HTTP ${resp.status}`;
      throw new Error(msg);
    }
    return data;
  }

  async function getCommandData(force = false) {
    if (cachedCommand && !force) return cachedCommand;
    const data = await api("/api/ptw/analytics/command");
    cachedCommand = data;
    currentRole = data.role || "reader";
    if (!selectedCompareIds.length && Array.isArray(data.top_competitors)) {
      selectedCompareIds = data.top_competitors.slice(0, 3).map((c) => c.firm_id);
    }
    if (subEl) {
      subEl.textContent = `Role: ${currentRole} · Scope: ${(data.scope_tiers || []).join(", ")}`;
    }
    return data;
  }

  function renderLoading(container, msg) {
    clear(container);
    container.append(el("p", { className: "fb-ptw-sub" }, msg || "Loading private intelligence..."));
  }

  function renderError(container, err) {
    clear(container);
    container.append(
      el(
        "div",
        { className: "fb-ptw-card" },
        el("strong", null, "Private intelligence unavailable: "),
        el("span", null, String((err && err.message) || err))
      )
    );
  }

  // ---------------------------------------------------------------------------
  // Crisp Native SVG Visualizations (zero external libraries, CSP-safe)
  // ---------------------------------------------------------------------------

  function buildHorizontalBarSvg(items, opts = {}) {
    // items: [{ label, sublabel, value, valueText, tone }]
    const width = opts.width || 560;
    const rowH = opts.rowH || 30;
    const padL = opts.padL || 168;
    const padR = opts.padR || 72;
    const padT = 8;
    const height = Math.max(60, padT + items.length * rowH + 8);
    const maxVal = Math.max(0.001, ...items.map((d) => Number(d.value) || 0));
    const barMaxW = Math.max(60, width - padL - padR);

    const svg = svgEl("svg", {
      class: "fb-chart-svg",
      viewBox: `0 0 ${width} ${height}`,
      role: "img",
      "aria-label": opts.ariaLabel || "Comparison bar chart",
    });

    items.forEach((item, idx) => {
      const y = padT + idx * rowH;
      const val = Math.max(0, Number(item.value) || 0);
      const barW = Math.max(3, (val / maxVal) * barMaxW);
      const fill =
        item.tone === "ok"
          ? "var(--color-ok, #1d6f47)"
          : item.tone === "warn"
            ? "var(--color-warn, #8a5600)"
            : "var(--color-accent, #1c4d8f)";

      const g = svgEl("g", opts.onClick ? { class: "fb-u-clickable" } : null);
      if (opts.onClick) {
        g.addEventListener("click", () => opts.onClick(item));
      }
      g.append(
        svgEl(
          "text",
          {
            x: padL - 8,
            y: y + 17,
            "text-anchor": "end",
            "font-size": "12",
            fill: "var(--color-fg, #18202c)",
          },
          item.label.length > 24 ? item.label.slice(0, 23) + "…" : item.label
        )
      );
      g.append(
        svgEl("rect", {
          x: padL,
          y: y + 5,
          width: barMaxW,
          height: 16,
          rx: 3,
          fill: "var(--color-surface-2, #eef1f5)",
        })
      );
      g.append(
        svgEl("rect", {
          x: padL,
          y: y + 5,
          width: barW.toFixed(1),
          height: 16,
          rx: 3,
          fill,
        })
      );
      g.append(
        svgEl(
          "text",
          {
            x: padL + barMaxW + 8,
            y: y + 17,
            "font-size": "12",
            "font-weight": "600",
            fill: "var(--color-fg, #18202c)",
          },
          item.valueText || String(val)
        )
      );
      svg.append(g);
    });
    return svg;
  }

  function buildPriceCurveSvg(curveData, sim) {
    const width = 620;
    const height = 270;
    const padL = 68;
    const padR = 24;
    const padT = 20;
    const padB = 40;
    const plotW = width - padL - padR;
    const plotH = height - padT - padB;

    const pts = (curveData.curve_points || []).filter(
      (p) => Number(p.quantity_each) > 0 && Number(p.unit_cost_usd) > 0
    );

    const svg = svgEl("svg", {
      class: "fb-chart-svg",
      viewBox: `0 0 ${width} ${height}`,
      role: "img",
      "aria-label": "Unit price versus quantity scatter and learning curve",
    });

    if (!pts.length) {
      svg.append(
        svgEl(
          "text",
          { x: width / 2, y: height / 2, "text-anchor": "middle", "font-size": "13", fill: "var(--color-muted, #566173)" },
          "No quantity-paired unit-price observations for this filter."
        )
      );
      return svg;
    }

    const xs = pts.map((p) => Math.log10(Number(p.quantity_each)));
    const ys = pts.map((p) => Math.log10(Number(p.unit_cost_usd)));
    if (sim && Number.isFinite(sim.qty) && sim.qty > 0 && Number.isFinite(sim.targetPrice) && sim.targetPrice > 0) {
      xs.push(Math.log10(sim.qty));
      ys.push(Math.log10(sim.targetPrice));
    }
    if (sim && Number.isFinite(sim.costFloor) && sim.costFloor > 0) {
      ys.push(Math.log10(sim.costFloor));
    }

    const minX = Math.floor(Math.min(...xs) * 2) / 2;
    const maxX = Math.max(minX + 0.5, Math.ceil(Math.max(...xs) * 2) / 2);
    const minY = Math.floor(Math.min(...ys) * 2) / 2;
    const maxY = Math.max(minY + 0.5, Math.ceil(Math.max(...ys) * 2) / 2);
    if (![minX, maxX, minY, maxY].every(Number.isFinite) || maxX - minX > 30 || maxY - minY > 30) {
      return svg;
    }

    const sx = (lx) => padL + ((lx - minX) / (maxX - minX)) * plotW;
    const sy = (ly) => padT + plotH - ((ly - minY) / (maxY - minY)) * plotH;

    // Background plot box
    svg.append(
      svgEl("rect", {
        x: padL,
        y: padT,
        width: plotW,
        height: plotH,
        fill: "var(--color-surface, #ffffff)",
        stroke: "var(--color-border, #dbe0e8)",
      })
    );

    // Shaded P25-P75 historical interquartile band
    const st = curveData.stats || {};
    if (st.p25_usd > 0 && st.p75_usd > 0) {
      const yTop = Math.max(padT, Math.min(padT + plotH, sy(Math.log10(st.p75_usd))));
      const yBot = Math.max(padT, Math.min(padT + plotH, sy(Math.log10(st.p25_usd))));
      svg.append(
        svgEl("rect", {
          x: padL,
          y: yTop.toFixed(1),
          width: plotW,
          height: Math.max(2, yBot - yTop).toFixed(1),
          fill: "var(--color-accent-soft, #e5edf8)",
          opacity: "0.75",
        })
      );
      svg.append(
        svgEl(
          "text",
          { x: padL + 6, y: Math.max(padT + 12, yTop + 12).toFixed(1), "font-size": "10", fill: "var(--color-accent, #1c4d8f)" },
          `P25–P75 historical band (${fmtUsd(st.p25_usd)} – ${fmtUsd(st.p75_usd)})`
        )
      );
    }

    // Y gridlines (log10 decades)
    for (let d = Math.ceil(minY); d <= Math.floor(maxY); d++) {
      const y = sy(d);
      svg.append(svgEl("line", { x1: padL, y1: y, x2: padL + plotW, y2: y, stroke: "var(--color-border, #dbe0e8)", "stroke-dasharray": "3 3" }));
      svg.append(
        svgEl("text", { x: padL - 6, y: y + 4, "text-anchor": "end", "font-size": "11", fill: "var(--color-muted, #566173)" }, fmtUsd(10 ** d))
      );
    }

    // X gridlines (log10 decades)
    for (let d = Math.ceil(minX); d <= Math.floor(maxX); d++) {
      const x = sx(d);
      svg.append(svgEl("line", { x1: x, y1: padT, x2: x, y2: padT + plotH, stroke: "var(--color-border, #dbe0e8)", "stroke-dasharray": "3 3" }));
      svg.append(
        svgEl("text", { x, y: padT + plotH + 16, "text-anchor": "middle", "font-size": "11", fill: "var(--color-muted, #566173)" }, fmtInt(10 ** d))
      );
    }

    // Axis labels
    svg.append(
      svgEl("text", { x: padL + plotW / 2, y: height - 6, "text-anchor": "middle", "font-size": "11", fill: "var(--color-muted, #566173)" }, "Quantity (units, log scale)")
    );
    svg.append(
      svgEl("text", { x: 14, y: padT + plotH / 2, "text-anchor": "middle", "font-size": "11", fill: "var(--color-muted, #566173)", transform: `rotate(-90 14 ${padT + plotH / 2})` }, "Unit USD (log)")
    );

    // Scatter points (historical P-5/P-5a observations)
    for (const p of pts) {
      const cx = sx(Math.log10(Number(p.quantity_each)));
      const cy = sy(Math.log10(Number(p.unit_cost_usd)));
      const dot = svgEl("circle", {
        cx: cx.toFixed(1),
        cy: cy.toFixed(1),
        r: "3.5",
        fill: "var(--chart-1, #2b6cb0)",
        opacity: "0.72",
      });
      const tip = svgEl(
        "title",
        null,
        `${p.round_model || curveData.caliber_group} (${p.fiscal_year || "FY?"})\nUnit: ${fmtExactUsd(p.unit_cost_usd)} · Qty: ${fmtInt(p.quantity_each)}\nContractor: ${p.contractor || "—"}`
      );
      dot.append(tip);
      svg.append(dot);
    }

    // Fitted OLS log-log trendline
    const reg = curveData.regression;
    if (reg) {
      const ln10 = Math.LN10;
      const q1 = 10 ** minX;
      const q2 = 10 ** maxX;
      const ly1 = (reg.intercept_ln + reg.slope_b * Math.log(q1)) / ln10;
      const ly2 = (reg.intercept_ln + reg.slope_b * Math.log(q2)) / ln10;
      svg.append(
        svgEl("line", {
          x1: sx(minX).toFixed(1),
          y1: Math.max(padT, Math.min(padT + plotH, sy(ly1))).toFixed(1),
          x2: sx(maxX).toFixed(1),
          y2: Math.max(padT, Math.min(padT + plotH, sy(ly2))).toFixed(1),
          stroke: "var(--color-accent, #1c4d8f)",
          "stroke-width": "2",
          "stroke-dasharray": "6 4",
        })
      );
    }

    // Simulated Economic Cost Floor horizontal line
    if (sim && sim.costFloor > 0) {
      const yFloor = Math.max(padT, Math.min(padT + plotH, sy(Math.log10(sim.costFloor))));
      svg.append(
        svgEl("line", {
          x1: padL,
          y1: yFloor.toFixed(1),
          x2: padL + plotW,
          y2: yFloor.toFixed(1),
          stroke: "var(--color-warn, #8a5600)",
          "stroke-width": "1.6",
          "stroke-dasharray": "4 3",
        })
      );
      const flLabel = `Cost floor ${fmtExactUsd(sim.costFloor)}`;
      const flW = flLabel.length * 6.4 + 10;
      const flY = Math.max(padT + 14, yFloor - 5);
      svg.append(
        svgEl("rect", {
          x: (padL + plotW - flW - 4).toFixed(1),
          y: (flY - 11).toFixed(1),
          width: flW.toFixed(1),
          height: "15",
          rx: "3",
          fill: "var(--color-surface, #ffffff)",
          opacity: "0.92",
        }),
        svgEl(
          "text",
          { x: padL + plotW - 9, y: flY.toFixed(1), "text-anchor": "end", "font-size": "10.5", "font-weight": "600", fill: "var(--color-warn, #8a5600)" },
          flLabel
        )
      );
    }

    // Simulated Target Bid Diamond Marker
    if (sim && sim.qty > 0 && sim.targetPrice > 0) {
      const bx = sx(Math.log10(sim.qty));
      const by = Math.max(padT, Math.min(padT + plotH, sy(Math.log10(sim.targetPrice))));
      const d = 7;
      svg.append(
        svgEl("polygon", {
          points: `${bx},${by - d} ${bx + d},${by} ${bx},${by + d} ${bx - d},${by}`,
          fill: "var(--color-ok, #1d6f47)",
          stroke: "#ffffff",
          "stroke-width": "1.5",
        })
      );
      const anchor = bx > padL + plotW * 0.62 ? "end" : "start";
      const dx = anchor === "end" ? -11 : 11;
      const bidLabel = `Target Bid ${fmtExactUsd(sim.targetPrice)}`;
      const bidW = bidLabel.length * 6.8 + 10;
      const rectX = anchor === "end" ? bx + dx - bidW + 4 : bx + dx - 4;
      svg.append(
        svgEl("rect", {
          x: rectX.toFixed(1),
          y: (by - 9).toFixed(1),
          width: bidW.toFixed(1),
          height: "17",
          rx: "3",
          fill: "var(--color-surface, #ffffff)",
          stroke: "var(--color-ok, #1d6f47)",
          "stroke-width": "0.8",
          opacity: "0.95",
        }),
        svgEl(
          "text",
          { x: (bx + dx).toFixed(1), y: (by + 3.5).toFixed(1), "text-anchor": anchor, "font-size": "11", "font-weight": "700", fill: "var(--color-ok, #1d6f47)" },
          bidLabel
        )
      );
    }

    return svg;
  }

  function buildFyTrendSvg(fyRows) {
    const clean = (fyRows || []).filter((r) => /^FY\d{4}$/i.test(String(r.fiscal_year || "")) && Number(r.median_usd) > 0);
    if (!clean.length) return null;
    const width = 620;
    const height = 148;
    const padL = 64;
    const padR = 16;
    const padT = 16;
    const padB = 28;
    const plotW = width - padL - padR;
    const plotH = height - padT - padB;
    const maxV = Math.max(1, ...clean.map((r) => Number(r.median_usd)));
    const slotW = plotW / clean.length;
    const barW = Math.min(44, slotW * 0.6);

    const svg = svgEl("svg", {
      class: "fb-chart-svg",
      viewBox: `0 0 ${width} ${height}`,
      role: "img",
      "aria-label": "Fiscal year median unit price trend",
    });

    clean.forEach((r, i) => {
      const val = Number(r.median_usd);
      const h = Math.max(4, (val / maxV) * plotH);
      const x = padL + i * slotW + (slotW - barW) / 2;
      const y = padT + plotH - h;
      svg.append(
        svgEl("rect", {
          x: x.toFixed(1),
          y: y.toFixed(1),
          width: barW.toFixed(1),
          height: h.toFixed(1),
          rx: 3,
          fill: "var(--color-accent, #1c4d8f)",
        })
      );
      svg.append(
        svgEl("text", { x: (x + barW / 2).toFixed(1), y: Math.max(11, y - 4).toFixed(1), "text-anchor": "middle", "font-size": "10.5", "font-weight": "600", fill: "var(--color-fg, #18202c)" }, fmtUsd(val))
      );
      svg.append(
        svgEl("text", { x: (x + barW / 2).toFixed(1), y: padT + plotH + 16, "text-anchor": "middle", "font-size": "11", fill: "var(--color-muted, #566173)" }, r.fiscal_year)
      );
    });
    return svg;
  }

  // ---------------------------------------------------------------------------
  // Workspace Navigation Router (#intel/<route>)
  // ---------------------------------------------------------------------------

  function navigateWorkspace(routeId, params = {}) {
    closeDrawer();
    if (params.caliberGroup) modelerState.caliberGroup = params.caliberGroup;
    if (params.roundModel !== undefined) modelerState.roundModel = params.roundModel;
    if (params.assumptions) {
      Object.assign(modelerState, params.assumptions);
      modelerSkipAutoSeed = true;
    }
    if (params.provenance) {
      Object.assign(modelerProvenance, params.provenance);
    }
    if (params.bidId !== undefined) selectedBidId = params.bidId;
    if (params.compareIds && params.compareIds.length) selectedCompareIds = params.compareIds;
    const nextHash = `#intel/${routeId}`;
    if (window.location.hash !== nextHash) {
      window.location.hash = nextHash;
    } else {
      renderWorkspaceRoute(routeId);
    }
  }

  function showStaticMain() {
    if (mainWorkspaceHost) {
      mainWorkspaceHost.setAttribute("hidden", "");
    }
    for (const node of staticMainChildren) {
      node.removeAttribute("hidden");
    }
    updateSidebarActive(null);
  }

  function ensureWorkspaceHost() {
    if (mainWorkspaceHost) return mainWorkspaceHost;
    const main = document.querySelector("main") || document.querySelector(".wk-main");
    if (!main) return null;
    staticMainChildren = Array.from(main.children);
    mainWorkspaceHost = el("div", { className: "fb-intel-page", hidden: "" });
    main.insertBefore(mainWorkspaceHost, main.firstChild);
    return mainWorkspaceHost;
  }

  function updateSidebarActive(activeRouteId) {
    const links = document.querySelectorAll(".fb-intel-nav-link[data-intel-route]");
    for (const link of links) {
      if (link.getAttribute("data-intel-route") === activeRouteId) {
        link.setAttribute("aria-current", "page");
      } else {
        link.removeAttribute("aria-current");
      }
    }
  }

  function renderWorkspaceRoute(routeId) {
    const host = ensureWorkspaceHost();
    if (!host) {
      openDrawerOn(routeId);
      return;
    }
    for (const node of staticMainChildren) {
      node.setAttribute("hidden", "");
    }
    host.removeAttribute("hidden");
    updateSidebarActive(routeId);
    window.scrollTo({ top: 0, behavior: "instant" });

    const slot = el("div");
    clear(host);
    host.append(slot);

    if (routeId === "command") return renderCommandCenter(slot, { includeReturnToLibrary: true });
    if (routeId === "modeler") return renderModelerWorkspace(slot, { fullPage: true });
    if (routeId === "bids") return renderBidsWorkspace(slot, { fullPage: true });
    if (routeId === "competitors") return renderCompetitorsWorkspace(slot, { fullPage: true });
    if (routeId === "pipeline") return renderPipelineWorkspace(slot, { fullPage: true });
    if (routeId === "facilities") return renderFacilitiesWorkspace(slot, { fullPage: true });
    if (routeId === "margins") return renderMarginsWorkspace(slot, { fullPage: true });
    if (routeId === "calibration") return renderCalibrationWorkspace(slot, { fullPage: true });
    if (routeId === "ingest") return renderIngestWorkspace(slot, { fullPage: true });
    if (routeId === "audit") return renderAuditWorkspace(slot);
    return renderCommandCenter(slot, { includeReturnToLibrary: true });
  }

  // ---------------------------------------------------------------------------
  // 1. EXECUTIVE COMMAND CENTER (Home & #intel/command)
  // ---------------------------------------------------------------------------

  async function renderCommandCenter(container, opts = {}) {
    renderLoading(container, "Loading Executive Command Center...");
    try {
      const data = await getCommandData();
      clear(container);
      const c = data.counts || {};
      const calTotal = (data.answered_calibration || 0) + (data.open_calibration || 0);
      const calPct = calTotal ? Math.round(((data.answered_calibration || 0) / calTotal) * 100) : 0;

      // Top Executive Hero
      const searchIn = el("input", {
        type: "search",
        className: "fb-ptw-input fb-u-search",
        placeholder: "Search competitors, unit prices, contracts, claims, or FAR rules...",
      });
      const goSearch = () => {
        const q = searchIn.value.trim();
        if (q) window.location.href = `/search.html?q=${encodeURIComponent(q)}`;
      };
      searchIn.addEventListener("keydown", (ev) => {
        if (ev.key === "Enter") goSearch();
      });

      const freshnessPill = el(
        "button",
        {
          type: "button",
          className: "fb-freshness-pill",
          title: "Open Data Freshness & Live Ingestion Console",
          onClick: () => navigateWorkspace("ingest"),
        },
        "Data Freshness & Ingest"
      );

      api("/api/ptw/ingest/status")
        .then((st) => {
          if (!st || !freshnessPill.isConnected) return;
          const dates = [];
          const fresh = st.freshness || st.tables || st.datasets || {};
          const entries = Array.isArray(fresh) ? fresh : Object.values(fresh);
          for (const entry of entries) {
            if (!entry || typeof entry !== "object") continue;
            const d = entry.latest_date || entry.latest_signed || entry.latest_as_of || entry.max_date || entry.latest_fy || "";
            if (d && /^\d{4}-\d{2}-\d{2}/.test(String(d))) dates.push(String(d).slice(0, 10));
          }
          dates.sort();
          const latest = dates.length ? dates[dates.length - 1] : null;
          freshnessPill.textContent = latest ? `Freshness · Latest ${latest}` : "Data Freshness · Live";
        })
        .catch(() => {});

      container.append(
        el(
          "section",
          { className: "fb-intel-hero" },
          el(
            "div",
            { className: "fb-u-grow" },
            el(
              "h1",
              null,
              "Pricing & Market Command Center",
              el("span", { className: "fb-ptw-badge" }, `Live Private DB · ${currentRole}`),
              freshnessPill
            ),
            el(
              "p",
              null,
              "Company-relevant competitive pricing, awarded contracts, opportunities, and peer margins layered directly over your regulatory knowledgebase."
            ),
            el(
              "div",
              { className: "fb-ptw-bar fb-u-mt10-mb0" },
              searchIn,
              el("button", { type: "button", className: "fb-ptw-btn fb-ptw-btn-primary", onClick: goSearch }, "Search All")
            )
          ),
          el(
            "div",
            { className: "fb-intel-hero-actions" },
            el("button", { type: "button", className: "fb-ptw-btn fb-ptw-btn-primary", onClick: () => navigateWorkspace("modeler") }, "Launch PTW Modeler"),
            el("button", { type: "button", className: "fb-ptw-btn", onClick: () => navigateWorkspace("bids") }, "Bid Workspaces"),
            el("button", { type: "button", className: "fb-ptw-btn", onClick: () => navigateWorkspace("competitors") }, "Compare Competitors"),
            el("button", { type: "button", className: "fb-ptw-btn", onClick: () => navigateWorkspace("calibration") }, `Calibration (${data.answered_calibration}/${calTotal})`),
            opts.includeReturnToLibrary
              ? el(
                  "button",
                  {
                    type: "button",
                    className: "fb-ptw-btn",
                    onClick: () => {
                      history.replaceState(null, "", window.location.pathname + window.location.search);
                      showStaticMain();
                    },
                  },
                  "View Static Library"
                )
              : null
          )
        )
      );

      // 6 Executive KPI Cards
      const kpiSpecs = [
        {
          lbl: "Awarded Contract Value",
          val: fmtUsd(data.total_obligated_usd),
          sub: `${fmtInt(c.contracts)} contracts · ${fmtUsd(data.total_potential_usd)} ceiling`,
          route: "pipeline",
        },
        {
          lbl: "Unit-Price Ledger",
          val: fmtInt(c.price_ledger),
          sub: `${(data.family_summary || []).length} product families · P-5/P-5a`,
          route: "modeler",
        },
        {
          lbl: "Tracked Competitors",
          val: fmtInt(c.competitors),
          sub: `${data.tier_counts.major || 0} major · ${data.tier_counts.minor || 0} minor`,
          route: "competitors",
        },
        {
          lbl: "Active Pipeline",
          val: fmtInt(c.opportunities),
          sub: "Solicitations, surveys & end watches",
          route: "pipeline",
        },
        {
          lbl: "Industrial Base",
          val: fmtInt(c.facilities),
          sub: "GOCO, Army-backed & company sites",
          route: "facilities",
        },
        {
          lbl: "Calibration Readiness",
          val: `${data.answered_calibration} / ${calTotal}`,
          sub: `${data.open_contradictions || 0} open multi-source conflicts`,
          route: "calibration",
        },
      ];
      container.append(
        el(
          "div",
          { className: "fb-ptw-kpis" },
          ...kpiSpecs.map((k) =>
            el(
              "div",
              { className: "fb-ptw-kpi clickable", onClick: () => navigateWorkspace(k.route) },
              el("div", { className: "fb-ptw-kpi-lbl" }, k.lbl),
              el("div", { className: "fb-ptw-kpi-val" }, k.val),
              el("div", { className: "fb-ptw-kpi-sub" }, k.sub)
            )
          )
        )
      );

      // Row 1 (2-Col): Priority Decisions & Deadlines  |  Product Family Price Bands & Contracts
      let priorityTab = "pipeline";
      const prioBody = el("div");
      const prioTabs = el("div", { className: "fb-ptw-subtabs" });
      const drawPriority = () => {
        clear(prioTabs);
        for (const [id, lbl] of [
          ["pipeline", `Urgent Pipeline (${(data.urgent_opportunities || []).length})`],
          ["cal", `Open Calibration (${data.open_calibration})`],
          ["ctr", `Open Conflicts (${data.open_contradictions})`],
        ]) {
          prioTabs.append(
            el(
              "button",
              {
                type: "button",
                className: `fb-ptw-subtab${priorityTab === id ? " active" : ""}`,
                onClick: () => {
                  priorityTab = id;
                  drawPriority();
                },
              },
              lbl
            )
          );
        }
        clear(prioBody);
        if (priorityTab === "pipeline") {
          const rows = (data.urgent_opportunities || []).slice(0, 7);
          const tbl = el("table", { className: "fb-ptw-table" });
          tbl.append(
            el("thead", null, el("tr", null, el("th", null, "Opportunity"), el("th", null, "Stage"), el("th", null, "Incumbent"), el("th", null, "Deadline")))
          );
          const tb = el("tbody");
          for (const o of rows) {
            const inc = o.incumbent || "—";
            const dl = o.response_deadline || o.dates || "—";
            const clip = (s, n) => (s.length > n ? s.slice(0, n - 1) + "…" : s);
            tb.append(
              el(
                "tr",
                { className: "clickable", onClick: () => navigateWorkspace("pipeline") },
                el("td", null, el("strong", null, clip(o.title || o.product || o.opp_id, 46)), el("div", { className: "fb-ptw-sub" }, `${o.opp_id} · ${o.family || "—"}`)),
                el("td", null, el("span", { className: "fb-ptw-pill", title: o.stage || "" }, clip(o.stage || "watch", 22))),
                el("td", { title: inc }, clip(inc, 34)),
                el("td", { className: "fb-ptw-mono", title: dl }, clip(dl, 24))
              )
            );
          }
          tbl.append(tb);
          prioBody.append(el("div", { className: "fb-ptw-table-wrap" }, tbl));
        } else if (priorityTab === "cal") {
          prioBody.append(
            el("div", { className: "fb-ptw-sub" }, `Internal model inputs answered: ${data.answered_calibration} of ${calTotal} (${calPct}%)`),
            el("progress", { className: "fb-progress", value: calPct, max: 100 })
          );
          for (const q of (data.calibration_questions || []).slice(0, 6)) {
            prioBody.append(
              el(
                "div",
                { className: "fb-ptw-card" },
                el(
                  "div",
                  { className: "fb-u-between" },
                  el("strong", null, `${q.question_id}: ${q.input_name}`),
                  el("span", { className: `fb-ptw-badge ${q.status === "open" ? "warn" : "ok"}` }, q.status)
                ),
                q.why_it_matters ? el("div", { className: "fb-ptw-sub" }, `Unlocks: ${q.why_it_matters}`) : null
              )
            );
          }
          prioBody.append(
            el("button", { type: "button", className: "fb-ptw-btn fb-ptw-btn-primary", onClick: () => navigateWorkspace("calibration") }, "Answer calibration inputs")
          );
        } else {
          for (const ct of (data.top_contradictions || []).slice(0, 6)) {
            prioBody.append(
              el(
                "div",
                { className: "fb-ptw-card" },
                el("strong", null, `${ct.contradiction_id}: ${ct.topic || "Multi-source discrepancy"}`),
                ct.decision_impact ? el("div", { className: "fb-ptw-sub" }, `Impact: ${ct.decision_impact}`) : null,
                ct.conflict_description ? el("div", { className: "fb-ptw-sub" }, ct.conflict_description.slice(0, 150)) : null
              )
            );
          }
          prioBody.append(
            el("button", { type: "button", className: "fb-ptw-btn", onClick: () => navigateWorkspace("calibration") }, "Open full conflicts queue")
          );
        }
      };
      drawPriority();

      const prioPanel = el(
        "div",
        { className: "fb-intel-panel" },
        el(
          "div",
          { className: "fb-intel-panel-head" },
          el("h2", null, "Decisions & Active Priorities"),
          el("span", { className: "fb-ptw-sub" }, `${fmtInt(c.claims)} cited claims · ${fmtInt(c.sources)} sources`)
        ),
        prioTabs,
        prioBody
      );

      // Family Price Bands Table (click any row to jump directly into PTW Modeler for that family!)
      const famTbl = el("table", { className: "fb-ptw-table" });
      famTbl.append(
        el(
          "thead",
          null,
          el(
            "tr",
            null,
            el("th", null, "Product Family"),
            el("th", { className: "fb-ptw-num" }, "Obs"),
            el("th", { className: "fb-ptw-num" }, "P25"),
            el("th", { className: "fb-ptw-num" }, "Median"),
            el("th", { className: "fb-ptw-num" }, "P75"),
            el("th", { className: "fb-ptw-num" }, "Obligated")
          )
        )
      );
      const famTb = el("tbody");
      for (const f of data.family_summary || []) {
        famTb.append(
          el(
            "tr",
            {
              className: "clickable",
              title: `Open PTW Modeler for ${f.caliber_group}`,
              onClick: () => navigateWorkspace("modeler", { caliberGroup: f.caliber_group, roundModel: "" }),
            },
            el("td", null, el("strong", null, capFirst(f.caliber_group)), el("div", { className: "fb-ptw-sub" }, `${f.distinct_models || 0} models · ${f.contract_count || 0} awards`)),
            el("td", { className: "fb-ptw-num" }, fmtInt(f.obs_count)),
            el("td", { className: "fb-ptw-num" }, fmtUsd(f.p25_usd)),
            el("td", { className: "fb-ptw-num" }, el("strong", null, fmtUsd(f.median_usd))),
            el("td", { className: "fb-ptw-num" }, fmtUsd(f.p75_usd)),
            el("td", { className: "fb-ptw-num" }, fmtUsd(f.obligated_usd))
          )
        );
      }
      famTbl.append(famTb);
      const famPanel = el(
        "div",
        { className: "fb-intel-panel" },
        el(
          "div",
          { className: "fb-intel-panel-head" },
          el("h2", null, "Product Family Price Bands & Awards"),
          el("span", { className: "fb-ptw-sub" }, "Click any family to launch PTW Modeler")
        ),
        el("div", { className: "fb-ptw-table-wrap" }, famTbl),
        el("div", { className: "fb-ptw-note fb-u-mb0" }, data.caveat)
      );

      container.append(el("div", { className: "fb-intel-grid-2" }, prioPanel, famPanel));

      // Row 2 (2-Col): Peer Operating Margin Benchmark SVG Chart | Pricing & Industrial Mix + Regulatory Guides
      const marginItems = (data.peer_margins || []).map((m) => ({
        label: m.parent,
        value: m.latest_margin_pct,
        valueText: `${fmtPct(m.latest_margin_pct)} (${m.latest_fy})`,
        tone: m.latest_margin_pct >= 20 ? "ok" : m.latest_margin_pct >= 13 ? "accent" : "warn",
      }));
      const marginPanel = el(
        "div",
        { className: "fb-intel-panel" },
        el(
          "div",
          { className: "fb-intel-panel-head" },
          el("h2", null, "Peer Operating Margin Benchmarks"),
          el("button", { type: "button", className: "fb-ptw-btn", onClick: () => navigateWorkspace("margins") }, "Full margin history")
        ),
        el("div", { className: "fb-chart-wrap" }, buildHorizontalBarSvg(marginItems, { padL: 165, padR: 92, ariaLabel: "Peer parent operating margins" })),
        el("p", { className: "fb-chart-caption" }, `Latest reported parent/segment operating margin across ${marginItems.length} tracked peers.`)
      );

      const pricingItems = (data.pricing_type_mix || []).map((p) => ({
        label: p.pricing_bucket,
        value: p.n,
        valueText: `${p.n} (${fmtUsd(p.obligated_usd)})`,
      }));
      const regPanel = el(
        "div",
        { className: "fb-intel-panel" },
        el(
          "div",
          { className: "fb-intel-panel-head" },
          el("h2", null, "Contract Pricing Mix & Regulatory Playbooks"),
          el("button", { type: "button", className: "fb-ptw-btn", onClick: () => navigateWorkspace("pipeline") }, `All ${fmtInt(c.contracts)} contracts`)
        ),
        el("div", { className: "fb-chart-wrap" }, buildHorizontalBarSvg(pricingItems, { padL: 185, padR: 112, rowH: 28, ariaLabel: "Contract pricing type distribution" })),
        el("div", { className: "fb-ptw-sub fb-u-label-strong" }, "Governing Fieldbook Knowledgebase Guides:"),
        el(
          "div",
          { className: "fb-reg-links" },
          ...[REG_GUIDES.tina, REG_GUIDES.fpepa, REG_GUIDES.ffp, REG_GUIDES.cas410].map((g) =>
            el("a", { className: "fb-reg-link", href: g.href }, el("span", null, g.title), el("span", { className: "fb-ptw-sub" }, "Open →"))
          )
        )
      );

      container.append(el("div", { className: "fb-intel-grid-2" }, marginPanel, regPanel));
    } catch (err) {
      renderError(container, err);
    }
  }

  // ---------------------------------------------------------------------------
  // 2. INTERACTIVE PRICE-TO-WIN (PTW) BID MODELER (#intel/modeler + a/est.html)
  // ---------------------------------------------------------------------------

  function numOr(v, fallback) {
    if (v === null || v === undefined || v === "") return fallback;
    const n = Number(v);
    return Number.isFinite(n) ? n : fallback;
  }

  function safeInternalHref(href) {
    const s = String(href || "").trim();
    return /^\/[A-Za-z0-9._/-]+$/.test(s) && !s.includes("..") ? s : null;
  }

  function safePublicRefHref(href) {
    const s = String(href || "").trim();
    if (!s || s.includes("..") || s.startsWith("//") || /^[A-Za-z][A-Za-z0-9+.-]*:/.test(s)) return null;
    return /^[A-Za-z0-9._~/#?=&%-]+$/.test(s) ? s : null;
  }

  function goNoGoMeta(status) {
    const s = String(status || "pending").toLowerCase();
    if (s === "go") return { key: "go", label: "✓ Go" };
    if (s === "conditional") return { key: "conditional", label: "◐ Conditional" };
    if (s === "no_go") return { key: "no_go", label: "✕ No-Go" };
    return { key: "pending", label: "○ Pending" };
  }

  async function loadOpportunitiesList() {
    if (Array.isArray(cachedOpportunities)) return cachedOpportunities;
    try {
      const res = await api("/api/ptw/opportunities");
      cachedOpportunities = Array.isArray(res && res.items) ? res.items : [];
    } catch {
      cachedOpportunities = [];
    }
    return cachedOpportunities;
  }

  function extractCalibratedModelerRates(calData) {
    const out = {};
    if (!calData || !calData.defaults || typeof calData.defaults !== "object") return out;
    const d = calData.defaults;
    if (d.fringe_rate !== null && d.fringe_rate !== undefined && Number.isFinite(Number(d.fringe_rate))) {
      out.fringePct = Number((Number(d.fringe_rate) * 100).toFixed(2));
    }
    if (d.overhead_rate !== null && d.overhead_rate !== undefined && Number.isFinite(Number(d.overhead_rate))) {
      out.overheadPct = Number((Number(d.overhead_rate) * 100).toFixed(2));
    }
    if (d.ga_rate !== null && d.ga_rate !== undefined && Number.isFinite(Number(d.ga_rate))) {
      out.gaPct = Number((Number(d.ga_rate) * 100).toFixed(2));
    }
    if (d.target_margin_pct !== null && d.target_margin_pct !== undefined && Number.isFinite(Number(d.target_margin_pct))) {
      out.targetFeePct = Number(Number(d.target_margin_pct).toFixed(2));
    }
    if (d.walk_away_margin_pct !== null && d.walk_away_margin_pct !== undefined && Number.isFinite(Number(d.walk_away_margin_pct))) {
      out.walkAwayPct = Number(Number(d.walk_away_margin_pct).toFixed(2));
    }
    if (d.labor_rate_usd !== null && d.labor_rate_usd !== undefined && Number.isFinite(Number(d.labor_rate_usd))) {
      out.directLabor = Number(Number(d.labor_rate_usd).toFixed(2));
    }
    return out;
  }

  async function renderModelerWorkspace(container, opts = {}) {
    const mySeq = (container._fbModelerSeq = (container._fbModelerSeq || 0) + 1);
    renderLoading(container, `Loading PTW Bid Modeler (${modelerState.caliberGroup})...`);
    try {
      await getCommandData().catch(() => {});
      if (mySeq !== container._fbModelerSeq) return;
      const qs = new URLSearchParams();
      if (modelerState.caliberGroup) qs.set("caliber_group", modelerState.caliberGroup);
      if (modelerState.roundModel) qs.set("round_model", modelerState.roundModel);
      const [data, calDefaults] = await Promise.all([
        api(`/api/ptw/analytics/price-curve?${qs.toString()}`),
        api("/api/ptw/bids/calibration-defaults").catch(() => null),
      ]);
      if (mySeq !== container._fbModelerSeq) return;
      clear(container);

      if (opts.fullPage) {
        container.append(
          el(
            "section",
            { className: "fb-intel-hero" },
            el(
              "div",
              null,
              el("h1", null, "Price-to-Win Bid Modeler", el("span", { className: "fb-ptw-badge" }, "Live P-5/P-5a Curves")),
              el("p", null, "Simulate bottom-up CAS 410 economic floor and target bid price against observed historical unit-price observations, log-log volume curves, and governing FAR/CAS rules.")
            ),
            el(
              "div",
              { className: "fb-intel-hero-actions" },
              el("button", { type: "button", className: "fb-ptw-btn fb-ptw-btn-primary", onClick: () => navigateWorkspace("bids") }, "Bid Workspaces"),
              el("a", { className: "fb-ptw-btn", href: `/api/ptw/export/price-ledger.csv?caliber_group=${encodeURIComponent(modelerState.caliberGroup)}`, download: "price-ledger.csv" }, "Export CSV"),
              el("button", { type: "button", className: "fb-ptw-btn", onClick: () => navigateWorkspace("calibration") }, "Calibration Inputs")
            )
          )
        );
      }

      // Selector Bar (Family + Round Model)
      const famSel = el(
        "select",
        {
          className: "fb-ptw-select",
          "aria-label": "Product family",
          onChange: (ev) => {
            modelerState.caliberGroup = ev.target.value;
            modelerState.roundModel = "";
            modelerSkipAutoSeed = false;
            renderModelerWorkspace(container, opts);
          },
        },
        ...(data.families || []).map((f) => {
          const opt = el("option", { value: f.caliber_group }, `${capFirst(f.caliber_group)} (${fmtInt(f.obs_count)} rows)`);
          if (f.caliber_group === modelerState.caliberGroup) opt.selected = true;
          return opt;
        })
      );

      const modelSel = el(
        "select",
        {
          className: "fb-ptw-select",
          "aria-label": "Round or model",
          onChange: (ev) => {
            modelerState.roundModel = ev.target.value;
            renderModelerWorkspace(container, opts);
          },
        },
        el("option", { value: "" }, `All ${capFirst(modelerState.caliberGroup)} models`),
        ...(data.models || []).map((m) => {
          const opt = el("option", { value: m.round_model }, `${m.round_model} (${m.priced_n} priced)`);
          if (m.round_model === modelerState.roundModel) opt.selected = true;
          return opt;
        })
      );

      container.append(
        el(
          "div",
          { className: "fb-ptw-bar" },
          el("strong", { className: "fb-ptw-sub" }, "Family:"),
          famSel,
          el("strong", { className: "fb-ptw-sub" }, "Model:"),
          modelSel,
          el("span", { className: "fb-ptw-sub" }, `${fmtInt((data.stats && data.stats.priced_count) || 0)} observed priced rows`),
          el("span", { className: "fb-prov-pill observed" }, "Observed P-5/P-5a")
        )
      );

      // Percentile KPIs
      const st = data.stats || {};
      const reg = data.regression;
      container.append(
        el(
          "div",
          { className: "fb-ptw-kpis" },
          ...[
            ["P25 (Observed Aggressive)", fmtUsd(st.p25_usd), `P10: ${fmtUsd(st.p10_usd)}`],
            ["Median (Observed P50)", fmtUsd(st.p50_usd), `Mean: ${fmtUsd(st.mean_usd)}`],
            ["P75 (Observed Upper Band)", fmtUsd(st.p75_usd), `P90: ${fmtUsd(st.p90_usd)}`],
            [
              "Volume Learning Slope",
              reg ? `${reg.learning_slope_pct}%` : "Insufficient n",
              reg ? `Log-log R² = ${reg.r_squared} (n=${reg.n})` : "Needs ≥4 qty-paired points",
            ],
          ].map(([lbl, val, sub]) =>
            el(
              "div",
              { className: "fb-ptw-kpi" },
              el("div", { className: "fb-ptw-kpi-lbl" }, lbl),
              el("div", { className: "fb-ptw-kpi-val" }, val),
              el("div", { className: "fb-ptw-kpi-sub" }, sub)
            )
          )
        )
      );

      // Default simulator direct material to sensible scale based on median when switching families
      if (st.p50_usd > 0 && opts._autoSeed !== false && !modelerSkipAutoSeed) {
        const ratio = modelerState.directMaterial / st.p50_usd;
        if (ratio > 15 || ratio < 0.02) {
          modelerState.directMaterial = Number((st.p50_usd * 0.45).toFixed(2));
          modelerState.directLabor = Number((st.p50_usd * 0.18).toFixed(2));
          modelerProvenance.directMaterial = "estimate";
          modelerProvenance.directLabor = "estimate";
        }
      }
      modelerSkipAutoSeed = false;

      // 2-Column Cockpit: Left SVG Curves | Right Bottom-Up Bid Simulator + Calibration Bridge + Save Workspace
      const chartSlot = el("div");
      const simOutSlot = el("div");
      const fieldInputs = {};
      const fieldProvBadges = {};

      const clamp = (v, min, max) => {
        const n = Number(v);
        return Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : min;
      };

      const computeSim = () => {
        const qty = clamp(modelerState.qty, 1, 1e12);
        const dm = clamp(modelerState.directMaterial, 0, 1e12);
        const dl = clamp(modelerState.directLabor, 0, 1e12);
        const fringe = clamp(modelerState.fringePct, 0, 500) / 100;
        const oh = clamp(modelerState.overheadPct, 0, 2000) / 100;
        const ga = clamp(modelerState.gaPct, 0, 500) / 100;
        const com = clamp(modelerState.comPct, 0, 100) / 100;
        const fee = Math.min(500, Math.max(-95, numOr(modelerState.targetFeePct, 0))) / 100;
        const walk = clamp(modelerState.walkAwayPct, 0, 500) / 100;

        const fringeCost = dl * fringe;
        const overheadCost = (dl + fringeCost) * oh;
        const tciSubtotal = dm + dl + fringeCost + overheadCost;
        const costFloor = tciSubtotal * (1 + ga + com);
        const walkAwayPrice = costFloor * (1 + walk);
        const targetPrice = costFloor * (1 + fee);
        const totalBidValue = targetPrice * qty;
        const totalFloorValue = costFloor * qty;

        let curveBench = null;
        if (reg && qty > 0) {
          curveBench = Math.exp(reg.intercept_ln + reg.slope_b * Math.log(qty));
        }

        let position = "Benchmark unavailable";
        let posTone = "";
        if (st.p25_usd > 0 && st.p50_usd > 0 && st.p75_usd > 0) {
          if (targetPrice < st.p25_usd) {
            position = "Below P25 — Aggressive (verify cost realism)";
            posTone = "ok";
          } else if (targetPrice <= st.p50_usd) {
            position = "P25 to Median — Competitive PTW Band";
            posTone = "ok";
          } else if (targetPrice <= st.p75_usd) {
            position = "Median to P75 — Upper-Mid Band";
            posTone = "warn";
          } else {
            position = "Above P75 — Premium / High Bid Risk";
            posTone = "bad";
          }
        }
        return { qty, costFloor, walkAwayPrice, targetPrice, totalBidValue, totalFloorValue, curveBench, position, posTone };
      };

      const redrawSim = () => {
        const sim = computeSim();
        clear(chartSlot);
        chartSlot.append(
          el("div", { className: "fb-chart-wrap" }, buildPriceCurveSvg(data, sim)),
          el("p", { className: "fb-chart-caption" }, "Hover any blue point for exact FY, model, unit USD, quantity, and contractor. Dashed blue line = OLS log-log volume fit; green diamond = your simulated Target Bid.")
        );
        const fySvg = buildFyTrendSvg(data.fy_trend);
        if (fySvg) {
          chartSlot.append(
            el("h3", { className: "fb-u-h3-sub" }, "Median Unit Price by Fiscal Year"),
            el("div", { className: "fb-chart-wrap" }, fySvg)
          );
        }

        clear(simOutSlot);
        const tinaTriggered = sim.totalBidValue >= 2_000_000;
        simOutSlot.append(
          el(
            "div",
            { className: "fb-sim-result" },
            el("div", { className: "fb-sim-row" }, el("span", null, "Economic Cost Floor (CAS 410 TCI)"), el("strong", null, `${fmtExactUsd(sim.costFloor)} / unit`)),
            el("div", { className: "fb-sim-row" }, el("span", null, "Walk-Away Price"), el("strong", null, `${fmtExactUsd(sim.walkAwayPrice)} / unit`)),
            el("div", { className: "fb-sim-row" }, el("span", null, "Target Bid Price"), el("strong", { className: "fb-u-ok-text" }, `${fmtExactUsd(sim.targetPrice)} / unit`)),
            el("div", { className: "fb-sim-row" }, el("span", null, `Total Bid Value (${fmtInt(sim.qty)} units)`), el("strong", null, fmtUsd(sim.totalBidValue))),
            sim.curveBench
              ? el("div", { className: "fb-sim-row" }, el("span", null, `Qty-Adjusted P-5 Curve @ ${fmtInt(sim.qty)}`), el("strong", null, `${fmtExactUsd(sim.curveBench)} / unit`))
              : null,
            el(
              "div",
              { className: "fb-u-mt8" },
              el("span", { className: `fb-ptw-badge ${sim.posTone}` }, sim.position)
            )
          ),
          el("div", { className: "fb-ptw-sub fb-u-label-strong" }, "Triggered Fieldbook Regulatory Rules:"),
          el(
            "div",
            { className: "fb-reg-links" },
            tinaTriggered
              ? el("a", { className: "fb-reg-link", href: REG_GUIDES.tina.href }, el("span", null, "⚠ Total Bid ≥ $2M: Certified Cost or Pricing Data (TINA)"), el("span", { className: "fb-ptw-badge warn" }, "Review"))
              : el("a", { className: "fb-reg-link", href: REG_GUIDES.tinaExceptions.href }, el("span", null, "Certified Data Exceptions & Competition"), el("span", { className: "fb-ptw-sub" }, "Guide →")),
            el("a", { className: "fb-reg-link", href: REG_GUIDES.fpepa.href }, el("span", null, "Multi-year material escalation: FPEPA clauses"), el("span", { className: "fb-ptw-sub" }, "Guide →")),
            el("a", { className: "fb-reg-link", href: REG_GUIDES.cas410.href }, el("span", null, "G&A allocation base check: CAS 410"), el("span", { className: "fb-ptw-sub" }, "Guide →"))
          )
        );
      };

      const updateFieldProvBadge = (key) => {
        const badge = fieldProvBadges[key];
        if (!badge) return;
        const p = modelerProvenance[key] || "estimate";
        badge.className = `fb-prov-pill ${p === "calibrated" ? "calibrated" : "estimate"}`;
        badge.textContent = p === "calibrated" ? "Calibrated" : "Estimate";
      };

      const numField = (label, key, step = "1") => {
        const p = modelerProvenance[key] || "estimate";
        const badge = el("span", { className: `fb-prov-pill ${p === "calibrated" ? "calibrated" : "estimate"}` }, p === "calibrated" ? "Calibrated" : "Estimate");
        fieldProvBadges[key] = badge;
        const inp = el("input", {
          type: "number",
          step,
          className: "fb-ptw-input",
          value: modelerState[key],
          onInput: (ev) => {
            modelerState[key] = Number(ev.target.value);
            if (modelerProvenance[key] === "calibrated") {
              modelerProvenance[key] = "estimate";
              updateFieldProvBadge(key);
            }
            redrawSim();
          },
        });
        fieldInputs[key] = inp;
        return el(
          "div",
          { className: "fb-field" },
          el("div", { className: "fb-field-head" }, el("label", null, label), badge),
          inp
        );
      };

      // Calibration Bridge Strip
      const calAnswered = calDefaults ? Number(calDefaults.answered_count || 0) : 0;
      const calTotalQ = calDefaults && calDefaults.total_questions != null ? Number(calDefaults.total_questions) : 0;
      const calRates = extractCalibratedModelerRates(calDefaults);
      const calKeys = Object.keys(calRates);
      const calStatusMsg = el("span", { className: "fb-ptw-sub" }, "");
      const basisNotes = (calDefaults && calDefaults.defaults && Array.isArray(calDefaults.defaults.basis_notes))
        ? calDefaults.defaults.basis_notes.join(" · ")
        : "";
      const calBadgeText = !calDefaults
        ? "Calibration: unavailable"
        : calTotalQ === 0
          ? "Calibration: Ready"
          : `Calibration: ${calAnswered}/${calTotalQ} answered`;
      const calBadgeTone = !calDefaults
        ? "warn"
        : calTotalQ === 0 || (calAnswered > 0 && calAnswered >= calTotalQ)
          ? "ok"
          : "warn";
      const calLinkLabel = calTotalQ === 0
        ? "Open Calibration Inputs"
        : calAnswered < calTotalQ
          ? "Complete Calibration Inputs"
          : null;

      const calBridgeEl = el(
        "div",
        { className: "fb-cal-bridge", title: basisNotes || "Internal calibration bridge from private calibration inputs" },
        el(
          "div",
          { className: "fb-u-gap-sm" },
          el("span", { className: `fb-ptw-badge ${calBadgeTone}` }, calBadgeText),
          el("span", { className: "fb-prov-pill observed" }, "Observed: Market"),
          el("span", { className: "fb-prov-pill calibrated" }, "Calibrated: Internal Inputs"),
          el("span", { className: "fb-prov-pill estimate" }, "Estimate: Model Input"),
          calStatusMsg
        ),
        el(
          "div",
          { className: "fb-u-gap-sm" },
          calKeys.length > 0
            ? el(
                "button",
                {
                  type: "button",
                  className: "fb-ptw-btn fb-ptw-btn-primary",
                  onClick: () => {
                    for (const k of calKeys) {
                      modelerState[k] = calRates[k];
                      modelerProvenance[k] = "calibrated";
                      if (fieldInputs[k]) fieldInputs[k].value = String(calRates[k]);
                      updateFieldProvBadge(k);
                    }
                    modelerSkipAutoSeed = true;
                    calStatusMsg.textContent = `Loaded ${calKeys.length} calibrated rate(s) from private DB`;
                    redrawSim();
                  },
                },
                `Load Calibrated Rates (${calKeys.length})`
              )
            : null,
          calLinkLabel
            ? el(
                "button",
                {
                  type: "button",
                  className: "fb-ptw-btn",
                  onClick: () => navigateWorkspace("calibration"),
                },
                calLinkLabel
              )
            : null
        )
      );

      // Save to Bid Workspace inline form
      const saveHost = el("div", { hidden: "" });
      const canWriteBids = currentRole === "owner" || currentRole === "lead";

      const openSaveForm = async () => {
        if (!saveHost.hasAttribute("hidden")) {
          saveHost.setAttribute("hidden", "");
          return;
        }
        saveHost.removeAttribute("hidden");
        clear(saveHost);
        const sim = computeSim();
        const box = el("div", { className: "fb-bid-save-box" });

        if (!canWriteBids) {
          box.append(
            el("div", { className: "fb-u-between-center" }, el("strong", null, "Save to Bid Workspace"), el("span", { className: "fb-ptw-badge warn" }, `Role: ${currentRole}`)),
            el("p", { className: "fb-ptw-sub" }, "Read-only role: saving or editing Bid Workspaces requires lead or owner permissions.")
          );
          saveHost.append(box);
          return;
        }

        const defaultTitle = `${capFirst(modelerState.caliberGroup)}${modelerState.roundModel ? ` ${modelerState.roundModel}` : ""} Bid — ${fmtInt(sim.qty)} units`;
        const titleIn = el("input", { type: "text", className: "fb-ptw-input fb-u-full", value: defaultTitle, placeholder: "Scenario title..." });
        const oppSel = el("select", { className: "fb-ptw-select fb-u-full" }, el("option", { value: "" }, "— Loading opportunities... —"));
        const decSel = el(
          "select",
          { className: "fb-ptw-select fb-u-full" },
          el("option", { value: "pending" }, "Pending Review"),
          el("option", { value: "go" }, "Go"),
          el("option", { value: "conditional" }, "Conditional Go"),
          el("option", { value: "no_go" }, "No-Go")
        );
        const ratIn = el("textarea", {
          className: "fb-ptw-textarea",
          placeholder: "Decision rationale, key pricing assumptions, competitor positioning...",
        });
        const feedback = el("div", { className: "fb-ptw-sub fb-u-mt6" }, "");
        const submitBtn = el(
          "button",
          {
            type: "button",
            className: "fb-ptw-btn fb-ptw-btn-primary",
            onClick: async () => {
              const title = titleIn.value.trim();
              if (!title) {
                feedback.textContent = "Scenario title is required.";
                return;
              }
              const latestSim = computeSim();
              if (!(latestSim.targetPrice > 0)) {
                feedback.textContent = "Target bid price must be greater than $0.";
                return;
              }
              submitBtn.disabled = true;
              feedback.textContent = "Saving bid scenario to private DB...";
              try {
                const payload = {
                  title,
                  opp_id: oppSel.value || null,
                  caliber_group: modelerState.caliberGroup,
                  unit_basis: "EA",
                  quantity: latestSim.qty,
                  target_unit_price: Number(latestSim.targetPrice.toFixed(4)),
                  direct_material: clamp(modelerState.directMaterial, 0, 1e12),
                  direct_labor: clamp(modelerState.directLabor, 0, 1e12),
                  fringe_rate: Number((clamp(modelerState.fringePct, 0, 500) / 100).toFixed(6)),
                  overhead_rate: Number((clamp(modelerState.overheadPct, 0, 2000) / 100).toFixed(6)),
                  ga_rate: Number((clamp(modelerState.gaPct, 0, 500) / 100).toFixed(6)),
                  com_rate: Number((clamp(modelerState.comPct, 0, 100) / 100).toFixed(6)),
                  margin_pct: Math.min(95, Math.max(-95, numOr(modelerState.targetFeePct, 0))),
                  go_no_go: decSel.value,
                  rationale: ratIn.value.trim(),
                  change_note: "Created from PTW Bid Modeler",
                };
                const created = await api("/api/ptw/bids", { method: "POST", body: payload });
                cachedCommand = null;
                refreshBidsSidebarCount();
                const newId = (created && created.bid && created.bid.bid_id) || (created && created.bid_id) || null;
                clear(feedback);
                feedback.append(
                  el("span", { className: "fb-u-ok-text" }, `Saved ${newId || "scenario"} to private Bid Workspaces. `),
                  el(
                    "button",
                    {
                      type: "button",
                      className: "fb-ptw-btn fb-u-btn-xs",
                      onClick: () => navigateWorkspace("bids", { bidId: newId }),
                    },
                    "Open in Bid Workspaces →"
                  )
                );
              } catch (err) {
                feedback.textContent = `Save failed: ${(err && err.message) || err}`;
              } finally {
                submitBtn.disabled = false;
              }
            },
          },
          "Save Scenario"
        );

        box.append(
          el("div", { className: "fb-u-between-center" }, el("strong", null, "Save to Bid Workspace"), el("button", { type: "button", className: "fb-ptw-btn fb-u-btn-xs", onClick: () => saveHost.setAttribute("hidden", "") }, "Cancel")),
          el("div", { className: "fb-field fb-u-mb8" }, el("label", null, "Scenario Title"), titleIn),
          el(
            "div",
            { className: "fb-form-grid" },
            el("div", { className: "fb-field" }, el("label", null, "Linked Opportunity (optional)"), oppSel),
            el("div", { className: "fb-field" }, el("label", null, "Go / No-Go Decision"), decSel)
          ),
          el("div", { className: "fb-field" }, el("label", null, "Rationale & Key Assumptions"), ratIn),
          el("div", { className: "fb-ptw-bar fb-u-mb0 fb-u-mt6" }, submitBtn),
          feedback
        );
        saveHost.append(box);

        const opportunities = await loadOpportunitiesList();
        if (mySeq !== container._fbModelerSeq || !oppSel.isConnected) return;
        clear(oppSel);
        oppSel.append(el("option", { value: "" }, "— None (standalone scenario) —"));
        for (const o of opportunities) {
          const lbl = `${o.opp_id || "?"} · ${(o.title || o.product || o.family || "").slice(0, 56)}`;
          oppSel.append(el("option", { value: o.opp_id || "" }, lbl));
        }
      };

      const leftPanel = el(
        "div",
        { className: "fb-intel-panel" },
        el(
          "div",
          { className: "fb-intel-panel-head" },
          el("h2", null, `Historical Price-Quantity Curve — ${capFirst(modelerState.caliberGroup)}${modelerState.roundModel ? ` · ${modelerState.roundModel}` : ""}`),
          el("span", { className: "fb-prov-pill observed" }, "Observed Historical + Estimate")
        ),
        chartSlot,
        el("div", { className: "fb-ptw-note fb-u-mb0" }, data.caveat)
      );

      const rightPanel = el(
        "div",
        { className: "fb-intel-panel" },
        el(
          "div",
          { className: "fb-intel-panel-head" },
          el("h2", null, "Bottom-Up Cost & Target Bid Simulator"),
          el("button", { type: "button", className: "fb-ptw-btn fb-ptw-btn-primary", onClick: openSaveForm }, "Save to Bid Workspace")
        ),
        calBridgeEl,
        el(
          "div",
          { className: "fb-form-grid" },
          numField("Target Quantity (units)", "qty", "100"),
          numField("Direct Material ($/unit)", "directMaterial", "1"),
          numField("Direct Labor ($/unit)", "directLabor", "1"),
          numField("Fringe Rate (%)", "fringePct", "0.5"),
          numField("Mfg Overhead (%)", "overheadPct", "0.5"),
          numField("G&A Rate (%)", "gaPct", "0.5"),
          numField("Cost of Money (%)", "comPct", "0.1"),
          numField("Target Margin / Fee (%)", "targetFeePct", "0.5"),
          numField("Walk-Away Margin (%)", "walkAwayPct", "0.5")
        ),
        simOutSlot,
        saveHost
      );

      container.append(el("div", { className: "fb-intel-grid-modeler" }, leftPanel, rightPanel));
      redrawSim();

      // Comparable Awarded Contracts below
      if (data.recent_contracts && data.recent_contracts.length) {
        const ctbl = el("table", { className: "fb-ptw-table" });
        ctbl.append(
          el("thead", null, el("tr", null, el("th", null, "Signed"), el("th", null, "PIID"), el("th", null, "Contractor"), el("th", null, "Pricing"), el("th", { className: "fb-ptw-num" }, "Obligated"), el("th", { className: "fb-ptw-num" }, "Potential"), el("th", null, "Competition")))
        );
        const ctb = el("tbody");
        for (const ct of data.recent_contracts) {
          ctb.append(
            el(
              "tr",
              null,
              el("td", null, ct.date_signed || "—"),
              el("td", { className: "fb-ptw-mono" }, ct.piid || ct.contract_id || "—"),
              el("td", null, ct.contractor || "—"),
              el("td", null, el("span", { className: "fb-ptw-pill" }, ct.pricing_type || "—")),
              el("td", { className: "fb-ptw-num" }, fmtUsd(ct.obligated_usd)),
              el("td", { className: "fb-ptw-num" }, fmtUsd(ct.potential_value_usd)),
              el("td", null, [ct.extent_competed, ct.offers_received ? `${ct.offers_received} offers` : ""].filter(Boolean).join(" · ") || "—")
            )
          );
        }
        ctbl.append(ctb);
        container.append(
          el(
            "div",
            { className: "fb-intel-panel" },
            el("div", { className: "fb-intel-panel-head" }, el("h3", null, `Comparable Awarded Contracts (${data.recent_contracts.length})`)),
            el("div", { className: "fb-ptw-table-wrap fb-u-mb0" }, ctbl)
          )
        );
      }
    } catch (err) {
      if (mySeq !== container._fbModelerSeq) return;
      renderError(container, err);
    }
  }

  // ---------------------------------------------------------------------------
  // 2B. BID WORKSPACES & 1-PAGE GO/NO-GO BRIEF (#intel/bids)
  // ---------------------------------------------------------------------------

  async function renderBidsWorkspace(container, opts = {}) {
    renderLoading(container, "Loading saved Bid Workspaces...");
    try {
      await getCommandData().catch(() => {});
      let statusFilter = "all";
      let familyFilter = "all";
      let queryFilter = "";
      let includeArchived = false;
      let bidsList = [];
      let detailSeq = 0;
      let listSeq = 0;

      clear(container);
      const heroCountBadge = el("span", { className: "fb-ptw-badge" }, "Private RLS");

      if (opts.fullPage) {
        container.append(
          el(
            "section",
            { className: "fb-intel-hero fb-no-print" },
            el(
              "div",
              null,
              el("h1", null, "Bid Workspaces & Go/No-Go Briefs", heroCountBadge),
              el("p", null, "Track living PTW bid scenarios, iterate cost buildup and margin revisions under FORCE RLS, review TINA/FPEPA/CAS 410 triggers, and print 1-page executive Go/No-Go briefs.")
            ),
            el(
              "div",
              { className: "fb-intel-hero-actions" },
              el("button", { type: "button", className: "fb-ptw-btn fb-ptw-btn-primary", onClick: () => navigateWorkspace("modeler") }, "+ New Scenario in Modeler"),
              el("button", { type: "button", className: "fb-ptw-btn", onClick: () => navigateWorkspace("calibration") }, "Calibration Inputs")
            )
          )
        );
      }

      const statusSel = el(
        "select",
        {
          className: "fb-ptw-select",
          "aria-label": "Filter by Go/No-Go status",
          onChange: (ev) => {
            statusFilter = ev.target.value;
            drawMasterList();
          },
        },
        el("option", { value: "all" }, "All decisions"),
        el("option", { value: "go" }, "Go"),
        el("option", { value: "conditional" }, "Conditional"),
        el("option", { value: "pending" }, "Pending"),
        el("option", { value: "no_go" }, "No-Go")
      );

      const familySel = el(
        "select",
        {
          className: "fb-ptw-select",
          "aria-label": "Filter by product family",
          onChange: (ev) => {
            familyFilter = ev.target.value;
            drawMasterList();
          },
        },
        el("option", { value: "all" }, "All families")
      );

      const qInput = el("input", {
        type: "search",
        className: "fb-ptw-input",
        placeholder: "Filter title, BID ID, opportunity...",
        onInput: (ev) => {
          queryFilter = ev.target.value;
          drawMasterList();
        },
      });

      const archCheck = el("input", {
        type: "checkbox",
        checked: false,
        onChange: (ev) => {
          includeArchived = ev.target.checked;
          reloadList();
        },
      });

      const filterBar = el(
        "div",
        { className: "fb-ptw-bar fb-no-print" },
        statusSel,
        familySel,
        qInput,
        el("label", { className: "fb-u-gap-sm fb-ptw-sub" }, archCheck, "Show archived")
      );

      const listSlot = el("div", { className: "fb-bid-list fb-no-print" });
      const detailSlot = el("div");
      container.append(filterBar, el("div", { className: "fb-bids-layout" }, listSlot, detailSlot));

      const formatVsP50 = (targetPrice, p50, pct) => {
        if (!(p50 > 0) || !(targetPrice > 0)) return "Benchmark N/A";
        const diffPct = ((targetPrice - p50) / p50) * 100;
        const sign = diffPct >= 0 ? "+" : "";
        const pctPart = pct !== null && pct !== undefined && Number.isFinite(Number(pct)) ? `P${Math.round(Number(pct))} · ` : "";
        return `${pctPart}${sign}${diffPct.toFixed(1)}% vs P50`;
      };

      const renderDetail = async (bidId) => {
        const mySeq = ++detailSeq;
        if (!bidId) {
          clear(detailSlot);
          detailSlot.append(
            el(
              "div",
              { className: "fb-bid-brief" },
              el("h3", { className: "fb-u-h3" }, "No Bid Scenario Selected"),
              el("p", { className: "fb-ptw-sub" }, "Select a saved scenario on the left, or create a new scenario directly from the PTW Bid Modeler."),
              el("button", { type: "button", className: "fb-ptw-btn fb-ptw-btn-primary fb-no-print", onClick: () => navigateWorkspace("modeler") }, "Launch PTW Bid Modeler")
            )
          );
          return;
        }

        renderLoading(detailSlot, `Loading scenario ${bidId}...`);
        try {
          const detail = await api(`/api/ptw/bids/${encodeURIComponent(bidId)}`);
          if (mySeq !== detailSeq || bidId !== selectedBidId) return;
          const b = detail.bid || detail;
          const revisions = Array.isArray(detail.revisions) ? detail.revisions : [];
          const linkedOpp = detail.linked_opportunity || b.opportunity || null;
          const mkt = detail.market_context || b.market_band || {};
          const triggers = Array.isArray(detail.regulatory_triggers) ? detail.regulatory_triggers : [];
          const gng = goNoGoMeta(b.go_no_go);
          const p50 = mkt.p50 ?? b.p50 ?? null;
          const p25 = mkt.p25 ?? b.p25 ?? null;
          const p75 = mkt.p75 ?? b.p75 ?? null;
          const pctRank = mkt.market_percentile ?? b.market_percentile ?? null;
          const breakdown = b.cost_breakdown || {};
          const canEdit = currentRole === "owner" || currentRole === "lead";

          clear(detailSlot);
          const brief = el("article", { className: "fb-bid-brief" });

          // Print-only executive header
          brief.append(
            el(
              "div",
              { className: "fb-brief-print-only fb-u-mb8" },
              el(
                "div",
                { className: "fb-u-between" },
                el("strong", null, "FIELDBOOK PRIVATE INTELLIGENCE · 1-PAGE BID REVIEW BRIEF"),
                el("span", { className: "fb-ptw-mono" }, `${b.bid_id} · Rev ${b.revision || 1} · ${new Date().toISOString().slice(0, 10)}`)
              )
            )
          );

          // Title + Actions toolbar
          let archiveArmed = false;
          const archBtn = canEdit && !b.archived
            ? el(
                "button",
                {
                  type: "button",
                  className: "fb-ptw-btn fb-ptw-btn-danger",
                  onClick: async () => {
                    if (!archiveArmed) {
                      archiveArmed = true;
                      archBtn.textContent = "Confirm Archive";
                      return;
                    }
                    archBtn.disabled = true;
                    archBtn.textContent = "Archiving...";
                    try {
                      await api(`/api/ptw/bids/${encodeURIComponent(b.bid_id)}`, { method: "DELETE" });
                      cachedCommand = null;
                      selectedBidId = null;
                      await reloadList();
                      if (includeArchived) refreshBidsSidebarCount();
                    } catch (err) {
                      archBtn.disabled = false;
                      archiveArmed = false;
                      archBtn.textContent = "Archive";
                      renderError(detailSlot, err);
                    }
                  },
                },
                "Archive"
              )
            : null;

          brief.append(
            el(
              "div",
              { className: "fb-intel-panel-head" },
              el(
                "div",
                null,
                el(
                  "h2",
                  null,
                  b.title || b.bid_id,
                  " ",
                  el("span", { className: `fb-gonogo-pill ${gng.key}` }, gng.label),
                  b.archived ? el("span", { className: "fb-ptw-badge warn" }, "Archived") : null
                ),
                el(
                  "div",
                  { className: "fb-ptw-sub" },
                  `${b.bid_id} · Family: ${capFirst(b.caliber_group)} · Revision ${b.revision || 1} · Updated by ${b.updated_by || "—"}`
                )
              ),
              el(
                "div",
                { className: "fb-u-gap-sm fb-no-print" },
                opts.fullPage
                  ? el("button", { type: "button", className: "fb-ptw-btn fb-ptw-btn-primary", onClick: () => window.print() }, "Print 1-Page Bid Review Brief")
                  : el(
                      "button",
                      {
                        type: "button",
                        className: "fb-ptw-btn fb-ptw-btn-primary",
                        onClick: () => navigateWorkspace("bids", { bidId: b.bid_id }),
                      },
                      "Open Full Brief to Print"
                    ),
                el(
                  "button",
                  {
                    type: "button",
                    className: "fb-ptw-btn",
                    onClick: () =>
                      navigateWorkspace("modeler", {
                        caliberGroup: b.caliber_group || "artillery",
                        roundModel: "",
                        assumptions: {
                          qty: numOr(b.quantity, 10000),
                          directMaterial: numOr(b.direct_material, 0),
                          directLabor: numOr(b.direct_labor, 0),
                          fringePct: Number((numOr(b.fringe_rate, 0) * 100).toFixed(2)),
                          overheadPct: Number((numOr(b.overhead_rate, 0) * 100).toFixed(2)),
                          gaPct: Number((numOr(b.ga_rate, 0) * 100).toFixed(2)),
                          comPct: Number((numOr(b.com_rate, 0.015) * 100).toFixed(2)),
                          targetFeePct: numOr(b.margin_pct, 12),
                        },
                      }),
                  },
                  "Open in Bid Modeler"
                ),
                archBtn
              )
            )
          );

          // 4 Executive KPI Cards
          brief.append(
            el(
              "div",
              { className: "fb-ptw-kpis" },
              ...[
                [
                  "Target Unit Price",
                  fmtExactUsd(b.target_unit_price),
                  `Floor: ${fmtExactUsd(b.cost_floor_unit)} · ${b.below_cost_floor ? "⚠ Below Floor" : "Above Floor"}`,
                ],
                [
                  "Total Bid Value",
                  fmtUsd(b.total_bid_value),
                  `${fmtInt(b.quantity)} ${b.unit_basis || "EA"} · Floor ${fmtUsd(b.cost_floor_total)}`,
                ],
                [
                  "Market Position vs P50",
                  formatVsP50(b.target_unit_price, p50, pctRank),
                  p25 && p75 ? `Observed P25–P75: ${fmtUsd(p25)} – ${fmtUsd(p75)}` : "Observed market band unavailable",
                ],
                [
                  "Target / Implied Margin",
                  fmtPct(b.margin_pct),
                  b.implied_margin_pct != null ? `Implied on price: ${fmtPct(b.implied_margin_pct)}` : gng.label,
                ],
              ].map(([lbl, val, sub]) =>
                el(
                  "div",
                  { className: "fb-ptw-kpi" },
                  el("div", { className: "fb-ptw-kpi-lbl" }, lbl),
                  el("div", { className: "fb-ptw-kpi-val" }, val),
                  el("div", { className: "fb-ptw-kpi-sub" }, sub)
                )
              )
            )
          );

          // CAS 410 Cost Buildup Summary Table (concise, print-ready)
          const bidQty = numOr(b.quantity, 0);
          const comRate = numOr(b.com_rate, 0);
          const comCostUnit = numOr(breakdown.cost_of_money, 0);
          const costTbl = el("table", { className: "fb-ptw-table" });
          costTbl.append(
            el("thead", null, el("tr", null, el("th", null, "Cost Element"), el("th", { className: "fb-ptw-num" }, "Rate / Input"), el("th", { className: "fb-ptw-num" }, "Unit USD"), el("th", { className: "fb-ptw-num" }, "Total USD"))),
            el(
              "tbody",
              null,
              el("tr", null, el("td", null, "Direct Material"), el("td", { className: "fb-ptw-num" }, "—"), el("td", { className: "fb-ptw-num" }, fmtExactUsd(b.direct_material)), el("td", { className: "fb-ptw-num" }, fmtUsd(numOr(b.direct_material, 0) * bidQty))),
              el("tr", null, el("td", null, "Direct Labor"), el("td", { className: "fb-ptw-num" }, "—"), el("td", { className: "fb-ptw-num" }, fmtExactUsd(b.direct_labor)), el("td", { className: "fb-ptw-num" }, fmtUsd(numOr(b.direct_labor, 0) * bidQty))),
              el("tr", null, el("td", null, "Fringe (on Direct Labor)"), el("td", { className: "fb-ptw-num" }, fmtPct(numOr(b.fringe_rate, 0) * 100)), el("td", { className: "fb-ptw-num" }, fmtExactUsd(breakdown.fringe_cost)), el("td", { className: "fb-ptw-num" }, fmtUsd(numOr(breakdown.fringe_cost, 0) * bidQty))),
              el("tr", null, el("td", null, "Mfg Overhead (on DL + Fringe)"), el("td", { className: "fb-ptw-num" }, fmtPct(numOr(b.overhead_rate, 0) * 100)), el("td", { className: "fb-ptw-num" }, fmtExactUsd(breakdown.overhead_cost)), el("td", { className: "fb-ptw-num" }, fmtUsd(numOr(breakdown.overhead_cost, 0) * bidQty))),
              el("tr", null, el("td", null, "G&A (CAS 410 TCI Base)"), el("td", { className: "fb-ptw-num" }, fmtPct(numOr(b.ga_rate, 0) * 100)), el("td", { className: "fb-ptw-num" }, fmtExactUsd(breakdown.ga_cost)), el("td", { className: "fb-ptw-num" }, fmtUsd(numOr(breakdown.ga_cost, 0) * bidQty))),
              el("tr", null, el("td", null, "Cost of Money (on TCI Base)"), el("td", { className: "fb-ptw-num" }, fmtPct(comRate * 100)), el("td", { className: "fb-ptw-num" }, fmtExactUsd(comCostUnit)), el("td", { className: "fb-ptw-num" }, fmtUsd(comCostUnit * bidQty))),
              el("tr", null, el("td", null, el("strong", null, "Economic Cost Floor")), el("td", { className: "fb-ptw-num" }, "CAS 410 TCI"), el("td", { className: "fb-ptw-num" }, el("strong", null, fmtExactUsd(b.cost_floor_unit))), el("td", { className: "fb-ptw-num" }, el("strong", null, fmtUsd(b.cost_floor_total))))
            )
          );
          brief.append(
            el("h3", { className: "fb-u-h3-sub" }, "Cost Buildup & Pricing Summary"),
            el("div", { className: "fb-ptw-table-wrap" }, costTbl)
          );

          // Linked Opportunity Card
          if (linkedOpp) {
            const samHref = safeExternalHref(linkedOpp.sam_url);
            brief.append(
              el(
                "div",
                { className: "fb-ptw-card" },
                el(
                  "div",
                  { className: "fb-u-between-center" },
                  el("strong", null, `Linked Opportunity: ${linkedOpp.opp_id} — ${linkedOpp.title || linkedOpp.product || ""}`),
                  el("span", { className: "fb-ptw-pill" }, linkedOpp.stage || "watch")
                ),
                el(
                  "div",
                  { className: "fb-ptw-sub" },
                  [
                    linkedOpp.agency ? `Agency: ${linkedOpp.agency}` : "",
                    linkedOpp.incumbent ? `Incumbent: ${linkedOpp.incumbent}` : "",
                    linkedOpp.response_deadline || linkedOpp.dates ? `Deadline: ${linkedOpp.response_deadline || linkedOpp.dates}` : "",
                  ]
                    .filter(Boolean)
                    .join(" · ")
                ),
                samHref
                  ? el("div", { className: "fb-u-mt6 fb-no-print" }, el("a", { href: samHref, target: "_blank", rel: "noopener noreferrer", className: "fb-ptw-sub" }, "Open SAM.gov notice ↗"))
                  : null
              )
            );
          }

          // Automatic Fieldbook Regulatory Links (TINA / FPEPA / CAS 410)
          const regMap = {
            TINA: REG_GUIDES.tina.href,
            FPEPA: REG_GUIDES.fpepa.href,
            CAS410: REG_GUIDES.cas410.href,
          };
          const effectiveTriggers = triggers.length
            ? triggers
            : [
                {
                  code: "TINA",
                  label: "TINA — Certified Cost or Pricing Data (FAR 15.403-4)",
                  triggered: Number(b.total_bid_value) >= 2_000_000,
                  reason: Number(b.total_bid_value) >= 2_000_000 ? "Total bid value meets or exceeds $2M threshold." : "Below $2M threshold.",
                  fieldbook_href: REG_GUIDES.tina.href,
                },
                {
                  code: "FPEPA",
                  label: "FPEPA — Economic Price Adjustment (FAR 16.203)",
                  triggered: Number(b.total_bid_value) >= 5_000_000,
                  reason: "Evaluate material escalation protection for multi-year or large production runs.",
                  fieldbook_href: REG_GUIDES.fpepa.href,
                },
                {
                  code: "CAS410",
                  label: "CAS 410 — G&A Allocation (48 CFR 9904.410)",
                  triggered: Number(b.total_bid_value) >= 2_000_000,
                  reason: "Verify consistent G&A Total Cost Input base allocation.",
                  fieldbook_href: REG_GUIDES.cas410.href,
                },
              ];

          brief.append(
            el("h3", { className: "fb-u-h3-sub" }, "Fieldbook Regulatory Triggers (TINA / FPEPA / CAS 410)"),
            el(
              "div",
              { className: "fb-reg-links fb-u-mb10" },
              ...effectiveTriggers.map((tr) => {
                const href = regMap[tr.code] || safeInternalHref(tr.fieldbook_href) || REG_GUIDES.tina.href;
                return el(
                  "a",
                  { className: "fb-reg-link", href },
                  el("div", null, el("strong", null, tr.label), el("div", { className: "fb-ptw-sub" }, tr.reason || "")),
                  el("span", { className: `fb-ptw-badge ${tr.triggered ? "warn" : "ok"}` }, tr.triggered ? "Triggered" : "Monitor")
                );
              })
            )
          );

          // Rationale display (always printed)
          brief.append(
            el(
              "div",
              { className: "fb-ptw-card" },
              el("strong", null, "Go / No-Go Executive Rationale"),
              el("p", { className: "fb-u-mt6 fb-u-mb0" }, b.rationale || "No rationale recorded yet.")
            )
          );

          // Edit & Save New Revision Form (or Restore panel for archived scenarios; hidden in print)
          if (canEdit && b.archived) {
            const restoreMsg = el("span", { className: "fb-ptw-sub" }, "");
            const restoreBtn = el(
              "button",
              {
                type: "button",
                className: "fb-ptw-btn fb-ptw-btn-primary",
                onClick: async () => {
                  restoreBtn.disabled = true;
                  restoreBtn.textContent = "Restoring...";
                  restoreMsg.textContent = "";
                  try {
                    await api(`/api/ptw/bids/${encodeURIComponent(b.bid_id)}`, {
                      method: "PUT",
                      body: { archived: false, change_note: "Restored scenario" },
                    });
                    cachedCommand = null;
                    await reloadList(b.bid_id);
                    if (includeArchived) refreshBidsSidebarCount();
                  } catch (err) {
                    restoreBtn.disabled = false;
                    restoreBtn.textContent = "Restore Scenario";
                    restoreMsg.textContent = `Restore failed: ${(err && err.message) || err}`;
                  }
                },
              },
              "Restore Scenario"
            );
            brief.append(
              el(
                "div",
                { className: "fb-ptw-card fb-no-print" },
                el("div", { className: "fb-ptw-note fb-u-mb8" }, "This scenario is archived. Restore it to edit assumptions or save new revisions."),
                el("div", { className: "fb-ptw-bar fb-u-mb0" }, restoreBtn, restoreMsg)
              )
            );
          } else if (canEdit) {
            const editTitle = el("input", { type: "text", className: "fb-ptw-input fb-u-full", value: b.title || "" });
            const editDec = el(
              "select",
              { className: "fb-ptw-select fb-u-full" },
              ...["pending", "go", "conditional", "no_go"].map((stVal) => {
                const opt = el("option", { value: stVal }, goNoGoMeta(stVal).label);
                if (stVal === b.go_no_go) opt.selected = true;
                return opt;
              })
            );
            const editQty = el("input", { type: "number", step: "100", className: "fb-ptw-input", value: numOr(b.quantity, 1) });
            const editTarget = el("input", { type: "number", step: "0.01", className: "fb-ptw-input", value: numOr(b.target_unit_price, 0) });
            const editDm = el("input", { type: "number", step: "0.01", className: "fb-ptw-input", value: numOr(b.direct_material, 0) });
            const editDl = el("input", { type: "number", step: "0.01", className: "fb-ptw-input", value: numOr(b.direct_labor, 0) });
            const editFringe = el("input", { type: "number", step: "0.5", className: "fb-ptw-input", value: Number((numOr(b.fringe_rate, 0) * 100).toFixed(2)) });
            const editOh = el("input", { type: "number", step: "0.5", className: "fb-ptw-input", value: Number((numOr(b.overhead_rate, 0) * 100).toFixed(2)) });
            const editGa = el("input", { type: "number", step: "0.5", className: "fb-ptw-input", value: Number((numOr(b.ga_rate, 0) * 100).toFixed(2)) });
            const editCom = el("input", { type: "number", step: "0.1", min: "0", max: "100", className: "fb-ptw-input", value: Number((numOr(b.com_rate, 0.015) * 100).toFixed(2)) });
            const editMargin = el("input", { type: "number", step: "0.5", className: "fb-ptw-input", value: numOr(b.margin_pct, 0) });
            const editRat = el("textarea", { className: "fb-ptw-textarea", placeholder: "Executive rationale..." });
            editRat.value = b.rationale || "";
            const editNote = el("input", { type: "text", className: "fb-ptw-input fb-u-full", placeholder: "Revision change note (e.g. Updated G&A rate after indirect-rate calibration)" });
            const saveMsg = el("span", { className: "fb-ptw-sub" }, "");

            const recalcBtn = el(
              "button",
              {
                type: "button",
                className: "fb-ptw-btn",
                onClick: () => {
                  const dm = numOr(editDm.value, 0);
                  const dl = numOr(editDl.value, 0);
                  const fr = numOr(editFringe.value, 0) / 100;
                  const oh = numOr(editOh.value, 0) / 100;
                  const ga = numOr(editGa.value, 0) / 100;
                  const com = Math.min(100, Math.max(0, numOr(editCom.value, 0))) / 100;
                  const mg = numOr(editMargin.value, 0) / 100;
                  const tci = dm + dl + dl * fr + (dl + dl * fr) * oh;
                  const fl = tci * (1 + ga + com);
                  if (fl > 0) {
                    const nextPrice = fl * (1 + mg);
                    editTarget.value = String(Number(nextPrice.toFixed(4)));
                    saveMsg.textContent = `Recalculated Target Unit Price to ${fmtExactUsd(nextPrice)} (floor ${fmtExactUsd(fl)})`;
                  }
                },
              },
              "Recalc Price from Cost + Margin"
            );

            const saveRevBtn = el(
              "button",
              {
                type: "button",
                className: "fb-ptw-btn fb-ptw-btn-primary",
                onClick: async () => {
                  saveRevBtn.disabled = true;
                  saveMsg.textContent = "Saving new revision...";
                  try {
                    await api(`/api/ptw/bids/${encodeURIComponent(b.bid_id)}`, {
                      method: "PUT",
                      body: {
                        title: editTitle.value.trim() || b.title,
                        go_no_go: editDec.value,
                        quantity: numOr(editQty.value, numOr(b.quantity, 1)),
                        target_unit_price: numOr(editTarget.value, numOr(b.target_unit_price, 0)),
                        direct_material: numOr(editDm.value, 0),
                        direct_labor: numOr(editDl.value, 0),
                        fringe_rate: Number((numOr(editFringe.value, 0) / 100).toFixed(6)),
                        overhead_rate: Number((numOr(editOh.value, 0) / 100).toFixed(6)),
                        ga_rate: Number((numOr(editGa.value, 0) / 100).toFixed(6)),
                        com_rate: Number((Math.min(100, Math.max(0, numOr(editCom.value, 0))) / 100).toFixed(6)),
                        margin_pct: numOr(editMargin.value, 0),
                        rationale: editRat.value.trim(),
                        change_note: editNote.value.trim() || "Updated in Bid Workspaces",
                      },
                    });
                    await reloadList(b.bid_id);
                  } catch (err) {
                    saveMsg.textContent = `Save failed: ${(err && err.message) || err}`;
                    saveRevBtn.disabled = false;
                  }
                },
              },
              `Save Revision ${(b.revision || 1) + 1}`
            );

            brief.append(
              el(
                "details",
                { className: "fb-ptw-card fb-no-print", open: "" },
                el("summary", { className: "fb-u-clickable" }, el("strong", null, "Edit Assumptions, Decision & Save New Revision")),
                el(
                  "div",
                  { className: "fb-u-mt8" },
                  el(
                    "div",
                    { className: "fb-form-grid" },
                    el("div", { className: "fb-field" }, el("label", null, "Scenario Title"), editTitle),
                    el("div", { className: "fb-field" }, el("label", null, "Go / No-Go Decision"), editDec),
                    el("div", { className: "fb-field" }, el("label", null, "Quantity"), editQty),
                    el("div", { className: "fb-field" }, el("label", null, "Target Unit Price ($)"), editTarget),
                    el("div", { className: "fb-field" }, el("label", null, "Direct Material ($/u)"), editDm),
                    el("div", { className: "fb-field" }, el("label", null, "Direct Labor ($/u)"), editDl),
                    el("div", { className: "fb-field" }, el("label", null, "Fringe (%)"), editFringe),
                    el("div", { className: "fb-field" }, el("label", null, "Overhead (%)"), editOh),
                    el("div", { className: "fb-field" }, el("label", null, "G&A (%)"), editGa),
                    el("div", { className: "fb-field" }, el("label", null, "Cost of Money (%)"), editCom),
                    el("div", { className: "fb-field" }, el("label", null, "Target Margin (%)"), editMargin)
                  ),
                  el("div", { className: "fb-field" }, el("label", null, "Decision Rationale"), editRat),
                  el("div", { className: "fb-field fb-u-mb8" }, el("label", null, "Revision Change Note"), editNote),
                  el("div", { className: "fb-ptw-bar fb-u-mb0" }, saveRevBtn, recalcBtn, saveMsg)
                )
              )
            );
          } else {
            brief.append(
              el("div", { className: "fb-ptw-note fb-no-print" }, `Read-only role (${currentRole}): scenario edits and archiving require lead or owner permissions.`)
            );
          }

          // Revision History Timeline (full history on screen; bounded to latest 3 in 1-page print brief)
          if (revisions.length) {
            const timeline = el("div", { className: "fb-rev-timeline" });
            revisions.forEach((rev, idx) => {
              const rg = goNoGoMeta(rev.go_no_go);
              timeline.append(
                el(
                  "div",
                  { className: idx >= 3 ? "fb-rev-item fb-no-print" : "fb-rev-item" },
                  el(
                    "div",
                    { className: "fb-u-between-center" },
                    el("div", { className: "fb-u-gap-sm" }, el("strong", null, `Rev ${rev.revision}`), el("span", { className: `fb-gonogo-pill ${rg.key}` }, rg.label), el("span", { className: "fb-ptw-mono" }, `${fmtExactUsd(rev.target_unit_price)} × ${fmtInt(rev.quantity)} (${fmtPct(rev.margin_pct)})`)),
                    el("span", { className: "fb-ptw-sub" }, `${rev.updated_by || "—"} · ${String(rev.updated_at || "").slice(0, 16).replace("T", " ")}`)
                  ),
                  rev.change_note ? el("div", { className: "fb-u-mt6" }, rev.change_note) : null
                )
              );
            });
            if (revisions.length > 3) {
              timeline.append(
                el(
                  "div",
                  { className: "fb-ptw-sub fb-print-only" },
                  `Showing latest 3 of ${revisions.length} revisions (full history retained in workspace audit log)`
                )
              );
            }
            brief.append(el("h3", { className: "fb-u-h3-sub" }, `Revision History (${revisions.length})`), timeline);
          }

          detailSlot.append(brief);
        } catch (err) {
          if (mySeq !== detailSeq || bidId !== selectedBidId) return;
          renderError(detailSlot, err);
        }
      };

      const drawMasterList = (drawOpts = {}) => {
        clear(listSlot);
        const filtered = bidsList.filter((b) => {
          if (statusFilter !== "all" && b.go_no_go !== statusFilter) return false;
          if (familyFilter !== "all" && (b.caliber_group || "").toLowerCase() !== familyFilter) return false;
          if (queryFilter) {
            const hay = `${b.bid_id} ${b.title || ""} ${b.opp_id || ""} ${b.caliber_group || ""} ${b.rationale || ""}`.toLowerCase();
            if (!hay.includes(queryFilter.toLowerCase())) return false;
          }
          return true;
        });

        if (!filtered.length) {
          listSlot.append(
            el(
              "div",
              { className: "fb-ptw-card" },
              el("strong", null, "No bid scenarios match."),
              el("p", { className: "fb-ptw-sub fb-u-mb0" }, "Use the PTW Bid Modeler to save your first bid scenario, or widen the filters above.")
            )
          );
          if (!selectedBidId && !drawOpts.skipDetail) renderDetail(null);
          return;
        }

        if (!selectedBidId || !filtered.some((b) => b.bid_id === selectedBidId)) {
          selectedBidId = filtered[0].bid_id;
          if (!drawOpts.skipDetail) renderDetail(selectedBidId);
        }

        for (const b of filtered) {
          const gng = goNoGoMeta(b.go_no_go);
          const flags = Array.isArray(b.regulatory_flags) ? b.regulatory_flags : [];
          listSlot.append(
            el(
              "button",
              {
                type: "button",
                className: `fb-bid-item${b.bid_id === selectedBidId ? " active" : ""}`,
                onClick: () => {
                  selectedBidId = b.bid_id;
                  drawMasterList();
                  renderDetail(b.bid_id);
                },
              },
              el(
                "div",
                { className: "fb-u-between" },
                el("span", { className: "fb-bid-item-title" }, b.title || b.bid_id),
                el("span", { className: `fb-gonogo-pill ${gng.key}` }, gng.label)
              ),
              el(
                "div",
                { className: "fb-ptw-sub" },
                `${b.bid_id} · ${capFirst(b.caliber_group)} · Rev ${b.revision || 1}${b.opp_id ? ` · ${b.opp_id}` : ""}`
              ),
              el(
                "div",
                { className: "fb-bid-item-kpis" },
                el("span", null, "Target ", el("strong", null, fmtExactUsd(b.target_unit_price))),
                el("span", null, "Total ", el("strong", null, fmtUsd(b.total_bid_value))),
                el("span", null, formatVsP50(b.target_unit_price, b.p50, b.market_percentile)),
                el("span", null, "Margin ", el("strong", null, fmtPct(b.margin_pct)))
              ),
              flags.length
                ? el(
                    "div",
                    { className: "fb-u-gap-sm" },
                    ...flags.map((f) => el("span", { className: "fb-ptw-badge warn" }, f))
                  )
                : null
            )
          );
        }
      };

      const reloadList = async (focusBidId = undefined) => {
        const myListSeq = ++listSeq;
        const qs = includeArchived ? "?include_archived=true" : "";
        const res = await api(`/api/ptw/bids${qs}`);
        if (myListSeq !== listSeq) return;
        bidsList = Array.isArray(res && res.items) ? res.items : [];
        if (res && res.role) currentRole = res.role;
        heroCountBadge.textContent = `${bidsList.length} Scenario${bidsList.length === 1 ? "" : "s"} · ${currentRole}`;
        if (!includeArchived) {
          const activeCount = res && res.count != null ? Number(res.count) : bidsList.length;
          updateSidebarCount("bids", activeCount);
        }

        const fams = [...new Set(bidsList.map((b) => String(b.caliber_group || "").toLowerCase()).filter(Boolean))].sort();
        clear(familySel);
        familySel.append(el("option", { value: "all" }, "All families"));
        for (const f of fams) {
          const opt = el("option", { value: f }, capFirst(f));
          if (f === familyFilter) opt.selected = true;
          familySel.append(opt);
        }

        if (focusBidId !== undefined) selectedBidId = focusBidId;
        drawMasterList({ skipDetail: true });
        if (selectedBidId && bidsList.some((b) => b.bid_id === selectedBidId)) {
          await renderDetail(selectedBidId);
        } else {
          await renderDetail(null);
        }
      };

      await reloadList(selectedBidId);
    } catch (err) {
      renderError(container, err);
    }
  }

  // ---------------------------------------------------------------------------
  // 3. COMPETITORS MATRIX & HEAD-TO-HEAD COMPARATOR (#intel/competitors + a/mkt.html)
  // ---------------------------------------------------------------------------

  async function renderCompetitorsWorkspace(container, opts = {}) {
    clear(container);
    let sub = opts.initialSub || "landscape";
    const subTabs = el("div", { className: "fb-ptw-subtabs" });
    const body = el("div");

    if (opts.fullPage) {
      const firmCount = (cachedCommand && cachedCommand.counts && cachedCommand.counts.competitors) || 0;
      container.append(
        el(
          "section",
          { className: "fb-intel-hero" },
          el(
            "div",
            null,
            el("h1", null, "Competitors & Head-to-Head Comparator", firmCount ? el("span", { className: "fb-ptw-badge" }, `${fmtInt(firmCount)} Tracked Firms`) : null),
            el("p", null, "Inspect product-family coverage across tracked competitors, compare up to 4 firms side-by-side on unit prices, contracts, facilities, and margins, and drill into cited dossiers.")
          )
        )
      );
    }

    const drawTabs = () => {
      clear(subTabs);
      for (const [id, lbl] of [
        ["landscape", "Coverage Matrix"],
        ["compare", `Head-to-Head Compare (${selectedCompareIds.length})`],
        ["contradictions", "Market Contradictions"],
      ]) {
        subTabs.append(
          el(
            "button",
            {
              type: "button",
              className: `fb-ptw-subtab${sub === id ? " active" : ""}`,
              onClick: () => {
                sub = id;
                drawTabs();
                drawBody();
              },
            },
            lbl
          )
        );
      }
    };

    const drawBody = () => {
      if (sub === "landscape") return renderLandscapeMatrix(body, { onCompareJump: () => { sub = "compare"; drawTabs(); drawBody(); } });
      if (sub === "compare") return renderCompareView(body);
      return renderContradictionsView(body);
    };

    container.append(subTabs, body);
    drawTabs();
    drawBody();
  }

  async function renderLandscapeMatrix(container, opts = {}) {
    renderLoading(container, "Loading competitor coverage matrix...");
    try {
      await getCommandData().catch(() => {});
      const data = await api("/api/ptw/analytics/landscape");
      clear(container);

      let tierFilter = "all";
      let qFilter = "";
      const wrap = el("div");

      const drawTable = () => {
        clear(wrap);
        const fams = data.families || [];
        const rows = (data.firms || []).filter((f) => {
          if (tierFilter !== "all" && (f.tier || "").toLowerCase() !== tierFilter) return false;
          if (qFilter) {
            const hay = `${f.display_name} ${f.parent || ""} ${f.firm_id}`.toLowerCase();
            if (!hay.includes(qFilter.toLowerCase())) return false;
          }
          return true;
        });

        const tbl = el("table", { className: "fb-ptw-table" });
        tbl.append(
          el(
            "thead",
            null,
            el(
              "tr",
              null,
              el("th", null, "Cmp"),
              el("th", null, "Competitor"),
              el("th", null, "Tier"),
              ...fams.map((fam) => el("th", { className: "fb-u-center" }, capFirst(fam))),
              el("th", { className: "fb-ptw-num" }, "Claims")
            )
          )
        );
        const tb = el("tbody");
        for (const f of rows) {
          const isChecked = selectedCompareIds.includes(f.firm_id);
          const cb = el("input", {
            type: "checkbox",
            checked: isChecked,
            "aria-label": `Select ${f.display_name} for comparison`,
            onChange: (ev) => {
              if (ev.target.checked) {
                if (!selectedCompareIds.includes(f.firm_id)) {
                  selectedCompareIds = [...selectedCompareIds, f.firm_id].slice(-4);
                }
              } else {
                selectedCompareIds = selectedCompareIds.filter((id) => id !== f.firm_id);
              }
              drawTable();
            },
          });
          tb.append(
            el(
              "tr",
              null,
              el("td", null, cb),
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
                ),
                f.parent ? el("div", { className: "fb-ptw-sub" }, f.parent) : null
              ),
              el("td", null, el("span", { className: "fb-ptw-pill" }, f.tier || "—")),
              ...fams.map((fam) =>
                el(
                  "td",
                  { className: "fb-u-center" },
                  f.coverage && f.coverage[fam] ? el("span", { className: "fb-mat-yes" }, "✓") : el("span", { className: "fb-mat-no" }, "·")
                )
              ),
              el("td", { className: "fb-ptw-num" }, fmtInt(f.existing_claim_count || 0))
            )
          );
        }
        tbl.append(tb);
        wrap.append(el("div", { className: "fb-ptw-table-wrap" }, tbl));
      };

      const searchIn = el("input", {
        type: "search",
        className: "fb-ptw-input",
        placeholder: "Filter firm or parent...",
        onInput: (ev) => {
          qFilter = ev.target.value;
          drawTable();
        },
      });
      const tierSel = el(
        "select",
        {
          className: "fb-ptw-select",
          onChange: (ev) => {
            tierFilter = ev.target.value;
            drawTable();
          },
        },
        el("option", { value: "all" }, "All tiers"),
        el("option", { value: "major" }, "Major primes"),
        el("option", { value: "minor" }, "Minor / specialty")
      );

      container.append(
        el(
          "div",
          { className: "fb-ptw-bar" },
          searchIn,
          tierSel,
          el(
            "button",
            {
              type: "button",
              className: "fb-ptw-btn fb-ptw-btn-primary",
              onClick: () => {
                if (opts.onCompareJump) opts.onCompareJump();
                else renderCompareView(container);
              },
            },
            `Compare Selected (${selectedCompareIds.length}/4)`
          )
        ),
        wrap
      );
      drawTable();
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderCompareView(container) {
    renderLoading(container, "Building side-by-side competitor comparison...");
    try {
      const cmd = await getCommandData();
      if (!selectedCompareIds.length) {
        selectedCompareIds = (cmd.top_competitors || []).slice(0, 3).map((c) => c.firm_id);
      }
      const data = await api(`/api/ptw/analytics/compare?firm_ids=${encodeURIComponent(selectedCompareIds.join(","))}`);
      clear(container);

      const items = data.items || [];
      if (!items.length) {
        container.append(el("p", { className: "fb-ptw-sub" }, "Select 1 to 4 competitors from the Coverage Matrix to compare side-by-side."));
        return;
      }

      const tbl = el("table", { className: "fb-ptw-table" });
      tbl.append(
        el(
          "thead",
          null,
          el(
            "tr",
            null,
            el("th", null, "Dimension"),
            ...items.map((it) =>
              el(
                "th",
                null,
                el(
                  "button",
                  {
                    type: "button",
                    className: "fb-ptw-btn",
                    onClick: () => openDrawerOn((c) => renderCompetitorDossier(c, it.competitor.firm_id)),
                  },
                  it.competitor.display_name
                )
              )
            )
          )
        )
      );

      const metricRow = (label, fn) => el("tr", null, el("th", null, label), ...items.map((it) => el("td", null, fn(it))));
      const tb = el(
        "tbody",
        null,
        metricRow("Parent / Country", (it) => `${it.competitor.parent || "—"} (${it.competitor.parent_country || "—"})`),
        metricRow("Tier & Families", (it) => `${it.competitor.tier || "—"} · ${it.competitor.families || "—"}`),
        metricRow("Cited Claims", (it) => fmtInt(it.competitor.existing_claim_count)),
        metricRow("Unit Prices (Min / Med / Max)", (it) => {
          const ps = it.price_summary || {};
          return ps.obs_count ? `${fmtUsd(ps.min_usd)} / ${fmtUsd(ps.median_usd)} / ${fmtUsd(ps.max_usd)} (n=${ps.obs_count})` : "No direct price rows";
        }),
        metricRow("Awarded Contracts", (it) => {
          const cs = it.contracts_summary || {};
          return cs.contract_count ? `${cs.contract_count} awards · ${fmtUsd(cs.obligated_usd)} obligated / ${fmtUsd(cs.potential_usd)} ceiling` : "—";
        }),
        metricRow("Parent Operating Margin", (it) => {
          const ms = it.parent_margins || [];
          return ms.length ? ms.slice(0, 3).map((m) => `${m.fiscal_year}: ${fmtPct(m.margin_pct)}`).join(" · ") : "Not publicly reported";
        }),
        metricRow("Tracked Facilities", (it) => {
          const fs = it.facilities || [];
          return fs.length ? fs.slice(0, 4).map((f) => f.facility_name).join("; ") + (fs.length > 4 ? ` (+${fs.length - 4})` : "") : "—";
        }),
        metricRow("Incumbent Opportunities", (it) => {
          const os = it.incumbent_opportunities || [];
          return os.length ? os.slice(0, 3).map((o) => `${o.opp_id}: ${o.title || o.family}`).join("; ") : "—";
        })
      );
      tbl.append(tb);
      container.append(el("div", { className: "fb-ptw-table-wrap" }, tbl));
    } catch (err) {
      renderError(container, err);
    }
  }

  // ---------------------------------------------------------------------------
  // 4. PIPELINE & AWARDED CONTRACTS RADAR (#intel/pipeline + a/prg.html + a/ctf.html)
  // ---------------------------------------------------------------------------

  async function renderPipelineWorkspace(container, opts = {}) {
    renderLoading(container, "Loading pipeline and awarded contracts...");
    try {
      const cmd = await getCommandData();
      clear(container);

      if (opts.fullPage) {
        container.append(
          el(
            "section",
            { className: "fb-intel-hero" },
            el(
              "div",
              null,
              el("h1", null, "Pipeline & Awarded Contracts Radar", el("span", { className: "fb-ptw-badge" }, `${fmtUsd(cmd.total_obligated_usd)} Obligated`)),
              el("p", null, `Track active solicitations, sources sought, recompete watches, and ${fmtInt(cmd.counts.contracts || 0)} awarded contracts with pricing-type and competition mix.`)
            )
          )
        );
      }

      const pricingItems = (cmd.pricing_type_mix || []).map((p) => ({
        label: p.pricing_bucket,
        value: p.n,
        valueText: `${p.n} (${fmtUsd(p.obligated_usd)})`,
      }));
      container.append(
        el(
          "div",
          { className: "fb-intel-panel fb-u-mb14" },
          el("div", { className: "fb-intel-panel-head" }, el("h3", null, "Award Pricing-Type Distribution"), el("span", { className: "fb-ptw-sub" }, `Total ceiling: ${fmtUsd(cmd.total_potential_usd)}`)),
          el("div", { className: "fb-chart-wrap fb-u-mb0" }, buildHorizontalBarSvg(pricingItems, { padL: 195, padR: 115, rowH: 26 }))
        )
      );

      let sub = opts.initialSub || "opportunities";
      const tabs = el("div", { className: "fb-ptw-subtabs" });
      const body = el("div");
      const draw = () => {
        clear(tabs);
        for (const [id, lbl] of [
          ["opportunities", `Opportunities Pipeline (${cmd.counts.opportunities || 0})`],
          ["contracts", `Awarded Contracts (${cmd.counts.contracts || 0})`],
        ]) {
          tabs.append(
            el(
              "button",
              {
                type: "button",
                className: `fb-ptw-subtab${sub === id ? " active" : ""}`,
                onClick: () => {
                  sub = id;
                  draw();
                },
              },
              lbl
            )
          );
        }
        if (sub === "opportunities") renderOpportunitiesView(body);
        else renderContractsView(body);
      };
      container.append(tabs, body);
      draw();
    } catch (err) {
      renderError(container, err);
    }
  }

  // ---------------------------------------------------------------------------
  // 5. INDUSTRIAL BASE & FACILITIES (#intel/facilities + a/ind.html + a/sup.html)
  // ---------------------------------------------------------------------------

  async function renderFacilitiesWorkspace(container, opts = {}) {
    renderLoading(container, "Loading industrial base footprint...");
    try {
      const cmd = await getCommandData();
      clear(container);
      if (opts.fullPage) {
        container.append(
          el(
            "section",
            { className: "fb-intel-hero" },
            el(
              "div",
              null,
              el("h1", null, "Industrial Base & Competitor Facilities", el("span", { className: "fb-ptw-badge" }, `${cmd.counts.facilities || 0} Sites`)),
              el("p", null, "GOCO, Army-backed, and company-owned production sites, operator contract terms, capital investments, and product lines.")
            )
          )
        );
      }
      const mixItems = (cmd.facility_mix || []).map((m) => ({
        label: m.bucket,
        value: m.n,
        valueText: `${m.n} sites`,
      }));
      container.append(
        el(
          "div",
          { className: "fb-intel-panel fb-u-mb14" },
          el("div", { className: "fb-intel-panel-head" }, el("h3", null, "Operating Arrangement Breakdown")),
          el("div", { className: "fb-chart-wrap fb-u-mb0" }, buildHorizontalBarSvg(mixItems, { padL: 245, padR: 80, rowH: 26 }))
        )
      );
      const tableHost = el("div");
      container.append(tableHost);
      renderFacilitiesView(tableHost);
    } catch (err) {
      renderError(container, err);
    }
  }

  // ---------------------------------------------------------------------------
  // 6. PEER MARGINS BENCHMARK (#intel/margins + a/fpa.html + a/mna.html + a/rte.html)
  // ---------------------------------------------------------------------------

  async function renderMarginsWorkspace(container, opts = {}) {
    renderLoading(container, "Loading peer operating margin benchmarks...");
    try {
      const cmd = await getCommandData();
      clear(container);
      if (opts.fullPage) {
        container.append(
          el(
            "section",
            { className: "fb-intel-hero" },
            el(
              "div",
              null,
              el("h1", null, "Peer Operating Margin Benchmarks", el("span", { className: "fb-ptw-badge" }, `${(cmd.peer_margins || []).length} Parents`)),
              el("p", null, "Reported parent and defense-segment operating margins across FY2023–FY2025 to calibrate target fee and walk-away margin bounds.")
            )
          )
        );
      }
      const marginItems = (cmd.peer_margins || []).map((m) => ({
        label: m.parent,
        value: m.latest_margin_pct,
        valueText: `${fmtPct(m.latest_margin_pct)} (${m.latest_fy})`,
        tone: m.latest_margin_pct >= 20 ? "ok" : m.latest_margin_pct >= 13 ? "accent" : "warn",
      }));
      container.append(
        el(
          "div",
          { className: "fb-intel-panel fb-u-mb14" },
          el("div", { className: "fb-intel-panel-head" }, el("h3", null, "Latest Reported Segment Operating Margin")),
          el("div", { className: "fb-chart-wrap fb-u-mb0" }, buildHorizontalBarSvg(marginItems, { padL: 185, padR: 96 }))
        )
      );
      const tableHost = el("div");
      container.append(tableHost);
      renderMarginsView(tableHost);
    } catch (err) {
      renderError(container, err);
    }
  }

  // ---------------------------------------------------------------------------
  // 7. CALIBRATION & CONTRADICTIONS WORKSPACE (#intel/calibration + a/fnd.html)
  // ---------------------------------------------------------------------------

  async function renderCalibrationWorkspace(container, opts = {}) {
    renderLoading(container, "Loading calibration readiness & conflicts...");
    try {
      const cmd = await getCommandData(true);
      clear(container);
      const calTotal = (cmd.answered_calibration || 0) + (cmd.open_calibration || 0);
      const calPct = calTotal ? Math.round(((cmd.answered_calibration || 0) / calTotal) * 100) : 0;

      if (opts.fullPage) {
        container.append(
          el(
            "section",
            { className: "fb-intel-hero" },
            el(
              "div",
              null,
              el("h1", null, "Calibration Readiness & Conflicts Resolution", el("span", { className: `fb-ptw-badge ${calPct >= 80 ? "ok" : "warn"}` }, `${cmd.answered_calibration}/${calTotal} Inputs Answered`)),
              el("p", null, "Capture private internal cost, capacity, qualification, and target-bid inputs directly in Postgres RLS, and resolve multi-source market contradictions.")
            )
          )
        );
      }

      container.append(
        el(
          "div",
          { className: "fb-intel-panel fb-u-mb14" },
          el("div", { className: "fb-u-between" }, el("strong", null, "PTW Model Internal Calibration Progress"), el("span", { className: "fb-ptw-sub" }, `${cmd.answered_calibration} of ${calTotal} answered (${calPct}%)`)),
          el("progress", { className: "fb-progress", value: calPct, max: 100 })
        )
      );

      let sub = opts.initialSub || "cal";
      const tabs = el("div", { className: "fb-ptw-subtabs" });
      const body = el("div");
      const draw = () => {
        clear(tabs);
        for (const [id, lbl] of [
          ["cal", `Internal Calibration Inputs (${calTotal})`],
          ["ctr", `Multi-Source Contradictions (${cmd.counts.contradictions || 0})`],
        ]) {
          tabs.append(
            el(
              "button",
              {
                type: "button",
                className: `fb-ptw-subtab${sub === id ? " active" : ""}`,
                onClick: () => {
                  sub = id;
                  draw();
                },
              },
              lbl
            )
          );
        }
        if (sub === "cal") renderCalibrationView(body);
        else renderContradictionsView(body);
      };
      container.append(tabs, body);
      draw();
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderAuditWorkspace(container) {
    renderLoading(container, "Loading hash-chained audit trail...");
    try {
      const data = await api("/api/ptw/audit?limit=60");
      clear(container);
      container.append(
        el(
          "section",
          { className: "fb-intel-hero" },
          el("div", null, el("h1", null, "Private Broker Audit Log", el("span", { className: "fb-ptw-badge" }, "SHA-256 Hash-Chained")), el("p", null, "Owner-only append-only record of every authenticated private data query, export, and mutation."))
        )
      );
      const tbl = el("table", { className: "fb-ptw-table" });
      tbl.append(
        el("thead", null, el("tr", null, el("th", null, "Seq"), el("th", null, "Time"), el("th", null, "Actor"), el("th", null, "Role"), el("th", null, "Action"), el("th", { className: "fb-ptw-num" }, "Rows"), el("th", null, "Hash")))
      );
      const tb = el("tbody");
      for (const e of data.entries || []) {
        tb.append(
          el(
            "tr",
            null,
            el("td", { className: "fb-ptw-mono" }, e.seq),
            el("td", { className: "fb-ptw-mono" }, String(e.created_at || "").slice(0, 19).replace("T", " ")),
            el("td", null, e.actor),
            el("td", null, el("span", { className: "fb-ptw-pill" }, e.actor_role)),
            el("td", null, e.action),
            el("td", { className: "fb-ptw-num" }, e.row_count),
            el("td", { className: "fb-ptw-mono" }, String(e.entry_hash || "").slice(0, 14))
          )
        );
      }
      tbl.append(tb);
      container.append(el("div", { className: "fb-ptw-table-wrap" }, tbl));
    } catch (err) {
      renderError(container, err);
    }
  }

  // ---------------------------------------------------------------------------
  // Reusable Detail & Table Renderers (Dossier, Prices, Opportunities, Contracts, etc.)
  // ---------------------------------------------------------------------------

  async function renderCompetitorDossier(container, firmId) {
    renderLoading(container, `Loading dossier for ${firmId}...`);
    try {
      await getCommandData().catch(() => {});
      const data = await api(`/api/ptw/competitors/${encodeURIComponent(firmId)}`);
      const c = data.competitor;
      clear(container);

      container.append(
        el(
          "div",
          { className: "fb-ptw-bar" },
          el("button", { type: "button", className: "fb-ptw-btn", onClick: () => renderLandscapeMatrix(container) }, "← Coverage Matrix"),
          el(
            "button",
            {
              type: "button",
              className: "fb-ptw-btn",
              onClick: () => {
                if (!selectedCompareIds.includes(firmId)) selectedCompareIds = [...selectedCompareIds, firmId].slice(-4);
                closeDrawer();
                navigateWorkspace("competitors", { compareIds: selectedCompareIds });
              },
            },
            "Add to Compare"
          )
        ),
        el(
          "div",
          { className: "fb-ptw-card" },
          el("h3", { className: "fb-u-h3" }, c.display_name),
          el("p", { className: "fb-ptw-sub" }, `ID: ${c.firm_id} · Parent: ${c.parent || "—"} (${c.parent_country || "—"}) · Tier: ${c.tier || "—"} · Families: ${c.families || "—"}`),
          c.notes ? el("p", null, c.notes) : null
        )
      );

      if (data.prices && data.prices.length) {
        container.append(el("h4", null, `Unit-Price Observations (${data.prices.length})`));
        const tbl = el("table", { className: "fb-ptw-table" });
        tbl.append(
          el("thead", null, el("tr", null, el("th", null, "FY"), el("th", null, "Segment"), el("th", null, "Model"), el("th", { className: "fb-ptw-num" }, "Unit USD"), el("th", { className: "fb-ptw-num" }, "Qty"), el("th", null, "Basis"), el("th", null, "Source")))
        );
        const tb = el("tbody");
        for (const p of data.prices.slice(0, 30)) {
          tb.append(
            el(
              "tr",
              null,
              el("td", null, p.fiscal_year || "—"),
              el("td", null, p.caliber_group || "—"),
              el("td", null, p.round_model || "—"),
              el("td", { className: "fb-ptw-num" }, fmtExactUsd(p.unit_cost_usd)),
              el("td", { className: "fb-ptw-num" }, p.quantity_each != null ? fmtInt(p.quantity_each) : "—"),
              el("td", null, el("span", { className: "fb-ptw-pill" }, p.money_basis || "—")),
              el("td", null, p.source_id ? el("button", { type: "button", className: "fb-ptw-btn", onClick: () => renderSourceView(container, p.source_id) }, p.source_id) : "—")
            )
          );
        }
        tbl.append(tb);
        container.append(el("div", { className: "fb-ptw-table-wrap" }, tbl));
      }

      if (data.claims && data.claims.length) {
        container.append(el("h4", null, `Cited Claims (${data.claims.length})`));
        for (const cl of data.claims.slice(0, 20)) {
          const actions = [];
          if (cl.source_id) {
            actions.push(el("button", { type: "button", className: "fb-ptw-btn", onClick: () => renderSourceView(container, cl.source_id) }, `Source ${cl.source_id}`));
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
          container.append(
            el(
              "div",
              { className: "fb-ptw-card" },
              el("div", null, el("strong", null, cl.claim_id), " ", el("span", { className: "fb-ptw-pill" }, cl.effective_status || "unchecked")),
              el("p", null, cl.claim_text),
              cl.quote ? el("p", { className: "fb-ptw-sub" }, `"${cl.quote}"`) : null,
              el("div", { className: "fb-ptw-bar fb-u-mb0" }, ...actions)
            )
          );
        }
      }

      if (currentRole === "owner" || currentRole === "lead") {
        const noteInput = el("textarea", {
          className: "fb-ptw-textarea",
          placeholder: "Add private analyst note for this competitor...",
        });
        container.append(
          el(
            "div",
            { className: "fb-ptw-card" },
            el("h4", { className: "fb-u-h3" }, "Private Analyst Notes"),
            ...(data.notes || []).map((n) => el("p", null, el("strong", null, `${n.author}: `), n.body)),
            noteInput,
            el(
              "div",
              { className: "fb-ptw-bar fb-u-mb0" },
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

      const qIn = el("input", { type: "search", className: "fb-ptw-input", placeholder: "Search model, contractor, notes...", value: filters.q || "" });
      const calIn = el("input", { type: "search", className: "fb-ptw-input", placeholder: "Family (artillery, mortar...)", value: filters.caliber_group || "" });
      const runFilter = () => renderPricesView(container, { q: qIn.value, caliber_group: calIn.value, limit: filters.limit });
      qIn.addEventListener("keydown", (ev) => { if (ev.key === "Enter") runFilter(); });
      calIn.addEventListener("keydown", (ev) => { if (ev.key === "Enter") runFilter(); });

      const exportQs = new URLSearchParams();
      if (filters.caliber_group) exportQs.set("caliber_group", filters.caliber_group);
      if (filters.q) exportQs.set("q", filters.q);
      const exportHref = `/api/ptw/export/price-ledger.csv${exportQs.toString() ? `?${exportQs.toString()}` : ""}`;

      container.append(
        el(
          "div",
          { className: "fb-ptw-bar" },
          qIn,
          calIn,
          el("button", { type: "button", className: "fb-ptw-btn", onClick: runFilter }, "Filter"),
          el("a", { className: "fb-ptw-btn", href: exportHref, download: "price-ledger.csv" }, "Export CSV"),
          el("span", { className: "fb-ptw-sub" }, `Showing ${(data.items || []).length} of ${fmtInt(data.total ?? 0)}`)
        )
      );

      const tbl = el("table", { className: "fb-ptw-table" });
      tbl.append(
        el("thead", null, el("tr", null, el("th", null, "FY"), el("th", null, "Family"), el("th", null, "Model / Item"), el("th", null, "Contractor"), el("th", { className: "fb-ptw-num" }, "Unit USD"), el("th", { className: "fb-ptw-num" }, "Qty"), el("th", null, "Basis"), el("th", null, "Source")))
      );
      const tb = el("tbody");
      for (const p of data.items || []) {
        const modelLabel = p.round_model || p.item_title || p.line_title || "—";
        const contractorLabel = p.contractor_norm || p.contractor || (p.is_to_be_selected ? "To be selected" : "—");
        tb.append(
          el(
            "tr",
            null,
            el("td", null, p.fiscal_year || "—"),
            el("td", null, p.caliber_group || "—"),
            el("td", null, modelLabel),
            el("td", null, contractorLabel),
            el("td", { className: "fb-ptw-num" }, fmtExactUsd(p.unit_cost_usd)),
            el("td", { className: "fb-ptw-num" }, p.quantity_each != null ? fmtInt(p.quantity_each) : "—"),
            el("td", null, el("span", { className: "fb-ptw-pill" }, p.money_basis || "—")),
            el("td", null, p.source_id ? el("button", { type: "button", className: "fb-ptw-btn", onClick: () => openDrawerOn((c) => renderSourceView(c, p.source_id)) }, p.source_id) : "—")
          )
        );
      }
      tbl.append(tb);
      container.append(el("div", { className: "fb-ptw-table-wrap" }, tbl));
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderOpportunitiesView(container) {
    renderLoading(container, "Loading opportunities pipeline...");
    try {
      const data = await api("/api/ptw/opportunities");
      clear(container);
      let stageQ = "";
      const wrap = el("div");

      const draw = () => {
        clear(wrap);
        const rows = (data.items || []).filter((o) => {
          if (!stageQ) return true;
          const hay = `${o.opp_id} ${o.title || ""} ${o.family || ""} ${o.stage || ""} ${o.incumbent || ""}`.toLowerCase();
          return hay.includes(stageQ.toLowerCase());
        });
        const tbl = el("table", { className: "fb-ptw-table" });
        tbl.append(
          el("thead", null, el("tr", null, el("th", null, "ID"), el("th", null, "Title / Notice"), el("th", null, "Family"), el("th", null, "Stage"), el("th", null, "Incumbent"), el("th", null, "Deadline"), el("th", null, "Action")))
        );
        const tb = el("tbody");
        for (const o of rows) {
          const fam = (o.family || "").toLowerCase();
          const modelFam = ["artillery", "mortar", "medium", "tank", "small", "grenade"].find((f) => fam.includes(f));
          const samHref = safeExternalHref(o.sam_url);
          tb.append(
            el(
              "tr",
              null,
              el("td", { className: "fb-ptw-mono" }, o.opp_id || "—"),
              el(
                "td",
                null,
                el("strong", null, o.title || o.product || "—"),
                samHref ? el("div", null, el("a", { href: samHref, target: "_blank", rel: "noopener noreferrer", className: "fb-ptw-sub" }, "SAM notice ↗")) : null
              ),
              el("td", null, o.family || "—"),
              el("td", null, el("span", { className: "fb-ptw-pill" }, o.stage || "watch")),
              el("td", null, o.incumbent || "—"),
              el("td", { className: "fb-ptw-mono" }, o.response_deadline || o.dates || "—"),
              el(
                "td",
                null,
                modelFam
                  ? el("button", { type: "button", className: "fb-ptw-btn", onClick: () => navigateWorkspace("modeler", { caliberGroup: modelFam, roundModel: "" }) }, "Model bid")
                  : "—"
              )
            )
          );
        }
        tbl.append(tb);
        wrap.append(el("div", { className: "fb-ptw-table-wrap" }, tbl));
      };

      const inp = el("input", {
        type: "search",
        className: "fb-ptw-input",
        placeholder: "Filter stage, family, incumbent...",
        onInput: (ev) => {
          stageQ = ev.target.value;
          draw();
        },
      });
      container.append(el("div", { className: "fb-ptw-bar" }, inp, el("span", { className: "fb-ptw-sub" }, `${(data.items || []).length} opportunities`)), wrap);
      draw();
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderContractsView(container, q = "") {
    renderLoading(container, "Loading awarded contracts...");
    try {
      const qs = q ? `?q=${encodeURIComponent(q)}&limit=80` : "?limit=80";
      const data = await api(`/api/ptw/contracts${qs}`);
      clear(container);

      const input = el("input", { type: "search", className: "fb-ptw-input", placeholder: "Filter contractor, PIID, family...", value: q });
      input.addEventListener("keydown", (ev) => { if (ev.key === "Enter") renderContractsView(container, input.value); });
      container.append(
        el("div", { className: "fb-ptw-bar" }, input, el("button", { type: "button", className: "fb-ptw-btn", onClick: () => renderContractsView(container, input.value) }, "Filter"), el("span", { className: "fb-ptw-sub" }, `${(data.items || []).length} contracts`))
      );

      const tbl = el("table", { className: "fb-ptw-table" });
      tbl.append(
        el("thead", null, el("tr", null, el("th", null, "Signed"), el("th", null, "PIID"), el("th", null, "Contractor"), el("th", null, "Family"), el("th", null, "Pricing"), el("th", { className: "fb-ptw-num" }, "Obligated"), el("th", { className: "fb-ptw-num" }, "Potential"), el("th", null, "Competed")))
      );
      const tb = el("tbody");
      for (const ct of data.items || []) {
        tb.append(
          el(
            "tr",
            null,
            el("td", null, ct.date_signed || "—"),
            el("td", { className: "fb-ptw-mono" }, ct.piid || ct.contract_id || "—"),
            el("td", null, ct.contractor || "—"),
            el("td", null, ct.family || ct.caliber_class || "—"),
            el("td", null, el("span", { className: "fb-ptw-pill" }, ct.pricing_type || "—")),
            el("td", { className: "fb-ptw-num" }, fmtUsd(ct.obligated_usd)),
            el("td", { className: "fb-ptw-num" }, fmtUsd(ct.potential_value_usd)),
            el("td", null, ct.extent_competed || "—")
          )
        );
      }
      tbl.append(tb);
      container.append(el("div", { className: "fb-ptw-table-wrap" }, tbl));
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderFacilitiesView(container) {
    renderLoading(container, "Loading facilities...");
    try {
      const data = await api("/api/ptw/facilities");
      clear(container);
      let q = "";
      const wrap = el("div");
      const draw = () => {
        clear(wrap);
        const rows = (data.items || []).filter((f) => {
          if (!q) return true;
          return `${f.facility_name || ""} ${f.location || ""} ${f.operator || ""} ${f.owner || ""} ${f.products || ""} ${f.operating_arrangement || ""}`.toLowerCase().includes(q.toLowerCase());
        });
        const tbl = el("table", { className: "fb-ptw-table" });
        tbl.append(
          el("thead", null, el("tr", null, el("th", null, "Facility"), el("th", null, "Location"), el("th", null, "Arrangement"), el("th", null, "Operator / Owner"), el("th", null, "Products"), el("th", null, "Status")))
        );
        const tb = el("tbody");
        for (const f of rows) {
          tb.append(
            el(
              "tr",
              null,
              el("td", null, el("strong", null, f.facility_name || f.facility_id || "—")),
              el("td", null, f.location || "—"),
              el("td", null, f.operating_arrangement || "—"),
              el("td", null, [f.operator, f.owner].filter(Boolean).join(" / ") || "—"),
              el("td", null, f.products || "—"),
              el("td", null, f.status || "—")
            )
          );
        }
        tbl.append(tb);
        wrap.append(el("div", { className: "fb-ptw-table-wrap" }, tbl));
      };
      const inp = el("input", { type: "search", className: "fb-ptw-input", placeholder: "Filter site, GOCO, operator, product...", onInput: (ev) => { q = ev.target.value; draw(); } });
      container.append(el("div", { className: "fb-ptw-bar" }, inp, el("span", { className: "fb-ptw-sub" }, `${(data.items || []).length} facilities`)), wrap);
      draw();
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderMarginsView(container, q = "") {
    renderLoading(container, "Loading margin history...");
    try {
      const qs = q ? `?q=${encodeURIComponent(q)}` : "";
      const data = await api(`/api/ptw/margins${qs}`);
      clear(container);
      const tbl = el("table", { className: "fb-ptw-table" });
      tbl.append(
        el("thead", null, el("tr", null, el("th", null, "Parent"), el("th", null, "Segment"), el("th", null, "FY"), el("th", { className: "fb-ptw-num" }, "Sales"), el("th", { className: "fb-ptw-num" }, "Operating Income"), el("th", { className: "fb-ptw-num" }, "Margin"), el("th", null, "Measure")))
      );
      const tb = el("tbody");
      for (const m of data.items || []) {
        const unit = [m.currency, m.unit].filter(Boolean).join(" ");
        tb.append(
          el(
            "tr",
            null,
            el("td", null, el("strong", null, m.parent || "—")),
            el("td", null, m.segment || "—"),
            el("td", null, m.fiscal_year || "—"),
            el("td", { className: "fb-ptw-num" }, m.sales ? `${m.sales}${unit ? ` ${unit}` : ""}` : "—"),
            el("td", { className: "fb-ptw-num" }, m.operating_income || "—"),
            el("td", { className: "fb-ptw-num" }, el("strong", null, fmtPct(m.margin_pct))),
            el("td", null, el("span", { className: "fb-ptw-pill" }, m.income_measure || "—"))
          )
        );
      }
      tbl.append(tb);
      container.append(el("div", { className: "fb-ptw-table-wrap" }, tbl));
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderContradictionsView(container) {
    renderLoading(container, "Loading multi-source contradictions...");
    try {
      await getCommandData().catch(() => {});
      const data = await api("/api/ptw/contradictions");
      clear(container);
      let statusFilter = "open";
      const wrap = el("div");

      const draw = () => {
        clear(wrap);
        const items = (data.items || []).filter((c) => statusFilter === "all" || c.status === statusFilter);
        if (!items.length) {
          wrap.append(el("p", { className: "fb-ptw-sub" }, "No contradictions match this status filter."));
          return;
        }
        for (const c of items.slice(0, 40)) {
          const canEdit = currentRole === "owner" || currentRole === "lead";
          const interpIn = canEdit
            ? el("textarea", { className: "fb-ptw-textarea", placeholder: "Record working interpretation or resolution rationale..." }, c.working_interpretation || "")
            : null;
          if (interpIn) interpIn.value = c.working_interpretation || "";
          const statusSel = canEdit
            ? el(
                "select",
                { className: "fb-ptw-select" },
                ...["open", "resolved_primary", "resolved_secondary", "unresolved_in_source", "closed"].map((st) => {
                  const opt = el("option", { value: st }, st);
                  if (st === c.status) opt.selected = true;
                  return opt;
                })
              )
            : null;
          const msgEl = el("span", { className: "fb-ptw-sub" }, "");

          wrap.append(
            el(
              "div",
              { className: "fb-ptw-card" },
              el("div", null, el("strong", null, `${c.contradiction_id}: ${c.topic || "Multi-source discrepancy"}`), " ", el("span", { className: `fb-ptw-badge ${c.status === "open" ? "warn" : "ok"}` }, c.status || "open")),
              c.conflict_description ? el("p", null, c.conflict_description) : null,
              c.decision_impact ? el("p", { className: "fb-ptw-sub" }, `Decision impact: ${c.decision_impact}`) : null,
              !canEdit && c.working_interpretation ? el("p", { className: "fb-ptw-sub" }, `Working interpretation: ${c.working_interpretation}`) : null,
              interpIn,
              canEdit
                ? el(
                    "div",
                    { className: "fb-ptw-bar fb-u-mb0" },
                    statusSel,
                    el(
                      "button",
                      {
                        type: "button",
                        className: "fb-ptw-btn fb-ptw-btn-primary",
                        onClick: async () => {
                          msgEl.textContent = "Saving...";
                          try {
                            await api(`/api/ptw/contradictions/${encodeURIComponent(c.contradiction_id)}`, {
                              method: "PUT",
                              body: { status: statusSel.value, working_interpretation: interpIn.value.trim() },
                            });
                            c.status = statusSel.value;
                            c.working_interpretation = interpIn.value.trim();
                            cachedCommand = null;
                            msgEl.textContent = "Saved to private DB";
                          } catch (err) {
                            msgEl.textContent = `Save failed: ${(err && err.message) || err}`;
                          }
                        },
                      },
                      "Update resolution"
                    ),
                    msgEl
                  )
                : null
            )
          );
        }
      };

      const sel = el(
        "select",
        { className: "fb-ptw-select", onChange: (ev) => { statusFilter = ev.target.value; draw(); } },
        el("option", { value: "open" }, "Open conflicts"),
        el("option", { value: "all" }, `All conflicts (${(data.items || []).length})`),
        el("option", { value: "resolved_primary" }, "Resolved (primary)"),
        el("option", { value: "closed" }, "Closed")
      );
      container.append(el("div", { className: "fb-ptw-bar" }, sel), wrap);
      draw();
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderCalibrationView(container) {
    renderLoading(container, "Loading private calibration questions...");
    try {
      await getCommandData().catch(() => {});
      const data = await api("/api/ptw/calibration");
      clear(container);
      container.append(
        el("div", { className: "fb-ptw-note" }, "Internal calibration inputs save directly to your private Postgres database behind FORCE RLS and never enter public git.")
      );
      for (const q of data.items || []) {
        const ta = el("textarea", { className: "fb-ptw-textarea", placeholder: "Enter internal cost, capacity, rate, or bid calibration input..." });
        ta.value = q.answer || "";
        const statusMsg = el("span", { className: "fb-ptw-sub" }, q.answered_by ? `Last updated by ${q.answered_by}` : "");
        container.append(
          el(
            "div",
            { className: "fb-ptw-card" },
            el("div", null, el("strong", null, `${q.question_id}: ${q.input_name}`), " ", el("span", { className: `fb-ptw-badge ${q.status === "open" ? "warn" : "ok"}` }, q.status)),
            q.why_it_matters ? el("p", { className: "fb-ptw-sub" }, `Unlocks: ${q.why_it_matters}`) : null,
            ta,
            el(
              "div",
              { className: "fb-ptw-bar fb-u-mb0" },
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
                          cachedCommand = null;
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
          )
        );
      }
    } catch (err) {
      renderError(container, err);
    }
  }

  async function renderSourceView(container, sourceId, windowNum = 1) {
    renderLoading(container, `Loading primary source ${sourceId}...`);
    try {
      const data = await api(`/api/ptw/sources/${encodeURIComponent(sourceId)}?window=${windowNum}`);
      const s = data.source;
      clear(container);
      container.append(
        el("div", { className: "fb-ptw-bar" }, el("button", { type: "button", className: "fb-ptw-btn", onClick: () => selectDrawerTab(activeDrawerTab) }, "← Back")),
        el(
          "div",
          { className: "fb-ptw-card" },
          el("h3", { className: "fb-u-h3" }, `${s.source_id}: ${s.title || ""}`),
          el("p", { className: "fb-ptw-sub" }, `Publisher: ${s.publisher || "—"} · Type: ${s.source_type || "—"} · Retrieved: ${s.retrieved_at || "—"} · SHA-256: ${(s.source_sha256 || "").slice(0, 16)}`)
        )
      );
      if (data.excerpt) {
        const ex = data.excerpt;
        container.append(
          el(
            "div",
            { className: "fb-ptw-bar" },
            el("span", { className: "fb-ptw-sub" }, `Lines ${ex.start_line}–${ex.end_line} of ${ex.total_lines} (${ex.file})`),
            windowNum > 1 ? el("button", { type: "button", className: "fb-ptw-btn", onClick: () => renderSourceView(container, sourceId, windowNum - 1) }, "Prev 50") : null,
            ex.end_line < ex.total_lines ? el("button", { type: "button", className: "fb-ptw-btn", onClick: () => renderSourceView(container, sourceId, windowNum + 1) }, "Next 50") : null
          ),
          el("pre", { className: "fb-ptw-pre" }, ex.text)
        );
      } else {
        container.append(el("p", { className: "fb-ptw-sub" }, "No plain-text snapshot excerpt available for this source."));
      }
    } catch (err) {
      renderError(container, err);
    }
  }

  // ---------------------------------------------------------------------------
  // 8. DATA FRESHNESS & LIVE INGESTION CONSOLE (#intel/ingest)
  // ---------------------------------------------------------------------------

  const MANUAL_INGEST_MAX_BYTES = 512 * 1024;
  const MANUAL_SAMPLE_HEADERS = {
    price_ledger: "observation_id,fiscal_year,caliber_group,round_model,unit_cost_usd,quantity_each,contractor,money_basis",
    opportunities: "opp_id,title,family,stage,incumbent,response_deadline,agency,sam_url",
    contracts: "piid,contractor,date_signed,family,pricing_type,obligated_usd,potential_value_usd,psc,naics",
    claims: "claim_id,claim_text,source_id,quote,as_of_date,value,unit",
  };

  function renderIngestPreviewBox(targetSlot, res, opts = {}) {
    clear(targetSlot);
    if (!res) return;
    const errors = Array.isArray(res.errors) ? res.errors : [];
    const preview = Array.isArray(res.preview) ? res.preview : [];
    const dupCount = Number(res.existing_count ?? res.rows_skipped ?? 0);
    const isCommitted = res.dry_run === false || res.status === "committed";

    const box = el("div", { className: "fb-ingest-preview" });
    box.append(
      el(
        "div",
        { className: "fb-u-between-center" },
        el("strong", null, isCommitted ? `Committed Run ${res.run_id || ""}` : `Dry-Run Preview ${res.run_id || ""}`),
        el("span", { className: `fb-ptw-badge ${errors.length ? "warn" : "ok"}` }, isCommitted ? "Committed to Private DB" : errors.length ? `${errors.length} Validation Issue(s)` : "Ready to Commit")
      ),
      el(
        "div",
        { className: "fb-u-gap-sm fb-u-mt6 fb-u-mb8" },
        el("span", { className: "fb-ptw-pill" }, `Parsed: ${fmtInt(res.rows_parsed ?? 0)}`),
        el("span", { className: "fb-ptw-pill" }, `Valid: ${fmtInt(res.rows_valid ?? 0)}`),
        isCommitted
          ? el("span", { className: "fb-ptw-badge ok" }, `Inserted: ${fmtInt(res.rows_inserted ?? 0)} · Updated: ${fmtInt(res.rows_updated ?? 0)}`)
          : el("span", { className: "fb-ptw-badge ok" }, `New: ${fmtInt(res.new_count ?? res.rows_inserted ?? 0)} · Existing/Updates: ${fmtInt(dupCount)}`),
        el("span", { className: "fb-ptw-pill" }, `Skipped: ${fmtInt(res.rows_skipped ?? 0)}`)
      )
    );

    if (errors.length) {
      const errBox = el("div", { className: "fb-ingest-errors" }, el("strong", null, `Validation Errors (${errors.length}):`));
      for (const e of errors.slice(0, 12)) {
        const line = typeof e === "string" ? e : `Row ${e.row ?? "?"}${e.field ? ` [${e.field}]` : ""}: ${e.error || JSON.stringify(e)}`;
        errBox.append(el("div", null, line));
      }
      if (errors.length > 12) {
        errBox.append(el("div", null, `… and ${errors.length - 12} more error(s)`));
      }
      box.append(errBox);
    }

    if (preview.length) {
      const sample = preview.slice(0, 10);
      const firstRec = (sample.find((p) => p && p.record && typeof p.record === "object") || {}).record || {};
      const recCols = Object.keys(firstRec).slice(0, 5);
      const tbl = el("table", { className: "fb-ptw-table" });
      tbl.append(
        el(
          "thead",
          null,
          el(
            "tr",
            null,
            el("th", null, "Row"),
            el("th", null, "Action"),
            el("th", null, "Key"),
            ...recCols.map((k) => el("th", null, k))
          )
        )
      );
      const tb = el("tbody");
      for (const p of sample) {
        const rec = (p && p.record) || {};
        const act = String((p && p.action) || "preview");
        const actTone = act === "insert" ? "ok" : act === "update" ? "warn" : "";
        tb.append(
          el(
            "tr",
            null,
            el("td", { className: "fb-ptw-mono" }, p.row ?? "—"),
            el("td", null, el("span", { className: `fb-ptw-badge ${actTone}` }, act)),
            el("td", { className: "fb-ptw-mono" }, p.key || "—"),
            ...recCols.map((k) => {
              const v = rec[k];
              return el("td", null, v === null || v === undefined || v === "" ? "—" : String(v).slice(0, 48));
            })
          )
        );
      }
      tbl.append(tb);
      box.append(
        el("div", { className: "fb-ptw-table-wrap fb-u-mb0" }, tbl),
        preview.length > 10 ? el("div", { className: "fb-ptw-sub fb-u-mt6" }, `Showing first 10 of ${preview.length} preview rows.`) : null
      );
    } else if (!errors.length) {
      box.append(el("p", { className: "fb-ptw-sub fb-u-mb0" }, opts.emptyNote || "No rows returned for this preview."));
    }

    targetSlot.append(box);
  }

  async function renderIngestWorkspace(container, opts = {}) {
    renderLoading(container, "Loading Data Freshness & Ingestion Console...");
    try {
      await getCommandData().catch(() => {});
      const statusSlot = el("div");
      const runsSlot = el("div");
      const watchlistSlot = el("div");
      const canWrite = () => currentRole === "owner" || currentRole === "lead";

      clear(container);
      const roleBadge = el("span", { className: "fb-ptw-badge" }, `Role: ${currentRole}`);

      if (opts.fullPage) {
        container.append(
          el(
            "section",
            { className: "fb-intel-hero" },
            el(
              "div",
              null,
              el("h1", null, "Data Freshness & Live Ingestion Console", roleBadge),
              el("p", null, "Monitor private Postgres dataset freshness, validate and commit structured CSV/JSON drops, and run public-only USASpending award refreshes with full audit provenance.")
            ),
            el(
              "div",
              { className: "fb-intel-hero-actions" },
              el("button", { type: "button", className: "fb-ptw-btn", onClick: () => refreshIngestStatus() }, "Refresh Status"),
              el("button", { type: "button", className: "fb-ptw-btn", onClick: () => navigateWorkspace("command") }, "Command Center")
            )
          )
        );
      }

      container.append(statusSlot);

      // ----- Left Panel: Manual Structured Drop -----
      let manualDryFingerprint = null;
      const targetSel = el(
        "select",
        { className: "fb-ptw-select fb-u-full", "aria-label": "Target table" },
        el("option", { value: "price_ledger" }, "price_ledger (Unit-Price Observations)"),
        el("option", { value: "opportunities" }, "opportunities (Active Pipeline)"),
        el("option", { value: "contracts" }, "contracts (Awarded Contracts)"),
        el("option", { value: "claims" }, "claims (Cited Intelligence Claims)")
      );
      const formatSel = el(
        "select",
        { className: "fb-ptw-select fb-u-full", "aria-label": "Input format" },
        el("option", { value: "csv" }, "CSV"),
        el("option", { value: "json" }, "JSON")
      );
      const sourceTitleIn = el("input", {
        type: "text",
        className: "fb-ptw-input fb-u-full",
        placeholder: "Provenance title (e.g. FY2027 Budget Exhibit P-5 Extract)",
      });
      const sourceUrlIn = el("input", {
        type: "url",
        className: "fb-ptw-input fb-u-full",
        placeholder: "Optional source URL (https://...)",
      });
      const manualDataTa = el("textarea", {
        className: "fb-ptw-textarea mono",
        placeholder: "Paste CSV or JSON rows here, or choose a local text file above...",
      });
      const byteMeter = el("span", { className: "fb-byte-meter" }, "0 B / 512 KiB");
      const sampleHint = el("div", { className: "fb-ptw-sub fb-u-mb8 fb-ingest-hint" }, `Expected CSV columns: ${MANUAL_SAMPLE_HEADERS.price_ledger}`);
      const manualPreviewSlot = el("div");
      const manualMsg = el("span", { className: "fb-ptw-sub" }, "");

      const manualCommitBtn = el(
        "button",
        {
          type: "button",
          className: "fb-ptw-btn fb-ptw-btn-primary",
          disabled: true,
        },
        "Commit to Private DB"
      );

      const buildManualRequestBody = (dryRun = true) => ({
        target: targetSel.value,
        format: formatSel.value,
        data: manualDataTa.value || "",
        source_title: sourceTitleIn.value.trim(),
        source_url: sourceUrlIn.value.trim() || null,
        dry_run: Boolean(dryRun),
      });

      const measureManualBodyBytes = (reqBody) =>
        new TextEncoder().encode(JSON.stringify(reqBody)).length;

      const currentManualFingerprint = () =>
        JSON.stringify([
          targetSel.value,
          formatSel.value,
          sourceTitleIn.value.trim(),
          sourceUrlIn.value.trim(),
          manualDataTa.value,
        ]);

      const invalidateManualDryRun = () => {
        manualDryFingerprint = null;
        manualCommitBtn.disabled = true;
        const reqBody = buildManualRequestBody(true);
        const bytes = measureManualBodyBytes(reqBody);
        const kb = (bytes / 1024).toFixed(1);
        byteMeter.textContent = `${kb} KiB / 512 KiB`;
        byteMeter.className = `fb-byte-meter${bytes > MANUAL_INGEST_MAX_BYTES ? " over" : ""}`;
      };

      targetSel.addEventListener("change", () => {
        sampleHint.textContent = `Expected CSV columns: ${MANUAL_SAMPLE_HEADERS[targetSel.value] || ""}`;
        invalidateManualDryRun();
      });
      formatSel.addEventListener("change", invalidateManualDryRun);
      sourceTitleIn.addEventListener("input", invalidateManualDryRun);
      sourceUrlIn.addEventListener("input", invalidateManualDryRun);
      manualDataTa.addEventListener("input", invalidateManualDryRun);

      const fileInput = el("input", {
        type: "file",
        accept: ".csv,.json,.txt",
        "aria-label": "Choose structured CSV or JSON file",
        onChange: (ev) => {
          const file = ev.target.files && ev.target.files[0];
          if (!file) return;
          if (file.size > MANUAL_INGEST_MAX_BYTES) {
            manualMsg.textContent = `File exceeds 512 KiB Worker cap (${(file.size / 1024).toFixed(1)} KiB). Split into smaller batches.`;
            return;
          }
          const reader = new FileReader();
          reader.onload = () => {
            manualDataTa.value = String(reader.result || "");
            if (file.name.toLowerCase().endsWith(".json")) formatSel.value = "json";
            else if (file.name.toLowerCase().endsWith(".csv")) formatSel.value = "csv";
            if (!sourceTitleIn.value.trim()) {
              sourceTitleIn.value = file.name.replace(/\.[^.]+$/, "");
            }
            manualMsg.textContent = `Loaded ${file.name} locally via FileReader (ready for Dry Run).`;
            invalidateManualDryRun();
            const envelopeBytes = measureManualBodyBytes(buildManualRequestBody(true));
            if (envelopeBytes > MANUAL_INGEST_MAX_BYTES) {
              manualMsg.textContent = `Serialized JSON payload (${(envelopeBytes / 1024).toFixed(1)} KiB) exceeds 512 KiB Worker cap. Split into smaller batches.`;
            }
          };
          reader.onerror = () => {
            manualMsg.textContent = "Failed to read local file.";
          };
          reader.readAsText(file);
        },
      });

      const runManualIngest = async (dryRun) => {
        if (!canWrite()) {
          manualMsg.textContent = "Read-only role: ingestion requires owner or lead permissions.";
          return;
        }
        const title = sourceTitleIn.value.trim();
        const rawUrl = sourceUrlIn.value.trim();
        const rawData = manualDataTa.value;
        if (title.length < 2) {
          manualMsg.textContent = "Source title must be at least 2 characters.";
          return;
        }
        if (rawUrl && !/^https?:\/\/\S+$/i.test(rawUrl)) {
          manualMsg.textContent = "Source URL must start with https:// or http:// (or leave blank).";
          return;
        }
        if (!rawData.trim()) {
          manualMsg.textContent = "Paste CSV/JSON data or choose a file first.";
          return;
        }
        const reqBody = buildManualRequestBody(dryRun);
        const payloadBytes = measureManualBodyBytes(reqBody);
        if (payloadBytes > MANUAL_INGEST_MAX_BYTES) {
          manualMsg.textContent = `Serialized request (${(payloadBytes / 1024).toFixed(1)} KiB) exceeds 512 KiB limit; split into smaller chunks.`;
          return;
        }
        const requestFp = currentManualFingerprint();
        if (!dryRun && manualDryFingerprint !== requestFp) {
          manualMsg.textContent = "Inputs changed since dry run. Run Preview Dry Run again before committing.";
          manualCommitBtn.disabled = true;
          return;
        }

        manualDryBtn.disabled = true;
        manualCommitBtn.disabled = true;
        manualMsg.textContent = dryRun ? "Validating structured drop (dry run)..." : "Committing rows to private Postgres DB...";
        try {
          const res = await api("/api/ptw/ingest/manual", {
            method: "POST",
            body: reqBody,
          });
          const errs = Array.isArray(res && res.errors) ? res.errors : [];
          if (dryRun) {
            if (currentManualFingerprint() !== requestFp) {
              clear(manualPreviewSlot);
              manualDryFingerprint = null;
              manualCommitBtn.disabled = true;
              manualMsg.textContent = "Inputs changed during dry run. Run Preview Dry Run again before committing.";
            } else {
              renderIngestPreviewBox(manualPreviewSlot, res);
              if (errs.length === 0 && Number(res.rows_valid || 0) > 0) {
                manualDryFingerprint = requestFp;
                manualCommitBtn.disabled = !canWrite();
                manualMsg.textContent = `Clean dry run: ${res.rows_valid} valid row(s). Commit unlocked.`;
              } else {
                manualDryFingerprint = null;
                manualCommitBtn.disabled = true;
                manualMsg.textContent = errs.length ? `Fix ${errs.length} validation error(s) before committing.` : "No valid rows parsed.";
              }
            }
          } else {
            renderIngestPreviewBox(manualPreviewSlot, res);
            manualDryFingerprint = null;
            manualCommitBtn.disabled = true;
            cachedCommand = null;
            manualMsg.textContent = `Committed ${res.rows_inserted || 0} inserted, ${res.rows_updated || 0} updated, ${res.rows_skipped || 0} skipped.`;
            await refreshIngestStatus();
          }
        } catch (err) {
          manualDryFingerprint = null;
          manualCommitBtn.disabled = true;
          manualMsg.textContent = `Ingest failed: ${(err && err.message) || err}`;
        } finally {
          manualDryBtn.disabled = !canWrite();
        }
      };

      const manualDryBtn = el(
        "button",
        { type: "button", className: "fb-ptw-btn", disabled: !canWrite(), onClick: () => runManualIngest(true) },
        "Preview Dry Run"
      );
      manualCommitBtn.addEventListener("click", () => runManualIngest(false));

      const manualPanel = el(
        "div",
        { className: "fb-intel-panel" },
        el(
          "div",
          { className: "fb-intel-panel-head" },
          el("h2", null, "Manual Structured Drop"),
          el("span", { className: "fb-ptw-badge" }, "Dry-Run Gated · ≤512 KiB")
        ),
        !canWrite()
          ? el("div", { className: "fb-ptw-note" }, `Read-only role (${currentRole}): structured ingestion requires lead or owner permissions.`)
          : null,
        el(
          "div",
          { className: "fb-form-grid" },
          el("div", { className: "fb-field" }, el("label", null, "Target Dataset"), targetSel),
          el("div", { className: "fb-field" }, el("label", null, "Format"), formatSel),
          el("div", { className: "fb-field" }, el("label", null, "Source Title"), sourceTitleIn),
          el("div", { className: "fb-field" }, el("label", null, "Source URL (optional)"), sourceUrlIn)
        ),
        el("div", { className: "fb-file-row" }, fileInput, byteMeter),
        sampleHint,
        manualDataTa,
        el("div", { className: "fb-ptw-bar fb-u-mb0" }, manualDryBtn, manualCommitBtn, manualMsg),
        manualPreviewSlot
      );

      // ----- Right Panel: Live Public USASpending Award Refresh + Watchlist -----
      let usaDryFingerprint = null;
      const usaRecipIn = el("input", { type: "text", className: "fb-ptw-input fb-u-full", placeholder: "Public recipient names (comma-separated)" });
      const usaPscIn = el("input", { type: "text", className: "fb-ptw-input fb-u-full", placeholder: "4-char PSC codes (e.g. 1315, 1320)" });
      const usaNaicsIn = el("input", { type: "text", className: "fb-ptw-input fb-u-full", placeholder: "NAICS codes (e.g. 332993, 332994)" });
      const usaDaysIn = el("input", { type: "number", min: "1", max: "730", step: "1", className: "fb-ptw-input", value: "90" });
      const usaLimitIn = el("input", { type: "number", min: "1", max: "100", step: "1", className: "fb-ptw-input", value: "25" });
      const usaPreviewSlot = el("div");
      const usaMsg = el("span", { className: "fb-ptw-sub" }, "");

      const parseCsvTokens = (str) =>
        String(str || "")
          .split(",")
          .map((s) => s.trim())
          .filter(Boolean);

      const getUsaQuery = () => ({
        recipient_names: parseCsvTokens(usaRecipIn.value),
        psc_codes: parseCsvTokens(usaPscIn.value).map((s) => s.toUpperCase()),
        naics_codes: parseCsvTokens(usaNaicsIn.value),
        days_back: Math.min(730, Math.max(1, Math.round(Number(usaDaysIn.value) || 90))),
        limit: Math.min(100, Math.max(1, Math.round(Number(usaLimitIn.value) || 25))),
      });

      const usaCommitBtn = el(
        "button",
        { type: "button", className: "fb-ptw-btn fb-ptw-btn-primary", disabled: true },
        "Commit New Awards"
      );

      const invalidateUsaDryRun = () => {
        usaDryFingerprint = null;
        usaCommitBtn.disabled = true;
      };
      for (const inp of [usaRecipIn, usaPscIn, usaNaicsIn, usaDaysIn, usaLimitIn]) {
        inp.addEventListener("input", invalidateUsaDryRun);
      }

      const runUsaSpending = async (dryRun) => {
        if (!canWrite()) {
          usaMsg.textContent = "Read-only role: live award refresh requires owner or lead permissions.";
          return;
        }
        const q = getUsaQuery();
        if (!q.recipient_names.length && !q.psc_codes.length && !q.naics_codes.length) {
          usaMsg.textContent = "Provide at least one Recipient name, 4-char PSC code, or NAICS code.";
          return;
        }
        const badPsc = q.psc_codes.find((c) => !/^[A-Z0-9]{4}$/.test(c));
        if (badPsc) {
          usaMsg.textContent = `Invalid PSC code "${badPsc}": must be exactly 4 alphanumeric characters.`;
          return;
        }
        const requestFp = JSON.stringify(q);
        if (!dryRun && usaDryFingerprint !== requestFp) {
          usaMsg.textContent = "Filters changed since dry run. Run Preview USASpending (Dry Run) first.";
          usaCommitBtn.disabled = true;
          return;
        }

        usaDryBtn.disabled = true;
        usaCommitBtn.disabled = true;
        usaMsg.textContent = dryRun ? "Querying public USASpending API (dry run)..." : "Committing new awards to private contracts table...";
        try {
          const res = await api("/api/ptw/ingest/usaspending", {
            method: "POST",
            body: { ...q, dry_run: dryRun },
          });
          if (dryRun) {
            if (JSON.stringify(getUsaQuery()) !== requestFp) {
              clear(usaPreviewSlot);
              usaDryFingerprint = null;
              usaCommitBtn.disabled = true;
              usaMsg.textContent = "Filters changed during dry run. Run Preview USASpending (Dry Run) again before committing.";
            } else {
              renderIngestPreviewBox(usaPreviewSlot, res, { emptyNote: "No public awards matched these filters in the selected window." });
              const errs = Array.isArray(res && res.errors) ? res.errors : [];
              if (errs.length === 0 && Number(res.rows_valid || 0) > 0) {
                usaDryFingerprint = requestFp;
                usaCommitBtn.disabled = !canWrite();
                usaMsg.textContent = `Preview complete: ${res.new_count ?? res.rows_inserted ?? 0} new award(s), ${res.existing_count ?? 0} existing.`;
              } else {
                usaDryFingerprint = null;
                usaCommitBtn.disabled = true;
                usaMsg.textContent = errs.length ? `Preview reported ${errs.length} issue(s).` : "No matching public awards to commit.";
              }
            }
          } else {
            renderIngestPreviewBox(usaPreviewSlot, res, { emptyNote: "No public awards matched these filters in the selected window." });
            usaDryFingerprint = null;
            usaCommitBtn.disabled = true;
            cachedCommand = null;
            usaMsg.textContent = `Committed ${res.rows_inserted || 0} inserted, ${res.rows_updated || 0} updated, ${res.rows_skipped || 0} skipped.`;
            await refreshIngestStatus();
          }
        } catch (err) {
          usaDryFingerprint = null;
          usaCommitBtn.disabled = true;
          usaMsg.textContent = `USASpending refresh failed: ${(err && err.message) || err}`;
        } finally {
          usaDryBtn.disabled = !canWrite();
        }
      };

      const usaDryBtn = el(
        "button",
        { type: "button", className: "fb-ptw-btn", disabled: !canWrite(), onClick: () => runUsaSpending(true) },
        "Preview USASpending (Dry Run)"
      );
      usaCommitBtn.addEventListener("click", () => runUsaSpending(false));

      // Watchlist inline creator
      const wlLabelIn = el("input", { type: "text", className: "fb-ptw-input fb-u-grow", placeholder: "Watchlist preset label..." });
      const wlSaveMsg = el("span", { className: "fb-ptw-sub" }, "");
      const wlSaveBtn = el(
        "button",
        {
          type: "button",
          className: "fb-ptw-btn",
          disabled: !canWrite(),
          onClick: async () => {
            const q = getUsaQuery();
            const label = wlLabelIn.value.trim();
            if (label.length < 2) {
              wlSaveMsg.textContent = "Enter a watchlist label (≥2 chars).";
              return;
            }
            if (!q.recipient_names.length && !q.psc_codes.length && !q.naics_codes.length) {
              wlSaveMsg.textContent = "Set at least one Recipient, PSC, or NAICS filter above first.";
              return;
            }
            wlSaveBtn.disabled = true;
            wlSaveMsg.textContent = "Saving watchlist preset...";
            try {
              await api("/api/ptw/ingest/watchlist", {
                method: "POST",
                body: {
                  label,
                  recipient_name: q.recipient_names[0] || null,
                  recipient_names: q.recipient_names,
                  psc_codes: q.psc_codes,
                  naics_codes: q.naics_codes,
                  enabled: true,
                },
              });
              wlLabelIn.value = "";
              wlSaveMsg.textContent = "Saved to watchlist.";
              await refreshIngestStatus();
            } catch (err) {
              wlSaveMsg.textContent = `Save failed: ${(err && err.message) || err}`;
            } finally {
              wlSaveBtn.disabled = !canWrite();
            }
          },
        },
        "Save to Watchlist"
      );

      const usaPanel = el(
        "div",
        { className: "fb-intel-panel" },
        el(
          "div",
          { className: "fb-intel-panel-head" },
          el("h2", null, "Live Public USASpending Award Refresh"),
          el("span", { className: "fb-ptw-badge ok" }, "Public query filters only · Zero private data egress")
        ),
        !canWrite()
          ? el("div", { className: "fb-ptw-note" }, `Read-only role (${currentRole}): running public award refreshes or editing the watchlist requires lead or owner permissions.`)
          : null,
        el(
          "div",
          { className: "fb-form-grid" },
          el("div", { className: "fb-field" }, el("label", null, "Recipient Names (comma-separated)"), usaRecipIn),
          el("div", { className: "fb-field" }, el("label", null, "4-Char PSC Codes"), usaPscIn),
          el("div", { className: "fb-field" }, el("label", null, "NAICS Codes"), usaNaicsIn),
          el("div", { className: "fb-field" }, el("label", null, "Days Back (1–730)"), usaDaysIn),
          el("div", { className: "fb-field" }, el("label", null, "Max Results Limit (1–100)"), usaLimitIn)
        ),
        el("div", { className: "fb-ptw-bar fb-u-mb8" }, usaDryBtn, usaCommitBtn, usaMsg),
        usaPreviewSlot,
        el("h3", { className: "fb-u-h3-sub" }, "Freshness Watchlist Presets"),
        canWrite() ? el("div", { className: "fb-ptw-bar fb-u-mb8" }, wlLabelIn, wlSaveBtn, wlSaveMsg) : null,
        watchlistSlot
      );

      container.append(el("div", { className: "fb-intel-grid-2" }, manualPanel, usaPanel), runsSlot);

      const refreshIngestStatus = async () => {
        const st = await api("/api/ptw/ingest/status");
        if (st && st.role) {
          currentRole = st.role;
          roleBadge.textContent = `Role: ${currentRole}`;
        }
        manualDryBtn.disabled = !canWrite();
        usaDryBtn.disabled = !canWrite();
        wlSaveBtn.disabled = !canWrite();
        if (!canWrite()) {
          manualCommitBtn.disabled = true;
          usaCommitBtn.disabled = true;
        }
        const f = (st && st.freshness) || {};
        const cInfo = f.contracts || {};
        const pInfo = f.price_ledger || {};
        const oInfo = f.opportunities || {};
        const clInfo = f.claims || {};

        // 1. Freshness KPI Strip
        clear(statusSlot);
        statusSlot.append(
          el(
            "div",
            { className: "fb-ptw-kpis" },
            ...[
              ["Awarded Contracts", fmtInt(cInfo.count), cInfo.latest_date ? `Latest signed: ${cInfo.latest_date}` : "Latest date unknown"],
              ["Unit-Price Ledger", fmtInt(pInfo.count), pInfo.latest_fy ? `Latest FY: ${pInfo.latest_fy}` : "Latest FY unknown"],
              ["Active Opportunities", fmtInt(oInfo.count), oInfo.latest_date ? `Latest date: ${oInfo.latest_date}` : "Latest date unknown"],
              ["Cited Claims", fmtInt(clInfo.count), clInfo.latest_date ? `Latest as-of: ${clInfo.latest_date}` : "Latest date unknown"],
            ].map(([lbl, val, sub]) =>
              el(
                "div",
                { className: "fb-ptw-kpi" },
                el("div", { className: "fb-ptw-kpi-lbl" }, lbl),
                el("div", { className: "fb-ptw-kpi-val" }, val),
                el("div", { className: "fb-ptw-kpi-sub" }, sub)
              )
            )
          )
        );

        // 2. Watchlist Manager
        clear(watchlistSlot);
        const wlItems = Array.isArray(st && st.watchlist) ? st.watchlist : [];
        if (!wlItems.length) {
          watchlistSlot.append(el("p", { className: "fb-ptw-sub fb-u-mb0" }, "No watchlist presets saved yet. Fill any public Recipient, PSC, or NAICS filter above and save it for 1-click refresh."));
        } else {
          for (const w of wlItems) {
            const recipients = Array.isArray(w.recipient_names) && w.recipient_names.length
              ? w.recipient_names
              : (w.recipient_name ? [w.recipient_name] : []);
            const pscStr = Array.isArray(w.psc_codes) && w.psc_codes.length ? `PSC: ${w.psc_codes.join(", ")}` : "";
            const naicsStr = Array.isArray(w.naics_codes) && w.naics_codes.length ? `NAICS: ${w.naics_codes.join(", ")}` : "";
            const recipStr = recipients.length
              ? `${recipients.length > 1 ? "Recipients" : "Recipient"}: ${recipients.join(", ")}`
              : "";
            const lastStr = w.last_run_at ? `Last run: ${String(w.last_run_at).slice(0, 16).replace("T", " ")}` : "Never run";

            watchlistSlot.append(
              el(
                "div",
                { className: "fb-watchlist-item" },
                el(
                  "div",
                  null,
                  el("strong", null, w.label || w.watch_id),
                  el("div", { className: "fb-ptw-sub" }, [recipStr, pscStr, naicsStr, lastStr].filter(Boolean).join(" · "))
                ),
                el(
                  "div",
                  { className: "fb-u-gap-sm" },
                  el(
                    "button",
                    {
                      type: "button",
                      className: "fb-ptw-btn",
                      disabled: !canWrite(),
                      title: canWrite() ? "Load filters and run dry-run preview" : "Requires lead or owner role",
                      onClick: () => {
                        if (!canWrite()) return;
                        usaRecipIn.value = recipients.join(", ");
                        usaPscIn.value = (w.psc_codes || []).join(", ");
                        usaNaicsIn.value = (w.naics_codes || []).join(", ");
                        invalidateUsaDryRun();
                        usaMsg.textContent = `Loaded watchlist "${w.label || w.watch_id}" — running dry-run preview...`;
                        runUsaSpending(true);
                      },
                    },
                    "Run Watchlist Item"
                  ),
                  canWrite()
                    ? el(
                        "button",
                        {
                          type: "button",
                          className: "fb-ptw-btn fb-ptw-btn-danger",
                          onClick: async () => {
                            try {
                              await api(`/api/ptw/ingest/watchlist/${encodeURIComponent(w.watch_id)}`, { method: "DELETE" });
                              await refreshIngestStatus();
                            } catch (err) {
                              wlSaveMsg.textContent = `Delete failed: ${(err && err.message) || err}`;
                            }
                          },
                        },
                        "Delete"
                      )
                    : null
                )
              )
            );
          }
        }

        // 3. Recent Ingestion Runs Audit Table
        clear(runsSlot);
        const runs = Array.isArray(st && st.recent_runs) ? st.recent_runs : [];
        const rTbl = el("table", { className: "fb-ptw-table" });
        rTbl.append(
          el(
            "thead",
            null,
            el(
              "tr",
              null,
              el("th", null, "Run ID"),
              el("th", null, "Source Type"),
              el("th", null, "Target"),
              el("th", null, "Status"),
              el("th", { className: "fb-ptw-num" }, "Inserted"),
              el("th", { className: "fb-ptw-num" }, "Updated"),
              el("th", { className: "fb-ptw-num" }, "Skipped"),
              el("th", null, "Actor"),
              el("th", null, "Timestamp")
            )
          )
        );
        const rTb = el("tbody");
        if (!runs.length) {
          rTb.append(el("tr", null, el("td", { colspan: "9", className: "fb-ptw-sub" }, "No ingestion runs recorded yet.")));
        } else {
          for (const r of runs) {
            const stTone = r.status === "committed" ? "ok" : r.status === "failed" ? "bad" : "warn";
            rTb.append(
              el(
                "tr",
                null,
                el("td", { className: "fb-ptw-mono" }, r.run_id || "—"),
                el("td", null, el("span", { className: "fb-ptw-pill" }, r.source_type || "—")),
                el("td", { className: "fb-ptw-mono" }, r.target_table || "—"),
                el("td", null, el("span", { className: `fb-ptw-badge ${stTone}` }, r.status || "—")),
                el("td", { className: "fb-ptw-num" }, fmtInt(r.rows_inserted ?? 0)),
                el("td", { className: "fb-ptw-num" }, fmtInt(r.rows_updated ?? 0)),
                el("td", { className: "fb-ptw-num" }, fmtInt(r.rows_skipped ?? 0)),
                el("td", null, r.triggered_by || "—"),
                el("td", { className: "fb-ptw-mono" }, String(r.started_at || r.completed_at || "").slice(0, 19).replace("T", " "))
              )
            );
          }
        }
        rTbl.append(rTb);
        runsSlot.append(
          el(
            "div",
            { className: "fb-intel-panel" },
            el(
              "div",
              { className: "fb-intel-panel-head" },
              el("h2", null, `Recent Ingestion Runs Audit (${runs.length})`),
              el("span", { className: "fb-ptw-sub" }, "All dry-run and committed runs logged under Postgres FORCE RLS")
            ),
            el("div", { className: "fb-ptw-table-wrap fb-u-mb0" }, rTbl)
          )
        );
      };

      await refreshIngestStatus();
    } catch (err) {
      renderError(container, err);
    }
  }

  function renderPanelById(container, panelId) {
    if (panelId === "command") return renderCommandCenter(container);
    if (panelId === "modeler") return renderModelerWorkspace(container);
    if (panelId === "bids") return renderBidsWorkspace(container);
    if (panelId === "landscape") return renderLandscapeMatrix(container);
    if (panelId === "compare") return renderCompareView(container);
    if (panelId === "competitors") return renderCompetitorsWorkspace(container);
    if (panelId === "prices") return renderPricesView(container);
    if (panelId === "pipeline") return renderPipelineWorkspace(container);
    if (panelId === "opportunities") return renderOpportunitiesView(container);
    if (panelId === "contracts") return renderContractsView(container);
    if (panelId === "facilities") return renderFacilitiesWorkspace(container);
    if (panelId === "margins") return renderMarginsWorkspace(container);
    if (panelId === "contradictions") return renderContradictionsView(container);
    if (panelId === "calibration") return renderCalibrationWorkspace(container);
    if (panelId === "ingest") return renderIngestWorkspace(container);
    if (panelId === "audit") return renderAuditWorkspace(container);
  }

  // ---------------------------------------------------------------------------
  // Native Transformation of Sidebar, Home, Subject Areas, Articles, Search, Ask
  // ---------------------------------------------------------------------------

  async function hydrateSidebarNav() {
    const sidebar = document.getElementById("fb:sidebar");
    if (!sidebar) return;

    const brandSmall = sidebar.querySelector(".wk-brand small");
    if (brandSmall) brandSmall.textContent = "Intelligence OS";

    const areasHead = document.getElementById("fb:areasHead");
    if (areasHead) areasHead.textContent = "Reference Knowledgebase";

    const head = el("div", { className: "wk-side-h fb-intel-side-head" }, "Intelligence Workspace", el("span", { className: "fb-intel-side-pill" }, "Live"));
    const ul = el("ul", { "aria-label": "Intelligence Workspace" });

    for (const r of WORKSPACE_ROUTES) {
      const em = el("em", null, "");
      if (r.countKey) sidebarCountEls[r.countKey] = em;
      ul.append(
        el(
          "li",
          null,
          el(
            "a",
            {
              className: "fb-intel-nav-link",
              href: `#intel/${r.id}`,
              "data-intel-route": r.id,
              onClick: (ev) => {
                ev.preventDefault();
                navigateWorkspace(r.id);
              },
            },
            el("span", null, r.label),
            em
          )
        )
      );
    }

    // Insert right before "Reference Knowledgebase"
    if (areasHead) {
      sidebar.insertBefore(head, areasHead);
      sidebar.insertBefore(ul, areasHead);
    } else {
      sidebar.append(head);
      sidebar.append(ul);
    }

    // Populate live counts + owner audit link asynchronously
    try {
      const data = await getCommandData();
      const c = data.counts || {};
      updateSidebarCount("price_ledger", c.price_ledger);
      updateSidebarCount("competitors", c.competitors);
      updateSidebarCount("opportunities", c.opportunities);
      updateSidebarCount("facilities", c.facilities);
      updateSidebarCount("parent_margins", c.parent_margins);
      updateSidebarCount("open_calibration", `${data.open_calibration} open`);
      if (c.bids != null) {
        updateSidebarCount("bids", Number(c.bids));
      } else {
        refreshBidsSidebarCount();
      }
      if (data.role === "owner") {
        ul.append(
          el(
            "li",
            null,
            el(
              "a",
              {
                className: "fb-intel-nav-link",
                href: "#intel/audit",
                "data-intel-route": "audit",
                onClick: (ev) => {
                  ev.preventDefault();
                  navigateWorkspace("audit");
                },
              },
              el("span", null, "Audit Log"),
              el("em", null, "owner")
            )
          )
        );
      }
    } catch {
      // Unauthenticated or unreachable: keep clean nav without counts.
    }
  }

  async function hydrateHomeExperience() {
    const home = document.querySelector(".wk-home");
    if (!home) return;

    // 1. Add live private-intel count badges onto the Subject Area tiles below
    const tiles = home.querySelectorAll(".wk-areas .wk-tile[href]");
    // 2. Prepend the live Executive Command Center right at the top of Home (above the knowledgebase foundation!)
    const cmdMount = el("div", { className: "fb-intel-page fb-u-pb12" });
    home.insertBefore(cmdMount, home.firstChild);

    // Hide the redundant passive textbook hero once the Command Center loads successfully
    const oldHero = home.querySelector(".wk-hero");
    const areasH = document.getElementById("areas-h");

    try {
      const data = await getCommandData();
      if (oldHero) oldHero.setAttribute("hidden", "");
      if (areasH) areasH.textContent = "Reference Knowledgebase Foundation (bolstered with live private intel)";
      await renderCommandCenter(cmdMount, { includeReturnToLibrary: false });

      const c = data.counts || {};
      const badgeByArea = {
        mkt: c.competitors ? `${c.competitors} competitors · ${c.contradictions || 0} conflicts` : null,
        est: c.price_ledger ? `${fmtInt(c.price_ledger)} unit prices · PTW Modeler` : null,
        prg: c.opportunities ? `${c.opportunities} opportunities · ${c.contracts || 0} contracts` : null,
        ctf: c.contracts ? `${c.contracts} awards (${fmtUsd(data.total_obligated_usd)})` : null,
        ind: c.facilities ? `${c.facilities} competitor facilities` : null,
        sup: c.facilities ? `${c.facilities} facilities · ${c.competitors || 0} firms` : null,
        fpa: c.parent_margins ? `${(data.peer_margins || []).length} peer margins` : null,
        mna: c.parent_margins ? `Peer margins · ${c.competitors || 0} firms` : null,
        rte: c.parent_margins ? `${(data.peer_margins || []).length} margin benchmarks` : null,
        fnd: `${data.answered_calibration || 0}/${(data.answered_calibration || 0) + (data.open_calibration || 0)} calibration inputs`,
      };
      for (const tile of tiles) {
        const href = tile.getAttribute("href") || "";
        const m = href.match(/(?:^|\/)a\/([a-z]{3})\.html$/);
        if (!m) continue;
        const label = badgeByArea[m[1]];
        if (label) {
          tile.append(el("span", { className: "fb-ptw-tile-badge" }, label));
        }
      }
    } catch {
      // Unauthenticated or broker unavailable: cleanly remove mount and keep static Home intact.
      cmdMount.remove();
    }
  }

  function hydrateAreaSection() {
    const areaEl = document.querySelector(".wk-area[data-area]");
    if (!areaEl) return;
    const code = (areaEl.getAttribute("data-area") || "").toLowerCase();
    const spec = AREA_PANELS[code];
    if (!spec) return;

    const panelBody = el("div");
    let currentPanel = spec.panels[0].id;
    const subtabsBar = el("div", { className: "fb-ptw-subtabs" });

    const mountPanel = (panelId) => {
      const slot = el("div");
      clear(panelBody);
      panelBody.append(slot);
      renderPanelById(slot, panelId);
    };

    const renderSubtabs = () => {
      clear(subtabsBar);
      for (const p of spec.panels) {
        subtabsBar.append(
          el(
            "button",
            {
              type: "button",
              className: `fb-ptw-subtab${p.id === currentPanel ? " active" : ""}`,
              onClick: () => {
                currentPanel = p.id;
                renderSubtabs();
                mountPanel(currentPanel);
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
        el("h2", { className: "fb-ptw-section-title" }, spec.title, el("span", { className: "fb-ptw-badge" }, "Live Private DB")),
        el("button", { type: "button", className: "fb-ptw-btn fb-ptw-btn-primary", onClick: () => navigateWorkspace(spec.workspace) }, "Expand full workspace")
      ),
      spec.panels.length > 1 ? subtabsBar : null,
      panelBody
    );

    const anchor = areaEl.querySelector(".wk-jump") || areaEl.querySelector(".wk-lead") || areaEl.querySelector(".wk-h1");
    if (anchor && anchor.nextSibling) {
      areaEl.insertBefore(section, anchor.nextSibling);
    } else {
      areaEl.append(section);
    }

    if (spec.panels.length > 1) renderSubtabs();
    mountPanel(currentPanel);
  }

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
      el("summary", null, el("span", null, `Company & Market Intelligence (${spec.title})`), el("span", { className: "fb-ptw-badge" }, "Live Private DB")),
      foldBody
    );

    fold.addEventListener("toggle", async () => {
      if (!fold.open || loaded) return;
      loaded = true;
      renderLoading(foldBody, "Matching private company & market records...");
      try {
        const res = await api("/api/ptw/ask-context", {
          method: "POST",
          body: { question: heading, max_items: 6 },
        }).catch(() => null);
        clear(foldBody);
        const hasHits = res && ((res.claims && res.claims.length) || (res.prices && res.prices.length) || (res.opportunities && res.opportunities.length));
        const contentHost = el("div");
        foldBody.append(contentHost);
        if (hasHits) {
          renderEvidencePack(contentHost, res);
        } else {
          renderPanelById(contentHost, spec.panels[0].id);
        }
        foldBody.append(
          el("div", { className: "fb-ptw-bar fb-u-mt10-mb0" }, el("button", { type: "button", className: "fb-ptw-btn fb-ptw-btn-primary", onClick: () => navigateWorkspace(spec.workspace) }, `Open ${spec.title}`))
        );
      } catch (err) {
        renderError(foldBody, err);
      }
    });

    const refs = artEl.querySelector(".wk-refs");
    if (refs) artEl.insertBefore(fold, refs);
    else artEl.append(fold);
  }

  function hydrateSearchPage() {
    const input = document.getElementById("fb:search-q");
    const out = document.getElementById("fb:search-out");
    if (!input || !out) return;

    const ptwBox = el("section", { className: "fb-ptw-search-section", hidden: "" });
    const ptwList = el("div");
    ptwBox.append(
      el("h2", null, "Private Company & Market Intelligence matches", el("span", { className: "fb-ptw-badge" }, "Live Private DB")),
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
          ptwList.append(el("p", { className: "fb-ptw-sub" }, "No matching private records."));
          return;
        }
        for (const r of results) {
          const btn =
            r.kind === "competitor"
              ? el("button", { type: "button", className: "fb-ptw-btn", onClick: () => openDrawerOn((c) => renderCompetitorDossier(c, r.id)) }, "Open dossier")
              : null;
          ptwList.append(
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

    const readQueryFromLocation = () => {
      const hash = window.location.hash || "";
      if (hash.startsWith("#q=")) {
        try {
          return decodeURIComponent(hash.slice(3).replace(/\+/g, " "));
        } catch {
          return hash.slice(3);
        }
      }
      return new URLSearchParams(window.location.search).get("q") || input.value || "";
    };

    input.addEventListener("input", () => {
      clearTimeout(timer);
      timer = setTimeout(() => runSearch(input.value), 250);
    });

    window.addEventListener("hashchange", () => {
      const h = window.location.hash || "";
      if (h.startsWith("#intel/")) return;
      runSearch(readQueryFromLocation());
    });

    const initial = readQueryFromLocation();
    if (initial && initial.trim().length >= 2) runSearch(initial);
  }

  // Ask Panel Fusion: Local-LLM Grounded Private Brief + Collapsible Evidence Pack
  // (zero private data leaves to any external LLM; pure DOM builders under strict CSP).
  function renderEvidencePack(container, data, publicSnippets = []) {
    if (data.prices && data.prices.length) {
      container.append(el("div", { className: "fb-ptw-sub fb-u-label-strong" }, `Matched Unit-Price Observations (${data.prices.length})`));
      for (const p of data.prices.slice(0, 6)) {
        const key = p.observation_id ? `PRICE:${p.observation_id}` : null;
        container.append(
          el(
            "div",
            { className: "fb-ptw-sub fb-u-pack-row", "data-evidence-key": key },
            `• ${p.observation_id ? `[${p.observation_id}] ` : ""}${p.fiscal_year || "FY?"} ${p.round_model || p.caliber_group}: `,
            el("strong", null, fmtExactUsd(p.unit_cost_usd)),
            p.quantity_each ? ` (qty ${fmtInt(p.quantity_each)})` : "",
            p.contractor ? ` · ${p.contractor}` : ""
          )
        );
      }
    }
    if (data.opportunities && data.opportunities.length) {
      container.append(el("div", { className: "fb-ptw-sub fb-u-label-strong" }, `Matched Opportunities (${data.opportunities.length})`));
      for (const o of data.opportunities.slice(0, 5)) {
        const key = o.opp_id ? `OPP:${o.opp_id}` : null;
        container.append(
          el(
            "div",
            { className: "fb-ptw-sub fb-u-pack-row", "data-evidence-key": key },
            `• ${o.opp_id}: ${o.title || o.family} (${o.stage || "watch"}${o.incumbent ? `, incumbent: ${o.incumbent}` : ""})`
          )
        );
      }
    }
    if (data.margins && data.margins.length) {
      container.append(el("div", { className: "fb-ptw-sub fb-u-label-strong" }, `Matched Peer Operating Margins (${data.margins.length})`));
      for (const m of data.margins.slice(0, 6)) {
        const mid = m.margin_id || (m.row_id != null ? `M-${m.row_id}` : null);
        container.append(
          el(
            "div",
            { className: "fb-ptw-sub fb-u-pack-row", "data-evidence-key": mid ? `MARGIN:${mid}` : null },
            `• ${mid ? `[${mid}] ` : ""}${m.parent || "—"}${m.segment ? ` (${m.segment})` : ""} ${m.fiscal_year || ""}: `,
            el("strong", null, fmtPct(m.margin_pct))
          )
        );
      }
    }
    if (data.claims && data.claims.length) {
      container.append(el("div", { className: "fb-ptw-sub fb-u-label-strong" }, `Matched Cited Claims (${data.claims.length})`));
      for (const cl of data.claims.slice(0, 8)) {
        const key = cl.claim_id ? `CLAIM:${cl.claim_id}` : null;
        container.append(
          el(
            "div",
            { className: "fb-ptw-card fb-u-pack-card", "data-evidence-key": key },
            el("div", null, el("strong", null, cl.claim_id), cl.source_id ? el("button", { type: "button", className: "fb-ptw-btn fb-u-btn-xs", onClick: () => openDrawerOn((c) => renderSourceView(c, cl.source_id)) }, cl.source_id) : null),
            el("div", { className: "fb-u-pack-text" }, cl.claim_text)
          )
        );
      }
    }
    const pubList = Array.isArray(publicSnippets) && publicSnippets.length
      ? publicSnippets
      : (Array.isArray(data && data.public_snippets) ? data.public_snippets : []);
    if (pubList.length) {
      container.append(el("div", { className: "fb-ptw-sub fb-u-label-strong" }, `Public Fieldbook Excerpts (${pubList.length})`));
      for (const ps of pubList.slice(0, 8)) {
        if (!ps || !ps.id) continue;
        const key = `PUB:${ps.id}`;
        const refHref = safePublicRefHref(ps.href);
        const titleNode = refHref
          ? el("a", { href: refHref }, el("strong", null, ps.title || ps.id))
          : el("strong", null, ps.title || ps.id);
        container.append(
          el(
            "div",
            { className: "fb-ptw-card fb-u-pack-card", "data-evidence-key": key },
            el("div", { className: "fb-u-between-center" }, titleNode, el("span", { className: "fb-ptw-pill fb-ptw-mono" }, ps.id)),
            ps.excerpt && ps.excerpt !== ps.title ? el("div", { className: "fb-u-pack-text" }, ps.excerpt) : null
          )
        );
      }
    }
  }

  function extractVisiblePublicSnippets(turnEl) {
    const out = [];
    const ansEl = turnEl && turnEl.querySelector(".ask-a");
    if (!ansEl || ansEl.querySelector(".ask-wait")) return out;
    const refs = ansEl.querySelectorAll(".ask-refs li");
    let idx = 0;
    for (const li of refs) {
      if (out.length >= 6) break;
      idx += 1;
      const a = li.querySelector("a");
      const bq = li.querySelector("blockquote");
      const title = ((a && a.textContent) || li.textContent || "").trim().slice(0, 200);
      const excerpt = ((bq && bq.textContent) || li.textContent || "").trim().slice(0, 800);
      const href = a ? safePublicRefHref(a.getAttribute("href")) : null;
      if (title || excerpt) {
        out.push({ id: `pub-ref-${idx}`, title: title || `Reference ${idx}`, excerpt: excerpt || title, href });
      }
    }
    if (!out.length) {
      const paras = ansEl.querySelectorAll("p:not(.ask-err):not(.ask-wait)");
      const text = Array.from(paras)
        .map((p) => (p.textContent || "").trim())
        .filter(Boolean)
        .join(" ")
        .slice(0, 1200);
      if (text) {
        out.push({ id: "pub-answer-1", title: "Fieldbook Public Knowledgebase Answer", excerpt: text, href: null });
      }
    }
    return out;
  }

  function buildGroundedBriefBody(answerText, citationMeta, evidenceFold, packRoot, evidenceData) {
    const bodyEl = el("div", { className: "fb-ask-synth-body" });
    const citeMap = new Map();
    const unverifiedSet = new Set(Array.isArray(citationMeta.unverified) ? citationMeta.unverified : []);
    for (const c of Array.isArray(citationMeta.citations) ? citationMeta.citations : []) {
      if (c && c.kind && c.id) {
        citeMap.set(`${String(c.kind).toUpperCase()}:${String(c.id).trim()}`, c);
      }
    }

    // Build fallback local evidence index to cross-verify tags deterministically
    const allowedLocal = new Set();
    const claimSourceById = new Map();
    for (const cl of (evidenceData && evidenceData.claims) || []) {
      if (cl.claim_id) {
        allowedLocal.add(`CLAIM:${cl.claim_id}`);
        if (cl.source_id) claimSourceById.set(String(cl.claim_id), String(cl.source_id));
      }
    }
    for (const p of (evidenceData && evidenceData.prices) || []) {
      if (p.observation_id) allowedLocal.add(`PRICE:${p.observation_id}`);
    }
    for (const o of (evidenceData && evidenceData.opportunities) || []) {
      if (o.opp_id) allowedLocal.add(`OPP:${o.opp_id}`);
    }
    for (const m of (evidenceData && evidenceData.margins) || []) {
      const mid = m.margin_id || (m.row_id != null ? `M-${m.row_id}` : null);
      if (mid) allowedLocal.add(`MARGIN:${mid}`);
    }
    for (const ps of citationMeta.publicSnippets || []) {
      if (ps && ps.id) allowedLocal.add(`PUB:${ps.id}`);
    }

    const focusEvidence = (key, kind, cid) => {
      if (evidenceFold) evidenceFold.open = true;
      const escapedKey = typeof CSS !== "undefined" && typeof CSS.escape === "function"
        ? CSS.escape(key)
        : String(key).replace(/["\\]/g, "\\$&");
      const target = packRoot.querySelector(`[data-evidence-key="${escapedKey}"]`);
      if (target) {
        target.scrollIntoView({ behavior: "smooth", block: "nearest" });
        target.classList.add("fb-evidence-highlight");
        setTimeout(() => target.classList.remove("fb-evidence-highlight"), 2200);
        return;
      }
      if (kind === "CLAIM" && claimSourceById.has(cid)) {
        openDrawerOn((c) => renderSourceView(c, claimSourceById.get(cid)));
      }
    };

    const appendCitationAwareText = (parent, text) => {
      const tagRe = /\[(CLAIM|PRICE|OPP|MARGIN|PUB):([^\]]+)\]/gi;
      let lastIdx = 0;
      let match;
      while ((match = tagRe.exec(text)) !== null) {
        if (match.index > lastIdx) {
          parent.append(document.createTextNode(text.slice(lastIdx, match.index)));
        }
        const kind = match[1].toUpperCase();
        const cid = match[2].trim();
        const key = `${kind}:${cid}`;
        const rawTag = `[${key}]`;
        const meta = citeMap.get(key);
        const isVerified = meta
          ? Boolean(meta.verified) && !unverifiedSet.has(rawTag)
          : allowedLocal.has(key) && !unverifiedSet.has(rawTag);

        if (isVerified) {
          parent.append(
            el(
              "button",
              {
                type: "button",
                className: "fb-cite-chip verified",
                title: (meta && meta.label) || `Verified ${kind} citation: ${cid} (click to inspect in Evidence Pack)`,
                onClick: () => focusEvidence(key, kind, cid),
              },
              `✓ ${key}`
            )
          );
        } else {
          parent.append(
            el(
              "span",
              {
                className: "fb-cite-chip unverified",
                title: "Unverified citation tag — not present in the supplied private evidence pack",
              },
              `⚠ Unverified ${key}`
            )
          );
        }
        lastIdx = tagRe.lastIndex;
      }
      if (lastIdx < text.length) {
        parent.append(document.createTextNode(text.slice(lastIdx)));
      }
    };

    const appendFormattedInline = (parent, text) => {
      const boldRe = /\*\*((?:[^*]|\*(?!\*))+?)\*\*/g;
      let lastIdx = 0;
      let match;
      while ((match = boldRe.exec(text)) !== null) {
        if (match.index > lastIdx) {
          appendCitationAwareText(parent, text.slice(lastIdx, match.index));
        }
        const strongEl = document.createElement("strong");
        appendCitationAwareText(strongEl, match[1]);
        parent.append(strongEl);
        lastIdx = boldRe.lastIndex;
      }
      if (lastIdx < text.length) {
        appendCitationAwareText(parent, text.slice(lastIdx));
      }
    };

    const rawLines = String(answerText || "").split(/\r?\n/);
    let currentList = null;
    const flushList = () => {
      if (currentList) {
        bodyEl.append(currentList);
        currentList = null;
      }
    };

    for (const rawLine of rawLines) {
      const line = rawLine.trim();
      if (!line) {
        flushList();
        continue;
      }
      const hMatch = line.match(/^#{2,3}\s+(.+)$/);
      if (hMatch) {
        flushList();
        const hEl = el("div", { className: "fb-ask-brief-h" });
        appendFormattedInline(hEl, hMatch[1].trim());
        bodyEl.append(hEl);
        continue;
      }
      const liMatch = line.match(/^[-*]\s+(.+)$/);
      if (liMatch) {
        if (!currentList) currentList = el("ul", { className: "fb-ask-brief-list" });
        const liEl = el("li");
        appendFormattedInline(liEl, liMatch[1]);
        currentList.append(liEl);
        continue;
      }
      flushList();
      const p = el("p");
      appendFormattedInline(p, line);
      bodyEl.append(p);
    }
    flushList();
    return bodyEl;
  }

  function hydrateAskFusion() {
    const synthCache = new Map();
    let statusProbed = false;
    let statusBarEl = null;

    const updateStatusBar = (st) => {
      if (!statusBarEl) return;
      clear(statusBarEl);
      if (st && st.reachable) {
        statusBarEl.append(
          el("span", { className: "fb-ptw-badge ok" }, "Local model · Zero external egress"),
          el("span", { className: "fb-ptw-mono" }, st.model || "local-llm")
        );
      } else {
        statusBarEl.append(
          el("span", { className: "fb-ptw-badge warn" }, "Private Evidence Pack · Local model offline"),
          el("span", null, "Local RLS DB · Zero egress")
        );
      }
    };

    const probeStatusOnce = () => {
      if (statusProbed) return;
      statusProbed = true;
      api("/api/ptw/ask-synthesize/status")
        .then((st) => updateStatusBar(st))
        .catch(() => updateStatusBar({ reachable: false }));
    };

    const renderPackIntoTurn = (turn, entry, threadBox) => {
      if (!turn || !turn.isConnected) return;
      const existing = turn.querySelector(".fb-ask-ptw-pack");
      if (existing) {
        if (existing.dataset.ptwState === entry.state) return;
        existing.remove();
      }

      if (entry.state === "waiting_public" || entry.state === "loading") {
        const loadingPack = el(
          "div",
          { className: "fb-ask-ptw-pack", "data-ptw-state": entry.state },
          el(
            "div",
            { className: "fb-u-between-center" },
            el("strong", null, "Private Intelligence Synthesis"),
            el("span", { className: "fb-ptw-badge" }, "Local-only · Querying...")
          ),
          el("div", { className: "fb-ptw-sub" }, "Retrieving Postgres RLS evidence and grounded local synthesis...")
        );
        turn.append(loadingPack);
        return;
      }

      if (entry.state !== "done" || !entry.payload) return;
      const res = entry.payload;
      const evidence = res.evidence_pack || res;
      const pubSnippets = Array.isArray(entry.publicSnippets) ? entry.publicSnippets : [];
      const hasPrivateEvidence = Boolean(
        (evidence.claims && evidence.claims.length) ||
          (evidence.prices && evidence.prices.length) ||
          (evidence.opportunities && evidence.opportunities.length) ||
          (evidence.margins && evidence.margins.length)
      );
      const hasEvidence = hasPrivateEvidence || pubSnippets.length > 0;
      const hasSynth = Boolean(res.answer && !res.fallback);
      if (!hasPrivateEvidence && !hasSynth) return;

      const pack = el("div", { className: "fb-ask-ptw-pack", "data-ptw-state": "done" });

      // Collapsible Evidence Pack (created first so citation chips can open & scroll into it)
      const countParts = [];
      if (evidence.claims && evidence.claims.length) countParts.push(`${evidence.claims.length} claims`);
      if (evidence.prices && evidence.prices.length) countParts.push(`${evidence.prices.length} prices`);
      if (evidence.opportunities && evidence.opportunities.length) countParts.push(`${evidence.opportunities.length} opportunities`);
      if (evidence.margins && evidence.margins.length) countParts.push(`${evidence.margins.length} margins`);
      if (pubSnippets.length) countParts.push(`${pubSnippets.length} public excerpts`);

      const evidenceBody = el("div", { className: "fb-u-mt6" });
      if (hasEvidence) {
        renderEvidencePack(evidenceBody, evidence, pubSnippets);
      } else {
        evidenceBody.append(el("p", { className: "fb-ptw-sub fb-u-mb0" }, "No direct private DB records matched."));
      }
      const evidenceFold = el(
        "details",
        { className: "fb-ask-evidence-fold", open: hasSynth ? null : "" },
        el(
          "summary",
          null,
          hasEvidence
            ? `Private Evidence Pack (${countParts.join(" · ")})`
            : "Private Evidence Pack"
        ),
        evidenceBody
      );

      if (hasSynth) {
        const citations = Array.isArray(res.citations) ? res.citations : [];
        const unverified = Array.isArray(res.unverified_citations) ? res.unverified_citations : [];
        const verifiedCount = citations.filter((c) => c && c.verified).length;
        const latText = res.latency_ms != null ? (res.latency_ms >= 1000 ? `${(res.latency_ms / 1000).toFixed(1)}s` : `${res.latency_ms}ms`) : null;

        const synthCard = el(
          "div",
          { className: `fb-ask-synth-card${unverified.length ? " warn" : ""}` },
          el(
            "div",
            { className: "fb-u-between-center" },
            el("strong", null, "Grounded Private Brief"),
            el("span", { className: "fb-ptw-badge ok" }, "Local-only · Zero external egress")
          ),
          buildGroundedBriefBody(
            res.answer,
            { citations, unverified, publicSnippets: entry.publicSnippets || [] },
            evidenceFold,
            pack,
            evidence
          ),
          el(
            "div",
            { className: "fb-ask-synth-meta" },
            res.model ? el("span", { className: "fb-ptw-pill fb-ptw-mono" }, res.model) : null,
            latText ? el("span", { className: "fb-ptw-pill fb-ptw-mono" }, latText) : null,
            verifiedCount > 0 ? el("span", { className: "fb-ptw-badge ok" }, `${verifiedCount} verified citation${verifiedCount === 1 ? "" : "s"}`) : null,
            unverified.length > 0 ? el("span", { className: "fb-ptw-badge warn" }, `⚠ ${unverified.length} unverified tag${unverified.length === 1 ? "" : "s"}`) : null
          )
        );
        pack.append(synthCard, evidenceFold);
      } else {
        pack.append(
          el(
            "div",
            { className: "fb-u-between-center" },
            el("strong", null, "Private Intelligence Evidence Pack"),
            el("span", { className: "fb-ptw-badge warn", title: res.fallback_reason || "Local synthesizer unavailable" }, "Private Evidence Pack · Local model offline")
          ),
          evidenceFold
        );
      }

      turn.append(pack);
      if (threadBox) threadBox.scrollTop = threadBox.scrollHeight;
    };

    const syncAllForQuestion = (threadBox, q) => {
      const entry = synthCache.get(q);
      if (!entry || !threadBox || !threadBox.isConnected) return;
      for (const turn of threadBox.querySelectorAll(".ask-turn")) {
        const qEl = turn.querySelector(".ask-q");
        if (((qEl && qEl.textContent) || "").trim() === q) {
          renderPackIntoTurn(turn, entry, threadBox);
        }
      }
    };

    const startSynthesis = (threadBox, q, publicSnippets) => {
      const entry = synthCache.get(q) || { state: "loading", timer: null, payload: null, publicSnippets: [] };
      if (entry.timer) {
        clearTimeout(entry.timer);
        entry.timer = null;
      }
      entry.state = "loading";
      entry.publicSnippets = publicSnippets || [];
      synthCache.set(q, entry);
      syncAllForQuestion(threadBox, q);

      api("/api/ptw/ask-synthesize", {
        method: "POST",
        body: {
          question: q,
          public_snippets: entry.publicSnippets.map((ps) => ({
            id: ps.id,
            title: ps.title,
            excerpt: ps.excerpt,
          })),
          max_claims: 12,
        },
      })
        .catch(() =>
          api("/api/ptw/ask-context", { method: "POST", body: { question: q, max_items: 6 } })
            .then((ctx) => ({
              answer: null,
              fallback: true,
              fallback_reason: "Local synthesizer unreachable; fell back to /api/ptw/ask-context.",
              evidence_pack: ctx,
            }))
            .catch(() => null)
        )
        .then((res) => {
          entry.payload = res;
          entry.state = res ? "done" : "empty";
          synthCache.set(q, entry);
          syncAllForQuestion(threadBox, q);
        });
    };

    const syncTurns = (threadBox) => {
      const turns = threadBox.querySelectorAll(".ask-turn");
      for (const turn of turns) {
        const qEl = turn.querySelector(".ask-q");
        const q = ((qEl && qEl.textContent) || "").trim();
        if (q.length < 3) continue;

        const isWaitingPublic = Boolean(turn.querySelector(".ask-a .ask-wait"));
        const existingEntry = synthCache.get(q);

        if (!existingEntry) {
          if (isWaitingPublic) {
            const entry = {
              state: "waiting_public",
              payload: null,
              publicSnippets: [],
              timer: setTimeout(() => startSynthesis(threadBox, q, []), 700),
            };
            synthCache.set(q, entry);
            renderPackIntoTurn(turn, entry, threadBox);
          } else {
            startSynthesis(threadBox, q, extractVisiblePublicSnippets(turn));
          }
        } else if (existingEntry.state === "waiting_public" && !isWaitingPublic) {
          startSynthesis(threadBox, q, extractVisiblePublicSnippets(turn));
        } else {
          renderPackIntoTurn(turn, existingEntry, threadBox);
        }
      }
    };

    const attach = () => {
      const panel = document.querySelector(".ask-panel");
      const threadBox = panel && panel.querySelector(".ask-thread");
      if (!panel || !threadBox || threadBox.dataset.ptwFused) return;
      threadBox.dataset.ptwFused = "1";

      // Mount compact local-model status badge inside Ask panel without touching ask.js
      if (!panel.querySelector(".fb-ask-status-bar")) {
        statusBarEl = el(
          "div",
          { className: "fb-ask-status-bar" },
          el("span", { className: "fb-ptw-badge" }, "Checking local synthesizer..."),
          el("span", null, "Zero external egress")
        );
        const head = panel.querySelector(".ask-head");
        if (head && head.nextSibling) panel.insertBefore(statusBarEl, head.nextSibling);
        else panel.insertBefore(statusBarEl, threadBox);
      }

      if (!panel.hidden) probeStatusOnce();
      const panelObs = new MutationObserver(() => {
        if (!panel.hidden) probeStatusOnce();
      });
      panelObs.observe(panel, { attributes: true, attributeFilter: ["hidden"] });

      const obs = new MutationObserver(() => syncTurns(threadBox));
      obs.observe(threadBox, { childList: true });
      syncTurns(threadBox);
    };

    attach();
    setTimeout(attach, 400);
    setTimeout(attach, 1200);
  }

  // ---------------------------------------------------------------------------
  // Global Quick Workbench Drawer (always accessible for Dossiers & Sources)
  // ---------------------------------------------------------------------------

  const DRAWER_TABS = [
    { id: "command", label: "Command" },
    { id: "modeler", label: "PTW Modeler" },
    { id: "bids", label: "Bid Workspaces" },
    { id: "landscape", label: "Competitors" },
    { id: "compare", label: "Compare" },
    { id: "opportunities", label: "Pipeline" },
    { id: "contracts", label: "Contracts" },
    { id: "facilities", label: "Facilities" },
    { id: "margins", label: "Margins" },
    { id: "calibration", label: "Calibration" },
    { id: "ingest", label: "Ingest" },
  ];

  function renderDrawerTabs() {
    const bar = drawerEl.querySelector(".fb-ptw-tabs");
    clear(bar);
    for (const t of DRAWER_TABS) {
      bar.append(
        el(
          "button",
          {
            type: "button",
            className: `fb-ptw-tab${t.id === activeDrawerTab ? " active" : ""}`,
            onClick: () => selectDrawerTab(t.id),
          },
          t.label
        )
      );
    }
  }

  function selectDrawerTab(tabId) {
    activeDrawerTab = tabId;
    renderDrawerTabs();
    const slot = el("div");
    clear(bodyEl);
    bodyEl.append(slot);
    renderPanelById(slot, tabId);
  }

  function openDrawerOn(action) {
    if (!drawerEl) return;
    backdropEl.classList.add("open");
    drawerEl.classList.add("open");
    if (typeof action === "function") {
      renderDrawerTabs();
      action(bodyEl);
    } else {
      selectDrawerTab(action || activeDrawerTab);
    }
  }

  function closeDrawer() {
    if (!drawerEl) return;
    backdropEl.classList.remove("open");
    drawerEl.classList.remove("open");
  }

  function handleHashRoute() {
    const h = window.location.hash || "";
    const m = h.match(/^#intel\/([a-z0-9-]+)$/);
    if (m) {
      renderWorkspaceRoute(m[1]);
    } else if (mainWorkspaceHost && !mainWorkspaceHost.hasAttribute("hidden")) {
      showStaticMain();
    }
  }

  function init() {
    backdropEl = el("div", { className: "fb-ptw-backdrop", onClick: closeDrawer });
    subEl = el("div", { className: "fb-ptw-sub" }, "Private Data Broker (Postgres FORCE RLS + Vault)");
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

    document.body.append(backdropEl);
    document.body.append(drawerEl);

    const trigger = el(
      "button",
      { type: "button", className: "fb-ptw-trigger", onClick: () => openDrawerOn("command") },
      "PTW Intel"
    );
    const topBar = document.querySelector(".wk-top-actions, .wk-top, header");
    if (topBar) topBar.append(trigger);
    else document.body.append(trigger);

    document.addEventListener("keydown", (ev) => {
      if (ev.key === "Escape" && drawerEl.classList.contains("open")) closeDrawer();
    });
    window.addEventListener("hashchange", handleHashRoute);

    // Transform the app natively
    hydrateSidebarNav();
    hydrateHomeExperience();
    hydrateAreaSection();
    hydrateArticleFold();
    hydrateSearchPage();
    hydrateAskFusion();
    handleHashRoute();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
