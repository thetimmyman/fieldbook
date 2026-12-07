+++
id = "fpa-budget-forecast-and-variance-explained"
title = "Budget, rolling forecast and variance analysis"
area = "fpa"
subarea = "planning-chain"
type = "concept"
stage = 3
readiness = "PUBLIC-NOW"
status = "draft"
as_of = 2026-06-24
handling = ["public"]
links = ["fpa-annual-budget-build", "fpa-rolling-forecast", "fpa-variance-analysis", "fpa-critical-accounting-estimates", "fpa-forecast-presentation-in-lieu-of-proforma", "fpa-mdna-results-of-operations", "fpa-funded-versus-unfunded-policy", "fpa-how-government-contract-funding-limits-work", "prg-evms-guideline-20-eac-updates", "prg-evms-guideline-23-program-manager-eac", "rte-pool-and-base-structure"]
+++

## Purpose

The annual budget, the rolling forecast and variance analysis are the three linked tools a finance team uses to say what should happen, what now looks likely, and why the two differ. A finance director cares because the budget is the fixed yardstick, the forecast is the moving estimate, and the variance explanation is what management and the customer read.

## The rule

The budget, forecast and variance mechanics below that are described as contractor practice are source-free assumptions of the lowest evidence grade, not regulation and not an established method; the company's own budget calendar, backlog definitions, rate build-up sequence, thresholds and procedures replace them at onboarding. Only the estimate-at-completion and earned-value statements come from program-management guidelines. In contractor practice, an annual budget starts from the booked backlog and its expected conversion to revenue by period, adds new business weighted by its probability of award, and so builds a revenue and direct cost plan by program [@CL-FPA-1301]. The budget is approved once for the fiscal year and then kept unchanged as the fixed comparison point for variance reporting, while forecasts are revised around it [@CL-FPA-1306]. See [Annual budget build](fpa-annual-budget-build.md).

## How it works

Budget (assumed practice). Funded backlog is treated as firm for the period; unfunded backlog, unexercised options and new business are kept as separate categories, each with its own timing or probability assumption, and never added to funded backlog [@CL-FPA-1302]. The budget is built in layer order: the direct plan by program first, then the fringe pool, then overhead, then general and administrative, because each layer's base includes the layers before it [@CL-FPA-1304]. Each pool owner submits a pool budget by cost element, and finance sets the planned allocation base from the budgets of the programs the pool serves [@CL-FPA-1303]. A planned rate for a layer is that layer's budgeted pool divided by its budgeted base, and the planned rates are used for pricing new work, for the indirect budgets of program baselines and for the billing rates the company proposes [@CL-FPA-1305]. The budget is tied out by applying the planned rates to program direct budgets and comparing the amount applied with each pool budget, with any difference shown as planned over-absorption or under-absorption [@CL-FPA-1307]. Funding limits that decide what counts as funded are in [How government contract funding limits work](../backlog/fpa-how-government-contract-funding-limits-work.md) and [Funded versus unfunded contract value](../backlog/fpa-funded-versus-unfunded-policy.md); pool structure is in [Fringe, overhead and G&A pools and their bases](../../indirect-rates/pools-bases/rte-pool-and-base-structure.md).

Rolling forecast. In contractor practice, a rolling forecast is refreshed on a fixed monthly or quarterly cadence and always covers the same number of forward periods, so its horizon moves forward each cycle [@CL-FPA-1311]. Each cycle starts from actuals closed for the latest period and re-estimates only what has changed: backlog and funding, program estimates at completion, indirect rates and the probability of new business [@CL-FPA-1312]. Revenue from existing programs is tied to backlog through a roll-forward in which opening backlog plus bookings plus modifications minus cancellations minus revenue equals ending backlog, and forecast revenue from existing programs does not exceed the backlog available in the period unless new orders are also forecast [@CL-FPA-1313]. The forecast year-end indirect rate for a pool is the year-to-date actual pool cost plus forecast remaining pool cost, divided by the year-to-date actual base plus forecast remaining base [@CL-FPA-1316]. Each forecast is stored as a dated, unchanged version recording the cycle date, the actuals cut-off date and the assumptions, and a correction is a new version, never an overwrite [@CL-FPA-1317]. Accuracy is measured by comparing each stored vintage's forecast for a period with the actual, grouped by how many periods ahead it was made [@CL-FPA-1318]. At the program level, the estimate at completion is the actual cost of work performed to date plus the estimate to complete for the remaining authorized work [@CL-PRG-0316]. At least monthly, the program manager's contract-level forecast builds on the performance measurement baseline estimate at completion, updated monthly, or the comprehensive estimate at completion, and results in the management estimate at completion [@CL-PRG-0359]. See [Rolling forecast](../forecast-vintage/fpa-rolling-forecast.md), [EVMS Guideline 20: estimate at completion updates](../../program-finance/eac/prg-evms-guideline-20-eac-updates.md) and [EVMS Guideline 23: program manager estimate at completion](../../program-finance/eac/prg-evms-guideline-23-program-manager-eac.md).

Variance analysis. Schedule and cost variance information is generated at least monthly for the control account and higher levels, using actual cost data from or reconcilable with the accounting system [@CL-PRG-0308]. Cost variance equals BCWP minus ACWP and schedule variance equals BCWP minus BCWS [@CL-PRG-0713; @CL-PRG-0704]; a positive value is favorable and a negative value unfavorable [@CL-PRG-0309]. Variances that exceed the established internal or external thresholds are significant enough to require in-depth analysis and possible management action [@CL-PRG-0708], and the analysis identifies the factors causing the variance, such as efficiency, rate and timing, and its potential impacts [@CL-PRG-0705]. In contractor practice, an explanation is required when a variance exceeds both an amount threshold and a percentage threshold set by company policy, and the thresholds differ by level of the reporting structure [@CL-FPA-1327]. A budget variance is explained against the budget and separately against the latest forecast, saying what happened, whether the effect is timing or permanent, and what action follows [@CL-FPA-1328]. For an indirect pool, under-absorption or over-absorption is split into a spending variance (actual pool cost less budgeted pool cost) and a volume variance (planned rate multiplied by budgeted base less actual base), to the extent the pool behaves as a fixed cost [@CL-FPA-1326]. See [Variance analysis](../kpi/fpa-variance-analysis.md).

For a public registrant, estimates and forecasts also reach the filing: see [Critical accounting estimates in MD&A](../forecast-vintage/fpa-critical-accounting-estimates.md), [MD&A results of operations](../kpi/fpa-mdna-results-of-operations.md) and [Presentation of a financial forecast in lieu of pro forma statements](../forecast-vintage/fpa-forecast-presentation-in-lieu-of-proforma.md).

## Worked example

Synthetic example. The numbers are made up.

A pool budgeted 10.0 million of cost on a 50.0 million base gives a planned rate of 20 percent. Actual pool cost is 10.4 million and the actual base is 48.0 million. The spending variance is 0.4 million (actual cost less budget). The volume variance is 20 percent times (50.0 less 48.0), which is 0.4 million, to the extent the pool behaves as a fixed cost. The explanation to management states which part is timing and which is permanent.

## Never confuse

The budget is not the forecast: the budget stays unchanged once approved and the forecast is revised around it [@CL-FPA-1306]. Funded backlog is not unfunded backlog, options or new business [@CL-FPA-1302]. A schedule variance (BCWP minus BCWS) is not a cost variance (BCWP minus ACWP) [@CL-PRG-0704; @CL-PRG-0713]. A forecast stored as a vintage is not edited later; a correction is a new version [@CL-FPA-1317].

What to check first: that the budget was approved once and has not been overwritten; that forecast revenue from existing programs does not exceed available backlog; that program estimates at completion use the latest indirect rates; and that each variance over the policy thresholds has an explanation against both budget and forecast.

## Company calibration

Not established. Every statement above labelled contractor practice is an assumption to be replaced by the company's own definitions, sequence and policy at onboarding.

## Sources

## Change note

- COMPATIBLE_EXTENSION, 2026-12-06: Labelled the budget, forecast and variance mechanics as source-free assumptions that the company replaces at onboarding.
- NEW_KNOWLEDGE, 2026-12-06: Overview article on budget, rolling forecast and variance analysis, assembled from existing claims and linking the detailed planning pages.
