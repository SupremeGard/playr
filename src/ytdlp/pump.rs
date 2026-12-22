use std::collections::VecDeque;
use std::io::Write;

#[must_use]
pub(crate) fn is_outdated(text: &str) -> bool {
    outdated_line(text).is_some()
}

pub(super) const MAX_CAPTURED_STDERR: usize = 256 * 1024;

#[derive(Default)]
pub(crate) struct StderrPump {
    segment: Vec<u8>,
    captured: VecDeque<u8>,
    outdated_segment: Option<String>,
}

impl StderrPump {
    pub(crate) fn feed(&mut self, bytes: &[u8], sink: &mut impl Write) {
        for &byte in bytes {
            self.segment.push(byte);
            if matches!(byte, b'\n' | b'\r') || self.segment.len() >= MAX_CAPTURED_STDERR {
                self.flush_segment(sink);
            }
        }
    }

    pub(crate) fn finish(mut self, sink: &mut impl Write) -> (Vec<u8>, Option<String>) {
        self.flush_segment(sink);
        (self.captured.into_iter().collect(), self.outdated_segment)
    }

    fn flush_segment(&mut self, sink: &mut impl Write) {
        if self.segment.is_empty() {
            return;
        }
        self.captured.extend(self.segment.iter().copied());
        if self.captured.len() > MAX_CAPTURED_STDERR {
            let excess = self.captured.len() - MAX_CAPTURED_STDERR / 2;
            self.captured.drain(..excess);
        }
        if segment_is_outdated(&self.segment) {
            if self.outdated_segment.is_none() {
                let text = String::from_utf8_lossy(&self.segment);
                self.outdated_segment = Some(text.trim_end_matches(['\r', '\n']).to_owned());
            }
        } else {
            let _ = sink.write_all(&self.segment);
            let _ = sink.flush();
        }
        self.segment.clear();
    }
}

pub(super) fn segment_is_outdated(segment: &[u8]) -> bool {
    let text = String::from_utf8_lossy(segment).to_ascii_lowercase();
    text.contains("outdated") || text.contains("please update")
}

pub(super) fn outdated_line(report: &str) -> Option<String> {
    report
        .lines()
        .map(str::trim)
        .find(|line| {
            let lower = line.to_ascii_lowercase();
            lower.contains("outdated") || lower.contains("please update")
        })
        .map(ToOwned::to_owned)
}
