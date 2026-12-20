//! Sample programs, group anim: domain ANIM (the skeleton, clips and sampling of `atlas-anim`,
//! and a model's skeleton and clip bound for an Animator by `atlas-import`).
//! The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_anim::{
    blend, sample, skin, BoneDesc, BoneTransform, Channel, Clip, Interpolation, Layer, Pose,
    Skeleton, SkinVertices, Skinned, TrackDesc, IDENTITY_MATRIX,
};

pub(super) fn anim_0001() -> AtlasError {
    let bone = |name: &str, parent| BoneDesc {
        name: name.to_owned(),
        parent,
        rest: BoneTransform::IDENTITY,
        inverse_bind: IDENTITY_MATRIX,
    };
    let bones = [bone("arm", Some(1)), bone("hand", Some(0))];
    Skeleton::new(&bones).err().unwrap_or_else(unexpected)
}

pub(super) fn anim_0002() -> AtlasError {
    let run = || -> Result<()> {
        let root = BoneDesc {
            name: "root".to_owned(),
            parent: None,
            rest: BoneTransform::IDENTITY,
            inverse_bind: IDENTITY_MATRIX,
        };
        let skeleton = Skeleton::new(&[root])?;
        let track = TrackDesc {
            bone: 3,
            channel: Channel::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0],
            values: vec![0.0, 1.0, 0.0],
        };
        Clip::new(&skeleton, vec![track])?;
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn anim_0003() -> AtlasError {
    let run = || -> Result<()> {
        let root = BoneDesc {
            name: "root".to_owned(),
            parent: None,
            rest: BoneTransform::IDENTITY,
            inverse_bind: IDENTITY_MATRIX,
        };
        let skeleton = Skeleton::new(&[root])?;
        let track = TrackDesc {
            bone: 0,
            channel: Channel::Scale,
            interpolation: Interpolation::Step,
            times: vec![0.5, 0.25],
            values: vec![1.0, 1.0, 1.0, 2.0, 2.0, 2.0],
        };
        Clip::new(&skeleton, vec![track])?;
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn anim_0004() -> AtlasError {
    let run = || -> Result<()> {
        let bone = |name: &str, parent| BoneDesc {
            name: name.to_owned(),
            parent,
            rest: BoneTransform::IDENTITY,
            inverse_bind: IDENTITY_MATRIX,
        };
        let skeleton = Skeleton::new(&[bone("root", None), bone("arm", Some(0))])?;
        let clip = Clip::new(&skeleton, Vec::new())?;
        let mut pose = Pose::new(1);
        sample(&clip, 0.0, &mut pose)?;
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn anim_0005() -> AtlasError {
    let run = || -> Result<()> {
        let root = BoneDesc {
            name: "root".to_owned(),
            parent: None,
            rest: BoneTransform::IDENTITY,
            inverse_bind: IDENTITY_MATRIX,
        };
        let skeleton = Skeleton::new(&[root])?;
        let clip = Clip::new(&skeleton, Vec::new())?;
        let mut pose = Pose::new(skeleton.len());
        sample(&clip, f32::NAN, &mut pose)?;
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn anim_0006() -> AtlasError {
    let run = || -> Result<()> {
        let root = BoneDesc {
            name: "root".to_owned(),
            parent: None,
            rest: BoneTransform::IDENTITY,
            inverse_bind: IDENTITY_MATRIX,
        };
        let skeleton = Skeleton::new(&[root])?;
        let walk = Pose::new(skeleton.len());
        let layers = [Layer {
            pose: &walk,
            weight: -1.0,
            mask: None,
        }];
        let mut pose = Pose::new(skeleton.len());
        blend(&skeleton, &layers, &mut pose)?;
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}

/// The clip `clip` of the glTF model `text`, as an Animator asks for it.
fn model_clip(text: &str, clip: &str) -> AtlasError {
    let run = || -> Result<()> {
        let settings = atlas_import::ImportSettings::default();
        let gltf = atlas_import::GltfImporter::default();
        if let atlas_import::Imported::Model(model) =
            atlas_import::Importer::import(&gltf, text.as_bytes(), &settings)?
        {
            atlas_import::model_animation(&model, "models/crate.gltf", clip)?;
        }
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn anim_0007() -> AtlasError {
    model_clip(
        r#"{"asset":{"version":"2.0"},"nodes":[{"name":"Lid"}]}"#,
        "Open",
    )
}

pub(super) fn anim_0008() -> AtlasError {
    model_clip(
        r#"{"asset":{"version":"2.0"},"nodes":[{"name":"Hip"}],"skins":[{"name":"Armature","joints":[0]}]}"#,
        "Run",
    )
}

pub(super) fn anim_0009() -> AtlasError {
    // The vertex leans on joint 2, but the palette has matrices for joints 0 and 1 only.
    let source = SkinVertices {
        positions: &[[0.0, 1.0, 0.0]],
        normals: &[[0.0, 0.0, 1.0]],
        tangents: &[],
        joints: &[[0, 2, 0, 0]],
        weights: &[[0.5, 0.5, 0.0, 0.0]],
    };
    let mut out = Skinned::default();
    skin(&source, &[IDENTITY_MATRIX; 2], &mut out)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn anim_0010() -> AtlasError {
    // The transition tests `sped`, but the graph declares `speed`.
    let text = r#"//! atlas anim_graph 1
{
  parameters: [ { name: "speed", kind: "float", default: 0.0 } ],
  states: [ { name: "idle", clip: "Idle" }, { name: "walk", clip: "Walk" } ],
  transitions: [ { from: "idle", to: "walk", when: [ { param: "sped", op: ">", value: 0.1 } ], fade: 0.2 } ],
}
"#;
    let run = || -> Result<()> {
        let graph = atlas_import::anim_graph_of("anims/hero.atl", text)?;
        atlas_anim::compile(&graph, &["Idle", "Walk"])?;
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn anim_0011() -> AtlasError {
    // The graph's `grounded` is a bool; a script sets it as a float.
    let run = || -> Result<()> {
        let graph = atlas_anim::GraphDesc {
            parameters: vec![atlas_anim::ParamDesc {
                name: "grounded".to_owned(),
                default: atlas_anim::ParamValue::Bool(true),
            }],
            states: vec![atlas_anim::StateDesc {
                name: "idle".to_owned(),
                motion: atlas_anim::Motion::Clip("Idle".to_owned()),
                speed: 1.0,
                looping: true,
            }],
            transitions: Vec::new(),
        };
        let graph = atlas_anim::compile(&graph, &["Idle"])?;
        let mut params = atlas_anim::Params::new(&graph);
        params.set_float(&graph, "grounded", 1.0)?;
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}
