// Fieldbook Private Intelligence OS — Executive Command Center, PTW Modeler,
// Competitive Comparator, Pipeline Radar, and Native Section Hydration.
// Progressive enhancement under strict CSP (zero innerHTML, zero external resources).
// Talks exclusively to same-origin /api/ptw/* (proxied by Worker to private Data Broker).

(() => {
  "use strict";

  const SVG_NS = "http://www.w3.org/2000/svg";

  // First-class workspace routes injected into Fieldbook's sidebar and accessible via #intel/<route>
  const WORKSPACE_ROUTES = [
    { id: "command", label: "Command Center", countKey: null },
    { id: "modeler", label: "PTW Bid Modeler", countKey: "price_ledger" },
    { id: "competitors", label: "Competitors & Compare", countKey: "competitors" },
    { id: "pipeline", label: "Pipeline & Awards", countKey: "opportunities" },
    { id: "facilities", label: "Industrial Base", countKey: "facilities" },
    { id: "margins", label: "Peer Margins", countKey: "parent_margins" },
    { id: "calibration", label: "Calibration & Conflicts", countKey: "open_calibration" },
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
  let selectedCompareIds = [];
  let modelerState = {
    caliberGroup: "artillery",
    roundModel: "",
    qty: 10000,
    directMaterial: 180,
    directLabor: 65,
    overheadPct: 35,
    gaPct: 12,
    comPct: 1.5,
    targetFeePct: 14,
    walkAwayPct: 8,
  };

  let drawerEl = null;
  let backdropEl = null;
  let bodyEl = null;
  let subEl = null;
  let activeDrawerTab = "command";
  let mainWorkspaceHost = null;
  let staticMainChildren = [];

  // ---------------------------------------------------------------------------
  // Safe DOM & SVG Builders (zero innerHTML)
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
      const msg = (data && (data.detail || data.error)) || `HTTP ${resp.status}`;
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
    if (routeId === "competitors") return renderCompetitorsWorkspace(slot, { fullPage: true });
    if (routeId === "pipeline") return renderPipelineWorkspace(slot, { fullPage: true });
    if (routeId === "facilities") return renderFacilitiesWorkspace(slot, { fullPage: true });
    if (routeId === "margins") return renderMarginsWorkspace(slot, { fullPage: true });
    if (routeId === "calibration") return renderCalibrationWorkspace(slot, { fullPage: true });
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
              el("span", { className: "fb-ptw-badge" }, `Live Private DB · ${currentRole}`)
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

  async function renderModelerWorkspace(container, opts = {}) {
    renderLoading(container, `Loading PTW Bid Modeler (${modelerState.caliberGroup})...`);
    try {
      const qs = new URLSearchParams();
      if (modelerState.caliberGroup) qs.set("caliber_group", modelerState.caliberGroup);
      if (modelerState.roundModel) qs.set("round_model", modelerState.roundModel);
      const data = await api(`/api/ptw/analytics/price-curve?${qs.toString()}`);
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
              el("p", null, "Simulate bottom-up economic floor and target bid price directly against historical unit-price observations, log-log volume curves, and governing FAR/CAS rules.")
            ),
            el(
              "div",
              { className: "fb-intel-hero-actions" },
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
          el("span", { className: "fb-ptw-sub" }, `${fmtInt((data.stats && data.stats.priced_count) || 0)} priced observations`)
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
            ["P25 (Aggressive)", fmtUsd(st.p25_usd), `P10: ${fmtUsd(st.p10_usd)}`],
            ["Median (P50)", fmtUsd(st.p50_usd), `Mean: ${fmtUsd(st.mean_usd)}`],
            ["P75 (Upper Band)", fmtUsd(st.p75_usd), `P90: ${fmtUsd(st.p90_usd)}`],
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
      if (st.p50_usd > 0 && opts._autoSeed !== false) {
        const ratio = modelerState.directMaterial / st.p50_usd;
        if (ratio > 15 || ratio < 0.02) {
          modelerState.directMaterial = Number((st.p50_usd * 0.45).toFixed(2));
          modelerState.directLabor = Number((st.p50_usd * 0.18).toFixed(2));
        }
      }

      // 2-Column Cockpit: Left SVG Curves | Right Bottom-Up Bid Simulator + Regulatory Rules
      const chartSlot = el("div");
      const simOutSlot = el("div");

      const clamp = (v, min, max) => {
        const n = Number(v);
        return Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : min;
      };

      const computeSim = () => {
        const qty = clamp(modelerState.qty, 1, 1e12);
        const dm = clamp(modelerState.directMaterial, 0, 1e12);
        const dl = clamp(modelerState.directLabor, 0, 1e12);
        const oh = clamp(modelerState.overheadPct, 0, 1000) / 100;
        const ga = clamp(modelerState.gaPct, 0, 1000) / 100;
        const com = clamp(modelerState.comPct, 0, 100) / 100;
        const fee = clamp(modelerState.targetFeePct, 0, 500) / 100;
        const walk = clamp(modelerState.walkAwayPct, 0, 500) / 100;

        const mfgCost = dm + dl * (1 + oh);
        const costFloor = mfgCost * (1 + ga + com);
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
            el("div", { className: "fb-sim-row" }, el("span", null, "Economic Cost Floor"), el("strong", null, `${fmtExactUsd(sim.costFloor)} / unit`)),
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

      const numField = (label, key, step = "1") => {
        const inp = el("input", {
          type: "number",
          step,
          className: "fb-ptw-input",
          value: modelerState[key],
          onInput: (ev) => {
            modelerState[key] = Number(ev.target.value);
            redrawSim();
          },
        });
        return el("div", { className: "fb-field" }, el("label", null, label), inp);
      };

      const leftPanel = el(
        "div",
        { className: "fb-intel-panel" },
        el(
          "div",
          { className: "fb-intel-panel-head" },
          el("h2", null, `Historical Price-Quantity Curve — ${capFirst(modelerState.caliberGroup)}${modelerState.roundModel ? ` · ${modelerState.roundModel}` : ""}`),
          el("span", { className: "fb-ptw-badge" }, "Estimate / Historical")
        ),
        chartSlot,
        el("div", { className: "fb-ptw-note fb-u-mb0" }, data.caveat)
      );

      const rightPanel = el(
        "div",
        { className: "fb-intel-panel" },
        el("div", { className: "fb-intel-panel-head" }, el("h2", null, "Bottom-Up Cost & Target Bid Simulator")),
        el(
          "div",
          { className: "fb-form-grid" },
          numField("Target Quantity (units)", "qty", "100"),
          numField("Direct Material ($/unit)", "directMaterial", "1"),
          numField("Direct Labor ($/unit)", "directLabor", "1"),
          numField("Mfg Overhead (%)", "overheadPct", "0.5"),
          numField("G&A Rate (%)", "gaPct", "0.5"),
          numField("Cost of Money (%)", "comPct", "0.1"),
          numField("Target Margin / Fee (%)", "targetFeePct", "0.5"),
          numField("Walk-Away Margin (%)", "walkAwayPct", "0.5")
        ),
        simOutSlot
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

  function renderPanelById(container, panelId) {
    if (panelId === "command") return renderCommandCenter(container);
    if (panelId === "modeler") return renderModelerWorkspace(container);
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

    const countEls = {};
    for (const r of WORKSPACE_ROUTES) {
      const em = el("em", null, "");
      if (r.countKey) countEls[r.countKey] = em;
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
      if (countEls.price_ledger) countEls.price_ledger.textContent = fmtInt(c.price_ledger);
      if (countEls.competitors) countEls.competitors.textContent = fmtInt(c.competitors);
      if (countEls.opportunities) countEls.opportunities.textContent = fmtInt(c.opportunities);
      if (countEls.facilities) countEls.facilities.textContent = fmtInt(c.facilities);
      if (countEls.parent_margins) countEls.parent_margins.textContent = fmtInt(c.parent_margins);
      if (countEls.open_calibration) countEls.open_calibration.textContent = `${data.open_calibration} open`;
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

  // Ask Panel Fusion: appends a local-RLS Private Intelligence Evidence Pack right below Ask answers
  // (zero private data leaves to any external LLM!).
  function renderEvidencePack(container, data) {
    if (data.prices && data.prices.length) {
      container.append(el("div", { className: "fb-ptw-sub fb-u-label-strong" }, `Matched Unit-Price Observations (${data.prices.length})`));
      for (const p of data.prices.slice(0, 4)) {
        container.append(
          el(
            "div",
            { className: "fb-ptw-sub fb-u-pack-row" },
            `• ${p.fiscal_year || "FY?"} ${p.round_model || p.caliber_group}: `,
            el("strong", null, fmtExactUsd(p.unit_cost_usd)),
            p.quantity_each ? ` (qty ${fmtInt(p.quantity_each)})` : "",
            p.contractor ? ` · ${p.contractor}` : ""
          )
        );
      }
    }
    if (data.opportunities && data.opportunities.length) {
      container.append(el("div", { className: "fb-ptw-sub fb-u-label-strong" }, `Matched Opportunities (${data.opportunities.length})`));
      for (const o of data.opportunities.slice(0, 3)) {
        container.append(
          el("div", { className: "fb-ptw-sub fb-u-pack-row" }, `• ${o.opp_id}: ${o.title || o.family} (${o.stage || "watch"}${o.incumbent ? `, incumbent: ${o.incumbent}` : ""})`)
        );
      }
    }
    if (data.claims && data.claims.length) {
      container.append(el("div", { className: "fb-ptw-sub fb-u-label-strong" }, `Matched Cited Claims (${data.claims.length})`));
      for (const cl of data.claims.slice(0, 4)) {
        container.append(
          el(
            "div",
            { className: "fb-ptw-card fb-u-pack-card" },
            el("div", null, el("strong", null, cl.claim_id), cl.source_id ? el("button", { type: "button", className: "fb-ptw-btn fb-u-btn-xs", onClick: () => openDrawerOn((c) => renderSourceView(c, cl.source_id)) }, cl.source_id) : null),
            el("div", { className: "fb-u-pack-text" }, cl.claim_text)
          )
        );
      }
    }
  }

  function hydrateAskFusion() {
    const packCache = new Map();

    const syncTurns = (threadBox) => {
      const turns = threadBox.querySelectorAll(".ask-turn");
      for (const turn of turns) {
        if (turn.querySelector(".fb-ask-ptw-pack")) continue;
        const qEl = turn.querySelector(".ask-q");
        const q = ((qEl && qEl.textContent) || "").trim();
        if (q.length < 3) continue;

        const mountPack = (data) => {
          if (!data || turn.querySelector(".fb-ask-ptw-pack") || !turn.isConnected) return;
          const hasHits =
            (data.claims && data.claims.length) ||
            (data.prices && data.prices.length) ||
            (data.opportunities && data.opportunities.length);
          if (!hasHits) return;
          const pack = el(
            "div",
            { className: "fb-ask-ptw-pack" },
            el("div", { className: "fb-u-between-center" }, el("strong", null, "Private Intelligence Evidence Pack"), el("span", { className: "fb-ptw-badge" }, "Local RLS DB · Zero Egress"))
          );
          renderEvidencePack(pack, data);
          turn.append(pack);
          threadBox.scrollTop = threadBox.scrollHeight;
        };

        if (packCache.has(q)) {
          const cached = packCache.get(q);
          if (cached && typeof cached.then === "function") cached.then(mountPack);
          else mountPack(cached);
        } else {
          const promise = api("/api/ptw/ask-context", { method: "POST", body: { question: q, max_items: 6 } })
            .then((data) => {
              packCache.set(q, data);
              return data;
            })
            .catch(() => {
              packCache.set(q, null);
              return null;
            });
          packCache.set(q, promise);
          promise.then(mountPack);
        }
      }
    };

    const attach = () => {
      const threadBox = document.querySelector(".ask-panel .ask-thread");
      if (!threadBox || threadBox.dataset.ptwFused) return;
      threadBox.dataset.ptwFused = "1";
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
    { id: "landscape", label: "Competitors" },
    { id: "compare", label: "Compare" },
    { id: "opportunities", label: "Pipeline" },
    { id: "contracts", label: "Contracts" },
    { id: "facilities", label: "Facilities" },
    { id: "margins", label: "Margins" },
    { id: "calibration", label: "Calibration" },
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
