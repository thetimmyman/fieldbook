//! Owner and assistant context-pack edits (`apply_edits`, `Edits`, `handoff-context` steps 3, 12).
//!
//! **Responsibility.** Applies pinned, removed, added, and suggested unit id lists on top of a
//! [`ContextPack`] against the current [`LabelledView`], preserving mandatory pins and their
//! required closure, keeping unavailable pins explicit (`stale = true, included = false`) so they
//! block send, trimming only optional dependency groups in reverse rank order, and rebuilding
//! exact text, labels, and [`RequestBudget`](super::context::RequestBudget).
//!
//! **Rules.** Pure: no I/O, no clock, no environment. A unit absent from `view` can never be
//! brought in by any edit.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::egress::LabelledView;
use crate::ids::{ClaimId, ConflictId};

use super::context::{Budget, ContextItem, Origin, Why};
use super::pack::{ContextPack, finalize_pack};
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

/// Included claim ids of `items`, in list order, excluding anything in `removed_set` and any unit
/// the current view no longer holds.
fn claim_ids(
    items: &[ContextItem],
    removed_set: &BTreeSet<String>,
    catalog: &ViewCatalog,
) -> Vec<String> {
    items
        .iter()
        .filter(|it| {
            it.included
                && !removed_set.contains(it.unit.as_str())
                && catalog
                    .units
                    .get(&it.unit)
                    .is_some_and(|u| u.kind == "claim")
        })
        .map(|it| it.unit.clone())
        .collect()
}

/// Applies `edits` to `pack` under `view` and `budget`, returning a rebuilt [`ContextPack`].
///
/// - `pinned` moves items first with `origin = Pinned`; an id absent from `view` stays listed as
///   `stale = true, included = false` and makes `request_budget.sendable = false` until removed.
/// - `added` and `suggested` append items with that origin and `why = Named`, pulling in conflict
///   rows and opponents as `Closure` items for any added/suggested claim; an id absent from `view`
///   is listed as `stale = true, included = false`.
/// - `removed` sets `included = false` while keeping the item listed.
/// - Mandatory content (rules, question, history, pins, and required pin closure) is never cut;
///   only optional dependency groups are trimmed in reverse rank order.
#[must_use]
pub fn apply_edits(
    view: &LabelledView,
    pack: &ContextPack,
    edits: &Edits,
    budget: impl Into<Budget>,
) -> ContextPack {
    let catalog = ViewCatalog::from_view(view);
    let budget = budget.into();
    let mut removed_set: BTreeSet<String> = edits.removed.iter().cloned().collect();

    // Index existing items from `pack` preserving their order.
    let mut existing: Vec<ContextItem> = pack.items().to_vec();
    // Re-validate availability against the current view and mark any unavailable item stale.
    for item in &mut existing {
        if !catalog.units.contains_key(&item.unit) {
            item.included = false;
            item.stale = true;
        }
    }

    // Track items that should start as included candidates before budget trimming.
    let mut items: Vec<ContextItem> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();

    // Helper: append conflict dependencies (conflict row + opposing claims) for a claim id.
    // Opponent styling is not recorded here: a claim is styled as the opponent of the
    // first-selected (earliest included) claim of its conflict, which the positional pass below
    // decides once the full item list is known.
    let push_conflict_deps = |claim_id: &str,
                              origin: Origin,
                              items: &mut Vec<ContextItem>,
                              seen: &mut BTreeSet<String>| {
        if let Some(entries) = catalog.claim_conflicts.get(claim_id) {
            for (xid, opponents) in entries {
                let xid_str = xid.as_str().to_owned();
                if catalog.units.contains_key(&xid_str) && seen.insert(xid_str.clone()) {
                    items.push(ContextItem {
                        unit: xid_str,
                        origin,
                        why: Why::Closure,
                        via: Some(claim_id.to_owned()),
                        included: true,
                        stale: false,
                    });
                }
                for opp in opponents {
                    let opp_str = opp.as_str().to_owned();
                    if catalog.units.contains_key(&opp_str) && seen.insert(opp_str.clone()) {
                        items.push(ContextItem {
                            unit: opp_str,
                            origin,
                            why: Why::Closure,
                            via: Some(claim_id.to_owned()),
                            included: true,
                            stale: false,
                        });
                    }
                }
            }
        }
    };

    // Helper: append full required closure for a pinned item (conflict deps + AD-18 closure).
    let push_pin_closure = |pin_id: &str,
                            items: &mut Vec<ContextItem>,
                            seen: &mut BTreeSet<String>| {
        push_conflict_deps(pin_id, Origin::Auto, items, seen);
        if let Some(unit) = catalog.units.get(pin_id) {
            for dep_id in &unit.closure {
                if !catalog.units.contains_key(dep_id) {
                    continue;
                }
                if seen.insert(dep_id.clone()) {
                    items.push(ContextItem {
                        unit: dep_id.clone(),
                        origin: Origin::Auto,
                        why: Why::Closure,
                        via: Some(pin_id.to_owned()),
                        included: true,
                        stale: false,
                    });
                }
                if catalog.units.get(dep_id).is_some_and(|u| u.kind == "claim") {
                    push_conflict_deps(dep_id, Origin::Auto, items, seen);
                    if let Some(claim_unit) = catalog.units.get(dep_id) {
                        for sub_dep in &claim_unit.closure {
                            if catalog.units.contains_key(sub_dep) && seen.insert(sub_dep.clone()) {
                                items.push(ContextItem {
                                    unit: sub_dep.clone(),
                                    origin: Origin::Auto,
                                    why: Why::Closure,
                                    via: Some(dep_id.clone()),
                                    included: true,
                                    stale: false,
                                });
                            }
                        }
                    }
                }
            }
        }
    };

    // 1. Pinned items first: explicit `edits.pinned` in order, then any previously-pinned items.
    let mut pin_ids: Vec<String> = Vec::new();
    for id in &edits.pinned {
        if !pin_ids.contains(id) {
            pin_ids.push(id.clone());
        }
    }
    for item in &existing {
        if item.origin == Origin::Pinned && !pin_ids.contains(&item.unit) {
            pin_ids.push(item.unit.clone());
        }
    }

    let existing_by_id: BTreeMap<String, &ContextItem> = existing
        .iter()
        .map(|item| (item.unit.clone(), item))
        .collect();

    // Every pin is listed as a pin before any pin's closure is walked, so a pin that another pin's
    // closure reaches first stays `Pinned` rather than becoming an `Auto` dependency.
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
    // A pin removed in this edit brings no closure: removing a pin must not introduce dependencies
    // that no remaining selection requires.
    for pin_id in &pin_ids {
        if catalog.units.contains_key(pin_id) && !removed_set.contains(pin_id.as_str()) {
            push_pin_closure(pin_id, &mut items, &mut seen);
        }
    }

    // 2. Remaining existing items in their original order.
    // Re-enable items that were only dropped for budget earlier so the new budget is evaluated fresh.
    let budget_dropped: BTreeSet<&str> = pack
        .left_out_budget()
        .iter()
        .map(|b| b.id.as_str())
        .collect();
    for item in &existing {
        if !seen.insert(item.unit.clone()) {
            continue;
        }
        let mut next = item.clone();
        if !next.included && !next.stale && budget_dropped.contains(next.unit.as_str()) {
            next.included = true;
        }
        items.push(next);
    }

    // 3. Added and suggested items.
    for (list, origin) in [
        (&edits.added, Origin::Added),
        (&edits.suggested, Origin::Suggested),
    ] {
        for id in list {
            let available = catalog.units.contains_key(id);
            if let Some(pos) = items.iter().position(|it| &it.unit == id) {
                if available {
                    items[pos].included = true;
                    if items[pos].origin != Origin::Pinned {
                        items[pos].origin = origin;
                    }
                    push_conflict_deps(id, origin, &mut items, &mut seen);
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
                push_conflict_deps(id, origin, &mut items, &mut seen);
            }
        }
    }

    // A conflict is sent whole or not at all. An explicit removal of a conflict row, or of a claim
    // that came in only as a conflict dependency, drops that row and the dependency claims it
    // brought in, so no partial group is sent. A selected claim keeps its place and is left
    // unstyled; the conflict dependencies a selected claim brings stay as before.
    let mut dropped_conflicts: BTreeSet<String> = BTreeSet::new();
    for item in &items {
        if !removed_set.contains(item.unit.as_str()) {
            continue;
        }
        if catalog.units.get(&item.unit).is_some_and(|u| u.kind == "conflict") {
            dropped_conflicts.insert(item.unit.clone());
        } else if item.origin == Origin::Auto
            && item.why == Why::Closure
            && let Some(entries) = catalog.claim_conflicts.get(&item.unit)
        {
            for (xid, _) in entries {
                dropped_conflicts.insert(xid.as_str().to_owned());
            }
        }
    }
    if !dropped_conflicts.is_empty() {
        let mut group_members: Vec<String> = Vec::new();
        for item in &items {
            let in_dropped_group = dropped_conflicts.contains(&item.unit)
                || catalog.claim_conflicts.get(&item.unit).is_some_and(|entries| {
                    entries
                        .iter()
                        .any(|(xid, _)| dropped_conflicts.contains(xid.as_str()))
                });
            if in_dropped_group && item.origin == Origin::Auto && item.why == Why::Closure {
                group_members.push(item.unit.clone());
            }
        }
        removed_set.extend(dropped_conflicts);
        removed_set.extend(group_members);
    }

    // Ensure any already-present conflict row/opponent for an included claim remains included
    // (unless explicitly removed). Inclusion is taken to a fixed point first: a claim restored
    // through another claim's conflict closure can bring further claims with it, and the
    // positional opponent map below must read the stabilized item set, or a restored opponent is
    // left unstyled and a later pass relabels it.
    loop {
        let included_claims: Vec<String> = claim_ids(&items, &removed_set, &catalog);
        let mut changed = false;
        for cid in &included_claims {
            let Some(entries) = catalog.claim_conflicts.get(cid) else {
                continue;
            };
            for (xid, opponents) in entries {
                for id in std::iter::once(xid.as_str()).chain(opponents.iter().map(ClaimId::as_str))
                {
                    if let Some(item) = items.iter_mut().find(|it| it.unit == id)
                        && !item.included
                        && !removed_set.contains(item.unit.as_str())
                    {
                        item.included = true;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    // Style conflict opponents once inclusion is stable. The anchor of a conflict is its earliest
    // included claim that was selected (by the question, the pack, a pin, or an owner edit) rather
    // than reached only as a conflict dependency; a conflict with no such claim is anchored at its
    // earliest included claim. Every other included claim of that conflict is styled as its
    // contradicted opponent. Styling follows selection rather than list position, so a rebuild
    // keeps the status each claim was rendered with, even when an opponent was promoted ahead of
    // the claim it opposes, and a claim that is re-added or restored does not relabel the claim it
    // was selected against.
    let included_claims: Vec<(String, bool)> = items
        .iter()
        .filter(|it| {
            it.included
                && !removed_set.contains(it.unit.as_str())
                && catalog
                    .units
                    .get(&it.unit)
                    .is_some_and(|u| u.kind == "claim")
        })
        .map(|it| {
            let selected = it.origin != Origin::Auto || it.why != Why::Closure;
            (it.unit.clone(), selected)
        })
        .collect();
    let mut anchor_of: BTreeMap<String, String> = BTreeMap::new();
    for selected_only in [true, false] {
        for (cid, selected) in &included_claims {
            if selected_only && !*selected {
                continue;
            }
            if let Some(entries) = catalog.claim_conflicts.get(cid) {
                for (xid, _) in entries {
                    anchor_of
                        .entry(xid.as_str().to_owned())
                        .or_insert_with(|| cid.clone());
                }
            }
        }
    }
    let mut conflict_opponents: BTreeMap<String, ConflictId> = BTreeMap::new();
    for (cid, _) in &included_claims {
        let Some(entries) = catalog.claim_conflicts.get(cid) else {
            continue;
        };
        for (xid, _) in entries {
            if anchor_of
                .get(xid.as_str())
                .is_some_and(|anchor| anchor != cid)
            {
                conflict_opponents
                    .entry(cid.clone())
                    .or_insert_with(|| xid.clone());
            }
        }
    }

    // 4. Apply `removed`: mark `included = false`, keep listed, and track explicitly excluded items
    // so they are never listed under `Left out (budget)`.
    let mut non_budget_excluded: BTreeSet<String> = BTreeSet::new();
    for item in &mut items {
        if removed_set.contains(item.unit.as_str()) {
            item.included = false;
            // A removed unavailable pin stops being a pin, so a later rebuild cannot revive it as a
            // send blocker.
            if item.origin == Origin::Pinned && !catalog.units.contains_key(&item.unit) {
                item.origin = Origin::Auto;
            }
            non_budget_excluded.insert(item.unit.clone());
        } else if !item.included {
            non_budget_excluded.insert(item.unit.clone());
        }
    }

    // Determine mandatory items: every non-removed Pinned item and its required closure/conflicts.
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
        mandatory.insert(pin_id.clone());
        // Required closure & conflict deps of this pin.
        let mut stack = vec![pin_id.clone()];
        while let Some(cur) = stack.pop() {
            if let Some(unit) = catalog.units.get(&cur) {
                for dep in unit.conflicts.iter().chain(unit.closure.iter()) {
                    if !removed_set.contains(dep.as_str())
                        && catalog.units.contains_key(dep)
                        && mandatory.insert(dep.clone())
                    {
                        // Follow one more hop for claims (their source, terms, conflicts).
                        if catalog.units.get(dep).is_some_and(|u| u.kind == "claim") {
                            stack.push(dep.clone());
                        }
                    }
                }
            }
        }
    }

    // Ensure every mandatory item present in `items` is marked included before budget evaluation.
    for item in &mut items {
        if mandatory.contains(&item.unit) {
            item.included = true;
            non_budget_excluded.remove(&item.unit);
        }
    }

    finalize_pack(
        view,
        &catalog,
        pack.question().to_owned(),
        pack.scope().clone(),
        pack.question_labels_ref().cloned(),
        pack.dest_ref(),
        pack.policy_ref(),
        items,
        &mandatory,
        &non_budget_excluded,
        &conflict_opponents,
        budget,
        has_unavailable_pin,
    )
}
