//! The quote-found fact: whether the build found a claim's quote in the stored text of the place
//! the claim cites (`docs/design/HANDOFF.md` section 7, revision 28).
//!
//! **Rules.** Pure: no I/O, no clock. The match is the one `FB0308` makes
//! ([`crate::check::quotes::match_claim`]), and [`QuoteFound::NotFound`] is returned exactly
//! where that check raises `FB0308`. The fact is an observation of the build: it never changes a
//! claim's `verification`, and nothing that counts supported claims may read it.

use crate::check::Tree;
use crate::check::quotes::{read_extraction, read_pages};
use crate::extraction::ExtractionToml;
use crate::ids::VersionId;
use crate::quote;
use crate::schema::claims::ClaimRow;
use crate::schema::locator::LocatorKind;

/// Whether the build found a claim's quote in the stored text of the cited place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuoteFound {
    /// The quote is in the stored text of the cited place.
    Found,
    /// The text of the cited place is held and the quote is not in it.
    NotFound,
    /// The text of the cited place is not held, so the quote could not be looked for.
    NotChecked,
}

impl QuoteFound {
    /// The words a page shows for the fact.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Found => "Quote found",
            Self::NotFound => "Quote not found",
            Self::NotChecked => "Quote not checked",
        }
    }
}

/// Looks for the quote of `claim` in the stored text of its cited place. `None` when the claim
/// has no quote. Every case in which the text of the place is not held (no source version, no
/// fine locator, no extraction, a locator the extraction does not resolve, a missing page file,
/// or a place made only of thin pages) is [`QuoteFound::NotChecked`].
#[must_use]
pub fn of(tree: &Tree, claim: &ClaimRow) -> Option<QuoteFound> {
    let quote_str = claim
        .quote
        .as_deref()
        .filter(|q| !quote::normalise(q).is_empty())?;
    Some(look_for(tree, claim, quote_str, None, None).unwrap_or(QuoteFound::NotChecked))
}

/// [`of`] with the extraction record of the claim's source version already read (`None` when
/// that version has none), for a caller that states the fact for many claims of one version.
#[must_use]
pub fn of_with(
    tree: &Tree,
    claim: &ClaimRow,
    extraction: Option<&ExtractionToml>,
) -> Option<QuoteFound> {
    let quote_str = claim
        .quote
        .as_deref()
        .filter(|q| !quote::normalise(q).is_empty())?;
    Some(look_for(tree, claim, quote_str, Some(extraction), None).unwrap_or(QuoteFound::NotChecked))
}

/// [`of_with`] backed by a shared [`quote::PageCache`] so repeated claims against the same
/// extracted pages normalise each page once.
#[must_use]
pub fn of_with_cache(
    tree: &Tree,
    claim: &ClaimRow,
    extraction: Option<&ExtractionToml>,
    cache: &mut quote::PageCache,
) -> Option<QuoteFound> {
    let quote_str = claim
        .quote
        .as_deref()
        .filter(|q| !quote::normalise(q).is_empty())?;
    Some(
        look_for(tree, claim, quote_str, Some(extraction), Some(cache))
            .unwrap_or(QuoteFound::NotChecked),
    )
}

fn look_for(
    tree: &Tree,
    claim: &ClaimRow,
    quote_str: &str,
    known: Option<Option<&ExtractionToml>>,
    cache: Option<&mut quote::PageCache>,
) -> Option<QuoteFound> {
    let sid = claim.source_id.as_ref()?;
    let ver = claim.version?;
    let locator = claim.locator.as_deref().filter(|s| !s.is_empty())?;
    if matches!(
        claim.locator_kind,
        Some(LocatorKind::NoFineLocator | LocatorKind::RecordField)
    ) {
        return None;
    }
    let vid = VersionId::parse(&format!("{sid}-v{ver}")).ok()?;
    let read;
    let extraction = match known {
        Some(given) => given?,
        None => {
            read = read_extraction(tree, &vid)?;
            &read
        }
    };
    let range = quote::locator_resolves(extraction, locator).ok()??;
    let pages = read_pages(tree, &vid, range.clone())?;
    let matched = match cache {
        Some(page_cache) => page_cache.find_cached(&vid, quote_str, &pages, range.clone()),
        None => quote::find(quote_str, &pages, range.clone()),
    };
    if matched.is_some() {
        return Some(QuoteFound::Found);
    }
    if range.clone().all(|p| extraction.thin_pages.contains(&p)) {
        return None;
    }
    Some(QuoteFound::NotFound)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::extraction::{Extraction, LocatorPages, PageText, build_record, page_file_name};
    use crate::ids::{AreaCode, ClaimId, SourceId};
    use crate::schema::vocab::{
        Adoption, Applicability, ClaimKind, DataOrigin, DraftedBy, Verification, Volatility,
    };

    const HELD: &str = "Synthetic compliance reviews occur every 30 days, and the reviewer \
        records each one in the synthetic register before the month closes.";

    fn tree_with(text: &str) -> Tree {
        let extraction = Extraction {
            method: "plain",
            pages: vec![PageText {
                number: 1,
                text: text.to_owned(),
            }],
            table: None,
        };
        let mut locators = BTreeMap::new();
        locators.insert("1".to_owned(), LocatorPages { first: 1, last: 1 });
        let record = build_record(&extraction, "plain", "1", &"0".repeat(64), &locators);
        let mut tree = Tree::new();
        tree.insert_bytes(
            "corpus/sources/text/S-0001-v1/extraction.toml",
            record.render().as_bytes(),
        );
        tree.insert_bytes(
            format!("corpus/sources/text/S-0001-v1/{}", page_file_name(1)),
            text.as_bytes(),
        );
        tree
    }

    fn claim(quote: Option<&str>) -> ClaimRow {
        ClaimRow {
            claim_id: ClaimId::parse("CL-CMP-0001").unwrap(),
            area: AreaCode::parse("cmp").unwrap(),
            kind: ClaimKind::Fact,
            statement: "Synthetic statement.".to_owned(),
            as_of: None,
            source_id: Some(SourceId::parse("S-0001").unwrap()),
            version: Some(1),
            locator_kind: Some(LocatorKind::TextSection),
            locator: Some("sec. 1".to_owned()),
            quote: quote.map(str::to_owned),
            consequential: false,
            drafted_by: DraftedBy::Codex,
            verification: Verification::Unchecked,
            verified_on: None,
            verified_by_role: None,
            applicability: Applicability::PendingCompanyConfirmation,
            adoption: Adoption::Proposed,
            data_origin: DataOrigin::Observed,
            volatility: Volatility::V1,
            value: None,
            unit: None,
            effective_from: None,
            effective_to: None,
            instrument: None,
            citation_codified: None,
            citation_rfo: None,
            edition_date: None,
            text_status: None,
            applies_to: None,
            evidence_grade: None,
            supersedes: Vec::new(),
            superseded_by: Vec::new(),
            conflict_id: None,
            question_id: None,
            note: None,
        }
    }

    #[test]
    fn quote_found_where_the_text_holds_the_quote() {
        let row = claim(Some("reviews occur every 30 days"));
        assert_eq!(of(&tree_with(HELD), &row), Some(QuoteFound::Found));
    }

    #[test]
    fn quote_not_found_where_the_held_text_lacks_it() {
        let row = claim(Some("reviews occur every 45 days"));
        assert_eq!(of(&tree_with(HELD), &row), Some(QuoteFound::NotFound));
    }

    #[test]
    fn quote_not_checked_where_the_text_is_not_held() {
        let row = claim(Some("reviews occur every 45 days"));
        assert_eq!(of(&Tree::new(), &row), Some(QuoteFound::NotChecked));
        let mut unresolved = row.clone();
        unresolved.locator = Some("sec. 99".to_owned());
        assert_eq!(
            of(&tree_with(HELD), &unresolved),
            Some(QuoteFound::NotChecked)
        );
        let mut coarse = row;
        coarse.locator_kind = Some(LocatorKind::NoFineLocator);
        assert_eq!(of(&tree_with(HELD), &coarse), Some(QuoteFound::NotChecked));
    }

    #[test]
    fn quote_found_with_a_given_extraction_agrees_with_reading_it() {
        let tree = tree_with(HELD);
        let vid = VersionId::parse("S-0001-v1").unwrap();
        let record = read_extraction(&tree, &vid);
        let mut cache = quote::PageCache::new();
        for text in ["reviews occur every 30 days", "reviews occur every 45 days"] {
            let row = claim(Some(text));
            let expected = of(&tree, &row);
            assert_eq!(of_with(&tree, &row, record.as_ref()), expected);
            assert_eq!(
                of_with_cache(&tree, &row, record.as_ref(), &mut cache),
                expected
            );
            // Second pass hits the populated cache and agrees with uncached lookup.
            assert_eq!(
                of_with_cache(&tree, &row, record.as_ref(), &mut cache),
                expected
            );
        }
        let row = claim(Some("reviews occur every 30 days"));
        assert_eq!(of_with(&tree, &row, None), Some(QuoteFound::NotChecked));
        assert_eq!(
            of_with_cache(&tree, &row, None, &mut cache),
            Some(QuoteFound::NotChecked)
        );
    }

    #[test]
    fn quote_absent_has_no_fact() {
        assert_eq!(of(&tree_with(HELD), &claim(None)), None);
        assert_eq!(of(&tree_with(HELD), &claim(Some("\u{a0}"))), None);
    }
}
