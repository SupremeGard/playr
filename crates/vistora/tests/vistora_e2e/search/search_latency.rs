mod cancellation;
mod catalog;
mod enrichment;
mod failure;
mod mock;
mod recovery;
mod support;

use gpui_kit::TestAppContext;

use self::cancellation::superseded_search_stops_enrichment;
use self::catalog::{catalog_ready_before_slow_enrichment, local_survives_catalog_failure};
use self::enrichment::tmdb_enrichment_after_ready;
use self::failure::{
    catalog_failure_with_failing_tmdb_stays_failed, catalog_failure_without_local_is_failed,
};
use self::mock::{MockServer, clear_search_env, set_search_env};
use self::recovery::catalog_failure_with_tmdb_rows_stays_failed;
use crate::harness::fixture::Fixture;
use crate::harness::seed;

#[gpui_kit::test]
fn search_latency_catalog_ready_before_slow_enrichment(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let server = MockServer::start();
    set_search_env(server.base());
    catalog_ready_before_slow_enrichment(cx, fixture.state(), &server);
    finish(&fixture);
}

#[gpui_kit::test]
fn search_latency_superseded_search_stops_enrichment(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let server = MockServer::start();
    set_search_env(server.base());
    superseded_search_stops_enrichment(cx, fixture.state(), &server);
    finish(&fixture);
}

#[gpui_kit::test]
fn search_latency_local_survives_catalog_failure(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_dir = fixture.seeded();
    let library_dir = library_dir.as_path();
    let server = MockServer::start();
    set_search_env(server.base());
    local_survives_catalog_failure(cx, fixture.state(), &server, library_dir);
    finish(&fixture);
}

#[gpui_kit::test]
fn search_latency_tmdb_enrichment_after_ready(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.movies_tmdb();
    let server = MockServer::start();
    set_search_env(server.base());
    tmdb_enrichment_after_ready(cx, fixture.state(), &server);
    finish(&fixture);
}

#[gpui_kit::test]
fn search_latency_catalog_failure_without_local_is_failed(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let server = MockServer::start();
    set_search_env(server.base());
    catalog_failure_without_local_is_failed(cx, fixture.state(), &server);
    finish(&fixture);
}

#[gpui_kit::test]
fn search_latency_catalog_failure_with_failing_tmdb_stays_failed(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.movies_tmdb();
    let server = MockServer::start();
    set_search_env(server.base());
    catalog_failure_with_failing_tmdb_stays_failed(cx, fixture.state(), &server);
    finish(&fixture);
}

#[gpui_kit::test]
fn search_latency_catalog_failure_with_tmdb_rows_stays_failed(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.movies_tmdb();
    let server = MockServer::start();
    set_search_env(server.base());
    catalog_failure_with_tmdb_rows_stays_failed(cx, fixture.state(), &server);
    finish(&fixture);
}

fn finish(fixture: &Fixture) {
    clear_search_env();
    seed::select_profile(fixture.state(), "");
}
