+++
id = "rte-how-indirect-rates-are-built"
title = "How indirect rates are built"
area = "rte"
subarea = "pools-bases"
type = "concept"
stage = 3
readiness = "PUBLIC-NOW"
status = "draft"
as_of = 2026-10-27
handling = ["public"]
terms = ["direct_cost", "indirect_cost", "cost_pool", "allocation_base", "fringe_benefits", "overhead", "general_and_administrative_expense", "wrap_rate"]
questions = ["Q-024"]
links = ["rte-direct-costs", "rte-indirect-cost-pools-bases", "rte-pool-and-base-structure", "rte-homogeneous-pools-and-bases", "rte-ga-pool-and-base-techniques", "rte-home-office-allocation-techniques", "rte-ird-bp-project-and-pool-techniques", "rte-wrap-rate-build-up", "rte-standard-average-cost-variances", "rte-incurred-cost-submission-walkthrough", "rte-how-final-indirect-rates-are-settled", "cmp-cas-410-hub", "cmp-cas-418-hub", "cmp-cas-403-hub", "cmp-cas-405-hub"]
+++

## Purpose

An indirect cost rate is a pool of indirect cost divided by an allocation base, and it is how costs that no single contract owns get spread across the work. A finance director needs to know how pools and bases are chosen because every indirect rate the contractor proposes is stated as a pool, a base and a calculated rate.

## The rule

Start with the split between direct and indirect. A direct cost is any cost identified specifically with a particular final cost objective [@CL-RTE-9074]; an indirect cost is any cost not directly identified with a single final cost objective, but identified with two or more final cost objectives or with at least one intermediate cost objective [@CL-RTE-9075]. An indirect cost rate is the percentage or dollar factor that expresses the ratio of indirect expense incurred in a given period to direct labor cost, manufacturing cost, or another appropriate base for the same period [@CL-RTE-9073]. Direct costs of the contract shall be charged directly to the contract [@CL-RTE-0202]. The same-purpose test runs both ways: no final cost objective shall have allocated to it as a direct cost any cost if other costs incurred for the same purpose in like circumstances have been included in any indirect cost pool [@CL-RTE-9133; @CL-RTE-0201], and none shall have allocated to it as an indirect cost any cost if other costs incurred for the same purpose, in like circumstances, have been included as a direct cost [@CL-RTE-9134; @CL-RTE-0208]. A contractor may treat a direct cost of a minor dollar amount as indirect if the treatment is consistently applied to all final cost objectives and produces substantially the same results as treating the cost as direct [@CL-RTE-0204; @CL-RTE-0205]. The detail is on [Direct costs](rte-direct-costs.md).

Next, how indirect costs are grouped and spread. The contractor accumulates indirect costs by logical cost groupings with due consideration of the reasons for incurring them [@CL-RTE-0209], determines each grouping so that an allocation base common to all cost objectives to which it is allocated can be used [@CL-RTE-0210], and selects a base that allocates the grouping on the basis of the benefits accruing to intermediate and final cost objectives [@CL-RTE-0019]. Once an appropriate base has been accepted, the contractor shall not fragment it by removing individual elements [@CL-RTE-0211], and all items properly includable in the base bear a pro rata share of indirect costs irrespective of their acceptance as Government contract costs [@CL-RTE-0212]. The period matters too: for contracts subject to full or modified CAS coverage, the contractor follows the criteria in 48 CFR 9904.406 for choosing cost accounting periods [@CL-RTE-0260], and for contracts other than those subject to paragraph (g)(1) of FAR 31.203, the base period is the contractor's fiscal year used for financial reporting under generally accepted accounting principles, which will normally be 12 months [@CL-RTE-0213; @CL-RTE-0261]. See [Indirect costs: pools and allocation bases](rte-indirect-cost-pools-bases.md).

## How it works

Most manufacturers run three layers, and the layers build on one another. [Fringe, overhead and G&A pools and their bases](rte-pool-and-base-structure.md) is the fuller account; this is the short version.

**Fringe.** Fringe benefits are allowances and services provided to employees as compensation in addition to regular wages and salaries [@CL-RTE-9280], and they are allowable to the extent that they are reasonable and required by law, employer-employee agreement, or an established contractor policy [@CL-RTE-9282]. Many contractors accumulate them in a pool and allocate them on a direct labor base [@CL-RTE-9283]. Some keep fringe as its own pool and others include it in overhead [@CL-RTE-9284].

**Overhead and other pools.** Indirect costs go into pools that are homogeneous [@CL-CMP-0217]. A pool is homogeneous if each significant activity in it has the same or a similar beneficial or causal relationship to cost objectives, or if allocating the activities together gives a result not materially different from allocating them separately [@CL-RTE-0661; @CL-RTE-0662]. Where a pool holds management or supervision of direct labor or direct material activities, the base shall be representative of the activity being managed [@CL-RTE-0664; @CL-RTE-0665], and a direct labor hour or direct labor cost base shall be used, whichever in the aggregate is more likely to vary in proportion to the pool's costs, except where a listed alternative applies [@CL-RTE-0666]. A machine-hour base fits a pool made up predominantly of facility-related costs such as depreciation, maintenance and utilities, and a units-of-production base fits common production of comparable units [@CL-RTE-0667]. Pools without material management or supervision costs are allocated on resource consumption [@CL-RTE-0668], then output if consumption cannot be measured [@CL-RTE-0669], then a surrogate that varies in proportion to the services received [@CL-CMP-8203]. See [Homogeneous pools and how their bases are chosen](../absorption/rte-homogeneous-pools-and-bases.md) and [the direct and indirect costs hub](../../compliance/cas-allowability/cmp-cas-418-hub.md).

**General and administrative expense.** A business unit groups G&A in a separate pool and allocates it only to final cost objectives [@CL-CMP-0213]. G&A means any management, financial and other expense incurred by or allocated to a business unit for its general management and administration as a whole [@CL-RTE-0671], and it does not include management expenses whose relationship to cost objectives can be more directly measured by a base other than a cost input base representing total activity [@CL-RTE-0672]. The base is a cost input base representing the unit's total activity [@CL-CMP-0214], and may be total cost input, value-added cost input or single element cost input [@CL-RTE-0675]. Total cost input is generally acceptable [@CL-RTE-0677]. Value-added cost input shall be used where including material and subcontract costs would significantly distort the allocation in relation to benefits received and where costs other than direct labor are significant measures of total activity [@CL-RTE-0676]; it is total cost input less material and subcontract costs [@CL-RTE-9295]. A single element base is inappropriate where it is an insignificant part of the total cost of some final cost objectives [@CL-RTE-0678]. See [G&A pool and allocation base techniques](../absorption/rte-ga-pool-and-base-techniques.md) and [the G&A allocation hub](../../compliance/cas-allowability/cmp-cas-410-hub.md).

**Home office and IR&D/B&P.** Residual home office expenses are allocated to all segments by a base representative of the total activity of those segments, except where paragraph (c)(2) or (3) of 9904.403-40 applies [@CL-CMP-0555]; centralized service functions follow a hierarchy of allocation techniques, preferring a measure of the activity of the organization performing the function [@CL-RTE-0682]. Where residual expenses are required to be allocated under 9904.403-40(c)(2), the three factor formula must be used [@CL-RTE-0686]. See [Home office expenses](../absorption/rte-home-office-allocation-techniques.md) and [the home office allocation hub](../../compliance/cas-allowability/cmp-cas-403-hub.md). The IR&D and B&P cost pools for a segment consist of the project costs plus allocable home office IR&D and B&P costs [@CL-RTE-0688]; at a business unit, pools not allocated under subparagraph (f)(1) of 9904.420-50 are allocated by the same base the unit uses for G&A under 9904.410-50, with a special allocation available by agreement where a final cost objective receives significantly more or less benefit [@CL-RTE-0021; @CL-RTE-0692; @CL-RTE-0030; @CL-RTE-0754]. See [IR&D and B&P: project accumulation and pool techniques](rte-ird-bp-project-and-pool-techniques.md).

**Turning pools into rates.** Each indirect cost rate is calculated by dividing the claimed pool by its corresponding allocation base [@CL-RTE-9290]. A proposal's rate summary shows pool, base and calculated rate [@CL-RTE-9290], and the proposal also carries the claimed allocation bases by element of cost [@CL-RTE-9294], a schedule of claimed overhead by element of cost for each final pool [@CL-RTE-9292] and a schedule of claimed G&A [@CL-RTE-9291]. Intermediate pools, for example occupancy expenses, may accumulate functional costs before they are distributed to final pools [@CL-RTE-9293]. The schedules are walked through on [Incurred cost submission: a walkthrough of the schedules](../rate-lifecycle/rte-incurred-cost-submission-walkthrough.md).

**Wrap rates.** A wrap rate is an informal pricing shortcut that applies fringe, overhead and G&A rates in turn to a direct labor rate, not a rate agreed with the Government [@CL-RTE-9252]. The layers run in order, and the base chosen for each layer is a company accounting choice [@CL-RTE-9253; @CL-RTE-9254]. See [Wrap rate: how a fully burdened labor rate is built](rte-wrap-rate-build-up.md).

## Worked example

Synthetic example. The numbers are made up.

Over a twelve-month period an invented contractor has direct labor of 1,000,000 and direct materials and subcontracts of 480,000. A fringe pool of 300,000 over direct labor of 1,000,000 gives a 30 percent fringe rate, so labor cost is 1,300,000. An overhead pool of 520,000 over that labor cost gives 40 percent. Total cost input is 1,300,000 plus 520,000 plus 480,000, or 2,300,000, and a G&A pool of 276,000 over it gives 12 percent. Each rate is the pool divided by its own base, and each later base already carries the earlier layers.

## Never confuse

A pool is the numerator and the allocation base is the denominator [@CL-RTE-9290]. G&A is not overhead: G&A covers general management and administration of the business unit as a whole [@CL-RTE-0671], while overhead covers indirect costs identified with operational activities or the management of direct labor or direct material activities [@CL-RTE-0663; @CL-RTE-0664]. A wrap rate is a pricing build-up and not a rate agreed with the Government [@CL-RTE-9252]. Allocating a cost is not the same as the Government allowing it: unallowable items that belong in the base stay in the base and bear their pro rata share [@CL-RTE-0212; @CL-RTE-0020]; see [the unallowable costs hub](../../compliance/cas-allowability/cmp-cas-405-hub.md) on identifying such costs.

What to check first: that the direct-or-indirect treatment of each cost is the same for every final cost objective; that no element has been dropped from an accepted base; that each pool is homogeneous or its base is representative of the activity managed; and that the G&A base still fits the business after a change in work mix. Direct costs are accounted at actual cost except for the standard-cost and average-labor exceptions in 9904.418-50(a)(2) [@CL-RTE-9156; @CL-RTE-0032], and their variances, if material, are disposed of at least annually [@CL-RTE-0651; @CL-RTE-0652; @CL-RTE-0653]; see [Standard costs, average costs, pre-established labor rates and variances](../variance/rte-standard-average-cost-variances.md). How rates are then billed and settled is in [how final indirect rates are settled](../rate-lifecycle/rte-how-final-indirect-rates-are-settled.md).

## Company calibration

How the company defines and reconciles its indirect cost pools, allocation bases and service-center charges. [@Q-024]

## Sources

## Change note

- NEW_KNOWLEDGE, 2026-12-06: Overview article for the pools-and-bases topic, assembled from existing claims and linking the detailed pages in this area.
