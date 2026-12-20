//! The manifest of a pack: the entry `manifest.atl`, what the runtime checks before it runs
//! (build-system design, section 6.2, contract item 2).
//!
//! ```text
//! //! atlas pack_manifest 1
//! {
//!   engine_version: "0.1.0",
//!   pack_version: 1,
//!   entry_scene: "scenes/main.atl",
//!   seed: 42,
//!   tick_rate: 60,
//!   features: ["audio", "physics"],
//!   assets: ["scenes/main.atl", "textures/rock.tex"],
//! }
//! ```
//!
//! `pack_version` and `assets` are written by the pack itself (the version of the layout and the
//! sorted paths of its other entries); the reader checks that they agree with the table.

use atlas_core::{err, Result};
use atlas_format::{parse, to_text, Document, Limits};
use atlas_reflect::Value;

use crate::errors::{PACK_MANIFEST_INVALID, PACK_MISSING_FEATURE, PACK_RUN_MISMATCH};
use crate::ProjectPath;

/// The document type of the manifest.
const DOC_TYPE: &str = "pack_manifest"; // fixed: the header of the manifest entry
/// The version of the manifest document.
const MANIFEST_VERSION: u32 = 1; // fixed: raised with the pack version and a fixture
/// The longest engine version text.
const MAX_ENGINE_VERSION: usize = 64; // fixed: far above any semantic version, bounds hostile text
/// The longest feature name.
const MAX_FEATURE: usize = 32; // fixed: far above the longest Cargo feature of the runtime
/// The keys of the manifest, in the order they are written.
const KEYS: [&str; 7] = [
    "engine_version",
    "pack_version",
    "entry_scene",
    "seed",
    "tick_rate",
    "features",
    "assets",
]; // fixed: the layout above

/// What the runtime checks before it runs a pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackManifest {
    /// The engine version that wrote the pack (printable ASCII, at most 64 characters).
    pub engine_version: String,
    /// The scene the game starts in, a path of an entry of the pack.
    pub entry_scene: String,
    /// The seed of the run.
    pub seed: u64,
    /// The fixed ticks per second, more than zero.
    pub tick_rate: u32,
    /// The engine features the game needs (`physics`, `audio`, `game-ui`, `lua`, `anim`...):
    /// lowercase letters, digits and `-`. A written pack holds them sorted, without repeats.
    pub features: Vec<String>,
}

impl PackManifest {
    /// Checks that every needed feature is in `available`; `file` names the pack.
    ///
    /// # Errors
    /// `ATL-PACK-0005` naming the first missing feature.
    pub fn check_features(&self, file: &str, available: &[&str]) -> Result<()> {
        match self
            .features
            .iter()
            .find(|feature| !available.contains(&feature.as_str()))
        {
            Some(feature) => Err(err!(PACK_MISSING_FEATURE, file = file, feature = feature)),
            None => Ok(()),
        }
    }

    /// Checks that the pack runs at the `seed` and `tick_rate` of this runtime; `file` names the
    /// pack.
    ///
    /// # Errors
    /// `ATL-PACK-0010` naming the first field that differs.
    pub fn check_run(&self, file: &str, seed: u64, tick_rate: u32) -> Result<()> {
        let differs = |what: &str, asked: u64, actual: u64| {
            Err(err!(
                PACK_RUN_MISMATCH,
                file = file,
                what = what,
                asked = asked,
                actual = actual
            ))
        };
        if self.seed != seed {
            return differs("seed", self.seed, seed);
        }
        if self.tick_rate != tick_rate {
            return differs("tick rate", u64::from(self.tick_rate), u64::from(tick_rate));
        }
        Ok(())
    }

    /// Checks the fields that do not depend on the table.
    fn validate(&self, file: &str) -> Result<()> {
        let invalid = |reason: String| err!(PACK_MANIFEST_INVALID, file = file, reason = reason);
        let version = &self.engine_version;
        if version.is_empty()
            || version.len() > MAX_ENGINE_VERSION
            || !version.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err(invalid(format!(
                "the engine version `{}` must be 1 to {MAX_ENGINE_VERSION} printable ASCII characters",
                version.escape_debug()
            )));
        }
        if ProjectPath::new(&self.entry_scene).is_err() {
            return Err(invalid(format!(
                "the entry scene `{}` is not a project path",
                self.entry_scene.escape_debug()
            )));
        }
        if self.tick_rate == 0 {
            return Err(invalid("the tick rate is 0".to_owned()));
        }
        if let Some(feature) = self.features.iter().find(|f| !is_feature(f)) {
            return Err(invalid(format!(
                "the feature `{}` must be 1 to {MAX_FEATURE} lowercase letters, digits or `-`, starting with a letter",
                feature.escape_debug()
            )));
        }
        Ok(())
    }

    /// The canonical text, with the features sorted and `assets` the sorted entry paths.
    pub(crate) fn to_text(&self, file: &str, pack_version: u32, assets: &[&str]) -> Result<String> {
        self.validate(file)?;
        let mut features: Vec<&str> = self.features.iter().map(String::as_str).collect();
        features.sort_unstable();
        features.dedup();
        let text = |s: &str| Value::Str(s.to_owned());
        let list = |items: &[&str]| Value::List(items.iter().map(|s| text(s)).collect());
        let value = Value::Struct(vec![
            (KEYS[0].into(), text(&self.engine_version)),
            (KEYS[1].into(), Value::UInt(u64::from(pack_version))),
            (KEYS[2].into(), text(&self.entry_scene)),
            (KEYS[3].into(), Value::UInt(self.seed)),
            (KEYS[4].into(), Value::UInt(u64::from(self.tick_rate))),
            (KEYS[5].into(), list(&features)),
            (KEYS[6].into(), list(assets)),
        ]);
        to_text(&Document::new(DOC_TYPE, MANIFEST_VERSION, value))
    }

    /// Reads the manifest of a pack of `pack_version` whose other entries are `assets`.
    pub(crate) fn parse(
        file: &str,
        text: &str,
        pack_version: u32,
        assets: &[&str],
    ) -> Result<Self> {
        let invalid = |reason: String| err!(PACK_MANIFEST_INVALID, file = file, reason = reason);
        let document = parse(file, text, &Limits::default())?;
        document.expect_version(file, MANIFEST_VERSION)?;
        if document.header.doc_type != DOC_TYPE {
            return Err(invalid(format!(
                "the document type is `{}`, not `{DOC_TYPE}`",
                document.header.doc_type
            )));
        }
        let Value::Struct(fields) = &document.value else {
            return Err(invalid("the content must be a struct".to_owned()));
        };
        let keys: Vec<&str> = fields.iter().map(|(key, _)| key.as_str()).collect();
        if keys != KEYS {
            return Err(invalid(format!(
                "the keys are {keys:?}, expected {KEYS:?} in that order"
            )));
        }
        let field = |index: usize| &fields[index].1;
        let text_of = |index: usize| match field(index) {
            Value::Str(text) => Ok(text.clone()),
            _ => Err(invalid(format!("`{}` must be text", KEYS[index]))),
        };
        let number = |index: usize| match field(index) {
            Value::UInt(n) => Ok(*n),
            Value::Int(n) => u64::try_from(*n)
                .map_err(|_| invalid(format!("`{}` must not be negative", KEYS[index]))),
            _ => Err(invalid(format!("`{}` must be a number", KEYS[index]))),
        };
        let texts = |index: usize| match field(index) {
            Value::List(items) => items
                .iter()
                .map(|item| match item {
                    Value::Str(text) => Ok(text.as_str()),
                    _ => Err(invalid(format!("`{}` must hold text", KEYS[index]))),
                })
                .collect::<Result<Vec<&str>>>(),
            _ => Err(invalid(format!("`{}` must be a list", KEYS[index]))),
        };
        if number(1)? != u64::from(pack_version) {
            return Err(invalid(format!(
                "it names pack version {}, and the pack has version {pack_version}",
                number(1)?
            )));
        }
        if texts(6)? != assets {
            return Err(invalid(
                "its asset list differs from the table of contents".to_owned(),
            ));
        }
        let features = texts(5)?;
        if features.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(invalid(
                "its features are not sorted without repeats".to_owned(),
            ));
        }
        let manifest = Self {
            engine_version: text_of(0)?,
            entry_scene: text_of(2)?,
            seed: number(3)?,
            tick_rate: u32::try_from(number(4)?)
                .map_err(|_| invalid("the tick rate is above the u32 range".to_owned()))?,
            features: features.into_iter().map(str::to_owned).collect(),
        };
        manifest.validate(file)?;
        Ok(manifest)
    }
}

/// A feature name: a lowercase letter, then lowercase letters, digits and `-`.
fn is_feature(name: &str) -> bool {
    name.len() <= MAX_FEATURE
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
