//! Owner and assistant context-pack edits (`apply_edits`, `apply_edits_for`, `Edits`, `handoff-context` steps 3, 12).
//!
//! **Responsibility.** Applies pinned, removed, added, and suggested unit id lists on top of a
//! [`ContextPack`] against the current [`LabelledView`], preserving mandatory pins and their
//! required closure, keeping unavailable pins explicit (`stale = true, included = false`) so they
//! block send until removed, enforcing HG-02 conflict-group integrity across explicit removals,
//! preserving conflict anchors across rebuilds, recomputing policy omission notices and handling
//! banners from the current destination and policy, trimming only optional dependency groups in
//! reverse rank order, and rebuilding exact text, labels, and
//! [`RequestBudget`](super::context::RequestBudget).
//!
//! **Rules.** Pure: no I/O, no clock, no environment. A unit absent from `view` can never be
//! brought in by any edit.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::egress::{Dest, LabelledView};
use crate::ids::{ClaimId, ConflictId};
use crate::labels::LabelId;
use crate::policy::EffectivePolicy;

use super::context::{Budget, ContextItem, Origin, Why};
use super::pack::{ContextPack, collect_banners, finalize_pack};
use super::view::ViewCatalog;

/// Caller-supplied edits applied on top of a [`ContextPack`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edits {
    /// Unit ids to pin at the front (`origin = Pinned`, mandatory).
    #[serde(default)]
    pub pinned: Vec<String>,
    /// Unit ids to exclude (`included = false`, kept listed).
    #[serde(default)]
    pub removed: Vec<String>,
    /// Unit ids added by the owner (`origin = Added`, `why = Named`).
    #[serde(default)]
    pub added: Vec<String>,
    /// Unit ids suggested by a model or helper (`origin = Suggested`, `why = Named`).
    #[serde(default)]
    pub suggested: Vec<String>,
}

/// Applies `edits` to `pack` under `view` and `budget`, returning a rebuilt [`ContextPack`].
///
/// Recomputes the policy omission notice from `view` for `pack`'s destination while preserving
/// existing handling banners. Use [`apply_edits_for`] when retargeting to another destination or
/// rebuilding under a changed [`EffectivePolicy`].
///
/// - `pinned` moves items first with `origin = Pinned`; an id absent from `view` stays listed as
///   `stale = true, included = false` and makes `request_budget.sendable = false` until removed.
/// - `added` and `suggested` append items with that origin and `why = Named`, pulling in conflict
///   rows and opponents as `Closure` items for any added/suggested claim; an id absent from `view`
///   is listed as `stale = true, included = false`.
/// - `removed` sets `included = false` while keeping the item listed; removing a pin clears its
///   pinned state across subsequent rebuilds without introducing unneeded closure, and removing
///   any member of a conflict group never leaves a partial conflict group sendable (HG-02).
/// - Mandatory content (rules, question, history, pins, and required pin closure) is never cut;
///   only optional dependency groups are trimmed in reverse rank order.
#[must_use]
pub fn apply_edits(
    view: &LabelledView,
    pack: &ContextPack,
    edits: &Edits,
    budget: impl Into<Budget>,
) -> ContextPack {
    apply_edits_inner(
        view,
        pack.dest(),
        pack.banners_ref().clone(),
        pack,
        edits,
        budget.into(),
    )
}

/// Applies `edits` to `pack` under the current `view`, `dest`, `policy`, and `budget`,
/// recomputing both the destination-specific policy omission notice and handling banners from
/// `view`, `dest`, and `policy`.
#[must_use]
pub fn apply_edits_for(
    view: &LabelledView,
    dest: &Dest,
    policy: Option<&EffectivePolicy>,
    pack: &ContextPack,
    edits: &Edits,
    budget: impl Into<Budget>,
) -> ContextPack {
    apply_edits_inner(
        view,
        dest,
        collect_banners(policy),
        pack,
        edits,
        budget.into(),
    )
}

/// Demotes a removed pin's origin so subsequent rebuilds keep it unpinned until re-added.
const fn demoted_pin_origin(why: Why) -> Origin {
    match why {
        Why::Named => Origin::Added,
        Why::Hit | Why::Closure | Why::Scope => Origin::Auto,
    }
}

/// Returns `true` when `item`'s `via` ancestry traces through `Auto`/`Closure` edges to a unit in
/// `removed_pins`.
fn closure_traces_to_removed_pin(
    start_unit: &str,
    items_by_id: &BTreeMap<&str, &ContextItem>,
    removed_pins: &BTreeSet<String>,
) -> bool {
    let mut visited: BTreeSet<&str> = BTreeSet::new();
    let mut cur = start_unit;
    while visited.insert(cur) {
        let Some(item) = items_by_id.get(cur) else {
            return false;
        };
        if item.origin != Origin::Auto || item.why != Why::Closure {
            return false;
        }
        let Some(via) = item.via.as_deref() else {
            return false;
        };
        if removed_pins.contains(via) {
            return true;
        }
        cur = via;
    }
    false
}

/// Prunes included `Auto`/`Closure` items that were introduced solely by a removed pin and are
/// not required by any remaining included selection.
fn prune_orphaned_pin_closure(
    items: &mut [ContextItem],
    removed_pins: &BTreeSet<String>,
    catalog: &ViewCatalog,
) {
    if removed_pins.is_empty() {
        return;
    }

    let traced_to_removed: BTreeSet<String> = {
        let items_by_id: BTreeMap<&str, &ContextItem> =
            items.iter().map(|it| (it.unit.as_str(), it)).collect();
        items
            .iter()
            .filter(|it| {
                it.included && closure_traces_to_removed_pin(&it.unit, &items_by_id, removed_pins)
            })
            .map(|it| it.unit.clone())
            .collect()
    };

    if traced_to_removed.is_empty() {
        return;
    }

    let currently_included: BTreeSet<String> = items
        .iter()
        .filter(|it| it.included)
        .map(|it| it.unit.clone())
        .collect();

    // Mark every unit still required by any remaining root (an included item not descended from a
    // removed pin), following closure and conflict edges inside the currently included set.
    let mut reachable: BTreeSet<String> = BTreeSet::new();
    let mut stack: Vec<String> = Vec::new();
    for item in items.iter() {
        if item.included
            && !traced_to_removed.contains(&item.unit)
            && reachable.insert(item.unit.clone())
        {
            stack.push(item.unit.clone());
        }
    }
    while let Some(cur) = stack.pop() {
        let Some(unit) = catalog.units.get(&cur) else {
            continue;
        };
        for dep in unit.conflicts.iter().chain(unit.closure.iter()) {
            if currently_included.contains(dep) && reachable.insert(dep.clone()) {
                stack.push(dep.clone());
            }
        }
    }

    for item in items.iter_mut() {
        if item.included
            && traced_to_removed.contains(&item.unit)
            && !reachable.contains(&item.unit)
        {
            item.included = false;
        }
    }
}

/// Builds connected eligible conflict components (claims + conflict rows present in `catalog`)
/// and drops any optional conflict group that is missing an eligible member (HG-02).
fn enforce_conflict_groups(
    items: &mut [ContextItem],
    catalog: &ViewCatalog,
    mandatory: &BTreeSet<String>,
) {
    let mut adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (cid, entries) in &catalog.claim_conflicts {
        if !catalog.units.contains_key(cid) {
            continue;
        }
        for (xid, opponents) in entries {
            let xid_str = xid.as_str().to_owned();
            if !catalog.units.contains_key(&xid_str) {
                continue;
            }
            adj.entry(cid.clone()).or_default().insert(xid_str.clone());
            adj.entry(xid_str.clone()).or_default().insert(cid.clone());
            for opp in opponents {
                let opp_str = opp.as_str().to_owned();
                if !catalog.units.contains_key(&opp_str) {
                    continue;
                }
                adj.entry(cid.clone()).or_default().insert(opp_str.clone());
                adj.entry(opp_str.clone()).or_default().insert(cid.clone());
                adj.entry(xid_str.clone())
                    .or_default()
                    .insert(opp_str.clone());
                adj.entry(opp_str).or_default().insert(xid_str.clone());
            }
        }
    }

    if adj.is_empty() {
        return;
    }

    let included_set: BTreeSet<String> = items
        .iter()
        .filter(|it| it.included)
        .map(|it| it.unit.clone())
        .collect();

    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut to_drop: BTreeSet<String> = BTreeSet::new();

    for node in adj.keys() {
        if !visited.insert(node.clone()) {
            continue;
        }
        let mut comp: BTreeSet<String> = BTreeSet::new();
        let mut stack = vec![node.clone()];
        while let Some(cur) = stack.pop() {
            comp.insert(cur.clone());
            if let Some(neighbors) = adj.get(&cur) {
                for next in neighbors {
                    if visited.insert(next.clone()) {
                        stack.push(next.clone());
                    }
                }
            }
        }
        if comp.len() < 2 {
            continue;
        }
        let has_any_included = comp.iter().any(|id| included_set.contains(id));
        if !has_any_included {
            continue;
        }
        let all_included = comp.iter().all(|id| included_set.contains(id));
        if !all_included {
            let has_mandatory = comp.iter().any(|id| mandatory.contains(id));
            if !has_mandatory {
                to_drop.extend(comp);
            }
        }
    }

    if !to_drop.is_empty() {
        for item in items.iter_mut() {
            if to_drop.contains(&item.unit) {
                item.included = false;
            }
        }
    }
}

/// Computes conflict anchors and opponent styling for every included conflict in `items` order.
///
/// Priority for choosing a conflict's anchor among its included participating claims:
/// 1. Earliest included `Origin::Pinned` claim (pinning an opponent moves the anchor to it).
/// 2. Preserved anchor from `prev_anchors` if still included in that conflict (preserves statuses
///    across no-op rebuilds and non-pinning edits even when a promoted opponent precedes the
///    selected claim).
/// 3. Earliest included non-`Closure` claim (`Hit`, `Named`, or `Scope`).
/// 4. Earliest included claim in `items` order.
fn compute_conflict_styling(
    items: &[ContextItem],
    catalog: &ViewCatalog,
    prev_anchors: &BTreeMap<ConflictId, String>,
) -> (BTreeMap<ConflictId, String>, BTreeMap<String, ConflictId>) {
    let mut conflict_claims: BTreeMap<ConflictId, Vec<usize>> = BTreeMap::new();
    for (idx, item) in items.iter().enumerate() {
        if !item.included {
            continue;
        }
        if !catalog
            .units
            .get(&item.unit)
            .is_some_and(|u| u.kind == "claim")
        {
            continue;
        }
        if let Some(entries) = catalog.claim_conflicts.get(&item.unit) {
            for (xid, _) in entries {
                let list = conflict_claims.entry(xid.clone()).or_default();
                if !list.contains(&idx) {
                    list.push(idx);
                }
            }
        }
    }

    let mut next_anchors = prev_anchors.clone();
    let mut conflict_opponents: BTreeMap<String, ConflictId> = BTreeMap::new();

    for item in items {
        if !item.included {
            continue;
        }
        if !catalog
            .units
            .get(&item.unit)
            .is_some_and(|u| u.kind == "conflict")
        {
            continue;
        }
        let Ok(xid) = ConflictId::parse(&item.unit) else {
            continue;
        };
        let Some(indices) = conflict_claims.get(&xid) else {
            continue;
        };
        if indices.len() < 2 {
            continue;
        }

        let anchor_idx = indices
            .iter()
            .copied()
            .find(|&idx| items[idx].origin == Origin::Pinned)
            .or_else(|| {
                prev_anchors.get(&xid).and_then(|prev_anchor| {
                    indices
                        .iter()
                        .copied()
                        .find(|&idx| items[idx].unit == *prev_anchor)
                })
            })
            .or_else(|| {
                indices
                    .iter()
                    .copied()
                    .find(|&idx| items[idx].why != Why::Closure)
            })
            .unwrap_or(indices[0]);

        let anchor_id = items[anchor_idx].unit.clone();
        next_anchors.insert(xid.clone(), anchor_id);

        for &idx in indices {
            if idx != anchor_idx {
                conflict_opponents
                    .entry(items[idx].unit.clone())
                    .or_insert_with(|| xid.clone());
            }
        }
    }

    (next_anchors, conflict_opponents)
}

fn apply_edits_inner(
    view: &LabelledView,
    dest: &Dest,
    banners: BTreeMap<LabelId, String>,
    pack: &ContextPack,
    edits: &Edits,
    budget: Budget,
) -> ContextPack {
    let catalog = ViewCatalog::from_view(view);
    let left_out_line = view.left_out_line(dest);
    let removed_set: BTreeSet<&str> = edits.removed.iter().map(String::as_str).collect();

    // Index existing items from `pack` preserving their order.
    let mut existing: Vec<ContextItem> = pack.items().to_vec();
    let budget_dropped: BTreeSet<&str> = pack
        .left_out_budget()
        .iter()
        .map(|b| b.id.as_str())
        .collect();

    // Track items that were explicitly excluded prior to this rebuild (not budget-dropped).
    let prior_explicit_excluded: BTreeSet<String> = existing
        .iter()
        .filter(|it| !it.included && !it.stale && !budget_dropped.contains(it.unit.as_str()))
        .map(|it| it.unit.clone())
        .collect();

    // Track previously-pinned items that are being removed in this edit so their orphaned closure
    // can be pruned cleanly.
    let removed_pins: BTreeSet<String> = existing
        .iter()
        .filter(|it| it.origin == Origin::Pinned && removed_set.contains(it.unit.as_str()))
        .map(|it| it.unit.clone())
        .collect();

    // Re-validate availability against the current view and mark any unavailable item stale.
    for item in &mut existing {
        if !catalog.units.contains_key(&item.unit) {
            item.included = false;
            item.stale = true;
        }
    }

    let mut items: Vec<ContextItem> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();

    let explicitly_restored: BTreeSet<String> = edits
        .pinned
        .iter()
        .chain(edits.added.iter())
        .chain(edits.suggested.iter())
        .filter(|id| !removed_set.contains(id.as_str()))
        .cloned()
        .collect();

    // Helper: append conflict dependencies (conflict row + opposing claims, transitively) for a
    // claim id. When `respect_prior_exclusions` is true (retained pin on a later rebuild), an item
    // explicitly excluded in an earlier edit stays excluded unless explicitly restored.
    let push_conflict_deps = |claim_id: &str,
                              origin: Origin,
                              respect_prior_exclusions: bool,
                              items: &mut Vec<ContextItem>,
                              seen: &mut BTreeSet<String>| {
        let mut pending = vec![claim_id.to_owned()];
        while let Some(current) = pending.pop() {
            if let Some(entries) = catalog.claim_conflicts.get(&current) {
                for (xid, opponents) in entries {
                    let xid_str = xid.as_str().to_owned();
                    if catalog.units.contains_key(&xid_str) && seen.insert(xid_str.clone()) {
                        let keep_excluded = respect_prior_exclusions
                            && prior_explicit_excluded.contains(&xid_str)
                            && !explicitly_restored.contains(&xid_str);
                        items.push(ContextItem {
                            unit: xid_str,
                            origin,
                            why: Why::Closure,
                            via: Some(current.clone()),
                            included: !keep_excluded,
                            stale: false,
                        });
                    }
                    for opp in opponents {
                        let opp_str = opp.as_str().to_owned();
                        if catalog.units.contains_key(&opp_str) && seen.insert(opp_str.clone()) {
                            let keep_excluded = respect_prior_exclusions
                                && prior_explicit_excluded.contains(&opp_str)
                                && !explicitly_restored.contains(&opp_str);
                            items.push(ContextItem {
                                unit: opp_str.clone(),
                                origin,
                                why: Why::Closure,
                                via: Some(current.clone()),
                                included: !keep_excluded,
                                stale: false,
                            });
                            if catalog
                                .units
                                .get(&opp_str)
                                .is_some_and(|u| u.kind == "claim")
                            {
                                pending.push(opp_str);
                            }
                        }
                    }
                }
            }
        }
    };

    // Helper: append full required closure for an active pinned item (conflict deps + AD-18 closure).
    let push_pin_closure = |pin_id: &str,
                            respect_prior_exclusions: bool,
                            items: &mut Vec<ContextItem>,
                            seen: &mut BTreeSet<String>| {
        push_conflict_deps(pin_id, Origin::Auto, respect_prior_exclusions, items, seen);
        if let Some(unit) = catalog.units.get(pin_id) {
            for dep_id in &unit.closure {
                if !catalog.units.contains_key(dep_id) {
                    continue;
                }
                if seen.insert(dep_id.clone()) {
                    let keep_excluded = respect_prior_exclusions
                        && prior_explicit_excluded.contains(dep_id)
                        && !explicitly_restored.contains(dep_id);
                    items.push(ContextItem {
                        unit: dep_id.clone(),
                        origin: Origin::Auto,
                        why: Why::Closure,
                        via: Some(pin_id.to_owned()),
                        included: !keep_excluded,
                        stale: false,
                    });
                }
                if catalog.units.get(dep_id).is_some_and(|u| u.kind == "claim") {
                    push_conflict_deps(dep_id, Origin::Auto, respect_prior_exclusions, items, seen);
                    if let Some(claim_unit) = catalog.units.get(dep_id) {
                        for sub_dep in &claim_unit.closure {
                            if catalog.units.contains_key(sub_dep) && seen.insert(sub_dep.clone()) {
                                let keep_excluded = respect_prior_exclusions
                                    && prior_explicit_excluded.contains(sub_dep)
                                    && !explicitly_restored.contains(sub_dep);
                                items.push(ContextItem {
                                    unit: sub_dep.clone(),
                                    origin: Origin::Auto,
                                    why: Why::Closure,
                                    via: Some(dep_id.clone()),
                                    included: !keep_excluded,
                                    stale: false,
                                });
                            }
                        }
                    }
                }
            }
        }
    };

    // 1. Pinned items first: apply `removed_set` before collecting pins so a removed pin neither
    // retains `Origin::Pinned` nor expands orphaned dependencies. Resolve every active pin before
    // expanding closure so one pin's closure cannot demote another explicit pin into `Auto`.
    let explicit_pin_set: BTreeSet<&str> = edits
        .pinned
        .iter()
        .map(String::as_str)
        .filter(|id| !removed_set.contains(id))
        .collect();

    let mut pin_ids: Vec<String> = Vec::new();
    for id in &edits.pinned {
        if !removed_set.contains(id.as_str()) && !pin_ids.contains(id) {
            pin_ids.push(id.clone());
        }
    }
    for item in &existing {
        if item.origin == Origin::Pinned
            && !removed_set.contains(item.unit.as_str())
            && !pin_ids.contains(&item.unit)
        {
            pin_ids.push(item.unit.clone());
        }
    }

    let existing_by_id: BTreeMap<String, &ContextItem> = existing
        .iter()
        .map(|item| (item.unit.clone(), item))
        .collect();

    for pin_id in &pin_ids {
        if !seen.insert(pin_id.clone()) {
            continue;
        }
        let available = catalog.units.contains_key(pin_id);
        let prev = existing_by_id.get(pin_id).copied();
        let why = prev.map_or(Why::Named, |p| p.why);
        let via = prev.and_then(|p| p.via.clone());
        let stale = !available || prev.is_some_and(|p| p.stale);
        items.push(ContextItem {
            unit: pin_id.clone(),
            origin: Origin::Pinned,
            why,
            via,
            included: available,
            stale,
        });
    }
    for pin_id in &pin_ids {
        if catalog.units.contains_key(pin_id) {
            let respect_prior_exclusions = !explicit_pin_set.contains(pin_id.as_str());
            push_pin_closure(pin_id, respect_prior_exclusions, &mut items, &mut seen);
        }
    }

    // 2. Remaining existing items in their original order.
    // Re-enable items that were only dropped for budget earlier so the new budget is evaluated fresh.
    // Demote any removed pin so subsequent rebuilds keep it removed and do not disable send again.
    for item in &existing {
        if !seen.insert(item.unit.clone()) {
            // A pin's closure may have reached an item the owner selected independently. Keep
            // that explicit selection's provenance so removing the pin cannot orphan it.
            let independent = matches!(item.origin, Origin::Added | Origin::Suggested);
            if independent
                && !removed_set.contains(item.unit.as_str())
                && let Some(reached) = items.iter_mut().find(|it| it.unit == item.unit)
                && reached.origin == Origin::Auto
                && reached.why == Why::Closure
            {
                reached.origin = item.origin;
                reached.why = item.why;
                reached.via.clone_from(&item.via);
            }
            continue;
        }
        let mut next = item.clone();
        if removed_set.contains(next.unit.as_str()) {
            next.included = false;
            if next.origin == Origin::Pinned {
                next.origin = demoted_pin_origin(next.why);
            }
        } else if !next.included && !next.stale && budget_dropped.contains(next.unit.as_str()) {
            next.included = true;
        }
        items.push(next);
    }

    // Keep any brand-new id that appeared in both `edits.pinned` and `edits.removed` listed as
    // removed without pinning it or expanding its closure.
    for id in &edits.pinned {
        if removed_set.contains(id.as_str()) && seen.insert(id.clone()) {
            let available = catalog.units.contains_key(id);
            items.push(ContextItem {
                unit: id.clone(),
                origin: Origin::Added,
                why: Why::Named,
                via: None,
                included: false,
                stale: !available,
            });
        }
    }

    // 3. Added and suggested items.
    for (list, origin) in [
        (&edits.added, Origin::Added),
        (&edits.suggested, Origin::Suggested),
    ] {
        for id in list {
            let available = catalog.units.contains_key(id);
            if removed_set.contains(id.as_str()) {
                if let Some(pos) = items.iter().position(|it| &it.unit == id) {
                    items[pos].included = false;
                    if items[pos].origin == Origin::Pinned {
                        items[pos].origin = demoted_pin_origin(items[pos].why);
                    }
                } else if seen.insert(id.clone()) {
                    items.push(ContextItem {
                        unit: id.clone(),
                        origin,
                        why: Why::Named,
                        via: None,
                        included: false,
                        stale: !available,
                    });
                }
                continue;
            }
            if let Some(pos) = items.iter().position(|it| &it.unit == id) {
                if available {
                    let was_excluded = !items[pos].included;
                    items[pos].included = true;
                    if items[pos].origin != Origin::Pinned {
                        items[pos].origin = origin;
                    }
                    if was_excluded {
                        items[pos].why = Why::Named;
                        items[pos].via = None;
                    }
                    push_conflict_deps(id, origin, false, &mut items, &mut seen);
                }
                continue;
            }
            if !seen.insert(id.clone()) {
                continue;
            }
            items.push(ContextItem {
                unit: id.clone(),
                origin,
                why: Why::Named,
                via: None,
                included: available,
                stale: !available,
            });
            if available {
                push_conflict_deps(id, origin, false, &mut items, &mut seen);
            }
        }
    }

    // 4. Apply explicit removals (`removed_set`) and prune orphaned closure of removed pins.
    for item in &mut items {
        if removed_set.contains(item.unit.as_str()) {
            item.included = false;
            if item.origin == Origin::Pinned {
                item.origin = demoted_pin_origin(item.why);
            }
        }
    }
    prune_orphaned_pin_closure(&mut items, &removed_pins, &catalog);

    // Determine mandatory items: every active non-removed Pinned item and its required closure.
    let mut mandatory: BTreeSet<String> = BTreeSet::new();
    let mut has_unavailable_pin = false;
    let active_pins: Vec<String> = items
        .iter()
        .filter(|it| it.origin == Origin::Pinned && !removed_set.contains(it.unit.as_str()))
        .map(|it| it.unit.clone())
        .collect();

    for pin_id in &active_pins {
        if !catalog.units.contains_key(pin_id) {
            has_unavailable_pin = true;
            continue;
        }
        let fresh_pin = explicit_pin_set.contains(pin_id.as_str());
        mandatory.insert(pin_id.clone());
        let mut stack = vec![pin_id.clone()];
        while let Some(cur) = stack.pop() {
            if let Some(unit) = catalog.units.get(&cur) {
                for dep in unit.conflicts.iter().chain(unit.closure.iter()) {
                    let blocked_by_removal = removed_set.contains(dep.as_str())
                        || (!fresh_pin
                            && prior_explicit_excluded.contains(dep)
                            && !explicitly_restored.contains(dep));
                    if !blocked_by_removal
                        && catalog.units.contains_key(dep)
                        && mandatory.insert(dep.clone())
                        && catalog.units.get(dep).is_some_and(|u| u.kind == "claim")
                    {
                        stack.push(dep.clone());
                    }
                }
            }
        }
    }

    for item in &mut items {
        if mandatory.contains(&item.unit) {
            item.included = true;
        }
    }

    // Ensure conflict rows and opposing claims for explicitly added/pinned/suggested claims are
    // included (to a fixed point) without overriding an explicit removal in `removed_set`.
    let mut restored_claims: BTreeSet<String> = explicitly_restored
        .iter()
        .filter(|id| catalog.units.get(*id).is_some_and(|u| u.kind == "claim"))
        .cloned()
        .collect();
    // An explicitly selected conflict row brings the claims it names, so the row is never
    // dropped as an incomplete group.
    let restored_rows: BTreeSet<String> = items
        .iter()
        .filter(|it| it.included && explicitly_restored.contains(&it.unit))
        .filter(|it| {
            catalog
                .units
                .get(&it.unit)
                .is_some_and(|u| u.kind != "claim")
        })
        .map(|it| it.unit.clone())
        .collect();
    let row_claims: Vec<(String, String)> = catalog
        .claim_conflicts
        .iter()
        .filter(|(cid, _)| !removed_set.contains(cid.as_str()))
        .filter_map(|(cid, entries)| {
            entries
                .iter()
                .find(|(xid, _)| restored_rows.contains(xid.as_str()))
                .map(|(xid, _)| (cid.clone(), xid.as_str().to_owned()))
        })
        .collect();
    for (cid, row) in row_claims {
        if !catalog.units.contains_key(&cid) {
            continue;
        }
        if let Some(item) = items.iter_mut().find(|it| it.unit == cid) {
            item.included = true;
        } else if seen.insert(cid.clone()) {
            items.push(ContextItem {
                unit: cid.clone(),
                origin: Origin::Auto,
                why: Why::Closure,
                via: Some(row),
                included: true,
                stale: false,
            });
        }
        restored_claims.insert(cid);
    }
    loop {
        let active_restored: Vec<String> = items
            .iter()
            .filter(|it| {
                it.included
                    && restored_claims.contains(&it.unit)
                    && catalog
                        .units
                        .get(&it.unit)
                        .is_some_and(|u| u.kind == "claim")
            })
            .map(|it| it.unit.clone())
            .collect();
        let mut changed = false;
        for cid in &active_restored {
            let Some(entries) = catalog.claim_conflicts.get(cid) else {
                continue;
            };
            for (xid, opponents) in entries {
                for id in std::iter::once(xid.as_str()).chain(opponents.iter().map(ClaimId::as_str))
                {
                    if removed_set.contains(id) || !catalog.units.contains_key(id) {
                        continue;
                    }
                    if let Some(item) = items.iter_mut().find(|it| it.unit == id) {
                        if !item.included {
                            item.included = true;
                            changed = true;
                            if catalog.units.get(id).is_some_and(|u| u.kind == "claim") {
                                restored_claims.insert(id.to_owned());
                            }
                        }
                    } else if seen.insert(id.to_owned()) {
                        items.push(ContextItem {
                            unit: id.to_owned(),
                            origin: Origin::Auto,
                            why: Why::Closure,
                            via: Some(cid.clone()),
                            included: true,
                            stale: false,
                        });
                        changed = true;
                        if catalog.units.get(id).is_some_and(|u| u.kind == "claim") {
                            restored_claims.insert(id.to_owned());
                        }
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    // 5. Apply HG-02 to conflict groups during edits: an optional group missing any eligible
    // conflict row or opposing claim is dropped whole rather than sent partial; a pinned claim
    // whose conflict member was explicitly removed stays unsendable via `finalize_pack`.
    enforce_conflict_groups(&mut items, &catalog, &mandatory);

    // Every item still excluded before budget evaluation is a non-budget exclusion so it never
    // appears under `Left out (budget)`.
    let non_budget_excluded: BTreeSet<String> = items
        .iter()
        .filter(|it| !it.included)
        .map(|it| it.unit.clone())
        .collect();

    // 6. Compute conflict anchors and opponent styling once inclusion is final.
    let (conflict_anchors, conflict_opponents) =
        compute_conflict_styling(&items, &catalog, pack.conflict_anchors_ref());

    finalize_pack(
        view,
        &catalog,
        dest.clone(),
        pack.question().to_owned(),
        pack.scope().clone(),
        pack.question_labels_ref().cloned(),
        banners,
        left_out_line,
        items,
        &mandatory,
        &non_budget_excluded,
        &conflict_opponents,
        conflict_anchors,
        budget,
        has_unavailable_pin,
    )
}
