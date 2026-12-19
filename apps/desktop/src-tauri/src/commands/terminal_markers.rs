//! Capture the shell's command markers before the bounded display tail can
//! discard them. A busy PTY needs only one pending status update per command.
use std::sync::Arc;
use tokio::sync::watch;

#[derive(Clone, Default)]
pub(crate) struct CommandProgress {
    pub cursor: u64,
    pub exit_code: Option<i32>,
    pub prompt_cursor: u64,
    pub cwd: Option<(u64, Arc<str>)>,
}

pub(super) struct CommandTracker {
    command_id: String,
    started: bool,
    fragment: String,
    changes: watch::Sender<CommandProgress>,
}

impl CommandTracker {
    pub fn new(command_id: &str) -> (Self, watch::Receiver<CommandProgress>) {
        let (changes, receiver) = watch::channel(CommandProgress::default());
        (
            Self {
                command_id: command_id.to_owned(),
                started: false,
                fragment: String::new(),
                changes,
            },
            receiver,
        )
    }

    pub fn push(&mut self, data: &str, cursor: u64) -> bool {
        if self.changes.is_closed() {
            return false;
        }
        let markers = drain_shell_markers(&mut self.fragment, data);
        let mut finished = false;
        self.changes.send_modify(|progress| {
            progress.cursor = cursor;
            for marker in markers {
                match marker {
                    ShellMarker::CommandStarted(id) if id == self.command_id => self.started = true,
                    ShellMarker::CommandFinished(exit) if self.started => {
                        progress.exit_code = Some(exit);
                        finished = true;
                        break;
                    }
                    ShellMarker::PromptReady => progress.prompt_cursor = cursor,
                    ShellMarker::CwdChanged(cwd) => progress.cwd = Some((cursor, cwd.into())),
                    _ => {}
                }
            }
        });
        !finished
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ShellMarker {
    CommandStarted(String),
    CommandFinished(i32),
    PromptReady,
    CwdChanged(String),
}

// Allow even a Windows extended path in a Cwd marker. This is a bound on
// incomplete OSC metadata only, never on the command or its output.
const MAX_MARKER_BYTES: usize = 128 * 1024;

pub(crate) fn drain_shell_markers(pending: &mut String, output: &str) -> Vec<ShellMarker> {
    const PREFIX: &str = "\x1b]633;";
    let mut markers = Vec::new();
    if pending.is_empty() && !output.contains('\x1b') {
        return markers;
    }
    pending.push_str(output);
    let mut cursor = 0;
    loop {
        let rest = &pending[cursor..];
        let Some(start) = rest.find(PREFIX) else {
            let keep = (1..PREFIX.len())
                .rev()
                .find(|n| rest.ends_with(&PREFIX[..*n]))
                .unwrap_or(0);
            cursor = pending.len() - keep;
            break;
        };
        cursor += start;
        let body = &pending[cursor + PREFIX.len()..];
        let Some(end) = body.find(['\x07', '\x1b', '\x18', '\x1a']) else {
            if body.len() > MAX_MARKER_BYTES {
                cursor = pending.len();
            }
            break;
        };
        let tail = &body[end..];
        let terminator_len = if tail.starts_with('\x07') {
            1
        } else if tail.starts_with("\x1b\\") {
            2
        } else if tail == "\x1b" && end <= MAX_MARKER_BYTES {
            break;
        } else {
            // A new escape or a cancellation abandons an incomplete marker.
            cursor += PREFIX.len() + end;
            continue;
        };
        cursor += PREFIX.len() + end + terminator_len;
        if end > MAX_MARKER_BYTES {
            continue;
        }
        let payload = &body[..end];
        if let Some(command_id) = payload.strip_prefix("B;") {
            markers.push(ShellMarker::CommandStarted(command_id.to_string()));
        } else if let Some(exit_code) = payload.strip_prefix("D;") {
            if let Ok(exit_code) = exit_code.parse::<i32>() {
                markers.push(ShellMarker::CommandFinished(exit_code));
            }
        } else if payload == "A" {
            markers.push(ShellMarker::PromptReady);
        } else if let Some(cwd) = payload.strip_prefix("P;Cwd=") {
            markers.push(ShellMarker::CwdChanged(cwd.to_string()));
        }
    }
    pending.drain(..cursor);
    markers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_status_survives_overflow_and_split_terminators() {
        let (mut tracker, mut changes) = CommandTracker::new("cmd");
        tracker.push("\x1b]633;P;Cwd=", 12);
        for _ in 0..128 {
            tracker.push(&"x".repeat(8192), 123);
        }
        assert!(tracker.fragment.len() <= MAX_MARKER_BYTES);
        tracker.push("\x1b]633;B;wrong\x07\x1b]633;D;0\x07", 150);
        assert_eq!(changes.borrow_and_update().exit_code, None);
        tracker.push("\x1b]633;B;cmd\x1b", 167);
        tracker.push("\\", 168);
        for _ in 0..32 {
            assert!(tracker.push(&"x".repeat(8192), 192));
        }
        assert!(!tracker.push("\x1b]633;D;7\x07\x1b]633;D;0\x07", 280_000));
        drop(tracker);
        assert_eq!(changes.borrow_and_update().exit_code, Some(7));
    }
}
