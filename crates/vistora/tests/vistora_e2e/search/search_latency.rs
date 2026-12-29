mod cancellation;
mod catalog;
mod enrichment;
mod failure;
mod mock;
mod recovery;
mod support;

use std::path::Path;

use gpui_kit::TestAppContext;

use self::cancellation::superseded_search_stops_enrichment;
use self::catalog::{catalog_ready_before_slow_enrichment, local_survives_catalog_failure};
use self::enrichment::tmdb_enrichment_after_ready;
use self::failure::{
    catalog_failure_with_failing_tmdb_stays_failed, catalog_failure_without_local_is_failed,
};
use self::mock::{MockServer, clear_search_env, set_search_env};
use self::recovery::catalog_failure_with_tmdb_rows_stays_failed;
use crate::harness::seed;

pub fn search_latency_flow(cx: &mut TestAppContext, state_root: &Path, library_dir: &Path) {
    let server = MockServer::start();
    set_search_env(server.base());
    catalog_ready_before_slow_enrichment(cx, state_root, &server);
    superseded_search_stops_enrichment(cx, state_root, &server);
    local_survives_catalog_failure(cx, state_root, &server, library_dir);
    tmdb_enrichment_after_ready(cx, state_root, &server);
    catalog_failure_without_local_is_failed(cx, state_root, &server);
    catalog_failure_with_failing_tmdb_stays_failed(cx, state_root, &server);
    catalog_failure_with_tmdb_rows_stays_failed(cx, state_root, &server);
    clear_search_env();
    seed::select_profile(state_root, "");
}
