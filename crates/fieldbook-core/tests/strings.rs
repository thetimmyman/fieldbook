//! The plain page-type names (`wiki-page-type-names`).

use fieldbook_core::schema::PageType;
use fieldbook_core::strings::{PAGE_TYPE_NAMES, js, page_type_name};

#[test]
fn every_page_type_has_one_plain_name() {
    for ty in PageType::ALL {
        let named = PAGE_TYPE_NAMES.iter().filter(|(t, _)| *t == ty).count();
        assert_eq!(named, 1, "{} needs exactly one name", ty.as_str());
        assert!(!page_type_name(ty).is_empty());
    }
    assert_eq!(PAGE_TYPE_NAMES.len(), PageType::ALL.len());
}

#[test]
fn names_read_as_plain_words_not_ids() {
    assert_eq!(page_type_name(PageType::ClauseCard), "Rule summary");
    assert_eq!(page_type_name(PageType::Concept), "Overview");
    assert_eq!(page_type_name(PageType::Calc), "Worked calculation");
    assert_eq!(page_type_name(PageType::Case), "Case study");
    assert_eq!(page_type_name(PageType::Brief), "Decision brief");
    for (ty, name) in PAGE_TYPE_NAMES {
        assert!(!name.contains('-'), "{name} is for readers, not the id");
        assert_ne!(name, ty.as_str());
    }
}

#[test]
fn strings_js_carries_the_names() {
    let rendered = js();
    assert!(rendered.contains("\"page_type_names\": {"));
    assert!(rendered.contains("\"clause-card\": \"Rule summary\""));
}
