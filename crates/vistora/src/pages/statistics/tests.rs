use super::*;

fn snapshot(tracked: usize, untracked: usize, plays: u64) -> StatsSnapshot {
    StatsSnapshot {
        total_entries: tracked + untracked,
        tracked_entries: tracked,
        untracked_entries: untracked,
        total_plays_tracked: plays,
        ..StatsSnapshot::default()
    }
}

#[test]
fn bar_fraction_scales_and_clamps_without_dividing_by_zero() {
    assert_eq!(bar_fraction(0, 0), 0.0);
    assert_eq!(bar_fraction(5, 0), 0.0);
    assert_eq!(bar_fraction(0, 10), 0.0);
    assert_eq!(bar_fraction(5, 10), 0.5);
    assert_eq!(bar_fraction(10, 10), 1.0);
    assert_eq!(bar_fraction(15, 10), 1.0);
}

#[test]
fn coverage_note_labels_tracked_and_untracked_coverage() {
    let mixed = coverage_note(&snapshot(3, 2, 7));
    assert!(
        mixed.contains("3 tracked entries and 7 tracked plays"),
        "{mixed}"
    );
    assert!(mixed.contains("2 older"), "{mixed}");
    assert!(mixed.contains("are not tracked"), "{mixed}");

    let legacy = coverage_note(&snapshot(0, 4, 0));
    assert!(legacy.contains("4 older entries"), "{legacy}");
    assert!(legacy.contains("never measured"), "{legacy}");

    let all_tracked = coverage_note(&snapshot(5, 0, 9));
    assert!(
        all_tracked.contains("5 tracked entries (9 tracked plays)"),
        "{all_tracked}"
    );
    assert!(all_tracked.contains("all recorded"), "{all_tracked}");
}
