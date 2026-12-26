//! Which variants there are: only what is used, the order of the demotions, a budget that cannot
//! be met, and the variant that draws a material best.

use std::collections::BTreeSet;

use proptest::prelude::*;

use crate::options_tests::{option, rock};
use crate::{Baked, Budget, MaterialType, OptionKind, OptionMode, ShaderOption};

/// Flags with these ranks, each in `mode`.
fn flags(ranks: &[u32], mode: OptionMode) -> Vec<ShaderOption> {
    let flag = |(index, rank): (usize, &u32)| ShaderOption {
        rank: *rank,
        mode,
        ..option(&format!("f{index}"), OptionKind::Bool)
    };
    ranks.iter().enumerate().map(flag).collect()
}

/// Every word of `ty`, whose options are flags.
fn every(ty: &MaterialType) -> BTreeSet<u32> {
    (0..1_u32 << ty.options().len()).collect()
}

fn budget(variants: u32, pipelines: u32) -> Budget {
    Budget {
        variants,
        pipelines,
    }
}

#[test]
fn only_the_choices_of_the_materials_are_variants() {
    let ty = rock(flags(&[0, 0, 0], OptionMode::Static));
    let used = BTreeSet::from([0b000, 0b101]);
    let plan = ty.plan_variants(&used, 6, Budget::default()).unwrap();
    assert_eq!((plan.modules, plan.variants), (used.clone(), used.clone()));
    let ty = rock(flags(&[0, 0, 0], OptionMode::Specialize));
    let plan = ty.plan_variants(&used, 6, Budget::default()).unwrap();
    assert_eq!(plan.modules, BTreeSet::from([0]), "one text");
    assert_eq!((plan.variants.len(), plan.pipelines()), (2, 12));
    let ty = rock(flags(&[0, 0, 0], OptionMode::Dynamic));
    let plan = ty.plan_variants(&used, 6, Budget::default()).unwrap();
    assert_eq!((plan.variants.len(), plan.pipelines()), (1, 6));
}

#[test]
fn demotion_follows_the_rank_and_stops_when_it_fits() {
    use OptionMode::{Dynamic, Specialize, Static};
    let ty = rock(flags(&[1, 9, 5], Static));
    let all = every(&ty);
    let modes = |budget| ty.plan_variants(&all, 6, budget).unwrap().modes;
    assert_eq!(modes(budget(8, 48)), [Static; 3]);
    // Seven modules: the least important goes first, and the pipelines still fit.
    assert_eq!(modes(budget(7, 48)), [Static, Specialize, Static]);
    assert_eq!(modes(budget(3, 48)), [Static, Specialize, Specialize]);
    // Fewer pipelines: to a branch, in the same order.
    assert_eq!(modes(budget(7, 47)), [Static, Dynamic, Static]);
    assert_eq!(modes(budget(8, 23)), [Static, Dynamic, Dynamic]);
    assert_eq!(modes(budget(8, 6)), [Dynamic; 3]);
    let plan = ty.plan_variants(&all, 6, budget(3, 23)).unwrap();
    let told: Vec<_> = plan
        .demoted
        .iter()
        .map(|d| (d.option, d.from, d.to))
        .collect();
    assert_eq!(told, [(1, Static, Dynamic), (2, Static, Dynamic)]);
    assert_eq!((plan.modules.len(), plan.pipelines()), (2, 12));
    // Of equal ranks the cheapest as a branch goes first, then the last one.
    let mut equal = flags(&[3, 3, 3], Static);
    equal[1].cost = 4;
    let ty = rock(equal);
    let plan = ty.plan_variants(&all, 6, budget(4, 48)).unwrap();
    assert_eq!(plan.modes, [Static, Static, Specialize]);
}

#[test]
fn a_budget_that_cannot_be_met_is_atl_shader_0005_or_0006() {
    let mut options = flags(&[1, 9], OptionMode::Specialize);
    let ty = rock(options.clone());
    let all = every(&ty);
    let error = ty.plan_variants(&all, 6, budget(64, 5)).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SHADER-0005");
    options[1].pinned = true;
    let ty = rock(options);
    let plan = ty.plan_variants(&all, 6, budget(64, 12)).unwrap();
    assert_eq!(plan.modes, [OptionMode::Dynamic, OptionMode::Specialize]);
    let error = ty.plan_variants(&all, 6, budget(64, 11)).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SHADER-0006");
    for said in ["`o_f1`", "12 pipelines", "64 and 11"] {
        assert!(error.to_string().contains(said), "{error}");
    }
}

#[test]
fn the_share_of_an_option_is_how_many_times_it_multiplies() {
    let ty = rock(flags(&[0, 0, 0], OptionMode::Specialize));
    let used = BTreeSet::from([0b000, 0b001, 0b010, 0b011]);
    let plan = ty.plan_variants(&used, 6, Budget::default()).unwrap();
    let shares = [0, 1, 2].map(|i| plan.share_of(&ty, i).to_string());
    assert_eq!(shares, ["2", "2", "1"]);
}

proptest! {
    /// A variant with more options built in never loses to one with fewer, the pick fits the
    /// material, and it does not depend on the run.
    #[test]
    fn best_fit_is_stable_and_monotone(
        ready in proptest::collection::vec((0_u32..256, 0_u32..256), 0..12),
        wanted in 0_u32..256,
    ) {
        let ty = rock(flags(&[0; 8], OptionMode::Specialize));
        let mut ready: Vec<Baked> = ready
            .into_iter()
            .map(|(mask, bits)| Baked { mask, bits: bits & mask })
            .collect();
        let fits = |b: &Baked| b.bits == wanted & b.mask;
        let picked = ty.best_fit(&ready, wanted);
        prop_assert_eq!(picked, ty.best_fit(&ready, wanted));
        prop_assert_eq!(picked.is_some(), ready.iter().any(fits));
        if let Some(at) = picked {
            prop_assert!(fits(&ready[at]));
            let most = ready.iter().copied().filter(fits).map(|b| b.mask.count_ones()).max();
            prop_assert_eq!(Some(ready[at].mask.count_ones()), most);
        }
        // The root variant is always there to fall back to, and the exact one wins over all.
        ready.push(Baked { mask: 0, bits: 0 });
        prop_assert!(ty.best_fit(&ready, wanted).is_some());
        ready.push(Baked { mask: 255, bits: wanted });
        let exact = ty.best_fit(&ready, wanted).map(|at| ready[at]);
        prop_assert_eq!(exact, Some(Baked { mask: 255, bits: wanted }));
    }

    /// Whatever the budget, a plan is inside it, and a pinned option keeps its mode.
    #[test]
    fn a_plan_is_inside_its_budget(
        ranks in proptest::collection::vec(0_u32..4, 1..6),
        pinned in 0_usize..8,
        variants in 1_u32..40,
        pipelines in 1_u32..200,
    ) {
        let mut options = flags(&ranks, OptionMode::Static);
        if let Some(option) = options.get_mut(pinned) {
            option.pinned = true;
        }
        let ty = rock(options);
        let budget = budget(variants, pipelines);
        match ty.plan_variants(&every(&ty), 6, budget) {
            Ok(plan) => {
                prop_assert!(plan.modules.len() <= variants as usize);
                prop_assert!(plan.pipelines() <= pipelines);
                if let Some(mode) = plan.modes.get(pinned) {
                    prop_assert_eq!(*mode, OptionMode::Static);
                }
            }
            Err(error) => {
                let code = error.code().to_string();
                let expected = if pinned < ranks.len() { "ATL-SHADER-0006" } else { "ATL-SHADER-0005" };
                prop_assert_eq!(code, expected);
            }
        }
    }
}
