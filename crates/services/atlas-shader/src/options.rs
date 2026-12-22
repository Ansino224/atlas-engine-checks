//! The options of a material type (shader-system D4, SH-5): the features of a surface a material
//! turns on, how each one is in the shader, the bits their values take, and the features of the
//! engine a project leaves out.
//!
//! An option is a choice among a few: a flag, one name of a list or a small whole number. What a
//! material chose is a word of bits ([`MaterialType::option_bits`]) that is always in the block of
//! the material, so a shader that reads it there draws every material of the type (the root
//! variant), and the bits of the options built into a pipeline are in its key.

use std::collections::BTreeSet;

use atlas_core::Result;

use crate::compose::Composed;
use crate::material::{check_names, invalid_material, is_name, MaterialType};
use crate::variants::Budget;

/// The mode of an option whose type names none: **the one place that says it**.
///
/// `cargo bench -p atlas-render --bench shader_modes` decides it (the rule in D4 of
/// `docs/design/rendering/shader-system.md`), and its table is not measured on a card yet. Until
/// then a choice is a constant of the pipeline: the compiler folds it as it folds text, and one
/// shader module serves every choice. Two figures would change it: a `dynamic` column at most 3 %
/// over the fastest of its row makes it [`OptionMode::Dynamic`]; a `specialize` column more than
/// 2 % over `static`, or a next variant that builds slower, makes it [`OptionMode::Static`].
pub const DEFAULT_MODE: OptionMode = OptionMode::Specialize; // fixed: D4, waits for the figures of SH-3

/// The most choices of one option; more is a parameter, not a shader.
pub const MAX_CHOICES: u32 = 64; // fixed: six bits of the word
/// The bits the options of a type may take together.
pub const MAX_OPTION_BITS: u32 = 32; // fixed: one word of the block and of the pipeline key

/// How an option is in the shader. A later one makes fewer pipelines and may cost more to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OptionMode {
    /// Text that is there or not: a shader module and its pipelines per choice.
    Static,
    /// A constant of the pipeline: pipelines per choice, one shader module.
    Specialize,
    /// A value of the material's block: nothing per choice, a branch in the shader.
    Dynamic,
}

impl OptionMode {
    /// Every mode with its name in a document.
    pub const NAMES: [(&'static str, Self); 3] = [
        ("static", Self::Static),
        ("specialize", Self::Specialize),
        ("dynamic", Self::Dynamic),
    ]; // fixed: the document format

    /// Its name in a document.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Specialize => "specialize",
            Self::Dynamic => "dynamic",
        }
    }
}

/// What an option chooses among.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptionKind {
    /// On or off.
    Bool,
    /// One of these names.
    Enum(Vec<String>),
    /// A whole number from `min` to `max`.
    Range {
        /// The least.
        min: u32,
        /// The most.
        max: u32,
    },
}

impl OptionKind {
    /// How many choices there are.
    #[must_use]
    pub fn choices(&self) -> u32 {
        match self {
            Self::Bool => 2,
            Self::Enum(names) => u32::try_from(names.len()).unwrap_or(u32::MAX),
            Self::Range { min, max } => max.saturating_sub(*min).saturating_add(1),
        }
    }

    /// The bits a choice takes.
    fn width(&self) -> u32 {
        u32::BITS - self.choices().saturating_sub(1).leading_zeros()
    }

    /// The choice as a document writes it.
    #[must_use]
    pub fn text(&self, choice: u32) -> String {
        match self {
            Self::Bool => (choice != 0).to_string(),
            Self::Enum(names) => names.get(choice as usize).cloned().unwrap_or_default(),
            Self::Range { min, .. } => min.saturating_add(choice).to_string(),
        }
    }

    /// The choice that `text` writes.
    #[must_use]
    pub fn choice(&self, text: &str) -> Option<u32> {
        (0..self.choices().min(MAX_CHOICES)).find(|choice| self.text(*choice) == text)
    }
}

/// One option of a material type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderOption {
    /// The stable id, what a material says.
    pub id: String,
    /// The name, what the surface reads: `option_<name>()`, and `@if(<name>)` for a flag or
    /// `@if(<name>_<choice>)` for one of a list.
    pub name: String,
    /// What it chooses among.
    pub kind: OptionKind,
    /// The choice of a material that does not say one, counted from 0.
    pub default: u32,
    /// How important it is that it costs nothing to draw: the lowest is the last to be demoted.
    pub rank: u32,
    /// What its author thinks it costs as a branch; among equal ranks the cheapest is demoted first.
    pub cost: u32,
    /// How it is in the shader while the variants of the type fit their budget.
    pub mode: OptionMode,
    /// It keeps its mode: a budget it does not fit is an error, not a demotion.
    pub pinned: bool,
    /// The feature it needs; a project that leaves the feature out has no such option.
    pub feature: Option<String>,
}

impl ShaderOption {
    /// The flags `@if` may name, each with the choice it stands for; none for a number.
    pub(crate) fn flags(&self) -> Vec<(String, u32)> {
        match &self.kind {
            OptionKind::Bool => vec![(self.name.clone(), 1)],
            OptionKind::Enum(names) => (0..)
                .zip(names)
                .map(|(choice, value)| (format!("{}_{value}", self.name), choice))
                .collect(),
            OptionKind::Range { .. } => Vec::new(),
        }
    }

    /// The choice of a stripped option: a flag is off, another one its default.
    #[must_use]
    pub fn off(&self) -> u32 {
        match self.kind {
            OptionKind::Bool => 0,
            _ => self.default,
        }
    }
}

/// The features a project lets its materials use (`render.shader.features`); every one by default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Features(Option<BTreeSet<String>>);

impl Features {
    /// Only `names`.
    #[must_use]
    pub fn only(names: impl IntoIterator<Item = String>) -> Self {
        Self(Some(names.into_iter().collect()))
    }

    /// Whether the project lets a material use `name`.
    #[must_use]
    pub fn allows(&self, name: &str) -> bool {
        self.0.as_ref().is_none_or(|names| names.contains(name))
    }
}

/// What a project says of its shaders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShaderRules {
    /// The features its materials may use.
    pub features: Features,
    /// The most variants and pipelines of one type.
    pub budget: Budget,
}

impl ShaderRules {
    /// The rules of a project that allows `features` (`None` for every one) and these budgets of
    /// a type.
    #[must_use]
    pub fn new(features: Option<&[String]>, variants: u32, pipelines: u32) -> Self {
        Self {
            features: features.map_or_else(Features::default, |names| {
                Features::only(names.iter().cloned())
            }),
            budget: Budget {
                variants,
                pipelines,
            },
        }
    }
}

impl MaterialType {
    /// The type with `options`.
    ///
    /// # Errors
    /// `ATL-MATERIAL-0001` for an id or a name that is there twice or is no name, a list with
    /// fewer than two choices or more than [`MAX_CHOICES`], a default that is no choice, two
    /// options that give `@if` the same flag, or more than [`MAX_OPTION_BITS`] bits.
    pub fn with_options(mut self, options: Vec<ShaderOption>) -> Result<Self> {
        let file = self.file().to_owned();
        let pairs = options.iter().map(|o| (o.id.as_str(), o.name.as_str()));
        check_names(&file, "options", pairs)?;
        let mut flags = BTreeSet::from(["true".to_owned(), "false".to_owned()]);
        let mut bits = 0;
        for (index, option) in options.iter().enumerate() {
            let refuse = |key: &str, reason: &str| {
                Err(invalid_material(
                    &file,
                    &format!("options[{index}].{key}"),
                    reason,
                ))
            };
            let choices = option.kind.choices();
            if !(2..=MAX_CHOICES).contains(&choices) {
                let key = match option.kind {
                    OptionKind::Range { .. } => "range",
                    _ => "values",
                };
                let reason = format!("there are {choices} choices, and it is 2 to {MAX_CHOICES}");
                return refuse(key, &reason);
            }
            if let OptionKind::Enum(names) = &option.kind {
                let distinct: BTreeSet<&String> = names.iter().collect();
                if distinct.len() != names.len() || !names.iter().all(|name| is_name(name)) {
                    let reason =
                        "each is there once, a small letter, then small letters, digits and `_`";
                    return refuse("values", reason);
                }
            }
            if option.default >= choices {
                return refuse("default", "it is not one of the choices");
            }
            for (flag, _) in option.flags() {
                if !flags.insert(flag.clone()) {
                    let reason = format!("`@if({flag})` would stand for two things");
                    return refuse("name", &reason);
                }
            }
            bits += option.kind.width();
        }
        if bits > MAX_OPTION_BITS {
            let reason =
                format!("their choices take {bits} bits, and the most is {MAX_OPTION_BITS}");
            return Err(invalid_material(&file, "options", &reason));
        }
        self.options = options;
        Ok(self)
    }

    /// The type of a project that allows `features`: an option whose feature is left out has no
    /// bits, no variant and no place in a key, and its code is compiled out.
    #[must_use]
    pub fn stripped(mut self, features: &Features) -> Self {
        let options = std::mem::take(&mut self.options);
        let allowed = |o: &ShaderOption| o.feature.as_ref().is_none_or(|f| features.allows(f));
        let (kept, left_out): (Vec<_>, Vec<_>) = options.into_iter().partition(allowed);
        self.options = kept;
        self.left_out.extend(left_out);
        self
    }

    /// The options, in the order of their bits.
    #[must_use]
    pub fn options(&self) -> &[ShaderOption] {
        &self.options
    }

    /// The options the project left out.
    #[must_use]
    pub fn left_out(&self) -> &[ShaderOption] {
        &self.left_out
    }

    /// Where the bits of option `index` start.
    pub(crate) fn option_shift(&self, index: usize) -> u32 {
        self.options
            .iter()
            .take(index)
            .map(|o| o.kind.width())
            .sum()
    }

    /// The bits of option `index`, from the lowest.
    pub(crate) fn option_low_mask(&self, index: usize) -> u32 {
        let width = self.options.get(index).map_or(0, |o| o.kind.width());
        1_u32.checked_shl(width).map_or(u32::MAX, |one| one - 1)
    }

    /// The bits of option `index` where they are in the word.
    pub(crate) fn option_mask(&self, index: usize) -> u32 {
        let shift = self.option_shift(index);
        self.option_low_mask(index).checked_shl(shift).unwrap_or(0)
    }

    /// The word of `choices`, one per option; a missing one, and one that is no choice, is the
    /// default.
    #[must_use]
    pub fn option_bits(&self, choices: &[u32]) -> u32 {
        let mut word = 0;
        for (index, option) in self.options.iter().enumerate() {
            let said = choices.get(index).copied();
            let choice = said
                .filter(|choice| *choice < option.kind.choices())
                .unwrap_or(option.default);
            word |= choice.checked_shl(self.option_shift(index)).unwrap_or(0);
        }
        word
    }

    /// The choice of option `index` in a word.
    #[must_use]
    pub fn choice(&self, index: usize, bits: u32) -> u32 {
        let shifted = bits.checked_shr(self.option_shift(index)).unwrap_or(0);
        shifted & self.option_low_mask(index)
    }

    /// A word as text, `o_moss=true,o_quality=high`; `-` for a type without options.
    #[must_use]
    pub fn describe_options(&self, bits: u32) -> String {
        let said: Vec<String> = self
            .options
            .iter()
            .enumerate()
            .map(|(index, o)| format!("{}={}", o.id, o.kind.text(self.choice(index, bits))))
            .collect();
        if said.is_empty() {
            "-".to_owned()
        } else {
            said.join(",")
        }
    }

    /// The word [`MaterialType::describe_options`] wrote; `None` for a text that is not exactly
    /// one of this type, such as one of a type that has other options since.
    #[must_use]
    pub fn read_options(&self, text: &str) -> Option<u32> {
        let mut choices = Vec::new();
        if !self.options.is_empty() {
            let mut said = text.split(',');
            for option in &self.options {
                let (id, choice) = said.next()?.split_once('=')?;
                choices.push(option.kind.choice(choice).filter(|_| id == option.id)?);
            }
        }
        let bits = self.option_bits(&choices);
        (self.describe_options(bits) == text).then_some(bits)
    }

    /// The ids of the options that the modules of `composed`, the root variant, do not read:
    /// neither an `@if` nor a call names them, so each choice of one draws the same.
    #[must_use]
    pub fn unread_options(&self, composed: &Composed) -> Vec<String> {
        let read = |option: &ShaderOption| {
            let call = format!("option_{}(", option.name);
            // The first is the declaration.
            composed.text().matches(&call).nth(1).is_some()
                || (option.flags().iter()).any(|(flag, _)| composed.named_options().contains(flag))
        };
        let unread = self.options.iter().filter(|option| !read(option));
        unread.map(|option| option.id.clone()).collect()
    }

    /// The mode each option asks for.
    #[must_use]
    pub fn option_modes(&self) -> Vec<OptionMode> {
        self.options.iter().map(|o| o.mode).collect()
    }

    /// The modes of the root variant, which draws every material of the type.
    #[must_use]
    pub fn root_modes(&self) -> Vec<OptionMode> {
        vec![OptionMode::Dynamic; self.options.len()]
    }

    /// The bits of the options whose mode is one of `of`.
    #[must_use]
    pub fn mode_mask(&self, modes: &[OptionMode], of: &[OptionMode]) -> u32 {
        (0..self.options.len())
            .zip(modes)
            .filter(|(_, mode)| of.contains(mode))
            .fold(0, |mask, (index, _)| mask | self.option_mask(index))
    }

    /// The pipeline constants of the variant of `bits`: the name of each `specialize` option in
    /// the shader and its value.
    #[must_use]
    pub fn option_constants(&self, modes: &[OptionMode], bits: u32) -> Vec<(String, f64)> {
        let all = self.options.iter().zip(modes).enumerate();
        all.filter(|(_, (_, mode))| **mode == OptionMode::Specialize)
            .map(|(index, (option, _))| {
                let value = f64::from(option.value(self.choice(index, bits)));
                (option.constant(), value)
            })
            .collect()
    }
}

impl ShaderOption {
    /// The number the shader reads for `choice`.
    pub(crate) fn value(&self, choice: u32) -> u32 {
        match self.kind {
            OptionKind::Range { min, .. } => min.saturating_add(choice),
            _ => choice,
        }
    }

    /// The name of its `override` in the shader.
    pub(crate) fn constant(&self) -> String {
        format!("chosen_{}", self.name)
    }
}
