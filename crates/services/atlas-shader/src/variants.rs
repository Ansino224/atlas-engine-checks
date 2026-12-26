//! Which variants of a material type exist (shader-system D4, SH-5): only what the materials of
//! the project choose, inside a budget. A type over its budget has its least important options
//! demoted, to a constant of the pipeline and then to a branch, and the report says which.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use atlas_core::{AtlasError, Diagnostic, ErrorInfo, Location, Result};

use crate::errors::{OVER_BUDGET, PINNED_OPTION};
use crate::material::MaterialType;
use crate::options::OptionMode;

/// The most a type may have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// Shader modules (`render.shader.variant_budget`).
    pub variants: u32,
    /// Pipelines (`render.shader.pipeline_budget`).
    pub pipelines: u32,
}

impl Default for Budget {
    /// 64 modules and 256 pipelines.
    fn default() -> Self {
        Self {
            variants: 64,
            pipelines: 256,
        }
    }
}

/// An option that is not in the mode its type asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Demotion {
    /// Its place among the options of the type.
    pub option: usize,
    /// The mode it asks for.
    pub from: OptionMode,
    /// The mode it has.
    pub to: OptionMode,
}

/// The variants of one type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The mode of each option.
    pub modes: Vec<OptionMode>,
    /// What was demoted, in the order it was.
    pub demoted: Vec<Demotion>,
    /// The bits of each shader module, the ones of the options that are not text at 0.
    pub modules: BTreeSet<u32>,
    /// The bits of each set of pipelines, the ones of the `dynamic` options at 0.
    pub variants: BTreeSet<u32>,
    /// How many pipelines a variant has.
    pub set: u32,
}

impl Plan {
    /// How many pipelines there are.
    #[must_use]
    pub fn pipelines(&self) -> u32 {
        count(&self.variants).saturating_mul(self.set)
    }

    /// How many times more variants there are because option `index` is not `dynamic`: 1 for one
    /// that makes none.
    #[must_use]
    pub fn share_of(&self, ty: &MaterialType, index: usize) -> f64 {
        let without = ty.option_mask(index);
        let rest: BTreeSet<u32> = self.variants.iter().map(|bits| bits & !without).collect();
        f64::from(count(&self.variants)) / f64::from(count(&rest).max(1))
    }
}

/// One pipeline set that exists: the options built into it, and their bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Baked {
    /// The bits of the options built in; the others are read from the material.
    pub mask: u32,
    /// Their choices.
    pub bits: u32,
}

fn count(set: &BTreeSet<u32>) -> u32 {
    u32::try_from(set.len()).unwrap_or(u32::MAX)
}

fn budget_error(def: &ErrorInfo, ty: &MaterialType, params: &[(&str, String)]) -> AtlasError {
    let mut all = vec![("path", ty.file().to_owned())];
    all.extend(params.iter().cloned());
    AtlasError::coded(Diagnostic::new(def, &all).at(Location::new(ty.file(), 1, 1)))
}

impl MaterialType {
    /// The variants that `used` (the word of each material's options) needs, each with `set`
    /// pipelines, inside `budget`. Options are demoted by falling rank: text to a constant until
    /// the modules fit, then anything to a branch until all fits.
    ///
    /// # Errors
    /// `ATL-SHADER-0006` when only an option with a pinned mode is left to demote;
    /// `ATL-SHADER-0005` when nothing is.
    pub fn plan_variants(&self, used: &BTreeSet<u32>, set: u32, budget: Budget) -> Result<Plan> {
        use OptionMode::{Dynamic, Specialize, Static};
        let options = self.options();
        let made = |modes: &[OptionMode]| {
            let text = self.mode_mask(modes, &[Static]);
            let baked = self.mode_mask(modes, &[Static, Specialize]);
            let only = |mask: u32| used.iter().map(|bits| bits & mask).collect();
            let (modules, variants): (BTreeSet<u32>, BTreeSet<u32>) = (only(text), only(baked));
            (modules, variants)
        };
        let mut modes = self.option_modes();
        let mut demoted: Vec<Demotion> = Vec::new();
        let mut order: Vec<usize> = (0..options.len()).collect();
        order.sort_by_key(|&i| (Reverse(options[i].rank), options[i].cost, Reverse(i)));
        for to in [Specialize, Dynamic] {
            for &option in &order {
                let (modules, variants) = made(&modes);
                let modules_fit = count(&modules) <= budget.variants;
                let all_fit =
                    modules_fit && count(&variants).saturating_mul(set) <= budget.pipelines;
                if all_fit || (to == Specialize && modules_fit) {
                    break;
                }
                if options[option].pinned || modes[option] >= to {
                    continue;
                }
                modes[option] = to;
                if let Some(before) = demoted.iter().position(|d| d.option == option) {
                    demoted[before].to = to;
                } else {
                    demoted.push(Demotion {
                        option,
                        from: options[option].mode,
                        to,
                    });
                }
            }
        }
        let (modules, variants) = made(&modes);
        let plan = Plan {
            modes,
            demoted,
            modules,
            variants,
            set,
        };
        let (shaders, pipelines) = (count(&plan.modules), plan.pipelines());
        if shaders <= budget.variants && pipelines <= budget.pipelines {
            return Ok(plan);
        }
        let mut params = vec![
            ("shaders", shaders.to_string()),
            ("pipelines", pipelines.to_string()),
            ("most_shaders", budget.variants.to_string()),
            ("most_pipelines", budget.pipelines.to_string()),
        ];
        let held = options
            .iter()
            .zip(&plan.modes)
            .find(|(o, mode)| o.pinned && **mode != Dynamic);
        Err(match held {
            Some((option, _)) => {
                params.push(("option", option.id.clone()));
                budget_error(&PINNED_OPTION, self, &params)
            }
            None => budget_error(&OVER_BUDGET, self, &params),
        })
    }

    /// Which of `ready` draws a material of `wanted` best: of those whose built-in choices are
    /// its own, the one with the most options built in, then the first. The root variant has none
    /// built in, so it always can.
    #[must_use]
    pub fn best_fit(&self, ready: &[Baked], wanted: u32) -> Option<usize> {
        let built_in = |baked: &Baked| {
            let options = 0..self.options().len();
            options
                .filter(|index| baked.mask & self.option_mask(*index) != 0)
                .count()
        };
        let fits = |baked: &Baked| (wanted ^ baked.bits) & baked.mask == 0;
        ready
            .iter()
            .enumerate()
            .filter(|(_, baked)| fits(baked))
            .max_by_key(|(index, baked)| (built_in(baked), Reverse(*index)))
            .map(|(index, _)| index)
    }
}
