use std::path::Path;

use super::{RemuxInput, RemuxPlan, safe_media_path};

pub(super) const H264_SCALE_FILTER: &str = "scale=w='min(1920,iw)':h='min(1080,ih)':force_original_aspect_ratio=decrease:force_divisible_by=2:flags=fast_bilinear";

#[must_use]
pub(crate) fn build_remux_command(input: &Path, output: &Path) -> Vec<String> {
    remux_args(&safe_media_path(input), output, RemuxPlan::Copy)
}

#[must_use]
pub(crate) fn build_remux_command_for(
    input: &RemuxInput,
    output: &Path,
    plan: RemuxPlan,
) -> Vec<String> {
    if let (RemuxInput::Local(path), RemuxPlan::Copy) = (input, plan) {
        return build_remux_command(path, output);
    }
    remux_args(&input.argument(), output, plan)
}

fn remux_args(input_arg: &str, output: &Path, plan: RemuxPlan) -> Vec<String> {
    let mut args = vec!["-y".to_string(), "-i".to_string(), input_arg.to_string()];
    match plan {
        RemuxPlan::Copy => {
            args.extend(["-map", "0:v:0", "-map", "0:a?", "-c", "copy"].map(str::to_string));
        }
        RemuxPlan::CopyVideoTranscodeAudio => {
            args.extend(
                [
                    "-map", "0:v:0", "-map", "0:a:0?", "-c:v", "copy", "-c:a", "aac", "-ac", "2",
                    "-b:a", "192k",
                ]
                .map(str::to_string),
            );
        }
        RemuxPlan::TranscodeVideo => {
            args.extend(
                [
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a:0?",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-crf",
                    "23",
                    "-pix_fmt",
                    "yuv420p",
                    "-vf",
                    H264_SCALE_FILTER,
                    "-c:a",
                    "aac",
                    "-ac",
                    "2",
                    "-b:a",
                    "192k",
                ]
                .map(str::to_string),
            );
        }
    }
    let output_arg = output.to_string_lossy().into_owned();
    args.extend(["-dn", "-movflags", "+faststart", "--", output_arg.as_str()].map(str::to_string));
    args
}
