//! Streaming OSC 7501 Program Status Protocol parser.
//!
//! Programs report `ESC ] 7501 ; state=...:title=... ST` (BEL or `ESC \`).
//! The parser is independent of the terminal backend and never stores more
//! than one bounded sequence, so arbitrary PTY output cannot grow memory.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use lapis_desktop::services::{Osc7501Kind, Osc7501State};

/// Longest accepted OSC sequence, from `ESC ]` through its terminator.
pub(crate) const MAX_SEQUENCE_BYTES: usize = 4096;
/// Longest accepted label, counted in Unicode scalar values after stripping controls.
pub(crate) const MAX_LABEL_CHARS: usize = 120;

/// Incremental OSC 7501 scanner. Feed arbitrary chunks; complete reports are returned in order.
#[derive(Debug, Default)]
pub(crate) struct Osc7501Parser {
    state: Scan,
    body: Vec<u8>,
    overflow: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Scan {
    #[default]
    Ground,
    Esc,
    Osc,
    OscEsc,
}

impl Osc7501Parser {
    /// Construct an empty parser.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Feed one chunk of terminal bytes and return every valid OSC 7501 report it completed.
    pub(crate) fn feed(&mut self, bytes: &[u8]) -> Vec<Osc7501State> {
        let mut out = Vec::new();
        for &byte in bytes {
            self.state = match self.state {
                Scan::Ground => {
                    if byte == 0x1b {
                        Scan::Esc
                    } else {
                        Scan::Ground
                    }
                }
                Scan::Esc => self.esc(byte),
                Scan::Osc => self.osc(byte, &mut out),
                Scan::OscEsc => self.osc_esc(byte, &mut out),
            };
        }
        out
    }

    fn esc(&mut self, byte: u8) -> Scan {
        match byte {
            b']' => {
                self.body.clear();
                self.overflow = false;
                Scan::Osc
            }
            0x1b => Scan::Esc,
            _ => Scan::Ground,
        }
    }

    fn osc(&mut self, byte: u8, out: &mut Vec<Osc7501State>) -> Scan {
        match byte {
            0x07 => {
                self.finish(out);
                Scan::Ground
            }
            0x1b => Scan::OscEsc,
            _ => {
                if !self.overflow {
                    if self.body.len() >= MAX_SEQUENCE_BYTES {
                        self.overflow = true;
                        self.body.clear();
                    } else {
                        self.body.push(byte);
                    }
                }
                Scan::Osc
            }
        }
    }

    fn osc_esc(&mut self, byte: u8, out: &mut Vec<Osc7501State>) -> Scan {
        match byte {
            b'\\' => {
                self.finish(out);
                Scan::Ground
            }
            0x1b => Scan::OscEsc,
            _ => {
                self.body.clear();
                self.overflow = false;
                Scan::Ground
            }
        }
    }

    fn finish(&mut self, out: &mut Vec<Osc7501State>) {
        let body = std::mem::take(&mut self.body);
        let overflow = std::mem::replace(&mut self.overflow, false);
        if overflow {
            return;
        }
        let Some(payload) = body.strip_prefix(b"7501;") else { return };
        if let Some(state) = parse_report(payload) {
            out.push(state);
        }
    }
}

#[derive(Default)]
struct ReportFields {
    kind: Option<Osc7501Kind>,
    label: Option<(String, bool)>,
    title: Option<(String, bool)>,
    message: Option<(String, bool)>,
}

impl ReportFields {
    fn push(&mut self, key: &str, value: &str) {
        if value.is_empty() {
            return;
        }
        match key {
            "state" => self.kind = parse_state(value),
            "label" => self.label = Some((value.to_string(), false)),
            "title" => self.title = Some((value.to_string(), true)),
            "msg" => self.message = Some((value.to_string(), true)),
            _ => {}
        }
    }
}

fn parse_state(value: &str) -> Option<Osc7501Kind> {
    match value {
        "idle" => Some(Osc7501Kind::Idle),
        "working" => Some(Osc7501Kind::Working),
        "blocked" => Some(Osc7501Kind::Blocked),
        "done" => Some(Osc7501Kind::Done),
        "error" | "failed" => Some(Osc7501Kind::Failed),
        _ => None,
    }
}

fn decode_field(value: &str) -> String {
    let bytes = STANDARD.decode(value).or_else(|_| STANDARD_NO_PAD.decode(value));
    match bytes {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => value.to_string(),
    }
}

fn parse_report(body: &[u8]) -> Option<Osc7501State> {
    let text = std::str::from_utf8(body).ok()?;
    let mut fields = ReportFields::default();
    for field in text.split(':') {
        let Some((key, value)) = field.split_once('=') else { continue };
        fields.push(key, value);
    }
    let kind = fields.kind?;
    let label = fields.label.or(fields.title).or(fields.message).and_then(|(raw, encoded)| {
        let text = if encoded { decode_field(&raw) } else { raw };
        let clean: String = text.chars().filter(|c| !c.is_control()).take(MAX_LABEL_CHARS).collect();
        (!clean.is_empty()).then_some(clean)
    });
    Some(Osc7501State { kind, label })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(kind: Osc7501Kind, label: Option<&str>) -> Osc7501State {
        Osc7501State { kind, label: label.map(str::to_string) }
    }

    fn bel(sequence: &str) -> Vec<u8> {
        let mut bytes = b"\x1b]7501;".to_vec();
        bytes.extend_from_slice(sequence.as_bytes());
        bytes.push(0x07);
        bytes
    }

    fn st(sequence: &str) -> Vec<u8> {
        let mut bytes = b"\x1b]7501;".to_vec();
        bytes.extend_from_slice(sequence.as_bytes());
        bytes.extend_from_slice(b"\x1b\\");
        bytes
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn parses_bel_and_st_terminators_with_all_states() {
        let mut parser = Osc7501Parser::new();
        let cases = [
            ("state=idle", Osc7501Kind::Idle),
            ("state=working:label=Build", Osc7501Kind::Working),
            ("state=blocked:label=Approve?", Osc7501Kind::Blocked),
            ("state=done:label=Done", Osc7501Kind::Done),
            ("state=failed:label=Oops", Osc7501Kind::Failed),
            ("state=error:label=Broken", Osc7501Kind::Failed),
        ];
        for (i, (body, kind)) in cases.iter().enumerate() {
            let bytes = if i % 2 == 0 { bel(body) } else { st(body) };
            let got = parser.feed(&bytes);
            let expected = if i == 0 {
                report(*kind, None)
            } else {
                let text = body.split_once("label=").map(|(_, l)| l).unwrap_or("");
                report(*kind, Some(text))
            };
            assert_eq!(got, vec![expected], "case {body}");
        }
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn chunked_feeds_and_multiple_reports_preserve_order() {
        let mut stream = Vec::new();
        stream.extend_from_slice(&bel("state=working:label=One"));
        stream.extend_from_slice(&st("state=done:label=Two"));
        let mut parser = Osc7501Parser::new();
        let mut got = Vec::new();
        for chunk in stream.chunks(3) {
            got.extend(parser.feed(chunk));
        }
        assert_eq!(
            got,
            vec![report(Osc7501Kind::Working, Some("One")), report(Osc7501Kind::Done, Some("Two"))]
        );
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn decodes_base64_title_and_msg_and_prefers_title() {
        let title = STANDARD.encode("Compiling");
        let msg = STANDARD.encode("A longer message");
        let mut parser = Osc7501Parser::new();
        let body = format!("state=working:msg={msg}:title={title}");
        assert_eq!(parser.feed(&bel(&body)), vec![report(Osc7501Kind::Working, Some("Compiling"))]);
        assert_eq!(
            parser.feed(&bel("state=working:msg=QnVpbGRpbmc")),
            vec![report(Osc7501Kind::Working, Some("Building"))]
        );
        assert_eq!(
            parser.feed(&bel("state=working:msg=not-base64!")),
            vec![report(Osc7501Kind::Working, Some("not-base64!"))]
        );
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn strips_control_characters_and_caps_label_at_120_chars() {
        let long = format!("state=done:label={}", "é".repeat(200));
        let mut parser = Osc7501Parser::new();
        let got = parser.feed(&bel(&long));
        let label = got.first().expect("report").label.as_deref().unwrap();
        assert_eq!(label.chars().count(), MAX_LABEL_CHARS);
        let got = parser.feed(&bel("state=blocked:label=A\u{0001}B\u{0002}C\u{0003}D"));
        assert_eq!(got, vec![report(Osc7501Kind::Blocked, Some("ABCD"))]);
        let empty = parser.feed(&bel("state=idle:label=\u{0001}"));
        assert_eq!(empty, vec![report(Osc7501Kind::Idle, None)]);
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn ignores_other_osc_invalid_reports_and_overflow() {
        let mut parser = Osc7501Parser::new();
        let ignored = b"\x1b]0;title\x07\x1b]7501;label=no-state\x07\x1b]7501;state=bogus:label=x\x07plain\x1b]7501;no_state=1:toooooooooooooooo=1\x07";
        assert!(parser.feed(ignored).is_empty());
        assert!(parser.feed(b"\x1b]7501;state=working:label=ok\x1b").is_empty());
        let mut huge = b"\x1b]7501;state=working:label=".to_vec();
        huge.extend(std::iter::repeat_n(b'x', MAX_SEQUENCE_BYTES + 10));
        huge.push(0x07);
        assert!(parser.feed(&huge).is_empty());
        assert_eq!(
            parser.feed(&bel("state=done:label=after-overflow")),
            vec![report(Osc7501Kind::Done, Some("after-overflow"))]
        );
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn last_valid_duplicate_state_wins_and_clear_is_not_a_status() {
        let mut parser = Osc7501Parser::new();
        assert_eq!(
            parser.feed(&bel("state=working:unknown=ignored:state=blocked:label=Wait")),
            vec![report(Osc7501Kind::Blocked, Some("Wait"))]
        );
        assert!(parser.feed(&bel("state=working:label=a:b=c:state=clear")).is_empty());
        assert!(parser.feed(b"\x1b]7501;state=working\x1bX").is_empty());
        assert_eq!(
            parser.feed(b"\x1b\x1b]7501;state=done:label=double\x07"),
            vec![report(Osc7501Kind::Done, Some("double"))]
        );
        assert_eq!(
            parser.feed(b"\x1b]7501;state=done:label=st-double\x1b\x1b\\"),
            vec![report(Osc7501Kind::Done, Some("st-double"))]
        );
        assert_eq!(parser.feed(&bel("state=working:state=")), vec![report(Osc7501Kind::Working, None)]);
        assert_eq!(
            parser.feed(&bel("state=working:title=:msg=QnVpbGRpbmc")),
            vec![report(Osc7501Kind::Working, Some("Building"))]
        );
    }
}
