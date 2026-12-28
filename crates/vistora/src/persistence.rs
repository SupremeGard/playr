mod flush;
mod payload;
mod queue;
mod writer;

use std::path::PathBuf;

#[cfg(test)]
use super::services;
use super::services::ProfileContext;
use payload::StateFile;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PersistKey {
    slug: Option<String>,
    state_root: Option<PathBuf>,
    file: StateFile,
}

impl PersistKey {
    fn new(ctx: &ProfileContext, file: StateFile) -> Self {
        Self {
            slug: ctx.slug().map(ToString::to_string),
            state_root: ctx.state_root().map(std::path::Path::to_path_buf),
            file,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct WorkerOutcome {
    pub(crate) last_report: Option<(PersistErrorReport, String)>,
}

#[cfg(test)]
mod tests;

pub(crate) use payload::{FlushMode, PersistErrorReport, PersistPayload};
pub(crate) use queue::PersistQueue;
pub(crate) use writer::register_quit_flush;
