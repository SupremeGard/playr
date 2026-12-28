mod categorize;
mod evidence;
mod scoring;

pub(crate) use scoring::{RecommendationInputs, recommend};

pub(crate) const MAX_PER_CATEGORY: usize = 10;

#[cfg(test)]
mod tests;
