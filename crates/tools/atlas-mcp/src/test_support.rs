//! Helpers shared by the tests: a throwaway directory tree.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A directory removed when dropped.
pub struct TempTree {
    root: PathBuf,
}

impl TempTree {
    /// Creates an empty unique directory.
    pub fn new() -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("atlas-mcp-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("create the temporary directory");
        Self { root }
    }

    /// The directory.
    pub fn path(&self) -> &Path {
        &self.root
    }

    /// Writes a file (creating folders) relative to the directory.
    pub fn file(&self, rel: &str, body: &str) -> &Self {
        let full = self.root.join(rel);
        std::fs::create_dir_all(full.parent().expect("a file has a parent")).expect("mkdir");
        std::fs::write(full, body).expect("write the file");
        self
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A small documentation tree with one document of each kind.
pub fn sample_docs() -> TempTree {
    let t = TempTree::new();
    t.file(
        "docs/design/studio/studio-mcp.md",
        "# Studio MCP\n\nThe server reads the snow map.\nSecond line about Snow.\n",
    )
    .file(
        "docs/modules/atlas-alpha.md",
        "# `atlas-alpha`\n\nAlpha crate. Snow is mentioned once.\n",
    )
    .file(
        "docs/modules/atlas-beta.md",
        "# `atlas-beta`\n\nBeta crate.\n",
    )
    .file(
        "docs/adr/0001-first.md",
        "# ADR 0001: first decision\n\nWe decided.\n",
    )
    .file(
        "docs/errors/codes/ATL-SIM-0008.md",
        "# ATL-SIM-0008\n\nThe ordering constraints form a cycle.\n",
    )
    .file(
        "docs/reference/settings.md",
        concat!(
            "# Settings reference\n\n## boot\n\n",
            "| Key | Type | Default | Range or choices | Unit | Scope | Applies | Flags | Description |\n",
            "|---|---|---|---|---|---|---|---|---|\n",
            "| `boot.seed` | integer | `0` |  |  | simulation | restart | not for end users | Simulation seed |\n",
            "| `boot.mode` | text | `a` | a, b |  | engine | restart |  | Mode: `a` \\| `b` |\n\n",
            "## collision\n\n",
            "| Key | Type | Default | Range or choices | Unit | Scope | Applies | Flags | Description |\n",
            "|---|---|---|---|---|---|---|---|---|\n",
            "| `collision.margin` | float | `8` | 1 to 64 |  | engine | next tick |  | Margin |\n",
        ),
    )
    .file("docs/plans/2026-plan.md", "no heading here\n")
    .file("docs/notes.txt", "not markdown")
    .file(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*/*\"]\n",
    )
    .file(
        "crates/core/atlas-alpha/Cargo.toml",
        concat!(
            "[package]\nname = \"atlas-alpha\"\nversion.workspace = true\n\n",
            "[dependencies]\nname = \"not-this\"\n\n",
            "[package.metadata.atlas]\ntier = 0\nfamily = \"core\"\nstatus = \"stable\"\n\n",
            "[lints]\nworkspace = true\n",
        ),
    )
    .file(
        "crates/tools/atlas-beta/Cargo.toml",
        concat!(
            "[package]\nname = \"atlas-beta\"\n\n",
            "[package.metadata.atlas]\ntier = 5\nfamily = \"tool\"\nstatus = \"experimental\"\n",
        ),
    )
    .file(
        "crates/tools/atlas-gamma/Cargo.toml",
        "[package]\nname = \"atlas-gamma\"\n\n[package.metadata.atlas]\ntier = 5\nfamily = \"tool\"\nstatus = \"preview\"\n",
    );
    t
}
