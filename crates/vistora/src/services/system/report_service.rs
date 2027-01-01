use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use super::super::error::{Result, ServiceError};
use super::super::state_dir_at;

#[must_use]
pub(crate) fn reports_path(state_home: Option<&Path>) -> PathBuf {
    state_dir_at(state_home, None).join("moderation-reports.txt")
}

fn report_line(title: &str, source: &str) -> String {
    let flatten = |text: &str| -> String {
        text.chars()
            .map(|ch| {
                if ch == '\n' || ch == '\r' || ch == '\t' {
                    ' '
                } else {
                    ch
                }
            })
            .collect::<String>()
            .trim()
            .to_string()
    };
    format!("{}\t{}", flatten(title), flatten(source))
}

pub(crate) fn append_report(path: &Path, title: &str, source: &str) -> Result<()> {
    if title.trim().is_empty() {
        return Err(ServiceError::Validation(
            "cannot report an untitled entry".to_string(),
        ));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{}", report_line(title, source))?;
    Ok(())
}

pub(crate) fn report_title(state_home: Option<&Path>, title: &str, source: &str) -> Result<()> {
    append_report(&reports_path(state_home), title, source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_line_flattens_newlines_and_tabs() {
        assert_eq!(report_line("A\nB\tC", "Catalog\r\nX"), "A B C\tCatalog  X");
        assert_eq!(report_line("  Title  ", "  Local  "), "Title\tLocal");
    }

    #[test]
    fn append_report_creates_file_and_appends_lines() {
        let dir = std::env::temp_dir().join(format!(
            "playr-report-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let path = dir.join("moderation-reports.txt");
        append_report(&path, "Some Title", "Catalog").expect("first report");
        append_report(&path, "Other\nTitle", "Local Library").expect("second report");
        let text = std::fs::read_to_string(&path).expect("read back");
        assert_eq!(text, "Some Title\tCatalog\nOther Title\tLocal Library\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn append_report_rejects_blank_title() {
        let path = std::env::temp_dir().join("playr-report-blank-never-created.txt");
        assert!(append_report(&path, "  ", "Catalog").is_err());
        assert!(!path.exists());
    }
}
