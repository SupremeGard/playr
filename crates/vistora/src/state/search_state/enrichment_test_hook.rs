use std::path::PathBuf;

pub(super) fn test_wait_for_enrichment_hold(cancelled: &dyn Fn() -> bool) -> bool {
    let Some(path) = std::env::var_os("PLAYR_TEST_ENRICH_HOLD_FILE") else {
        return true;
    };
    let path = PathBuf::from(path);
    while path.exists() {
        if cancelled() {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    !cancelled()
}
