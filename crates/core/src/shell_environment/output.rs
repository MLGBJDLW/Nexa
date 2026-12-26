//! Agent-facing shell text. The terminal emulator still receives raw PTY data.
use encoding_rs::{Decoder, Encoding, UTF_8};

/// One filter per stream, so split CSI styling and OSC hyperlinks / command
/// markers never become part of a tool result. No control payload is buffered.
#[derive(Default)]
pub struct TerminalText {
    state: Escape,
}

#[derive(Default)]
enum Escape {
    #[default]
    Text,
    Start,
    Csi,
    ControlString,
    Terminator,
}

impl TerminalText {
    pub fn push(&mut self, text: &str) -> String {
        use Escape::*;
        let mut visible = String::with_capacity(text.len());
        for ch in text.chars() {
            self.state = match (&self.state, ch) {
                // Recover at the line boundary from a truncated control.
                (_, '\n') => {
                    visible.push(ch);
                    Text
                }
                (ControlString | Terminator, '\x07' | '\u{9c}') | (Terminator, '\\') => Text,
                (ControlString | Terminator, '\x1b') => Terminator,
                (ControlString | Terminator, _) => ControlString,
                (_, '\x1b') => Start,
                (Start, '[') | (Text, '\u{9b}') => Csi,
                (Start, ']' | 'P' | 'X' | '^' | '_') | (Text, '\u{9d}') => ControlString,
                (Start, ' '..='/') => Start,
                (Start, _) | (Csi, '@'..='~') => Text,
                (Csi, _) => Csi,
                (Text, _) => {
                    if ch == '\t' || !ch.is_control() {
                        visible.push(ch);
                    }
                    Text
                }
            };
        }
        visible
    }
}

/// Decode each pipe independently. Try UTF-8 first even on a legacy console.
/// An incomplete code point is carried into the next read, never interpreted
/// as evidence of a different code page.
#[derive(Default)]
pub(crate) struct ProcessDecoder {
    pending: Vec<u8>,
    started: bool,
    decoder: Option<Decoder>,
    visible: TerminalText,
}

impl ProcessDecoder {
    /// An empty slice signals EOF and flushes any pending scalar.
    pub(crate) fn push(&mut self, bytes: &[u8]) -> String {
        let last = bytes.is_empty();
        self.pending.extend_from_slice(bytes);
        let mut input = self.pending.as_slice();
        if !self.started {
            if !last
                && [b"\xef\xbb\xbf".as_slice(), b"\xff\xfe", b"\xfe\xff"]
                    .iter()
                    .any(|bom| input.len() < bom.len() && bom.starts_with(input))
            {
                return String::new();
            }
            self.started = true;
            if let Some((encoding, length)) = Encoding::for_bom(input) {
                input = &input[length..];
                self.decoder = Some(encoding.new_decoder_without_bom_handling());
            }
        }
        if self.decoder.is_none() {
            match std::str::from_utf8(input) {
                Ok(text) => {
                    let visible = self.visible.push(text);
                    self.pending.clear();
                    return visible;
                }
                Err(error) if !last && error.error_len().is_none() => {
                    let valid = error.valid_up_to();
                    let visible = self
                        .visible
                        .push(std::str::from_utf8(&input[..valid]).unwrap());
                    self.pending.drain(..valid);
                    return visible;
                }
                Err(_) => {
                    self.decoder = Some(legacy_encoding().new_decoder_without_bom_handling());
                }
            }
        }
        let decoder = self.decoder.as_mut().unwrap();
        let mut text = String::with_capacity(decoder.max_utf8_buffer_length(input.len()).unwrap());
        let (_, read, _) = decoder.decode_to_string(input, &mut text, last);
        debug_assert_eq!(read, input.len());
        self.pending.clear();
        self.visible.push(&text)
    }
}

fn legacy_encoding() -> &'static Encoding {
    #[cfg(windows)]
    {
        // Hidden commands have their own console. Its default OEM code page
        // can differ from the app's console and from a Windows ANSI file.
        // SAFETY: GetOEMCP takes no arguments and has no preconditions.
        match unsafe { windows::Win32::Globalization::GetOEMCP() } {
            932 => return encoding_rs::SHIFT_JIS,
            936 | 54936 => return encoding_rs::GB18030,
            949 => return encoding_rs::EUC_KR,
            950 => return encoding_rs::BIG5,
            866 => return encoding_rs::IBM866,
            _ => {}
        }
    }
    UTF_8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_byte_boundary_preserves_multilingual_text_and_discards_controls() {
        let styled = "de\x1b[7mscript\x1b[0mion: 中文窗口 · 가나다 🧪\r\n\x1b]8;;https://example.org\x1b\\链接\x1b]8;;\x07";
        let expected = "description: 中文窗口 · 가나다 🧪\n链接";
        let mut utf16 = vec![0xff, 0xfe];
        utf16.extend(styled.encode_utf16().flat_map(u16::to_le_bytes));
        for bytes in [
            styled.as_bytes(),
            format!("\u{feff}{styled}").as_bytes(),
            &utf16,
        ] {
            let mut decoder = ProcessDecoder::default();
            let mut rendered = String::new();
            for byte in bytes {
                rendered.push_str(&decoder.push(&[*byte]));
            }
            rendered.push_str(&decoder.push(&[]));
            assert_eq!(rendered, expected);
        }
        let mut decoder = ProcessDecoder {
            started: true,
            decoder: Some(encoding_rs::GB18030.new_decoder_without_bom_handling()),
            ..Default::default()
        };
        assert_eq!(decoder.push(&[0xd6]), "");
        assert_eq!(decoder.push(&[0xd0, 0xce]), "中");
        assert_eq!(decoder.push(&[0xc4]), "文");
        assert_eq!(decoder.push(&[]), "");
    }
}
