use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, div};

use crate::components::states::empty_state;
use crate::services::library_service::{
    DuplicateGroup, DuplicateHashState, DuplicateMember, HashProgress, duplicate_summary,
};
use crate::services::storage_service::format_bytes;
use crate::state::ui_copy::quality_text;

use super::RescanHandler;

pub(crate) struct DuplicatesView<'a> {
    pub showing: bool,
    pub groups: &'a [DuplicateGroup],
    pub hash_enabled: bool,
    pub hash_running: bool,
    pub hash_progress: HashProgress,
    pub hash_message: Option<&'a str>,
    pub on_toggle_view: RescanHandler,
    pub on_toggle_hashing: RescanHandler,
    pub on_hash_action: RescanHandler,
}

fn hash_progress_line(progress: &HashProgress) -> String {
    format!(
        "Hashing duplicate candidates\u{2026} {} of {} files hashed.",
        progress.completed, progress.total
    )
}

fn short_hash(hash: &str) -> &str {
    hash.get(..12).unwrap_or(hash)
}

fn member_detail_line(member: &DuplicateMember) -> String {
    let mut parts = vec![
        member.path().to_string(),
        member
            .size
            .map_or_else(|| "size unknown".to_string(), format_bytes),
    ];
    if let Some(year) = member.media.year {
        parts.push(year.to_string());
    }
    if let Some(quality) = member.media.quality {
        parts.push(quality_text(quality));
    }
    parts.push(match &member.hash_state {
        DuplicateHashState::NotHashed => "SHA-256 not hashed".to_string(),
        DuplicateHashState::Hashed(hash) => format!("SHA-256 {}\u{2026}", short_hash(hash)),
        DuplicateHashState::ExactMatch(hash) => {
            format!(
                "SHA-256 {}\u{2026} \u{b7} exact content match",
                short_hash(hash)
            )
        }
    });
    parts.join(" \u{b7} ")
}

fn duplicate_group_section(group: &DuplicateGroup, cx: &mut App) -> impl IntoElement {
    let year_label = group
        .year
        .map_or_else(|| "year unknown".to_string(), |year| year.to_string());
    let mut section = v_flex()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_base()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(format!(
                    "{} ({year_label}) \u{b7} {} \u{b7} {}",
                    group.display_title,
                    group.kind_family.label(),
                    group.classification.label()
                )),
        );
    for member in &group.members {
        section = section.child(
            v_flex()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child(member.media.title.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(member_detail_line(member)),
                ),
        );
    }
    section
}

pub(super) fn duplicates_section(view: &DuplicatesView<'_>, cx: &mut App) -> impl IntoElement {
    let on_toggle_hashing = view.on_toggle_hashing.clone();
    let on_hash_action = view.on_hash_action.clone();
    let mut controls = h_flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_lg()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("Duplicate candidates"),
        )
        .child(
            Button::new("library-duplicates-hash-toggle")
                .small()
                .label(if view.hash_enabled {
                    "Hashing: On"
                } else {
                    "Hashing: Off"
                })
                .tooltip("Opt in to background SHA-256 hashing of same-size duplicate candidates (never during playback)")
                .on_click(move |_, window, cx| on_toggle_hashing(window, cx)),
        );
    if view.hash_enabled {
        controls = controls.child(
            Button::new("library-duplicates-hash-action")
                .small()
                .label(if view.hash_running {
                    "Cancel hashing"
                } else {
                    "Hash candidates"
                })
                .on_click(move |_, window, cx| on_hash_action(window, cx)),
        );
    }

    let mut section = v_flex()
        .gap_3()
        .child(controls)
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(
                    "Grouping only, for manual cleanup: nothing here deletes, moves, or changes a file. Same title and year with the same size are likely duplicates; different sizes are variants.",
                ),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(duplicate_summary(view.groups).line()),
        );
    if view.hash_running {
        section = section.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(hash_progress_line(&view.hash_progress)),
        );
    }
    if let Some(message) = view.hash_message {
        section = section.child(
            div()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(message.to_string()),
        );
    }
    if !view.hash_enabled {
        section = section.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(
                    "Content hashing is off. Turn Hashing on to verify same-size candidates by SHA-256 in the background (never during playback); results stay in memory for this session.",
                ),
        );
    }
    if view.groups.is_empty() {
        section = section.child(empty_state(
            "No duplicates found",
            "No two local files share a clean title, year, and kind. Rescan after adding or removing files.",
            cx,
        ));
    } else {
        for group in view.groups {
            section = section.child(duplicate_group_section(group, cx));
        }
    }
    section
}
