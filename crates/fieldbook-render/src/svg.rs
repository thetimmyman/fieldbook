//! Inline SVG written by the build (`build-home-and-areas` and `build-charts`).
//!
//! **Rules.** Geometry and classes only: no text inside the SVG and no `style` attribute, so the
//! AD-12 CSP holds and the bar reads with scripts blocked. Colour comes from `assets/app.css`;
//! labels, values and the legend are HTML beside the plot.

use fieldbook_core::schema::Verification;
use fieldbook_core::schema::vocab::PageType;
use fieldbook_core::strings;

use crate::meta::format_comma_separated;

/// Hundredths of a viewBox unit across the 100-unit track, so widths sum exactly.
const TRACK_HUNDREDTHS: usize = 10_000;

/// The least width of a state that has any claim, so a lone contradicted claim among thousands
/// still shows past the segment's edge stroke. The label and the legend carry the exact counts.
const MIN_SEGMENT_HUNDREDTHS: usize = 200;

/// How many claims hold each of the five verification states.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CoverageCounts {
    /// `primary_source_supported`: the numerator of "N of M supported".
    pub supported: usize,
    /// `unchecked`.
    pub unchecked: usize,
    /// `contradicted`.
    pub contradicted: usize,
    /// `stale`.
    pub stale: usize,
    /// `unresolved`.
    pub unresolved: usize,
}

impl CoverageCounts {
    /// Counts one claim in its verification state.
    pub const fn add(&mut self, verification: Verification) {
        match verification {
            Verification::PrimarySourceSupported => self.supported += 1,
            Verification::Unchecked => self.unchecked += 1,
            Verification::Contradicted => self.contradicted += 1,
            Verification::Stale => self.stale += 1,
            Verification::Unresolved => self.unresolved += 1,
        }
    }

    /// The denominator: all five counts.
    #[must_use]
    pub const fn total(&self) -> usize {
        self.supported + self.unchecked + self.contradicted + self.stale + self.unresolved
    }

    /// `"N of M supported"`, or `"No claims"` when there are none.
    #[must_use]
    pub fn summary(&self) -> String {
        if self.total() == 0 {
            "No claims".to_owned()
        } else {
            format!("{} of {} supported", self.supported, self.total())
        }
    }

    /// Honest KPI subtitle naming the actual verification state (never claims support when zero).
    #[must_use]
    pub fn kpi_subtitle(&self) -> String {
        if self.total() == 0 {
            return "No claims".to_owned();
        }
        let supported = format!("{} supported", format_comma_separated(self.supported));
        let mut others = Vec::new();
        for (count, word) in [
            (self.unchecked, "unchecked"),
            (self.contradicted, "contradicted"),
            (self.stale, "stale"),
            (self.unresolved, "unresolved"),
        ] {
            if count > 0 {
                others.push(format!("{} {word}", format_comma_separated(count)));
            }
        }
        if others.is_empty() {
            supported
        } else {
            format!("{supported} · {}", others.join(", "))
        }
    }

    /// The accessible label of the bar: the summary and all five counts.
    #[must_use]
    pub fn label(&self) -> String {
        if self.total() == 0 {
            return self.summary();
        }
        format!(
            "{}: {} supported, {} unchecked, {} contradicted, {} stale, {} unresolved",
            self.summary(),
            self.supported,
            self.unchecked,
            self.contradicted,
            self.stale,
            self.unresolved
        )
    }

    /// The five states in bar order: `(count, segment class, legend word)`.
    const fn segments(&self) -> [(usize, &'static str, &'static str); 5] {
        [
            (self.supported, "s-ok", "Supported"),
            (self.unchecked, "s-un", "Unchecked"),
            (self.contradicted, "s-bad", "Contradicted"),
            (self.stale, "s-stale", "Stale"),
            (self.unresolved, "s-unres", "Unresolved"),
        ]
    }
}

fn units(hundredths: usize) -> String {
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
}

/// Writes one `CoverageBar`: a bar 8 units tall in a 10-unit track, one segment per nonzero state.
/// Zero claims leave the track empty. `role="img"` and the `aria-label` carry every count.
#[must_use]
pub fn coverage_bar(counts: &CoverageCounts) -> String {
    let mut out = format!(
        "<svg class=\"cover\" viewBox=\"0 0 100 10\" preserveAspectRatio=\"none\" focusable=\"false\" role=\"img\" aria-label=\"{}\"><rect class=\"track\" x=\"0\" y=\"1\" width=\"100\" height=\"8\"/>",
        counts.label()
    );
    let total = counts.total();
    if total > 0 {
        let drawn = counts.segments().iter().filter(|s| s.0 > 0).count();
        let share = TRACK_HUNDREDTHS - drawn * MIN_SEGMENT_HUNDREDTHS;
        let mut running = 0;
        let mut floors = 0;
        let mut at = 0;
        for (count, class, _) in counts.segments() {
            if count == 0 {
                continue;
            }
            running += count;
            floors += MIN_SEGMENT_HUNDREDTHS;
            // Each edge rounds from the running count, so the widths always meet the track's end.
            let edge = floors + (2 * running * share + total) / (2 * total);
            out.push_str(&format!(
                "<rect class=\"seg {class}\" x=\"{}\" y=\"1\" width=\"{}\" height=\"8\"/>",
                units(at),
                units(edge - at)
            ));
            at = edge;
        }
    }
    out.push_str("</svg>");
    out
}

/// Writes the HTML legend of the bar, with each state's count when `counts` is given.
#[must_use]
pub fn coverage_legend(counts: Option<&CoverageCounts>) -> String {
    let shown = counts.copied().unwrap_or_default();
    let mut out = String::from("<span class=\"legend\">");
    for (count, class, word) in shown.segments() {
        out.push_str(&format!("<span><i class=\"{class}\"></i>{word}"));
        if counts.is_some() {
            out.push_str(&format!(" {count}"));
        }
        out.push_str("</span>");
    }
    out.push_str("</span>");
    out
}

/// Writes one `BarList` track: a horizontal bar in a 10-unit tall track.
///
/// The track is `aria-hidden` because the row's text carries the value, and the hover `<title>`
/// sits on the bar.
#[must_use]
pub fn bar_track(start: usize, end: usize, total: bool, tip: &str) -> String {
    let mut start = start.min(TRACK_HUNDREDTHS);
    let end = end.min(TRACK_HUNDREDTHS);
    if end <= start {
        return String::from(
            "<svg class=\"track\" viewBox=\"0 0 100 10\" preserveAspectRatio=\"none\" focusable=\"false\" aria-hidden=\"true\"></svg>",
        );
    }
    let w = end.saturating_sub(start).max(80);
    if start.saturating_add(w) > TRACK_HUNDREDTHS {
        start = TRACK_HUNDREDTHS.saturating_sub(w);
    }
    let class = if total { "bar1 tot" } else { "bar1" };
    let tip_esc = crate::links::escape_html(tip);
    format!(
        "<svg class=\"track\" viewBox=\"0 0 100 10\" preserveAspectRatio=\"none\" focusable=\"false\" aria-hidden=\"true\"><rect class=\"{class}\" x=\"{}\" y=\"1\" width=\"{}\" height=\"8\"><title>{tip_esc}</title></rect></svg>",
        units(start),
        units(w)
    )
}

/// Writes one `LineChart` plot: an SVG line chart in a 100x100 viewBox.
///
/// No area fill is drawn; the 2px stroke and the 8px dot with a 12px surface ring come from the
/// stylesheet with non-scaling strokes. Axis labels are HTML beside the plot.
#[must_use]
pub fn line_plot(points: &[(String, i64)], lo: i64, hi: i64, label: &str) -> String {
    let esc_label = crate::links::escape_html(label);
    let mut out = format!(
        "<svg class=\"plot\" viewBox=\"0 0 100 100\" preserveAspectRatio=\"none\" focusable=\"false\" role=\"img\" aria-label=\"{esc_label}\"><line class=\"grid\" x1=\"0\" x2=\"100\" y1=\"0\" y2=\"0\"/><line class=\"grid\" x1=\"0\" x2=\"100\" y1=\"50\" y2=\"50\"/><line class=\"grid\" x1=\"0\" x2=\"100\" y1=\"100\" y2=\"100\"/>"
    );
    if points.len() < 2 || hi <= lo {
        out.push_str("</svg>");
        return out;
    }

    let n = points.len();
    let denom = n - 1;
    let hi_128 = i128::from(hi);
    let lo_128 = i128::from(lo);
    let span = hi_128 - lo_128;

    let mut coords = Vec::with_capacity(n);
    for (i, (_, v)) in points.iter().enumerate() {
        let x = i.saturating_mul(TRACK_HUNDREDTHS) / denom;
        let v_128 = i128::from(*v);
        let dividend = (hi_128 - v_128).saturating_mul(10_000);
        let unclamped = dividend / span;
        let clamped = unclamped.clamp(0, 10_000);
        let y = usize::try_from(clamped).unwrap_or_default();
        coords.push((x, y));
    }

    for (i, (pt_label, val)) in points.iter().enumerate() {
        let start_x = if i == 0 {
            0
        } else {
            (coords[i - 1].0 + coords[i].0) / 2
        };
        let end_x = if i == n - 1 {
            TRACK_HUNDREDTHS
        } else {
            (coords[i].0 + coords[i + 1].0) / 2
        };
        let width = end_x.saturating_sub(start_x);
        let esc_pt_label = crate::links::escape_html(pt_label);
        out.push_str(&format!(
            "<rect class=\"hit\" x=\"{}\" y=\"0\" width=\"{}\" height=\"100\"><title>{esc_pt_label}: {val}</title></rect>",
            units(start_x),
            units(width)
        ));
    }

    out.push_str("<polyline class=\"line\" points=\"");
    for (i, &(x, y)) in coords.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&units(x));
        out.push(',');
        out.push_str(&units(y));
    }
    out.push_str("\"/>");

    if let Some(&(last_x, last_y)) = coords.last() {
        let x_last = units(last_x);
        let y_last = units(last_y);
        out.push_str(&format!(
            "<line class=\"ring\" x1=\"{x_last}\" y1=\"{y_last}\" x2=\"{x_last}\" y2=\"{y_last}\"/><line class=\"dot\" x1=\"{x_last}\" y1=\"{y_last}\" x2=\"{x_last}\" y2=\"{y_last}\"/>"
        ));
    }

    out.push_str("</svg>");
    out
}

/// Crisp 16×16 stroke SVG path elements for each subject area and view code.
#[must_use]
pub fn area_icon_paths(code: &str) -> &'static str {
    match code.to_ascii_lowercase().as_str() {
        // Foundation: compass / book
        "fnd" => "<circle cx=\"8\" cy=\"8\" r=\"5.5\"/><path d=\"M6.5 6.5l4-1.5-1.5 4-4 1.5z\"/>",
        // Markets: globe / radar
        "mkt" | "cpy" | "cpt" | "pgm" => {
            "<circle cx=\"8\" cy=\"8\" r=\"5.5\"/><path d=\"M2.5 8h11M8 2.5c1.8 1.6 1.8 9.4 0 11M8 2.5c-1.8 1.6-1.8 9.4 0 11\"/>"
        }
        // Estimating: calculator
        "est" => {
            "<rect x=\"3.5\" y=\"2.5\" width=\"9\" height=\"11\" rx=\"1.5\"/><path d=\"M5.5 5.5h5M5.5 8.5h1M8 8.5h1M10.5 8.5h0M5.5 11h1M8 11h2.5\"/>"
        }
        // Supply chain: nodes / flow
        "sup" => {
            "<rect x=\"2\" y=\"5\" width=\"4\" height=\"4\" rx=\"1\"/><rect x=\"10\" y=\"2.5\" width=\"4\" height=\"4\" rx=\"1\"/><rect x=\"10\" y=\"9.5\" width=\"4\" height=\"4\" rx=\"1\"/><path d=\"M6 7h2l2-2.5M8 7l2 4.5\"/>"
        }
        // Indirect rates: layered sliders / pools
        "rte" => {
            "<path d=\"M2.5 4.5h11M2.5 8h11M2.5 11.5h11\"/><circle cx=\"5.5\" cy=\"4.5\" r=\"1.3\"/><circle cx=\"10.5\" cy=\"8\" r=\"1.3\"/><circle cx=\"6.5\" cy=\"11.5\" r=\"1.3\"/>"
        }
        // Program finance: bar & trend cockpit
        "prg" => "<path d=\"M2.5 13h11M4 10.5V8M7.5 10.5V5.5M11 10.5V3.5\"/>",
        // FP&A: rising trend line
        "fpa" => "<path d=\"M2.5 12.5 6 8.5l2.5 2 5-6\"/><path d=\"M10.5 4.5h3v3\"/>",
        // Contract finance: briefcase / contract
        "ctf" => {
            "<rect x=\"2.5\" y=\"5\" width=\"11\" height=\"8\" rx=\"1.5\"/><path d=\"M6 5V3.5a1 1 0 0 1 1-1h2a1 1 0 0 1 1 1V5M2.5 8.5h11\"/>"
        }
        // Compliance: shield
        "cmp" => {
            "<path d=\"M8 2.2 13 4.2v3.6c0 3-2.1 5-5 6-2.9-1-5-3-5-6V4.2z\"/><path d=\"M5.8 8.2 7.3 9.7 10.4 6.5\"/>"
        }
        // Close & revenue: ledger / calendar check
        "cls" => {
            "<rect x=\"2.5\" y=\"3.5\" width=\"11\" height=\"10\" rx=\"1.5\"/><path d=\"M5.5 2v2.5M10.5 2v2.5M2.5 6.5h11M5.8 10l1.5 1.4 3-2.8\"/>"
        }
        // M&A: intersecting rings / portfolio
        "mna" => "<circle cx=\"6.2\" cy=\"8\" r=\"3.8\"/><circle cx=\"9.8\" cy=\"8\" r=\"3.8\"/>",
        // Operating model: org chart
        "opm" => {
            "<rect x=\"6\" y=\"2.5\" width=\"4\" height=\"3\" rx=\"0.8\"/><rect x=\"2\" y=\"10.5\" width=\"3.5\" height=\"3\" rx=\"0.8\"/><rect x=\"6.25\" y=\"10.5\" width=\"3.5\" height=\"3\" rx=\"0.8\"/><rect x=\"10.5\" y=\"10.5\" width=\"3.5\" height=\"3\" rx=\"0.8\"/><path d=\"M8 5.5V8M3.75 10.5V8h8.5v2.5M8 8v2.5\"/>"
        }
        // Industrialization: factory / ramp
        "ind" => {
            "<path d=\"M2.5 13.5V7l3.5 2V7l3.5 2V4.5l4 1.5v7.5z\"/><path d=\"M5 11h1M8 11h1M11 11h1\"/>"
        }
        _ => {
            "<rect x=\"3\" y=\"2.5\" width=\"10\" height=\"11\" rx=\"1.5\"/><path d=\"M5.5 6h5M5.5 9h5\"/>"
        }
    }
}

/// Accent tone class for an area's icon badge and bar highlights.
#[must_use]
pub fn area_tone(code: &str) -> &'static str {
    match code.to_ascii_lowercase().as_str() {
        "est" | "cls" => "tone-crimson",
        "mkt" | "cpy" | "cpt" | "pgm" | "ind" => "tone-teal",
        "sup" | "ctf" => "tone-amber",
        "prg" | "fpa" => "tone-emerald",
        "rte" | "mna" | "opm" => "tone-purple",
        _ => "tone-blue",
    }
}

/// Static inline SVG horizontal bar (`viewBox="0 0 100 8"`, zero `style` attributes).
#[must_use]
pub fn horizontal_bar_svg(value: usize, max: usize, tone_class: &str) -> String {
    let Some(raw_w) = value.saturating_mul(TRACK_HUNDREDTHS).checked_div(max) else {
        return String::from(
            "<svg class=\"wk-hbar\" viewBox=\"0 0 100 8\" preserveAspectRatio=\"none\" focusable=\"false\" aria-hidden=\"true\"><rect class=\"wk-hbar-track\" x=\"0\" y=\"0\" width=\"100\" height=\"8\" rx=\"4\"/></svg>",
        );
    };
    if value == 0 {
        return String::from(
            "<svg class=\"wk-hbar\" viewBox=\"0 0 100 8\" preserveAspectRatio=\"none\" focusable=\"false\" aria-hidden=\"true\"><rect class=\"wk-hbar-track\" x=\"0\" y=\"0\" width=\"100\" height=\"8\" rx=\"4\"/></svg>",
        );
    }
    let width_h = raw_w.clamp(300, TRACK_HUNDREDTHS);
    format!(
        "<svg class=\"wk-hbar\" viewBox=\"0 0 100 8\" preserveAspectRatio=\"none\" focusable=\"false\" aria-hidden=\"true\"><rect class=\"wk-hbar-track\" x=\"0\" y=\"0\" width=\"100\" height=\"8\" rx=\"4\"/><rect class=\"wk-hbar-fill {tone_class}\" x=\"0\" y=\"0\" width=\"{}\" height=\"8\" rx=\"4\"/></svg>",
        units(width_h)
    )
}

/// Static inline SVG donut chart (`viewBox="0 0 120 120"`, zero `style` attributes, zero `<text>`).
///
/// Each slice is `(label, count, css_class)`. Uses `r="42"` (circumference ≈ 263.89 units, scaled
/// via `pathLength="100"` so `stroke-dasharray` and `stroke-dashoffset` are exact percentages).
#[must_use]
pub fn donut_svg(slices: &[(&str, usize, &str)], aria_label: &str) -> String {
    /// Minimum hundredths-of-a-circle slot reserved for each nonzero slice when multiple slices
    /// exist, so rare page types (e.g. 4 procedures among 1,809 pages) stay visible without
    /// rounding to zero or drifting past 100.
    const MIN_DONUT_HUNDREDTHS: usize = 100;

    let esc_label = crate::links::escape_html(aria_label);
    let total: usize = slices.iter().map(|(_, c, _)| *c).sum();
    let mut out = format!(
        "<svg class=\"wk-donut\" viewBox=\"0 0 120 120\" focusable=\"false\" role=\"img\" aria-label=\"{esc_label}\"><circle class=\"wk-donut-track\" cx=\"60\" cy=\"60\" r=\"42\" pathLength=\"100\"/>"
    );
    if total > 0 {
        let nonzero: Vec<&(&str, usize, &str)> = slices.iter().filter(|(_, c, _)| *c > 0).collect();
        let floor_h = if nonzero.len() > 1
            && nonzero.len().saturating_mul(MIN_DONUT_HUNDREDTHS) < TRACK_HUNDREDTHS
        {
            MIN_DONUT_HUNDREDTHS
        } else {
            0
        };
        let share = TRACK_HUNDREDTHS.saturating_sub(nonzero.len().saturating_mul(floor_h));
        let mut running = 0usize;
        let mut floors = 0usize;
        let mut at = 0usize;
        for (name, count, class) in &nonzero {
            running = running.saturating_add(*count);
            floors = floors.saturating_add(floor_h);
            // Round each edge from the cumulative running count so slices never drift past 100.
            let edge = floors + (2 * running * share + total) / (2 * total);
            let len_h = edge.saturating_sub(at);
            if len_h == 0 {
                continue;
            }
            // Leave a crisp 0.6-unit gap when there are multiple slices.
            let draw_h = if nonzero.len() > 1 {
                len_h.saturating_sub(60).max(40)
            } else {
                len_h
            };
            let rest_h = TRACK_HUNDREDTHS.saturating_sub(draw_h);
            // Offset starts at 12 o'clock (transform="rotate(-90 60 60)" on the circle).
            let esc_name = crate::links::escape_html(name);
            out.push_str(&format!(
                "<circle class=\"wk-donut-seg {class}\" cx=\"60\" cy=\"60\" r=\"42\" pathLength=\"100\" transform=\"rotate(-90 60 60)\" stroke-dasharray=\"{} {}\" stroke-dashoffset=\"-{}\"><title>{esc_name}: {count}</title></circle>",
                units(draw_h),
                units(rest_h),
                units(at),
            ));
            at = edge;
        }
    }
    out.push_str("</svg>");
    out
}

/// One row in the HTML legend beside a page-type donut chart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DonutLegendItem {
    /// Plain display name of the page type.
    pub label: &'static str,
    /// Comma-separated count of pages of this type.
    pub count_text: String,
    /// Whole-percent share of the chart denominator (e.g. `"42%"`).
    pub pct_text: String,
    /// Swatch and SVG slice CSS class (`"c1"`..`"c9"`).
    pub swatch_class: &'static str,
}

/// Swatch CSS class for each of the nine v1 [`PageType`] variants.
const fn page_type_swatch(pt: PageType) -> &'static str {
    match pt {
        PageType::Concept => "c1",
        PageType::ClauseCard => "c2",
        PageType::Reference => "c3",
        PageType::Brief => "c4",
        PageType::Checklist => "c5",
        PageType::Case => "c6",
        PageType::Procedure => "c7",
        PageType::Calc => "c8",
        PageType::Template => "c9",
    }
}

/// Builds the page-type donut SVG, formatted center total, and legend over EVERY supported
/// [`PageType`] so the slices, center total, and legend percentages always share the exact same
/// denominator.
#[must_use]
pub fn page_type_donut(
    page_types: impl IntoIterator<Item = PageType>,
    aria_prefix: &str,
) -> (String, String, Vec<DonutLegendItem>) {
    let mut counts = [0usize; PageType::ALL.len()];
    let mut total = 0usize;
    for pt in page_types {
        total += 1;
        if let Some(idx) = PageType::ALL.iter().position(|&candidate| candidate == pt) {
            counts[idx] += 1;
        }
    }

    let mut raw: Vec<(&'static str, usize, &'static str)> = PageType::ALL
        .iter()
        .enumerate()
        .filter_map(|(idx, &pt)| {
            let count = counts[idx];
            (count > 0).then_some((strings::page_type_name(pt), count, page_type_swatch(pt)))
        })
        .collect();
    raw.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));

    let slice_sum: usize = raw.iter().map(|(_, n, _)| *n).sum();
    debug_assert_eq!(slice_sum, total);

    let aria = format!(
        "{aria_prefix}: {}",
        raw.iter()
            .map(|(lbl, n, _)| format!("{n} {lbl}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let svg = if slice_sum == 0 {
        String::new()
    } else {
        donut_svg(&raw, &aria)
    };
    let legend = raw
        .iter()
        .map(|&(label, count, swatch_class)| {
            let pct = (count.saturating_mul(100) + slice_sum / 2)
                .checked_div(slice_sum)
                .unwrap_or(0);
            DonutLegendItem {
                label,
                count_text: format_comma_separated(count),
                pct_text: format!("{pct}%"),
                swatch_class,
            }
        })
        .collect();
    (svg, format_comma_separated(slice_sum), legend)
}

#[cfg(test)]
mod tests {
    use super::{bar_track, donut_svg, horizontal_bar_svg, line_plot};

    #[test]
    fn bar_track_total() {
        let svg = bar_track(0, 5000, true, "Total cost");
        assert!(svg.contains("bar1 tot"));
        assert!(svg.contains("aria-hidden=\"true\""));
        assert!(!svg.contains("<text"));
    }

    #[test]
    fn line_plot_three_points() {
        let points = vec![
            ("Jan".to_owned(), 100),
            ("Feb".to_owned(), 150),
            ("Mar".to_owned(), 120),
        ];
        let svg = line_plot(&points, 50, 200, "Trend");
        assert_eq!(svg.matches("<polyline").count(), 1);
        assert!(svg.contains("role=\"img\""));
        assert!(!svg.contains("<text"));
    }

    #[test]
    fn donut_and_hbar_have_no_text_or_style() {
        let donut = donut_svg(&[("Overview", 20, "c1"), ("Reference", 80, "c2")], "Mix");
        assert!(donut.contains("role=\"img\""));
        assert!(!donut.contains("<text"));
        assert!(!donut.contains("style="));
        let hbar = horizontal_bar_svg(40, 100, "tone-blue");
        assert!(hbar.contains("aria-hidden=\"true\""));
        assert!(!hbar.contains("style="));
    }

    #[test]
    fn donut_keeps_rare_slice_visible() {
        use fieldbook_core::schema::vocab::PageType;
        use fieldbook_core::strings;

        let proc_name = strings::page_type_name(PageType::Procedure);
        // 4 procedures among 1,809 total pages (0.22%) must still produce a drawn <circle>.
        let donut = donut_svg(
            &[
                (strings::page_type_name(PageType::ClauseCard), 1_200, "c2"),
                (strings::page_type_name(PageType::Concept), 605, "c1"),
                (proc_name, 4, "c7"),
            ],
            "Mix",
        );
        assert_eq!(donut.matches("<circle class=\"wk-donut-seg ").count(), 3);
        assert!(donut.contains(&format!("<title>{proc_name}: 4</title>")));
    }

    #[test]
    fn kpi_subtitle_reports_exact_verification_states() {
        use super::CoverageCounts;
        assert_eq!(CoverageCounts::default().kpi_subtitle(), "No claims");
        assert_eq!(
            CoverageCounts {
                supported: 12,
                ..Default::default()
            }
            .kpi_subtitle(),
            "12 supported"
        );
        assert_eq!(
            CoverageCounts {
                unchecked: 610,
                ..Default::default()
            }
            .kpi_subtitle(),
            "0 supported · 610 unchecked"
        );
        assert_eq!(
            CoverageCounts {
                supported: 3,
                unchecked: 4,
                contradicted: 1,
                stale: 2,
                unresolved: 1,
            }
            .kpi_subtitle(),
            "3 supported · 4 unchecked, 1 contradicted, 2 stale, 1 unresolved"
        );
    }
}
