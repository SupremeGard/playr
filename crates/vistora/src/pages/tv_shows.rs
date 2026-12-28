mod inputs;
mod local;
mod rails;
mod render;

pub(crate) use inputs::TvShowsRenderInputs;
pub(crate) use render::render;

#[cfg(test)]
use local::{is_tv_kind, series_slug, tv_rows};

#[cfg(test)]
mod tests;
