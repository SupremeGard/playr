use super::super::MediaRef;

mod genre_clauses;
mod grammar;
mod merge;
mod structured;

pub(crate) use genre_clauses::genre_vocab;
pub(crate) use grammar::translate;
pub(crate) use merge::{group_search_results, merge_search_results};
#[cfg(test)]
pub(crate) use structured::QueryKind;
pub(crate) use structured::StructuredQuery;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SearchGroup {
    pub label: &'static str,
    pub items: Vec<MediaRef>,
}

#[cfg(test)]
mod tests;
