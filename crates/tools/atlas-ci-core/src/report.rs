//! What a check prints and how it ends. The conventions are the ones of the PowerShell scripts:
//! findings are lines on standard output, the last line is a summary, exit code 0 means pass,
//! 1 means at least one finding, 2 means the command could not run (usage or input error).

/// The result of one check: lines for standard output and whether it failed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    lines: Vec<String>,
    failed: bool,
    code: Option<u8>,
}

impl Report {
    /// An empty, passing report.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a line that does not change the verdict (summaries, notes).
    pub fn note(&mut self, line: impl Into<String>) {
        self.lines.push(line.into());
    }

    /// Adds a `warning: ` line; the verdict stays "pass".
    pub fn warn(&mut self, message: &str) {
        self.lines.push(format!("warning: {message}"));
    }

    /// Adds an `error: ` line and fails the check.
    pub fn error(&mut self, message: &str) {
        self.lines.push(format!("error: {message}"));
        self.failed = true;
    }

    /// Adds a finding printed exactly as given (each check keeps its own prefix) and fails.
    pub fn finding(&mut self, line: impl Into<String>) {
        self.lines.push(line.into());
        self.failed = true;
    }

    /// Fails the check without printing anything.
    pub fn fail(&mut self) {
        self.failed = true;
    }

    /// The lines for standard output, in the order they were added.
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// True when at least one finding failed the check.
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// Makes the process exit with `code` (a wrapped command passes its own code through); a
    /// non-zero code also fails the report.
    pub fn exit_with(&mut self, code: u8) {
        self.code = Some(code);
        if code != 0 {
            self.failed = true;
        }
    }

    /// The process exit code: 0 for a pass, 1 for a failure, or the code given to [`Report::exit_with`].
    pub fn exit_code(&self) -> u8 {
        if let Some(code) = self.code {
            return code;
        }
        u8::from(self.failed) // fixed: exit code 1 means findings
    }
}
