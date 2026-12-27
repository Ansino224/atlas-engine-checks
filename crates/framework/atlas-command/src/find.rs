//! `cmd.find`: search the registry.

use crate::dispatch::{Dispatcher, HostKind};
use crate::spec::{CommandSpec, Host, Presentation, Tier};

/// How much a hit says (about 8, 30 and 120 tokens).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// Id and flags only.
    Names,
    /// Plus the summary.
    Summary,
    /// Plus argument and result schemas.
    Schema,
}

/// One search hit.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// Command id.
    pub id: String,
    /// Summary (from `Summary` up).
    pub summary: Option<String>,
    /// Argument schema in compact form (`Schema` only).
    pub args: Option<String>,
    /// Result schema in compact form (`Schema` only).
    pub result: Option<String>,
    /// Capability tier.
    pub tier: Tier,
    /// Host need.
    pub host: Host,
    /// Exposed to remote clients.
    pub remote: bool,
    /// Whether this host can run it.
    pub available: bool,
    /// Why not, when it is not available.
    pub reason: Option<&'static str>,
    /// How the command presents itself (empty when it declared nothing).
    pub presentation: Presentation,
}

/// Points for one word of the query against one command.
fn score_word(spec: &CommandSpec, summary: &str, word: &str) -> u32 {
    if spec.id == word {
        100 // fixed: exact id beats any partial match
    } else if spec.id.split('.').any(|part| part == word) {
        50 // fixed: a whole name segment beats a substring
    } else if spec.id.contains(word) {
        30 // fixed: a substring of the id beats the summary
    } else if summary.contains(word) {
        10 // fixed: summary words rank last
    } else {
        0
    }
}

impl<S> Dispatcher<S> {
    /// `cmd.find`: every word of `query` must match the id or the summary; best first, then by id.
    /// An empty query lists everything by id.
    #[must_use]
    pub fn find(&self, query: &str, detail: Detail, limit: usize) -> Vec<Hit> {
        let lowered = query.to_lowercase();
        let words: Vec<&str> = lowered.split_whitespace().collect();
        let mut scored: Vec<(u32, &CommandSpec)> = Vec::new();
        for spec in self.registry.specs() {
            let summary = spec.summary.to_lowercase();
            let mut total = 0;
            let mut all = true;
            for word in &words {
                let points = score_word(spec, &summary, word);
                all &= points > 0;
                total += points;
            }
            if all {
                scored.push((total, spec));
            }
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
        scored
            .into_iter()
            .take(limit)
            .map(|(_, spec)| self.hit(spec, detail))
            .collect()
    }

    fn hit(&self, spec: &CommandSpec, detail: Detail) -> Hit {
        let missing = spec.host == Host::Editor && self.host == HostKind::Headless;
        Hit {
            id: spec.id.clone(),
            summary: (detail != Detail::Names).then(|| spec.summary.clone()),
            args: (detail == Detail::Schema).then(|| spec.args.to_string()),
            result: (detail == Detail::Schema).then(|| spec.result.to_string()),
            tier: spec.tier,
            host: spec.host,
            remote: spec.remote,
            available: !missing,
            reason: missing.then_some("needs editor host"),
            presentation: spec.presentation.clone(),
        }
    }
}
