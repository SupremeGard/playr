use tracing::debug;

use crate::embedded::pick::{TorrentFile, choose_file, chosen_file_blocked};
use crate::embedded::subtitle;
use crate::embedded::subtitle_pick::{
    SubtitleChoiceSource, derive_subtitle_pref, pick_from_ranked, prompt_for_subtitle_pick,
    serve_subtitle_index,
};
use crate::error::{Error, Result};
use crate::history::SubtitlePref;

use super::helpers::file_choice_error;
use super::setup::SetupInput;

pub(super) struct TorrentDescription {
    pub(super) files: Vec<TorrentFile>,
    pub(super) internal_name: Option<String>,
    pub(super) trackers: Vec<String>,
}

pub(super) struct SelectedMedia {
    pub(super) chosen: TorrentFile,
    pub(super) subtitle: Option<TorrentFile>,
    pub(super) subtitle_pref: Option<SubtitlePref>,
}

pub(super) fn select_media(
    input: &SetupInput<'_>,
    description: TorrentDescription,
) -> Result<SelectedMedia> {
    let TorrentDescription {
        files,
        internal_name,
        trackers,
    } = description;
    let index = choose_file(&files, input.season, input.episode, input.file_hint)
        .map_err(|error| file_choice_error(error, input.season, input.episode, input.file_hint))?;
    debug!(file = %files[index].name, bytes = files[index].len, "torrent file chosen");
    if chosen_file_blocked(
        &files[index].name,
        input.torrent_name.as_deref(),
        internal_name.as_deref(),
        &trackers,
        None,
    ) {
        return Err(Error::ModerationBlocked {
            detail: files[index].name.clone(),
        });
    }
    let (subtitle, subtitle_pref) = if input.include_subtitles {
        resolve_subtitle(&files, index, input)?
    } else {
        (None, None)
    };
    if let Some(subtitle_file) = &subtitle
        && chosen_file_blocked(
            &files[index].name,
            input.torrent_name.as_deref(),
            internal_name.as_deref(),
            &trackers,
            Some(&subtitle_file.name),
        )
    {
        return Err(Error::ModerationBlocked {
            detail: subtitle_file.name.clone(),
        });
    }
    let chosen = files
        .into_iter()
        .nth(index)
        .ok_or_else(|| Error::TorrentFailed {
            detail: "chosen torrent file vanished from the file list".to_string(),
        })?;
    Ok(SelectedMedia {
        chosen,
        subtitle,
        subtitle_pref,
    })
}

fn resolve_subtitle(
    files: &[TorrentFile],
    index: usize,
    input: &SetupInput<'_>,
) -> Result<(Option<TorrentFile>, Option<SubtitlePref>)> {
    use std::io::IsTerminal as _;

    let ranked = subtitle::ranked_subtitle_candidates(files, &files[index].name, input.sub_lang);
    let (subtitle_index, source) = match input.sub_pick {
        Some(_) => (
            pick_from_ranked(&ranked, input.sub_pick)?,
            SubtitleChoiceSource::ExplicitPick,
        ),
        None if input.allow_picker && ranked.len() > 1 && std::io::stdin().is_terminal() => (
            prompt_for_subtitle_pick(
                files,
                &ranked,
                subtitle::choose_subtitle(files, &files[index].name, input.sub_lang),
            ),
            SubtitleChoiceSource::Picker,
        ),
        None => (
            serve_subtitle_index(files, &files[index].name, input.sub_lang, input.sub_pick)?,
            if input.sub_lang.is_some() {
                SubtitleChoiceSource::SubLangOnly
            } else {
                SubtitleChoiceSource::Automatic
            },
        ),
    };
    let subtitle_pref = derive_subtitle_pref(files, subtitle_index, source, input.sub_lang);
    Ok((
        subtitle_index.map(|sub_index| files[sub_index].clone()),
        subtitle_pref,
    ))
}
