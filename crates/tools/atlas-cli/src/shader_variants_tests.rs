//! `atlas shader check` over material types with options (SH-5): every variant is checked, the
//! report says what they cost, a stripped feature is refused by name, and a changed shader fails
//! until it is accepted.

use crate::testutil::Scratch;
use crate::{execute, Outcome};

fn check(dir: &Scratch, more: &[&str]) -> Outcome {
    let args = ["shader", "check", "game"].iter().chain(more);
    let args: Vec<String> = args.map(|a| (*a).to_owned()).collect();
    execute(&args, dir.path())
}

const TYPE: &str = "//! atlas material_type 1\n{ template: \"project::rock\", options: [\n  { id: \"o_moss\", name: \"moss\", kind: \"bool\", mode: \"static\", rank: 5, feature: \"moss\" },\n  { id: \"o_wet\", name: \"wet\", kind: \"bool\" },\n  { id: \"o_old\", name: \"old\", kind: \"bool\", mode: \"dynamic\" } ] }\n";
const SURFACE: &str = "fn surface(input: SurfaceInput) -> SurfaceOutput {\n    var out = surface_defaults(input);\n    @if(moss) {\n        out.roughness = 1.0;\n    }\n    if (option_wet()) {\n        out.roughness = 0.1;\n    }\n    return out;\n}\n";
const LIST: &str = "game/shaders/variants.txt";

/// A project with the type and a material per line of options.
fn project(materials: &[&str]) -> Scratch {
    let dir = Scratch::new();
    atlas_project::create_project(&dir.path().join("game")).unwrap();
    dir.write("game/shaders/rock.wgsl", SURFACE);
    dir.write("game/materials/rock.material-type.atl", TYPE);
    for (index, options) in materials.iter().enumerate() {
        let text = format!("//! atlas material 1\n{{ type: \"materials/rock.material-type.atl\", options: {{ {options} }} }}\n");
        dir.write(&format!("game/materials/{index}.atl"), &text);
    }
    dir
}

fn settings(dir: &Scratch, shader: &str) {
    let text = format!("//! atlas settings 1\n{{ render: {{ shader: {{ {shader} }} }} }}\n");
    dir.write("game/settings.atl", &text);
}

fn has(outcome: &Outcome, said: &str) -> bool {
    outcome.stdout.iter().any(|line| line.contains(said))
}

#[test]
fn the_report_says_what_the_variants_of_a_type_cost() {
    let dir = project(&[
        "",
        "o_moss: true",
        "o_moss: true, o_wet: true",
        "o_old: true",
    ]);
    let outcome = check(&dir, &[]);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    for said in [
        "materials/rock.material-type.atl: 3 variants, 2 shaders, 18 pipelines",
        "  o_moss: `static`, 1.5 times the variants",
        "  o_wet: `specialize`, 1.5 times the variants",
        "note: materials/rock.material-type.atl: the option o_old changes nothing in its shader",
    ] {
        assert!(has(&outcome, said), "{said}: {outcome:?}");
    }
    assert!(!dir.path().join(LIST).exists(), "nothing is written");
    // Two shaders are over a budget of one: the static option is the one to change.
    settings(&dir, "variant_budget: 1");
    let outcome = check(&dir, &[]);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert!(has(&outcome, "  o_moss: over the budget as `static`"));
    assert!(has(&outcome, "`mode: \"specialize\"` here fits"));
}

#[test]
fn a_fault_of_one_variant_is_an_error_of_the_check() {
    let dir = project(&[""]);
    // The root variant is whole; without moss the text lacks what the rest reads.
    let broken = SURFACE.replace(
        "fn surface(",
        "@if(moss) const DEEP: f32 = 1.0;\nfn surface(",
    );
    let broken = broken.replace("out.roughness = 0.1;", "out.roughness = DEEP;");
    dir.write("game/shaders/rock.wgsl", &broken);
    let outcome = check(&dir, &[]);
    assert_eq!(outcome.code, 1, "{outcome:?}");
    assert!(has(&outcome, "shaders/rock.wgsl: ATL-SHADER-0002"));
}

#[test]
fn a_feature_left_out_names_the_material_that_needs_it() {
    let dir = project(&["", "o_moss: true"]);
    settings(&dir, "features: \"\"");
    let outcome = check(&dir, &[]);
    assert_eq!(outcome.code, 1, "{outcome:?}");
    assert!(has(&outcome, "materials/1.atl: ATL-SHADER-0012"));
    assert!(has(&outcome, ": 1 variants, 1 shaders, 6 pipelines"));
    assert!(!has(&outcome, "  o_moss:"), "it is no option there");
}

#[test]
fn a_changed_shader_fails_until_accepted() {
    let dir = project(&["", "o_moss: true"]);
    let accepted = check(&dir, &["--accept"]);
    assert_eq!(accepted.code, 0, "{accepted:?}");
    assert!(has(&accepted, "shaders/variants.txt: 2 variants accepted"));
    assert_eq!(check(&dir, &[]).code, 0);
    let list = std::fs::read(dir.path().join(LIST)).unwrap();

    let changed = SURFACE.replace("1.0;", "0.9;");
    dir.write("game/shaders/rock.wgsl", &changed);
    let outcome = check(&dir, &[]);
    assert_eq!(outcome.code, 1, "{outcome:?}");
    assert!(has(&outcome, "shaders/variants.txt: ATL-SHADER-0017"));
    // Only the variant with the changed line.
    assert!(has(&outcome, "1 changed and 0 new"), "{outcome:?}");
    assert!(has(&outcome, "o_moss=true"));
    assert_eq!(std::fs::read(dir.path().join(LIST)).unwrap(), list);

    // A shader with an error is not accepted.
    dir.write("game/shaders/rock.wgsl", "fn surface(");
    assert_eq!(check(&dir, &["--accept"]).code, 1);
    assert_eq!(std::fs::read(dir.path().join(LIST)).unwrap(), list);

    dir.write("game/shaders/rock.wgsl", &changed);
    assert_eq!(check(&dir, &["--accept"]).code, 0);
    assert_eq!(check(&dir, &[]).code, 0);
    assert_ne!(std::fs::read(dir.path().join(LIST)).unwrap(), list);
}

#[test]
fn accepting_needs_a_project() {
    let dir = Scratch::new();
    let args = ["shader", "check", "--accept"].map(str::to_owned);
    let outcome = execute(&args, dir.path());
    assert_eq!(outcome.code, 2, "{outcome:?}");
    assert!(outcome.stderr[0].contains("ATL-PROJECT-0004"));
    assert!(dir.snapshot().is_empty());
}
