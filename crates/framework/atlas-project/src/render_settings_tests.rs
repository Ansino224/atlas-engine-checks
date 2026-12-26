//! The render settings of a project (`render.aa.*`, `render.scale`, `render.shadow.filter`).

#![expect(
    clippy::float_cmp,
    reason = "the numbers are read from text, not computed"
)]

use crate::testutil::Scratch;
use crate::{render_settings, render_settings_of, Manifest, ProjectRender};

fn of(body: &str) -> atlas_core::Result<ProjectRender> {
    render_settings_of("settings.atl", &format!("//! atlas settings 1\n{body}\n"))
}

fn refused(body: &str, key: &str) {
    let error = of(body).unwrap_err();
    assert_eq!(
        error.code().to_string(),
        "ATL-PROJECT-0028",
        "{body}: {error}"
    );
    let shown = error.to_string();
    assert!(shown.contains(&format!("`{key}`")), "{body}: {shown}");
    assert!(shown.contains("`settings.atl`"), "{body}: {shown}");
}

#[test]
fn render_settings_default_to_msaa_4x_with_pcf() {
    let d = ProjectRender::default();
    assert_eq!(d.aa_mode, "msaa");
    assert_eq!(d.msaa_samples, 4);
    assert_eq!(d.sharpen, 0.0);
    assert_eq!(d.scale, 1.0);
    assert_eq!(d.shadow_filter, "pcf3x3");
    assert_eq!(of("{}").unwrap(), d, "no section: the defaults");
    assert_eq!(of("{ render: { aa: { }, shadow: { } } }").unwrap(), d);
}

#[test]
fn render_settings_read_every_key() {
    let r = of(
        "{ render: { aa: { mode: \"fxaa\", msaa_samples: 8, sharpen: 0.3 }, scale: 0.5, \
         shadow: { filter: \"disk16\" } } }",
    )
    .unwrap();
    assert_eq!(
        r,
        ProjectRender {
            aa_mode: "fxaa",
            msaa_samples: 8,
            sharpen: 0.3,
            scale: 0.5,
            shadow_filter: "disk16",
            ..ProjectRender::default()
        }
    );
    // One key alone keeps the others at their defaults; whole numbers count as numbers.
    let r = of("{ render: { scale: 1 } }").unwrap();
    assert_eq!(r.scale, 1.0);
    assert_eq!(r.aa_mode, "msaa");
    for mode in ProjectRender::AA_MODES {
        let body = format!("{{ render: {{ aa: {{ mode: \"{mode}\" }} }} }}");
        assert_eq!(of(&body).unwrap().aa_mode, mode);
    }
    for filter in ProjectRender::SHADOW_FILTERS {
        let body = format!("{{ render: {{ shadow: {{ filter: \"{filter}\" }} }} }}");
        assert_eq!(of(&body).unwrap().shadow_filter, filter);
    }
}

#[test]
fn render_settings_accept_the_edges() {
    for samples in [1, 2, 4, 8] {
        let body = format!("{{ render: {{ aa: {{ msaa_samples: {samples} }} }} }}");
        assert_eq!(of(&body).unwrap().msaa_samples, samples);
    }
    assert_eq!(of("{ render: { scale: 0.25 } }").unwrap().scale, 0.25);
    assert_eq!(
        of("{ render: { aa: { sharpen: 0 } } }").unwrap().sharpen,
        0.0
    );
    assert_eq!(
        of("{ render: { aa: { sharpen: 1 } } }").unwrap().sharpen,
        1.0
    );
}

#[test]
fn render_settings_refuse_what_is_out_of_range_or_of_the_wrong_kind() {
    for body in [
        "{ render: { aa: { mode: \"dlss\" } } }",
        "{ render: { aa: { mode: \"MSAA\" } } }",
        "{ render: { aa: { mode: 4 } } }",
    ] {
        refused(body, "render.aa.mode");
    }
    for body in [
        "{ render: { aa: { msaa_samples: 0 } } }",
        "{ render: { aa: { msaa_samples: 3 } } }",
        "{ render: { aa: { msaa_samples: 16 } } }",
        "{ render: { aa: { msaa_samples: -4 } } }",
        "{ render: { aa: { msaa_samples: 4.0 } } }",
    ] {
        refused(body, "render.aa.msaa_samples");
    }
    for body in [
        "{ render: { aa: { sharpen: -0.1 } } }",
        "{ render: { aa: { sharpen: 1.01 } } }",
        "{ render: { aa: { sharpen: \"high\" } } }",
    ] {
        refused(body, "render.aa.sharpen");
    }
    for body in [
        "{ render: { scale: 0.24 } }",
        "{ render: { scale: 1.01 } }",
        "{ render: { scale: -1 } }",
        "{ render: { scale: true } }",
    ] {
        refused(body, "render.scale");
    }
    refused(
        "{ render: { shadow: { filter: \"pcf\" } } }",
        "render.shadow.filter",
    );
    refused("{ render: 1 }", "render");
    refused("{ render: { aa: true } }", "render.aa");
    refused("{ render: { shadow: 2 } }", "render.shadow");
}

#[test]
fn render_settings_read_the_sun_cascades() {
    let d = ProjectRender::default();
    assert_eq!(d.shadow_cascades, 4);
    assert_eq!(d.shadow_distance, 150.0);
    assert_eq!(d.shadow_first_far, 10.0);
    assert_eq!(d.shadow_overlap, 0.1);
    assert_eq!(d.shadow_lambda, 0.75);
    assert_eq!(d.shadow_resolution, 2048);
    let r = of(
        "{ render: { shadow: { filter: \"hard\", directional: { cascades: 2, distance: 400, \
         first_far: 25.5, overlap: 0.2, lambda: 0.5, resolution: 1024 } } } }",
    )
    .unwrap();
    assert_eq!(
        r,
        ProjectRender {
            shadow_filter: "hard",
            shadow_cascades: 2,
            shadow_distance: 400.0,
            shadow_first_far: 25.5,
            shadow_overlap: 0.2,
            shadow_lambda: 0.5,
            shadow_resolution: 1024,
            ..ProjectRender::default()
        }
    );
    // The edges of every range are accepted.
    for body in [
        "{ cascades: 1, distance: 10, first_far: 1, overlap: 0, lambda: 0, resolution: 512 }",
        "{ cascades: 4, distance: 5000, first_far: 200, overlap: 0.5, lambda: 1, resolution: 8192 }",
    ] {
        let text = format!("{{ render: {{ shadow: {{ directional: {body} }} }} }}");
        assert!(of(&text).is_ok(), "{text}: {:?}", of(&text));
    }
    // One cascade has no first bound to compare with the distance.
    let one =
        of("{ render: { shadow: { directional: { cascades: 1, distance: 10, first_far: 50 } } } }")
            .unwrap();
    assert_eq!(one.shadow_first_far, 50.0);
}

#[test]
fn render_settings_refuse_cascades_out_of_range_or_inconsistent() {
    let key = |name: &str| format!("render.shadow.directional.{name}");
    for (name, values) in [
        ("cascades", &["0", "5", "2.0", "-1", "\"four\""][..]),
        ("distance", &["9.99", "5000.5", "\"far\""][..]),
        ("first_far", &["0.99", "200.01", "true"][..]),
        ("overlap", &["-0.01", "0.51"][..]),
        ("lambda", &["-0.01", "1.01"][..]),
        ("resolution", &["511", "8193", "1024.0"][..]),
    ] {
        for value in values {
            let body =
                format!("{{ render: {{ shadow: {{ directional: {{ {name}: {value} }} }} }} }}");
            refused(&body, &key(name));
        }
    }
    // A first bound at or past the distance leaves nothing for the other cascades.
    for body in [
        "{ render: { shadow: { directional: { distance: 50, first_far: 50 } } } }",
        "{ render: { shadow: { directional: { distance: 20, first_far: 30 } } } }",
    ] {
        refused(body, &key("first_far"));
    }
    refused(
        "{ render: { shadow: { directional: 3 } } }",
        "render.shadow.directional",
    );
}

#[test]
fn render_settings_read_the_contact_shadows() {
    let d = ProjectRender::default();
    assert!(d.shadow_contact);
    assert_eq!(d.shadow_contact_length, 0.3);
    assert_eq!(d.shadow_contact_steps, 16);
    assert_eq!(d.shadow_contact_thickness, 0.1);
    // A switch alone, or the numbers (which turn them on).
    let off = of("{ render: { shadow: { contact: false } } }").unwrap();
    assert_eq!(
        off,
        ProjectRender {
            shadow_contact: false,
            ..d.clone()
        }
    );
    assert_eq!(of("{ render: { shadow: { contact: true } } }").unwrap(), d);
    let r = of(
        "{ render: { shadow: { filter: \"hard\", contact: { length: 0.5, steps: 32, \
         thickness: 0.25 } } } }",
    )
    .unwrap();
    assert_eq!(
        r,
        ProjectRender {
            shadow_filter: "hard",
            shadow_contact_length: 0.5,
            shadow_contact_steps: 32,
            shadow_contact_thickness: 0.25,
            ..d
        }
    );
    // `on` inside the section switches them while keeping the numbers.
    let kept = of("{ render: { shadow: { contact: { on: false, steps: 8 } } } }").unwrap();
    assert!(!kept.shadow_contact);
    assert_eq!(kept.shadow_contact_steps, 8);
    assert!(
        of("{ render: { shadow: { contact: { on: true } } } }")
            .unwrap()
            .shadow_contact
    );
    // The edges of every range are accepted.
    for body in [
        "{ length: 0.01, steps: 4, thickness: 0.005 }",
        "{ length: 2, steps: 64, thickness: 1 }",
    ] {
        let text = format!("{{ render: {{ shadow: {{ contact: {body} }} }} }}");
        assert!(of(&text).is_ok(), "{text}: {:?}", of(&text));
    }
    let edges =
        of("{ render: { shadow: { contact: { length: 2, steps: 4, thickness: 1 } } } }").unwrap();
    assert_eq!(
        (
            edges.shadow_contact_length,
            edges.shadow_contact_steps,
            edges.shadow_contact_thickness
        ),
        (2.0, 4, 1.0)
    );
}

#[test]
fn render_settings_refuse_contact_shadows_out_of_range() {
    let key = |name: &str| format!("render.shadow.contact.{name}");
    for (name, values) in [
        ("length", &["0.0099", "2.01", "-1", "\"long\""][..]),
        ("steps", &["3", "65", "16.0", "-16", "true"][..]),
        ("thickness", &["0.0049", "1.01", "\"thin\""][..]),
        ("on", &["1", "\"yes\""][..]),
    ] {
        for value in values {
            let body = format!("{{ render: {{ shadow: {{ contact: {{ {name}: {value} }} }} }} }}");
            refused(&body, &key(name));
        }
    }
    for body in [
        "{ render: { shadow: { contact: 1 } } }",
        "{ render: { shadow: { contact: \"on\" } } }",
    ] {
        refused(body, "render.shadow.contact");
    }
}

#[test]
fn render_settings_of_a_project_folder() {
    let scratch = Scratch::new();
    let manifest = Manifest::new("p").unwrap();
    assert_eq!(
        render_settings(scratch.path(), &manifest).unwrap(),
        ProjectRender::default(),
        "no settings file: the defaults"
    );
    let settings = scratch.path().join(&manifest.settings);
    std::fs::write(
        &settings,
        "//! atlas settings 1\n{ render: { aa: { mode: \"none\" } } }\n",
    )
    .unwrap();
    assert_eq!(
        render_settings(scratch.path(), &manifest).unwrap().aa_mode,
        "none"
    );
    std::fs::write(
        &settings,
        "//! atlas settings 1\n{ render: { scale: 2 } }\n",
    )
    .unwrap();
    let error = render_settings(scratch.path(), &manifest).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0028");
}

#[test]
fn render_settings_read_the_layer_names() {
    let names = |body: &str| of(body).unwrap().layer_names;
    assert_eq!(names("{}"), ["default"]);
    let read = ["default", "hud", "mini-map"];
    assert_eq!(
        names("{ render: { layer_names: \"hud, mini-map\" } }"),
        read
    );
    // Layer 0 may be written; it is `default` all the same.
    assert_eq!(
        names("{ render: { layer_names: \"default, hud, mini-map\" } }"),
        read
    );
    let most: Vec<String> = (1..32).map(|k| format!("l{k}")).collect();
    let all = format!("{{ render: {{ layer_names: \"{}\" }} }}", most.join(","));
    assert_eq!(names(&all).len(), 32);
    let over = all.replace("l31", "l31,l32");
    for bad in [
        "{ render: { layer_names: 3 } }",
        "{ render: { layer_names: \"hud, hud\" } }",
        "{ render: { layer_names: \"hud, default\" } }",
        "{ render: { layer_names: \"3d\" } }",
        "{ render: { layer_names: \"Hud\" } }",
        &over,
    ] {
        refused(bad, "render.layer_names");
    }
}

#[test]
fn render_settings_read_the_shader_rules() {
    let shader = |body: &str| of(&format!("{{ render: {{ shader: {{ {body} }} }} }}"));
    let d = ProjectRender::default();
    assert_eq!((d.shader_variants, d.shader_pipelines), (64, 256));
    assert_eq!(d.shader_features, None, "every feature");
    assert_eq!(shader("").unwrap(), d);
    assert_eq!(shader("features: \"all\"").unwrap(), d);
    let r = shader("features: \"snow, rain_2\", variant_budget: 1, pipeline_budget: 6").unwrap();
    assert_eq!((r.shader_variants, r.shader_pipelines), (1, 6));
    let named = ["snow", "rain_2"].map(str::to_owned).to_vec();
    assert_eq!(r.shader_features, Some(named));
    let skip = shader("pending: \"skip\"").unwrap();
    assert_eq!(
        (d.shader_pending, skip.shader_pending),
        ("ubershader", "skip")
    );
    let none = shader("features: \"\"").unwrap().shader_features;
    assert_eq!(none, Some(Vec::new()), "an empty text allows none");
    refused("{ render: { shader: true } }", "render.shader");
    for (key, bodies) in [
        ("features", ["true", "\"Snow\"", "\"all, snow\""]),
        ("pending", ["true", "\"wait\"", "\"Skip\""]),
        ("variant_budget", ["0", "2049", "1.5"]),
        ("pipeline_budget", ["5", "16385", "\"many\""]),
    ] {
        for body in bodies {
            refused(
                &format!("{{ render: {{ shader: {{ {key}: {body} }} }} }}"),
                &format!("render.shader.{key}"),
            );
        }
    }
}

#[test]
fn render_settings_read_the_ambient_occlusion() {
    assert_eq!(ProjectRender::default().ao, "off");
    assert_eq!(of("{ render: { post: { } } }").unwrap().ao, "off");
    let cheap = of("{ render: { post: { ao: \"cheap\" } } }").unwrap();
    assert_eq!(
        cheap,
        ProjectRender {
            ao: "cheap",
            ..ProjectRender::default()
        }
    );
    for value in ["\"gtao\"", "true", "1"] {
        refused(
            &format!("{{ render: {{ post: {{ ao: {value} }} }} }}"),
            "render.post.ao",
        );
    }
    refused("{ render: { post: 1 } }", "render.post");
}
