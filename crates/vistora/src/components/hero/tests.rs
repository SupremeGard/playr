use super::{env_sets_reduce_motion, hero_play_label, rotation_allowed};
use crate::state::ui_copy::progress_caption;

#[test]
fn env_reduce_motion_parses_false_like_values() {
    assert!(!env_sets_reduce_motion(None));
    assert!(!env_sets_reduce_motion(Some("")));
    assert!(!env_sets_reduce_motion(Some(" ")));
    assert!(!env_sets_reduce_motion(Some("0")));
    assert!(!env_sets_reduce_motion(Some("false")));
    assert!(!env_sets_reduce_motion(Some(" OFF ")));
    assert!(!env_sets_reduce_motion(Some("no")));
    assert!(env_sets_reduce_motion(Some("1")));
    assert!(env_sets_reduce_motion(Some("true")));
    assert!(env_sets_reduce_motion(Some("reduce")));
}

#[test]
fn rotation_respects_app_and_env_reduced_motion() {
    assert!(rotation_allowed(false, false));
    assert!(!rotation_allowed(true, false));
    assert!(!rotation_allowed(false, true));
    assert!(!rotation_allowed(true, true));
}

#[test]
fn hero_play_label_uses_resume_only_with_a_usable_position() {
    assert_eq!(hero_play_label(None), "Play");
    assert_eq!(hero_play_label(Some(0)), "Play");
    assert_eq!(hero_play_label(Some(3)), "Play");
    assert_eq!(hero_play_label(Some(4)), "Resume");
    assert_eq!(hero_play_label(Some(546)), "Resume");
}

#[test]
fn progress_caption_clamps_and_rounds() {
    assert_eq!(progress_caption(0.09), "9% watched");
    assert_eq!(progress_caption(0.0), "0% watched");
    assert_eq!(progress_caption(1.0), "100% watched");
    assert_eq!(progress_caption(1.2), "100% watched");
    assert_eq!(progress_caption(-0.1), "0% watched");
}

#[test]
fn auto_rotation_advances_wraps_and_pauses() {
    use super::next_auto_slide;
    assert_eq!(next_auto_slide(0, 3, false, true), Some(1));
    assert_eq!(next_auto_slide(2, 3, false, true), Some(0));
    assert_eq!(next_auto_slide(0, 3, true, true), None);
    assert_eq!(next_auto_slide(0, 3, false, false), None);
    assert_eq!(next_auto_slide(0, 1, false, true), None);
    assert_eq!(next_auto_slide(0, 0, false, true), None);
}
