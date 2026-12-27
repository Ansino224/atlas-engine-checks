//! Sample programs, group pack: domain PACK (the `atlaspack` format of `atlas-assets`). The table
//! is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use std::collections::BTreeMap;

use atlas_assets::{
    cook, parse_build_manifest, EntryKind, PackManifest, PackReader, PackWriter, ProjectPath,
    Reached,
};

/// The manifest of the sample packs.
fn pack_manifest() -> PackManifest {
    PackManifest {
        engine_version: "0.1.0".to_owned(),
        entry_scene: "scenes/main.atl".to_owned(),
        seed: 1,
        tick_rate: 60,
        features: vec!["physics".to_owned()],
    }
}

/// A pack with the entry scene and one texture.
fn sample_pack() -> Result<Vec<u8>> {
    let mut writer = PackWriter::new(pack_manifest());
    writer.add("scenes/main.atl", EntryKind::Scene, b"{}".to_vec())?;
    writer.add("textures/rock.tex", EntryKind::Texture, vec![7; 64])?;
    writer.finish()
}

pub(super) fn pack_0001() -> AtlasError {
    PackReader::open("notes.txt", b"just some text")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn pack_0002() -> AtlasError {
    let run = || -> Result<()> {
        let bytes = sample_pack()?;
        // The copy stopped 40 bytes before the end.
        PackReader::open("game.atlaspack", &bytes[..bytes.len() - 40])?;
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn pack_0003() -> AtlasError {
    let run = || -> Result<()> {
        let mut bytes = sample_pack()?;
        let offset = PackReader::open("game.atlaspack", &bytes)?
            .entries()
            .find(|entry| entry.path == "textures/rock.tex")
            .map_or(0, |entry| entry.offset);
        // One byte of the texture changed after the export.
        let at = usize::try_from(offset).unwrap_or(0);
        bytes[at] ^= 0xff;
        PackReader::open("game.atlaspack", &bytes)?;
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn pack_0004() -> AtlasError {
    let run = || -> Result<Vec<u8>> {
        let mut writer = PackWriter::new(pack_manifest());
        // The entry scene `scenes/main.atl` was never added.
        writer.add("scenes/menu.atl", EntryKind::Scene, b"{}".to_vec())?;
        writer.finish()
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn pack_0005() -> AtlasError {
    let run = || -> Result<()> {
        let bytes = sample_pack()?;
        let reader = PackReader::open("game.atlaspack", &bytes)?;
        // A runtime built without physics.
        reader
            .manifest()
            .check_features("game.atlaspack", &["audio", "lua"])
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn pack_0006() -> AtlasError {
    let run = || -> Result<()> {
        let mut writer = PackWriter::new(pack_manifest());
        writer.add("scenes/main.atl", EntryKind::Scene, b"{}".to_vec())?;
        writer.add("scenes/main.atl", EntryKind::Scene, b"{ }".to_vec())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn pack_0007() -> AtlasError {
    let run = || -> Result<()> {
        // The scene names a sound file that is not in the project.
        let mut reached = Reached::default();
        reached.problems.push(atlas_core::err!(
            atlas_assets::errors::MISSING_FILE_REF,
            file = "scenes/main.atl",
            target = "sounds/door.wav",
            path = "entities[1].AudioSource.sound"
        ));
        cook(&reached, &BTreeMap::new(), pack_manifest())?;
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn pack_0008() -> AtlasError {
    let run = || -> Result<()> {
        let mut reached = Reached::default();
        reached
            .files
            .insert(ProjectPath::new("scenes/main.atl")?, EntryKind::Scene);
        // `atlas build` did not run, so no product exists for the scene.
        let products: BTreeMap<ProjectPath, Vec<u8>> = BTreeMap::new();
        cook(&reached, &products, pack_manifest())?;
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn pack_0009() -> AtlasError {
    // A line without the tab and the hash of its product.
    parse_build_manifest("atlas-manifest 1\nscenes/main.atl\n")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn pack_0010() -> AtlasError {
    let run = || -> Result<()> {
        let bytes = sample_pack()?;
        let reader = PackReader::open("game.atlaspack", &bytes)?;
        // A runtime that runs at 30 ticks a second, and a pack cooked for 60.
        reader.manifest().check_run("game.atlaspack", 1, 30)
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn pack_0011() -> AtlasError {
    // The runner of an exported game found no `APPDATA` in its environment
    // (`atlas_runtime::user_base_folder`).
    atlas_core::err!(
        atlas_assets::errors::NO_USER_FOLDER,
        reason = "`APPDATA` is not set"
    )
}

pub(super) fn pack_0012() -> AtlasError {
    // A pack run whose script gives an `Animator` a clip that no scene and no graph of the export
    // names (`atlas_runtime::anim`).
    atlas_core::err!(
        atlas_assets::errors::PACK_NOT_IMPORTED,
        path = "models/robot.gltf.Wave.clip"
    )
}

pub(super) fn pack_0013() -> AtlasError {
    // A model product cut after its first bytes (`atlas_scene_render::product`).
    atlas_core::err!(
        atlas_assets::errors::PRODUCT_DAMAGED,
        path = "models/robot.gltf.model",
        reason = "it ends inside the header"
    )
}

pub(super) fn pack_0014() -> AtlasError {
    // A Lua script plays `"sounds/voices/" .. who .. ".wav"` in a run of a pack whose settings
    // declare no `pack.include` (`atlas_runtime` sound files).
    atlas_core::err!(
        atlas_assets::errors::NOT_PACKED,
        path = "sounds/voices/hello.wav"
    )
}
