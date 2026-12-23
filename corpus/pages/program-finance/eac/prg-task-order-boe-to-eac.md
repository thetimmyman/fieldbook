+++
id = "prg-task-order-boe-to-eac"
title = "Task order BOE to EAC with time-phased labor escalation"
area = "prg"
subarea = "eac"
type = "case"
stage = 3
readiness = "SYNTHETIC-NOW"
status = "draft"
as_of = 2026-06-24
handling = ["public"]
terms = ["earned_value"]
questions = ["Q-010"]
links = ["prg-estimate-at-completion-explained", "est-direct-labor-rates", "rte-wrap-rate-build-up", "ctf-how-contract-funding-and-cost-limits-work"]
+++

## Purpose

Use this synthetic case to check whether a task-order basis of estimate (BOE) feeds the estimate to complete (ETC) and estimate at completion (EAC) without mixing cost, price, funding, or sales. It is a walkthrough and acceptance checklist, not a second workbook engine.

## The rule

EAC combines costs incurred through the stated cutoff with forecast costs for the remaining authorized work [@CL-PRG-0130; @CL-PRG-0316]. Control account and summary level planning package EACs are not constrained by funding, negotiated contract costs or factored budgets [@CL-PRG-0317], and this case treats a task order the same way. The burden bases and rate elections below are fictional inputs, not general cost accounting rules.

## How it works

### Public record

[What an estimate at completion is and how it is calculated](prg-estimate-at-completion-explained.md) explains the cost forecast. See [direct labor rates](../../estimating/pricing/est-direct-labor-rates.md), [wrap-rate build-up](../../indirect-rates/pools-bases/rte-wrap-rate-build-up.md), and [contract funding and cost limits](../../contract-finance/funding/ctf-how-contract-funding-and-cost-limits-work.md) for the separate concepts.

### Inference

- Put task timing for labor and nonlabor in one view. Keep source detail separate: labor rows use task ID, role ID, month and hours; nonlabor rows use task ID, month and direct material amount. Validate each ID and look up rates by role and effective year rather than row position.
- Select and document the EAC date and mode. In plan-only mode, documented zero actuals and the full in-scope plan produce a planning EAC. In actuals mode, use actuals through the last closed period and remaining forecast after it. Reject an overlap or an uncovered period; never replace missing actuals with zero.
- Use the annual labor base and escalator to calculate direct labor for each time bucket. Then apply fringe to labor, overhead to burdened labor plus direct material, G&A to cost through overhead, and profit to total cost. These are the bases chosen for this case, not a prescription for other estimates.
- Display a visible REVIEW with the missing field, task or period and the needed correction. A missing EAC date blocks the EAC view; missing labor or indirect rates block the affected cost and roll-up. A missing sales driver blocks forecast sales and margin, but not a valid cost forecast. An explicit zero is not a missing entry.

## Worked example

Synthetic example. The numbers are made up.

Task A uses the same hours in December and January. Base rates in year 1 are Analyst at $100/hour and Coordinator at $50/hour; a 10% escalation gives $110 and $55 in year 2. Choose whole-month cutoff dates for the example.

| Rate | Base it applies to | Year 1 | Year 2 |
| --- | --- | ---: | ---: |
| Fringe | Direct labor | 20% | 25% |
| Overhead | Labor with fringe plus direct material | 10% | 12% |
| G&A | Cost through overhead | 5% | 6% |
| Profit | Total cost including G&A | 10% | 10% |

| Task | Role | December hours | January hours |
| --- | --- | ---: | ---: |
| A | Analyst | 10 | 10 |
| A | Coordinator | 4 | 4 |

| Cost build | December, year 1 | January, year 2 |
| --- | ---: | ---: |
| Direct labor | 10 × $100 + 4 × $50 = $1,200.00 | 10 × $110 + 4 × $55 = $1,320.00 |
| Labor with fringe | $1,200 × 1.20 = $1,440.00 | $1,320 × 1.25 = $1,650.00 |
| Direct material | $100.00 | $200.00 |
| Cost through overhead | ($1,440 + $100) × 1.10 = $1,694.00 | ($1,650 + $200) × 1.12 = $2,072.00 |
| Total cost including G&A | $1,694 × 1.05 = $1,778.70 | $2,072 × 1.06 = $2,196.32 |
| Estimated price including profit | $1,778.70 × 1.10 = $1,956.57 | $2,196.32 × 1.10 = $2,415.95 |

Keep precision through each calculation and round displayed currency to cents. The initial plan-only snapshot, dated before December, gives ETC and EAC of $1,778.70 + $2,196.32 = **$3,975.02** and an estimated price of $1,956.57 + $2,415.95 = **$4,372.52**. The separately recorded contract value is **$4,500**, with **$3,000 funded** and an explicitly selected forecast-sales input of **$4,200**. None drives the cost calculation: the EAC stays above the funding, and forecast sales less the planning EAC leaves a forecast margin of **$224.98**. At the December close, with **$1,800** actual cost, the next snapshot gives ETC of **$2,196.32** and EAC of $1,800.00 + $2,196.32 = **$3,996.32**. The December forecast is replaced, not added to actuals.

### Acceptance checklist

| Edit or action | Expected result |
| --- | --- |
| Load the planning case; then switch to December close and enter actuals | Match both snapshots and reconcile the task detail to the cover and EAC. |
| Insert an unrelated rate row; then remove the January Analyst rate | Insertion preserves both results. Deletion yields REVIEW for Analyst/year 2 and blocks affected totals. |
| Enter a valid January fringe rate of zero; then paste over it with text | Zero calculates. Text produces REVIEW even if pasting bypasses cell validation. |
| Clear the EAC date or introduce labor on both sides of the actual/forecast boundary | Date and overlap checks identify what to fix; no misleading valid EAC. |
| Clear forecast sales while leaving contract value and funded value | Forecast sales and margin show REVIEW; cost and the other values stay visible. Re-enter $4,200 and reconcile. |

In a disposable copy, recalculate, save and reopen in native Excel. Record the build, workbook revision, calculation mode and any result or status that did not survive reopen. Revert the test edits before handing back a clean template.

## Never confuse

The BOE justifies and builds the estimate. The EAC is a cost forecast. Proposed price includes the chosen profit markup; contract value, funding, and recognized revenue answer different questions. Forecast sales in this case is a separately supported input, not an accounting conclusion or an automatic copy of the funding or award amount.

## Company calibration

Confirm the calendar, rate ownership, escalation rules, burden bases, EAC cutoffs and authoritative sales input before adopting this example. Keep the approved workbook, actuals and contract terms in the authorized company store. [@Q-010]

## Sources

## Change note

- COMPATIBLE_EXTENSION, 2026-12-23: Listed the rates and their bases as inputs, corrected the overhead and G&A base labels, scoped the funding rule to its source, and showed the sums behind each total.
- NEW_KNOWLEDGE, 2026-12-15: Added a synthetic task-order BOE-to-EAC reconciliation with explicit missing-input and cutoff checks.
