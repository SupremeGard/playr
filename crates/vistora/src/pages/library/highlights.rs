use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, div, rems,
};

use crate::components::page_chrome::{media_cover_layer, stat_card, tracked_entries_sub};
use crate::components::poster_card::OpenHandler;
use crate::components::sidebar::SelectHandler;
use crate::navigation::Page;
use crate::services::MediaRef;
use crate::services::history_service::{HistoryItem, progress_fraction, resumable_position_secs};
use crate::services::stats_service::StatsSnapshot;
use crate::services::text::plural;
use crate::state::ui_copy::{TRACKED_PLAYS_LABEL, UNIQUE_TITLES_PLAYED_LABEL, progress_caption};

pub(super) fn library_highlights(
    items: &[MediaRef],
    history: &[HistoryItem],
) -> Vec<(MediaRef, u32, Option<f32>)> {
    let mut scored: Vec<(MediaRef, u32, u64, Option<f32>)> = Vec::new();
    for media in items {
        let needle = playr::backend::normalize(&media.title);
        if needle.is_empty() {
            continue;
        }
        let matching: Vec<&HistoryItem> = history
            .iter()
            .filter(|row| playr::backend::normalize(&row.title) == needle)
            .collect();
        if matching.is_empty() {
            continue;
        }
        let play_count = matching.iter().map(|row| row.play_count).max().unwrap_or(0);
        let played_at = matching.iter().map(|row| row.played_at).max().unwrap_or(0);
        let progress = matching
            .iter()
            .filter(|row| row.position_secs.is_some())
            .max_by_key(|row| row.played_at)
            .and_then(|row| {
                resumable_position_secs(row)
                    .and_then(|position| progress_fraction(Some(position), row.duration_secs))
            });
        scored.push((media.clone(), play_count, played_at, progress));
    }
    scored.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| right.2.cmp(&left.2)));
    scored.truncate(2);
    scored
        .into_iter()
        .map(|(media, play_count, _, progress)| (media, play_count, progress))
        .collect()
}

#[must_use]
fn highlight_meta(media: &MediaRef, play_count: u32, progress: Option<f32>) -> Vec<String> {
    let mut meta = Vec::new();
    if let Some(year) = media.year {
        meta.push(year.to_string());
    }
    meta.extend(media.genres.iter().cloned());
    if let Some(fraction) = progress {
        meta.push(progress_caption(fraction));
    } else if play_count > 0 {
        meta.push(format!(
            "{play_count} tracked play{}",
            plural(play_count == 1, "", "s")
        ));
    }
    meta
}

fn highlight_card(
    media: MediaRef,
    play_count: u32,
    progress: Option<f32>,
    on_open: &OpenHandler,
    cx: &mut App,
) -> impl IntoElement {
    let meta = highlight_meta(&media, play_count, progress);
    let open = on_open.clone();
    let open_media = media.clone();
    v_flex()
        .id(format!("library-highlight-{}", media.id))
        .gap_2()
        .flex_1()
        .min_w_0()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .cursor_pointer()
        .on_click(move |_, window, cx| open(open_media.clone(), window, cx))
        .child(
            div()
                .relative()
                .w_full()
                .h(rems(11.25))
                .rounded_lg()
                .overflow_hidden()
                .bg(cx.theme().secondary)
                .child(media_cover_layer(&media, 2, cx)),
        )
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(media.title.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(meta.join(" · ")),
        )
}

fn sources_panel(on_select: &SelectHandler, cx: &mut App) -> impl IntoElement {
    let select = on_select.clone();
    v_flex()
        .gap_2()
        .flex_1()
        .min_w_0()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child("LIBRARY SOURCES"),
        )
        .child(
            div()
                .text_base()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("Local media"),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("Manage your folders and refresh the titles available to Vistora."),
        )
        .child(
            h_flex().pt_2().child(
                Button::new("library-manage-sources")
                    .outline()
                    .small()
                    .label("MANAGE SOURCES")
                    .on_click(move |_, window, cx| select(Page::Settings, window, cx)),
            ),
        )
}

pub(super) fn summary_cards_row(snapshot: &StatsSnapshot, cx: &mut App) -> impl IntoElement {
    h_flex()
        .items_stretch()
        .gap_4()
        .child(stat_card(
            UNIQUE_TITLES_PLAYED_LABEL,
            snapshot.unique_titles_played.to_string(),
            "From playback history".to_string(),
            cx,
        ))
        .child(stat_card(
            TRACKED_PLAYS_LABEL,
            snapshot.total_plays_tracked.to_string(),
            tracked_entries_sub(snapshot.tracked_entries),
            cx,
        ))
        .child(stat_card(
            "OLDER ENTRIES",
            snapshot.untracked_entries.to_string(),
            "External or untracked".to_string(),
            cx,
        ))
}

pub(super) fn highlights_and_sources_row(
    items: &[MediaRef],
    history: &[HistoryItem],
    on_open: &OpenHandler,
    on_select: &SelectHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut row = h_flex().items_stretch().gap_4();
    for (media, play_count, progress) in library_highlights(items, history) {
        row = row.child(highlight_card(media, play_count, progress, on_open, cx));
    }
    row.child(sources_panel(on_select, cx))
}

#[cfg(test)]
mod tests {
    use super::highlight_meta;
    use crate::services::MediaRef;

    fn sample_media() -> MediaRef {
        MediaRef {
            title: "Example".to_string(),
            year: Some(2024),
            genres: vec!["Drama".to_string(), "Sci-Fi".to_string()],
            ..MediaRef::default()
        }
    }

    #[test]
    fn highlight_meta_prefers_progress_caption() {
        let media = sample_media();
        assert_eq!(
            highlight_meta(&media, 3, Some(0.5)),
            vec!["2024", "Drama", "Sci-Fi", "50% watched"]
        );
        assert_eq!(
            highlight_meta(&media, 1, Some(0.0)),
            vec!["2024", "Drama", "Sci-Fi", "0% watched"]
        );
    }

    #[test]
    fn highlight_meta_pluralizes_tracked_plays() {
        let media = sample_media();
        assert_eq!(
            highlight_meta(&media, 1, None),
            vec!["2024", "Drama", "Sci-Fi", "1 tracked play"]
        );
        assert_eq!(
            highlight_meta(&media, 2, None),
            vec!["2024", "Drama", "Sci-Fi", "2 tracked plays"]
        );
        assert_eq!(
            highlight_meta(&media, 0, None),
            vec!["2024", "Drama", "Sci-Fi"]
        );
    }

    #[test]
    fn highlight_meta_preserves_metadata_order() {
        let media = sample_media();
        assert_eq!(
            highlight_meta(&media, 4, Some(1.0)),
            vec!["2024", "Drama", "Sci-Fi", "100% watched"]
        );
        let no_year = MediaRef {
            year: None,
            ..sample_media()
        };
        assert_eq!(
            highlight_meta(&no_year, 4, None),
            vec!["Drama", "Sci-Fi", "4 tracked plays"]
        );
        let no_genres = MediaRef {
            genres: Vec::new(),
            ..sample_media()
        };
        assert_eq!(
            highlight_meta(&no_genres, 4, None),
            vec!["2024", "4 tracked plays"]
        );
        assert_eq!(
            highlight_meta(&MediaRef::default(), 0, None),
            Vec::<String>::new()
        );
    }
}
