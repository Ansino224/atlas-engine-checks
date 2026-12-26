//! The result of a test run: one case per scenario (or per command for a native project), its
//! text lines, a JSON report and a `JUnit` XML report, both written by hand (no dependency).

use std::fmt::Write as _;

use atlas_core::AtlasError;

/// How a case ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Every step passed.
    Passed,
    /// A check, a query or a golden replay failed (exit code 1).
    Failed,
    /// The case could not run: a scenario that does not read, a project that does not load
    /// (exit code 2).
    Error,
    /// The case ran to its end, but a picture had nothing to be compared with: no reference for
    /// this adapter, or no adapter at all. Reported with its notice, never as passed; the exit
    /// code stays 0.
    Skipped,
}

impl Status {
    /// The word reports use: `passed`, `failed` or `error`.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Error => "error",
            Self::Skipped => "skipped",
        }
    }
}

/// One test case.
#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    /// The scenario's name.
    pub name: String,
    /// The file, relative to the project folder with forward slashes.
    pub file: String,
    /// How it ended.
    pub status: Status,
    /// The error of a failed case or a case that could not run, the notice of a skipped one.
    pub message: Option<String>,
    /// Ticks run.
    pub ticks: u64,
    /// The lines of its log steps, queries and run diagnostics, in order.
    pub log: Vec<String>,
}

impl Case {
    /// A notice: something the case could not compare. It is in the log, and a case that has not
    /// failed counts as skipped with its first notice as the message.
    pub(crate) fn notice(&mut self, notice: &AtlasError) {
        let text = notice.to_string();
        if self.status == Status::Passed {
            self.status = Status::Skipped;
            self.message = Some(text.clone());
        }
        if !self.log.contains(&text) {
            self.log.push(text);
        }
    }
}

/// Every case of a run, in the order they ran (sorted by file).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// The cases.
    pub cases: Vec<Case>,
}

/// Text as a JSON string.
fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Text inside an XML attribute or element.
fn xml(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // XML 1.0 has no other control characters than tab and line breaks.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

impl Report {
    /// The number of cases with `status`.
    #[must_use]
    pub fn count(&self, status: Status) -> usize {
        self.cases.iter().filter(|c| c.status == status).count()
    }

    /// Whether no case failed and every case could run (no case is a pass). A skipped case is
    /// neither: its notice is in the report.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.exit_code() == 0
    }

    /// The exit code: 0 when every case passed or was skipped with a notice, 2 when a case could not run, else 1.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        if self.count(Status::Error) > 0 {
            2
        } else {
            u8::from(self.count(Status::Failed) > 0)
        }
    }

    /// The JSON report: the counts, then every case with its file, status, ticks, message and
    /// log.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = format!(
            "{{\n  \"passed\": {},\n  \"failed\": {},\n  \"errors\": {},\n  \"skipped\": {},\n  \"cases\": [",
            self.count(Status::Passed),
            self.count(Status::Failed),
            self.count(Status::Error),
            self.count(Status::Skipped)
        );
        for (i, case) in self.cases.iter().enumerate() {
            let message = case
                .message
                .as_deref()
                .map_or("null".to_owned(), json_string);
            let log: Vec<String> = case.log.iter().map(|l| json_string(l)).collect();
            out.push_str(if i == 0 { "\n" } else { ",\n" });
            let _ = write!(
                out,
                "    {{ \"name\": {}, \"file\": {}, \"status\": \"{}\", \"ticks\": {}, \"message\": {message}, \"log\": [{}] }}",
                json_string(&case.name),
                json_string(&case.file),
                case.status.word(),
                case.ticks,
                log.join(", ")
            );
        }
        out.push_str(if self.cases.is_empty() {
            "]\n}\n"
        } else {
            "\n  ]\n}\n"
        });
        out
    }

    /// The `JUnit` XML report: one suite, one test case per case (the file is its class name),
    /// a `failure`, `error` or `skipped` element with the message, the log as `system-out`.
    #[must_use]
    pub fn to_junit(&self) -> String {
        let counts = format!(
            "tests=\"{}\" failures=\"{}\" errors=\"{}\" skipped=\"{}\"",
            self.cases.len(),
            self.count(Status::Failed),
            self.count(Status::Error),
            self.count(Status::Skipped)
        );
        let mut out = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites {counts}>\n  <testsuite name=\"atlas test\" {counts}>\n"
        );
        for case in &self.cases {
            let _ = writeln!(
                out,
                "    <testcase classname=\"{}\" name=\"{}\">",
                xml(&case.file),
                xml(&case.name)
            );
            let element = match case.status {
                Status::Passed => None,
                Status::Failed => Some("failure"),
                Status::Error => Some("error"),
                Status::Skipped => Some("skipped"),
            };
            if let Some(element) = element {
                let message = xml(case.message.as_deref().unwrap_or_default());
                let _ = writeln!(
                    out,
                    "      <{element} message=\"{message}\">{message}</{element}>"
                );
            }
            if !case.log.is_empty() {
                let _ = writeln!(
                    out,
                    "      <system-out>{}</system-out>",
                    xml(&case.log.join("\n"))
                );
            }
            out.push_str("    </testcase>\n");
        }
        out.push_str("  </testsuite>\n</testsuites>\n");
        out
    }

    /// The text lines of the run: one per case (`ok   <name>`, `FAIL <name>: <message>`,
    /// `ERR  <name>: <message>`, `SKIP <name>: <notice>`), then the summary line.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .cases
            .iter()
            .map(|case| match (&case.status, &case.message) {
                (Status::Passed, _) => format!("ok   {}", case.name),
                (Status::Failed, m) => {
                    format!("FAIL {}: {}", case.name, m.as_deref().unwrap_or_default())
                }
                (Status::Error, m) => {
                    format!("ERR  {}: {}", case.name, m.as_deref().unwrap_or_default())
                }
                (Status::Skipped, m) => {
                    format!("SKIP {}: {}", case.name, m.as_deref().unwrap_or_default())
                }
            })
            .collect();
        let n = self.cases.len();
        let mut summary = format!("atlas test: {n} case{}", if n == 1 { "" } else { "s" });
        for (status, word) in [
            (Status::Passed, "passed"),
            (Status::Failed, "failed"),
            (Status::Error, "could not run"),
            (Status::Skipped, "skipped"),
        ] {
            let k = self.count(status);
            if k > 0 {
                let _ = write!(summary, ", {k} {word}");
            }
        }
        lines.push(summary);
        lines
    }
}
