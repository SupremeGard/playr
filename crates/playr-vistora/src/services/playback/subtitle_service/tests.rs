use std::path::PathBuf;

use super::{
    convert_to_webvtt, explicit_subtitle_pref, select_local_sidecar, sidecar_language_tag,
    subtitle_lang_tag_for,
};
use playr::backend::history::SubtitlePref;

fn sidecars(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

#[test]
fn srt_timing_and_multiline_text_convert_to_webvtt() {
    let srt = "1\n00:00:01,000 --> 00:00:02,500\nHello world\nsecond line\n\n\
                   2\n01:02:03,040 --> 01:02:04,005\nNext cue\n";
    let vtt = convert_to_webvtt(srt, "movie.en.srt").expect("srt converts");
    assert_eq!(
        vtt,
        "WEBVTT\n\n00:00:01.000 --> 00:00:02.500\nHello world\nsecond line\n\n\
             01:02:03.040 --> 01:02:04.005\nNext cue\n"
    );
}

#[test]
fn srt_strips_inline_tags_unescapes_entities_and_escapes_for_webvtt() {
    let srt = "1\n00:00:01,000 --> 00:00:02,000\n<i>Hi</i> &amp; &quot;bye&quot; \
                   &lt;tag&gt; <font color=\"#fff\">x</font><br>line &#65;&#x42;\n";
    let vtt = convert_to_webvtt(srt, "m.srt").expect("srt converts");
    assert_eq!(
        vtt,
        "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHi &amp; \"bye\" &lt;tag&gt; x\nline AB\n"
    );
}

#[test]
fn srt_cue_entities_use_the_cue_policy() {
    let srt = "1\n00:00:01,000 --> 00:00:02,000\n&nbsp;A&#0;&#x0;&#0000000065;\n";
    let vtt = convert_to_webvtt(srt, "m.srt").expect("srt converts");
    assert_eq!(vtt, "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\n A\0\0A\n");
}

#[test]
fn srt_malformed_blocks_are_skipped_and_empty_result_is_an_error() {
    let srt = "garbage block\nno timing here\n\n\
                   7\nnot-a-timing --> nope\nBad cue\n\n\
                   8\n00:00:05,000 --> 00:00:06,000\nGood cue\n";
    let vtt = convert_to_webvtt(srt, "m.srt").expect("one good cue converts");
    assert_eq!(vtt, "WEBVTT\n\n00:00:05.000 --> 00:00:06.000\nGood cue\n");
    assert!(convert_to_webvtt("no cues at all\n", "m.srt").is_err());
    assert!(convert_to_webvtt("", "m.srt").is_err());
}

#[test]
fn webvtt_passthrough_is_validated_light() {
    let vtt = "WEBVTT - a title\n\n00:00:01.000 --> 00:00:02.000\nHi\n";
    assert_eq!(
        convert_to_webvtt(vtt, "m.vtt").expect("vtt passes through"),
        "WEBVTT - a title\n\n00:00:01.000 --> 00:00:02.000\nHi\n"
    );
    let crlf = "\u{FEFF}WEBVTT\r\n\r\n00:00:01.000 --> 00:00:02.000\r\nHi\r\n";
    assert_eq!(
        convert_to_webvtt(crlf, "m.vtt").expect("crlf vtt converts"),
        "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHi\n"
    );
    assert!(convert_to_webvtt("not a webvtt file\n", "m.vtt").is_err());
}

#[test]
fn ass_dialogue_rows_extract_text_and_times_dropping_overrides() {
    let ass = "[Script Info]\nTitle: x\n\n[Events]\n\
                   Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Text\n\
                   Dialogue: 0,0:00:01.50,0:00:04.25,Default,,0,0,0,{\\pos(10,20)}Hello, \\Nworld!\n\
                   Comment: 0,0:00:09.00,0:00:10.00,Default,,0,0,0,ignored\n\
                   Dialogue: 0,1:02:03.05,1:02:05.99,Default,,0,0,0,Second {\\i1}cue{/i}\n";
    let vtt = convert_to_webvtt(ass, "movie.ass").expect("ass converts");
    assert_eq!(
        vtt,
        "WEBVTT\n\n00:00:01.500 --> 00:00:04.250\nHello, \nworld!\n\n\
             01:02:03.050 --> 01:02:05.990\nSecond cue\n"
    );
}

#[test]
fn ass_honours_a_reordered_format_line() {
    let ass = "[Events]\n\
                   Format: Start, End, Text, Layer\n\
                   Dialogue: 0:00:02.00,0:00:03.00,Reordered,0\n";
    let vtt = convert_to_webvtt(ass, "m.ssa").expect("ssa converts");
    assert_eq!(vtt, "WEBVTT\n\n00:00:02.000 --> 00:00:03.000\nReordered\n");
}

#[test]
fn microdvd_sub_frames_convert_at_25fps_with_tags_stripped() {
    let sub = "{25}{50}<i>Hello</i> frames\n{75}{100}Second\nnot a cue line\n";
    let vtt = convert_to_webvtt(sub, "m.sub").expect("microdvd converts");
    assert_eq!(
        vtt,
        "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHello frames\n\n\
             00:00:03.000 --> 00:00:04.000\nSecond\n"
    );
}

#[test]
fn unknown_and_binary_formats_are_rejected() {
    assert!(convert_to_webvtt("\u{0}\u{1}binary", "m.sub").is_err());
    assert!(convert_to_webvtt("whatever\n", "m.idx").is_err());
    assert!(convert_to_webvtt("whatever\n", "m.txt").is_err());
}

#[test]
fn format_is_sniffed_when_extension_is_unknown() {
    let srt = "1\n00:00:01,000 --> 00:00:02,000\nSniffed\n";
    assert!(
        convert_to_webvtt(srt, "m.bin")
            .expect("srt sniffed")
            .contains("Sniffed")
    );
    let ass = "[Events]\nFormat: Start, End, Text\nDialogue: 0:00:01.00,0:00:02.00,Sniffed ass\n";
    assert!(
        convert_to_webvtt(ass, "m.bin")
            .expect("ass sniffed")
            .contains("Sniffed ass")
    );
}

#[test]
fn lang_tag_delegates_to_the_embedded_parser() {
    assert_eq!(subtitle_lang_tag_for("Movie.EN.srt").as_deref(), Some("en"));
    assert_eq!(
        subtitle_lang_tag_for("Movie.pt-br.ass").as_deref(),
        Some("pt-BR")
    );
    assert_eq!(subtitle_lang_tag_for("Movie.srt"), None);
}

#[test]
fn local_sidecar_selection_handles_empty_and_no_preference_in_input_order() {
    assert_eq!(select_local_sidecar(&[], None), None);
    assert_eq!(select_local_sidecar(&[], Some("en")), None);

    let ordered = sidecars(&["/lib/Movie.en.srt", "/lib/Movie.fr.srt"]);
    let choice = select_local_sidecar(&ordered, None).expect("first sidecar selected");
    assert_eq!(choice.path, PathBuf::from("/lib/Movie.en.srt"));
    assert_eq!(choice.lang.as_deref(), Some("en"));

    let untagged = sidecars(&["/lib/A.srt", "/lib/Movie.pt-br.ass"]);
    let choice = select_local_sidecar(&untagged, None).expect("first sidecar selected");
    assert_eq!(choice.path, PathBuf::from("/lib/A.srt"));
    assert_eq!(choice.lang, None);
}

#[test]
fn sidecar_language_tag_handles_fuzzy_names_qualifiers_and_non_language_stems() {
    for (name, expected) in [
        ("Movie.English.srt", Some("en")),
        ("Movie.en_US.srt", Some("en-US")),
        ("Movie_en.srt", Some("en")),
        ("Movie - French.srt", Some("fr")),
        ("Movie.English.SDH.srt", Some("en")),
        ("Movie.pt-BR.forced.ass", Some("pt-BR")),
        ("Movie.SDH.srt", None),
        ("Movie.cc.srt", None),
        ("Movie.2017.srt", None),
        ("It.2017.srt", None),
        ("en.srt", None),
        ("Movie.srt", None),
        ("Other.srt", None),
    ] {
        assert_eq!(
            sidecar_language_tag(name).as_deref(),
            expected,
            "language tag for {name}"
        );
    }
}

#[test]
fn local_sidecar_selection_matches_fuzzy_language_names_and_regions() {
    let choices = sidecars(&[
        "/lib/Movie.fr.srt",
        "/lib/Movie.English.sup",
        "/lib/Movie.pt-BR.ass",
    ]);
    let english = select_local_sidecar(&choices, Some("en")).expect("English alias matches en");
    assert_eq!(english.path, PathBuf::from("/lib/Movie.English.sup"));
    assert_eq!(english.lang.as_deref(), Some("en"));
    let eng = select_local_sidecar(&choices, Some("eng")).expect("ISO 639-2 code matches alias");
    assert_eq!(eng.path, PathBuf::from("/lib/Movie.English.sup"));
    let portuguese =
        select_local_sidecar(&choices, Some("pt")).expect("base language matches region");
    assert_eq!(portuguese.path, PathBuf::from("/lib/Movie.pt-BR.ass"));
    assert_eq!(portuguese.lang.as_deref(), Some("pt-BR"));
    assert_eq!(select_local_sidecar(&choices, Some("es")), None);

    let regions = sidecars(&["/lib/Movie.en-GB.srt", "/lib/Movie.en-US.srt"]);
    let exact = select_local_sidecar(&regions, Some("en-us")).expect("exact region wins");
    assert_eq!(exact.path, PathBuf::from("/lib/Movie.en-US.srt"));
    assert_eq!(exact.lang.as_deref(), Some("en-US"));

    let fallback = sidecars(&["/lib/Movie.en-GB.srt", "/lib/Movie.en.srt"]);
    let base = select_local_sidecar(&fallback, Some("en-US"))
        .expect("specific preference falls back to the base language file");
    assert_eq!(base.path, PathBuf::from("/lib/Movie.en.srt"));
    let other_region = select_local_sidecar(&sidecars(&["/lib/Movie.en-GB.srt"]), Some("en-US"));
    assert_eq!(other_region, None, "a conflicting region does not match");
}

#[test]
fn local_sidecar_selection_prefers_matching_language_region_and_case() {
    let choices = sidecars(&[
        "/lib/Movie.srt",
        "/lib/Movie.en.srt",
        "/lib/Movie.pt-br.ass",
        "/lib/Movie.en.vtt",
    ]);
    let choice = select_local_sidecar(&choices, Some("EN")).expect("en sidecar selected");
    assert_eq!(choice.path, PathBuf::from("/lib/Movie.en.srt"));
    assert_eq!(choice.lang.as_deref(), Some("en"));

    let choice = select_local_sidecar(&choices, Some("  pt-br  ")).expect("pt-BR sidecar selected");
    assert_eq!(choice.path, PathBuf::from("/lib/Movie.pt-br.ass"));
    assert_eq!(choice.lang.as_deref(), Some("pt-BR"));

    let duplicates = sidecars(&["/lib/A.en.srt", "/lib/B.en.srt"]);
    let choice = select_local_sidecar(&duplicates, Some("en")).expect("first match selected");
    assert_eq!(choice.path, PathBuf::from("/lib/A.en.srt"));
}

#[test]
fn local_sidecar_selection_falls_back_to_first_untagged_sidecar() {
    let choices = sidecars(&[
        "/lib/Movie.en.srt",
        "/lib/Movie.srt",
        "/lib/Other.srt",
        "/lib/Movie.fr.srt",
    ]);
    let choice = select_local_sidecar(&choices, Some("de")).expect("untagged fallback selected");
    assert_eq!(choice.path, PathBuf::from("/lib/Movie.srt"));
    assert_eq!(choice.lang, None);
}

#[test]
fn local_sidecar_selection_skips_wrong_languages_and_honors_none_or_blank() {
    let choices = sidecars(&["/lib/Movie.fr.srt", "/lib/Movie.de.srt"]);
    assert_eq!(select_local_sidecar(&choices, Some("en")), None);
    assert_eq!(select_local_sidecar(&choices, Some(" NONE ")), None);
    assert_eq!(select_local_sidecar(&choices, Some("none")), None);

    let blank = select_local_sidecar(&choices, Some("   ")).expect("blank is no preference");
    assert_eq!(blank.path, PathBuf::from("/lib/Movie.fr.srt"));
    assert_eq!(blank.lang.as_deref(), Some("fr"));
}

#[test]
fn explicit_pref_records_nothing_without_explicit_interaction() {
    assert_eq!(explicit_subtitle_pref(false, true, Some("en")), None);
    assert_eq!(explicit_subtitle_pref(false, false, Some("en")), None);
}

#[test]
fn explicit_pref_maps_final_toggle_state_and_track_language() {
    assert_eq!(
        explicit_subtitle_pref(true, false, Some("en")),
        Some(SubtitlePref::None)
    );
    assert_eq!(
        explicit_subtitle_pref(true, true, Some("EN")),
        Some(SubtitlePref::Lang("en".to_string()))
    );
    assert_eq!(
        explicit_subtitle_pref(true, true, Some(" pt-BR ")),
        Some(SubtitlePref::Lang("pt-br".to_string()))
    );
    assert_eq!(explicit_subtitle_pref(true, true, None), None);
    assert_eq!(explicit_subtitle_pref(true, true, Some("  ")), None);
}

#[test]
fn overflowing_timestamps_are_skipped_instead_of_panicking() {
    let srt = "1\n18446744073709551615:00:00,000 --> 18446744073709551615:00:01,000\nHuge\n\n\
                   2\n00:00:01,000 --> 00:00:02,000\nValid\n";
    let vtt = convert_to_webvtt(srt, "m.srt").expect("valid cue still converts");
    assert_eq!(vtt, "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nValid\n");

    let ass = "[Events]\nFormat: Start, End, Text\n\
               Dialogue: 18446744073709551615:00:00.00,18446744073709551615:00:01.00,Huge\n\
               Dialogue: 0:00:01.00,0:00:02.00,Valid\n";
    let vtt = convert_to_webvtt(ass, "m.ass").expect("valid ASS cue still converts");
    assert_eq!(vtt, "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nValid\n");

    let sub = "{18446744073709551615}{18446744073709551615}Huge\n{25}{50}Valid\n";
    let vtt = convert_to_webvtt(sub, "m.sub").expect("valid MicroDVD cue still converts");
    assert_eq!(vtt, "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nValid\n");
}
