+++
id = "prg-how-earned-value-works"
title = "How earned value works: budgets, progress and variances"
area = "prg"
subarea = "evms"
type = "concept"
stage = 3
readiness = "PUBLIC-NOW"
status = "draft"
as_of = 2026-06-24
handling = ["public"]
terms = ["earned_value", "control_account", "performance_measurement_baseline"]
questions = ["Q-048"]
links = ["prg-evms-guideline-1-wbs", "prg-evms-guideline-2-obs", "prg-evms-guideline-3-control-accounts", "prg-evms-guideline-4-integration", "prg-evms-guideline-5-progress-indicators", "prg-evms-guideline-6-schedule-work", "prg-evms-guideline-8-authorize-cost-elements", "prg-evms-guideline-9-work-and-planning-packages", "prg-evms-guideline-10-performance-measurement-criteria", "prg-evms-guideline-11-indirect-budgets", "prg-evms-guideline-14-assess-progress", "prg-evms-guideline-15-record-costs", "prg-evms-guideline-16-purchased-material", "prg-evms-guideline-17-schedule-cost-variance", "prg-evms-guideline-18-analyze-variances", "prg-evms-guideline-19-indirect-cost-variances", "prg-evms-guideline-21-summarize-performance", "prg-evms-guideline-22-corrective-actions", "prg-evms-organization-category", "prg-when-earned-value-is-required-and-approved", "prg-estimate-at-completion-explained"]
+++

## Purpose

Earned value compares three things for the same work: the budget planned, the budget earned for work actually accomplished, and the actual cost. A finance director cares because the cost and schedule variances that come out of it are the program's standard performance signal, and they must be built from actual costs that come from, or reconcile to, the accounting system.

## The rule

The library describes the system through the DoD guidelines. Schedule variance compares the planned budget with the budget earned for work accomplished [@CL-PRG-0306], and cost variance compares the budget earned with the actual (applied where appropriate) direct costs for the same work [@CL-PRG-0307]. In the guideline's formulas schedule variance is BCWP minus BCWS [@CL-PRG-0704] and cost variance is BCWP minus ACWP [@CL-PRG-0713], where BCWS is the Budgeted Cost for Work Scheduled, BCWP the Budgeted Cost for Work Performed and ACWP the Actual Cost of Work Performed [@CL-PRG-0352]. A positive value is favorable and a negative value unfavorable [@CL-PRG-0309]. The comparison is generated at least monthly, for the control account and higher levels as needed for management control, using actual cost data from or reconcilable with the accounting system [@CL-PRG-0308]. See [Calculate schedule variance and cost variance](prg-evms-guideline-17-schedule-cost-variance.md).

## How it works

Planning. The work is first defined in a product-oriented work breakdown structure that includes all subcontracted work [@CL-PRG-0153; @CL-PRG-0154] (see [defining the work breakdown structure](prg-evms-guideline-1-wbs.md)), and the responsible organization is identified in an organizational breakdown structure [@CL-PRG-0159; @CL-PRG-0160] (see [the organizational structure](prg-evms-guideline-2-obs.md)). Control accounts are set at the intersection of the lowest level element of work and the organizational structure, and each has a Control Account Manager [@CL-PRG-0167; @CL-PRG-0169] (see [control accounts](prg-evms-guideline-3-control-accounts.md)). Scheduling, budgeting, work authorization and cost accumulation must be integrated so cost and performance can be measured by elements of either structure [@CL-PRG-0174] (see [integration](prg-evms-guideline-4-integration.md) and [the Organization category](prg-evms-organization-category.md)). The authorized work is scheduled with its sequence and interdependencies [@CL-PRG-0206], and objective indicators for measuring progress are identified in the schedule [@CL-PRG-0201] (see [scheduling the work](prg-evms-guideline-6-schedule-work.md) and [progress indicators](prg-evms-guideline-5-progress-indicators.md)).

Budgeting. Control account budgets are established by element of cost: direct labor, subcontractor, material and other direct costs [@CL-PRG-0223] (see [authorizing scope, schedule and budget](prg-evms-guideline-8-authorize-cost-elements.md)). Budgets are planned into work packages and planning packages so that their sum equals the control account budget [@CL-PRG-0228; @CL-PRG-0233] (see [work packages and planning packages](prg-evms-guideline-9-work-and-planning-packages.md)). Indirect rates are applied to the direct resource budgets to determine the indirect budgets in the baseline [@CL-PRG-0262] (see [indirect budgets](prg-evms-guideline-11-indirect-budgets.md)).

Measuring progress. Each work package carries an objective measurement criterion chosen to fit how the work is accomplished, and only effort that cannot be measured is treated as level of effort [@CL-PRG-0252]. Level of effort earns value only as time passes, so it never shows a schedule variance [@CL-PRG-0258]. Schedule status and physical progress are updated no less than monthly [@CL-PRG-0289]. Earned value for material may not be credited before the material is actually received and may not be credited after it is consumed [@CL-PRG-0288], and the transfer of the material's actual cost to the earned value system happens in the same accounting period as the earned value claimed [@CL-PRG-0291]. See [performance measurement criteria](prg-evms-guideline-10-performance-measurement-criteria.md) and [assessing progress against the plan](prg-evms-guideline-14-assess-progress.md).

Recording costs. Actual costs, direct and indirect, are collected by element of cost from a formal system controlled by the general books of account [@CL-PRG-0301], and estimated costs are entered where actuals are not available [@CL-PRG-0302]. All purchased material for which earned value has been calculated must be accounted for, including residual material [@CL-PRG-0304]. See [recording costs](prg-evms-guideline-15-record-costs.md) and [accounting for purchased material](prg-evms-guideline-16-purchased-material.md).

Analysis and action. Significant differences between planned and actual schedule and cost performance are identified and evaluated at least monthly for each control account [@CL-PRG-0310], with causes such as efficiency, rate and timing [@CL-PRG-0705]; variances over the established internal or external thresholds need in-depth analysis and possible management action [@CL-PRG-0708]. Indirect cost variance is the portion of total cost variance attributed to indirect rate adjustments [@CL-PRG-0314]. A corrective action plan states what, how, who and when, and is monitored until resolved [@CL-PRG-0356]. Data is summarized from the control account through the work breakdown structure and organizational breakdown structure, and data for internal control and external reporting must come from the same data in the system [@CL-PRG-0351; @CL-PRG-0353]. See [analyzing variances](prg-evms-guideline-18-analyze-variances.md), [indirect cost variances](prg-evms-guideline-19-indirect-cost-variances.md), [summarizing performance](prg-evms-guideline-21-summarize-performance.md) and [corrective actions](prg-evms-guideline-22-corrective-actions.md).

## Worked example

Synthetic example. The numbers are made up.

A control account has 100 of budget planned through this month, work worth 90 of budget accomplished, and 110 of actual cost. Schedule variance is 90 minus 100, which is negative 10 (unfavorable). Cost variance is 90 minus 110, which is negative 20 (unfavorable).

## Never confuse

Level of effort, which earns value with the passage of time, is not discrete work measured by output [@CL-PRG-0258; @CL-PRG-0253]. Cost variance compares earned budget with actual cost, not planned budget with actual cost [@CL-PRG-0307]. The forecast built on these figures is covered in [What an estimate at completion is](../eac/prg-estimate-at-completion-explained.md).

What to check first: that actual costs in the earned value system reconcile to the books, that the month's material earned value and material cost fall in the same accounting period, and that level of effort is confined to work with no practicable measurable output [@CL-PRG-0253]. Whether a system is required at all is in [When an earned value management system is required](prg-when-earned-value-is-required-and-approved.md).

## Company calibration

What work breakdown and control account standards, and which scheduling tool, programs use. [@Q-048]

## Sources

## Change note

- NEW_KNOWLEDGE, 2026-12-06: Overview article on how earned value works, assembled from existing claims and linking the detailed pages in this area.
