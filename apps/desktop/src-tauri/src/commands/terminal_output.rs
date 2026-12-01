use std::io::{self, Read};
use std::sync::Mutex;
use tokio::sync::mpsc;
use tokio::time::{Duration, Instant};

use super::{append_terminal_output, TerminalOutputBuffer, TerminalTextDecoder};

const READ_BYTES: usize = 8192;
const EVENT_BYTES: usize = 64 * 1024;
const FRAME: Duration = Duration::from_millis(12);
pub(super) type Chunk = Result<String, String>;

pub(super) fn read(
    mut reader: impl Read,
    output: &Mutex<TerminalOutputBuffer>,
    chunks: &mpsc::Sender<Chunk>,
) -> io::Result<()> {
    let mut buffer = [0u8; READ_BYTES];
    let mut decoder = TerminalTextDecoder::default();
    loop {
        let result = reader.read(&mut buffer);
        if result
            .as_ref()
            .is_err_and(|error| error.kind() == io::ErrorKind::Interrupted)
        {
            continue;
        }
        let n = result.as_ref().copied().unwrap_or(0);
        let data = decoder.decode(&buffer[..n], n == 0);
        if !data.is_empty() {
            append_terminal_output(&mut output.lock().unwrap_or_else(|e| e.into_inner()), &data);
            if chunks.blocking_send(Ok(data)).is_err() {
                return Ok(());
            }
        }
        if n == 0 {
            return result.map(|_| ());
        }
    }
}

pub(super) async fn emit(
    mut receiver: mpsc::Receiver<Chunk>,
    mut send: impl FnMut(Chunk, u64, u64),
) {
    let mut next_emit = Instant::now();
    let mut cursor = 0_u64;
    let mut carry = None;
    loop {
        let message = match carry.take() {
            Some(message) => message,
            None => match receiver.recv().await {
                Some(message) => message,
                None => break,
            },
        };
        let mut data = match message {
            Ok(data) => data,
            Err(error) => {
                send(Err(error), cursor, cursor);
                break;
            }
        };
        // The first bytes after idle are delivered immediately. A burst flushes
        // at its byte limit or deadline even when the next PTY read blocks.
        while data.len() < EVENT_BYTES && Instant::now() < next_emit {
            match tokio::time::timeout_at(next_emit, receiver.recv()).await {
                Ok(Some(Ok(next))) if data.len() + next.len() <= EVENT_BYTES => {
                    data.push_str(&next)
                }
                Ok(Some(next)) => {
                    carry = Some(next);
                    break;
                }
                Ok(None) | Err(_) => break,
            }
        }
        // A full frame can arrive faster than the WebView can paint. Hold it
        // until its slot, applying backpressure through the bounded channel.
        // At EOF the last partial frame can be delivered immediately.
        if Instant::now() < next_emit
            && (carry.is_some() || !receiver.is_closed() || !receiver.is_empty())
        {
            tokio::time::sleep_until(next_emit).await;
        }
        let start = cursor;
        cursor = cursor.saturating_add(data.len() as u64);
        send(Ok(data), start, cursor);
        next_emit = Instant::now() + FRAME;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn first_character_is_immediate_and_trailing_output_flushes_while_shell_is_idle() {
        let (input, receiver) = mpsc::channel(8);
        let (events, mut output) = mpsc::unbounded_channel();
        let pump = tokio::spawn(emit(receiver, move |chunk, start, end| {
            events
                .send((chunk.unwrap(), start, end, Instant::now()))
                .unwrap();
        }));
        let started = Instant::now();
        input.send(Ok("λ".into())).await.unwrap();
        assert_eq!(output.recv().await.unwrap(), ("λ".into(), 0, 2, started));
        for text in ["終", "!", "\r\n"] {
            input.send(Ok(text.into())).await.unwrap();
        }
        tokio::task::yield_now().await;
        assert!(output.try_recv().is_err());
        tokio::time::advance(FRAME).await;
        assert_eq!(
            output.recv().await.unwrap(),
            ("終!\r\n".into(), 2, 8, started + FRAME)
        );
        tokio::time::advance(FRAME * 2).await;
        let resumed = Instant::now();
        input.send(Ok("x".into())).await.unwrap();
        assert_eq!(output.recv().await.unwrap(), ("x".into(), 8, 9, resumed));
        input.send(Ok("last".into())).await.unwrap();
        drop(input);
        assert_eq!(
            output.recv().await.unwrap(),
            ("last".into(), 9, 13, resumed)
        );
        pump.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn bulk_output_coalesces_exact_utf8_bytes_and_retains_the_snapshot_tail() {
        let text = format!("{}\x1b]633;D;0\x07", "abcd終".repeat(75_000));
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(0xe2); // A partial final code point is flushed exactly once at EOF.
        let expected = format!("{text}�");
        let buffer = std::sync::Arc::new(Mutex::new(TerminalOutputBuffer::default()));
        let writer = buffer.clone();
        let (input, receiver) = mpsc::channel(bytes.len() / READ_BYTES + 3);
        std::thread::spawn(move || read(&bytes[..], &writer, &input))
            .join()
            .unwrap()
            .unwrap();
        let mut delivered = String::new();
        let mut count = 0;
        let mut last = None;
        emit(receiver, |chunk, start, end| {
            let chunk = chunk.unwrap();
            assert!(chunk.len() <= EVENT_BYTES);
            assert_eq!(start, delivered.len() as u64);
            delivered.push_str(&chunk);
            assert_eq!(end, delivered.len() as u64);
            let now = Instant::now();
            if let Some(previous) = last {
                if delivered.len() < expected.len() {
                    assert!(now.duration_since(previous) >= FRAME);
                }
            }
            last = Some(now);
            count += 1;
        })
        .await;
        assert_eq!(delivered, expected);
        let retained = buffer.lock().unwrap();
        assert_eq!(retained.text, &expected[retained.start_cursor as usize..]);
        assert!(
            count <= expected.len().div_ceil(EVENT_BYTES - READ_BYTES) + 1,
            "{count} events"
        );
    }

    #[test]
    #[ignore = "runs the host shell through its native PTY"]
    fn native_shell_drains_all_output_through_the_batched_reader() {
        use portable_pty::{native_pty_system, CommandBuilder, PtySize};
        let pair = native_pty_system().openpty(PtySize::default()).unwrap();
        #[cfg(windows)]
        let mut command = CommandBuilder::new("cmd.exe");
        #[cfg(windows)]
        let scripts = tempfile::tempdir().unwrap();
        #[cfg(windows)]
        {
            std::fs::write(scripts.path().join("burst.cmd"), "@echo off\r\necho NEXA-PTY-FIRST\r\nfor /L %%i in (1,1,2048) do echo NEXA-PTY-LINE-%%i\r\necho NEXA-PTY-LAST\r\n").unwrap();
            command.cwd(scripts.path());
            command.args(["/D", "/Q", "/C", "burst.cmd"]);
        }
        #[cfg(not(windows))]
        let mut command = CommandBuilder::new("/bin/sh");
        #[cfg(not(windows))]
        command.args(["-c", "echo NEXA-PTY-FIRST; i=0; while [ \"$i\" -lt 2048 ]; do echo NEXA-PTY-LINE-$i; i=$((i+1)); done; echo NEXA-PTY-LAST"]);
        let mut child = pair.slave.spawn_command(command).unwrap();
        let mut killer = child.clone_killer();
        drop(pair.slave);
        let reader = pair.master.try_clone_reader().unwrap();
        #[cfg(windows)]
        let _console_input = {
            // ConPTY requests the initial cursor position before running the shell.
            use std::io::Write;
            let mut input = pair.master.take_writer().unwrap();
            input.write_all(b"\x1b[1;1R").unwrap();
            input.flush().unwrap();
            input
        };
        let status = std::thread::spawn(move || {
            let exit = child.wait().unwrap();
            drop(pair.master);
            exit
        });
        let buffer = std::sync::Arc::new(Mutex::new(TerminalOutputBuffer::default()));
        let retained = buffer.clone();
        let (input, receiver) = mpsc::channel(8);
        let reader = std::thread::spawn(move || read(reader, &retained, &input));
        let mut delivered = String::new();
        let mut count = 0;
        let result = tauri::async_runtime::block_on(async {
            tokio::time::timeout(
                Duration::from_secs(25),
                emit(receiver, |data, start, end| {
                    assert_eq!(start, delivered.len() as u64);
                    delivered.push_str(&data.unwrap());
                    assert_eq!(end, delivered.len() as u64);
                    count += 1;
                }),
            )
            .await
        });
        if result.is_err() {
            let _ = killer.kill();
        }
        result.expect("native PTY must drain");
        let status = status.join().unwrap();
        assert!(
            status.success(),
            "shell exited with {status:?}: {delivered:.300}"
        );
        reader.join().unwrap().unwrap();
        assert!(delivered.contains("NEXA-PTY-FIRST") && delivered.contains("NEXA-PTY-LAST"));
        let retained = buffer.lock().unwrap();
        assert_eq!(retained.text, delivered[retained.start_cursor as usize..]);
        eprintln!(
            "Native PTY delivered {} bytes in {count} ordered events",
            delivered.len()
        );
    }
}
