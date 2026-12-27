//! A material with a code surface through the loader (SH-4): read whole from the folder and from a
//! pack, on the worker as in place, over the look of a model; a change to any file it reads makes
//! it again, and one that cannot be made says where and is made when the file is corrected.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};

use atlas_assets::{EntryKind, Project, ProjectPath};
use atlas_import::ImporterSet;
use atlas_math::Mat4;
use atlas_reflect::Value;

use crate::background::{Kind, Loads, Status};
use crate::items::ModelSource as _;
use crate::loader::ModelLoader;
use crate::loader_tests::{gltf, png, Dir};
use crate::mesh_value::Models;
use crate::meshes::MeshLibrary;
use crate::product::cook_product;
use crate::table::{DrawTable, MaterialUpload};
use crate::work::Step;

const TYPE: &str = "//! atlas material_type 1\n{ id: \"mt_stone0001\", template: \"project::stone::face\",\n  params: [ { id: \"p_tint\", name: \"tint\", kind: \"vec3\", default: [1, 1, 1] } ],\n  textures: [ { id: \"t_base\", name: \"face\", role: \"base_color\" },\n    { id: \"t_mask\", name: \"mask\", role: \"mask\" } ] }\n";
const MATERIAL: &str = "//! atlas material 1\n{ id: \"mat_stone0001\", type: \"stone.material-type.atl\",\n  params: { p_tint: [0.5, 0.25, 1] },\n  textures: { t_base: \"face.png\", t_mask: \"face.png\" } }\n";
const SURFACE: &str = "import project::noise;\n\nfn surface(input: SurfaceInput) -> SurfaceOutput {\n    var out = surface_defaults(input);\n    out.base_color = sample_face(input.uv).rgb * params_tint() * grain(input.position);\n    return out;\n}\n";
const NOISE: &str = "fn grain(p: vec3<f32>) -> f32 {\n    return 0.5 + 0.5 * sin(p.x);\n}\n";
const PATH: &str = "stone.material.atl";

fn project(name: &str) -> Dir {
    let dir = Dir::new(&format!("material-{name}"));
    std::fs::create_dir_all(dir.path().join("shaders/stone")).unwrap();
    for (file, text) in [
        ("stone.material-type.atl", TYPE),
        (PATH, MATERIAL),
        ("shaders/stone/face.wgsl", SURFACE),
        ("shaders/noise.wgsl", NOISE),
    ] {
        dir.write(file, text.as_bytes());
    }
    dir.write("face.png", &png([200, 100, 50, 255]));
    dir.write("models/thing.gltf", &gltf());
    dir.write("models/paint.png", &png([255, 0, 0, 255]));
    dir
}

fn loader(dir: &Path) -> (ModelLoader, MeshLibrary) {
    let mut loader = ModelLoader::default();
    loader.set_root(dir);
    (loader, MeshLibrary::default())
}

/// A `Mesh` value of the model of the project with these fields besides.
fn mesh(fields: &[(&str, Value)]) -> Value {
    let path = [("path", Value::Str("models/thing.gltf".into()))];
    let all = path.iter().chain(fields);
    Value::Struct(all.map(|(n, v)| ((*n).to_owned(), v.clone())).collect())
}

#[test]
fn a_material_is_read_with_its_type_its_shaders_and_its_pictures() {
    let dir = project("whole");
    let (mut loader, mut library) = loader(dir.path());
    let name = loader.material(&mut library, PATH).unwrap();
    let data = library.surface(&name).unwrap().clone();
    assert_eq!(data.params, [[0.5, 0.25, 1.0, 0.0]]);
    assert_eq!(
        data.textures,
        [
            Some(format!("{name}/t_base")),
            Some(format!("{name}/t_mask"))
        ]
    );
    // One file in two slots is read as light in the one and as data in the other.
    let srgb = |slot: usize| {
        let texture = data.textures[slot].as_deref().unwrap();
        library.texture(texture).unwrap().srgb
    };
    assert!(srgb(0) && !srgb(1));
    assert_eq!(library.material_textures(&name).unwrap().len(), 2);
    for file in [
        PATH,
        "stone.material-type.atl",
        "shaders/stone/face.wgsl",
        "shaders/noise.wgsl",
        "face.png",
    ] {
        assert_eq!(loader.dependents(file), [PATH], "{file}");
    }
    assert_eq!(loader.material(&mut library, PATH).unwrap(), name);
    assert_eq!(library.texture_names().count(), 2);
}

#[test]
fn materials_of_one_type_share_its_surface_and_the_standard_one_needs_no_file() {
    let dir = project("share");
    dir.write(
        "other.atl",
        b"//! atlas material 1\n{ type: \"stone.material-type.atl\" }\n",
    );
    dir.write(
        "plain.atl",
        b"//! atlas material 1\n{ type: \"standard\", params: { p_roughness: 0.25 } }\n",
    );
    let (mut loader, mut library) = loader(dir.path());
    let names =
        [PATH, "other.atl", "plain.atl"].map(|path| loader.material(&mut library, path).unwrap());
    let [one, two, plain] = names.map(|name| library.surface(&name).unwrap().clone());
    assert!(Arc::ptr_eq(&one.surface, &two.surface));
    assert_eq!(
        two.params,
        [[1.0, 1.0, 1.0, 0.0]],
        "the default of the type"
    );
    assert_eq!(two.textures, [None, None]);
    assert!(Arc::ptr_eq(
        &plain.surface,
        &atlas_render::Surface::standard().unwrap()
    ));
}

#[test]
fn a_material_replaces_the_look_of_a_model_and_the_mesh_goes_over_it() {
    let dir = project("dress");
    let (mut loader, mut library) = loader(dir.path());
    let material = ("material", Value::Str(PATH.into()));
    let mut items = |fields: &[(&str, Value)]| {
        let mut models = Models::new(&mut loader, &mut library);
        models
            .items("ent", &mesh(fields), Mat4::IDENTITY)
            .unwrap()
            .remove(0)
    };
    let own = items(&[]);
    assert!(own.texture.is_some() && own.material.unwrap().starts_with("model/"));
    let dressed = items(std::slice::from_ref(&material));
    assert!(dressed.material.unwrap().starts_with("material/"));
    assert_eq!((dressed.color.map(f32::to_bits), dressed.texture), {
        ([1.0_f32; 4].map(f32::to_bits), None)
    });
    let red = Value::List(vec![
        Value::Float(1.0),
        Value::Float(0.0),
        Value::Float(0.0),
    ]);
    let over = items(&[
        material,
        ("color", red),
        ("texture", Value::Str("face.png".into())),
    ]);
    assert!(over.material.unwrap().starts_with("material/"));
    assert!(over.color[1].abs() < 1e-6 && over.texture.is_some());
}

#[test]
fn a_change_to_a_shader_makes_the_material_again_and_a_fault_keeps_the_old_one() {
    let dir = project("reload");
    let (mut loader, mut library) = loader(dir.path());
    let first = loader.material(&mut library, PATH).unwrap();
    dir.write(
        "shaders/noise.wgsl",
        b"fn grain(p: vec3<f32>) -> f32 {\n    return missing;\n}\n",
    );
    let error = loader.reload(&mut library, PATH).unwrap_err().to_string();
    assert!(error.contains("ATL-SHADER-"), "{error}");
    assert!(error.contains("shaders/noise.wgsl:2"), "{error}");
    assert!(library.surface(&first).is_some(), "the old one is kept");
    dir.write(
        "shaders/noise.wgsl",
        b"fn grain(p: vec3<f32>) -> f32 {\n    return p.x;\n}\n",
    );
    assert_eq!(loader.dependents("shaders/noise.wgsl"), [PATH]);
    let second = loader.reload(&mut library, PATH).unwrap();
    assert_ne!(first, second);
    loader.forget_replaced(&mut library, &|name| name == second);
    assert!(library.surface(&first).is_none() && library.surface(&second).is_some());
    assert_eq!(library.texture_names().count(), 2, "its pictures went too");
    // A picture painted again in its file is another material, so its pixels are uploaded.
    dir.write("face.png", &png([9, 8, 7, 255]));
    let third = loader.reload(&mut library, PATH).unwrap();
    assert_ne!(second, third);
}

#[test]
fn a_material_that_could_not_be_made_is_made_when_the_file_comes() {
    let dir = project("broken");
    let noise = dir.path().join("shaders/noise.wgsl");
    std::fs::remove_file(&noise).unwrap();
    let (mut loader, mut library) = loader(dir.path());
    let error = loader.material(&mut library, PATH).unwrap_err().to_string();
    assert!(error.starts_with("ATL-SHADER-0001"), "{error}");
    assert!(error.contains("shaders/stone/face.wgsl:1"), "{error}");
    assert_eq!(loader.dependents("shaders/noise.wgsl"), [PATH]);
    dir.write("shaders/noise.wgsl", NOISE.as_bytes());
    let name = loader.reload(&mut library, PATH).unwrap();
    assert!(library.surface(&name).is_some());
}

#[test]
fn what_a_material_names_and_is_not_there_is_atl_material_0002() {
    let dir = project("missing");
    std::fs::remove_file(dir.path().join("face.png")).unwrap();
    let (mut loader, mut library) = loader(dir.path());
    for (field, text) in [
        ("textures.t_base", MATERIAL.to_owned()),
        ("type", MATERIAL.replace("stone.material-type", "none")),
        ("type", MATERIAL.replace("stone.material-type", "../none")),
    ] {
        dir.write(PATH, text.as_bytes());
        let error = loader.material(&mut library, PATH).unwrap_err().to_string();
        assert!(error.starts_with("ATL-MATERIAL-0002"), "{error}");
        assert!(error.contains(PATH) && error.contains(field), "{error}");
    }
    assert!(
        library.texture_names().next().is_none(),
        "nothing half made"
    );
}

/// A sampler changes no pixel: the settings of a picture are among what the material is made of.
#[test]
fn a_material_is_made_again_when_the_settings_of_its_picture_change() {
    let dir = project("picture-settings");
    let (mut loader, mut library) = loader(dir.path());
    let first = loader.material(&mut library, PATH).unwrap();
    let settings = "face.png.atl";
    assert_eq!(loader.dependents(settings), [PATH]);
    dir.write(
        settings,
        b"//! atlas import 1\n{ sampler: { filter: \"nearest\" } }\n",
    );
    let second = loader.reload(&mut library, PATH).unwrap();
    assert_ne!(second, first);
    let sampler = |name: &str| {
        let texture = library.texture(&format!("{name}/t_base")).unwrap();
        texture.sampler.mag_filter
    };
    assert_eq!(sampler(&first), atlas_render::FilterMode::Linear);
    assert_eq!(sampler(&second), atlas_render::FilterMode::Nearest);
}

#[test]
fn a_material_restored_for_a_new_device_keeps_its_name_and_gets_its_pixels() {
    let dir = project("restore");
    let (mut loader, mut library) = loader(dir.path());
    let name = loader.material(&mut library, PATH).unwrap();
    let texture = format!("{name}/t_base");
    assert!(library.release_pixels(&texture));
    dir.write("face.png", &png([1, 2, 3, 255]));
    assert_eq!(loader.restore(&mut library, PATH).unwrap(), name);
    assert_eq!(library.texture(&texture).unwrap().rgba[..3], [1, 2, 3]);
}

#[test]
fn a_material_loads_on_the_worker_as_in_place_and_a_failure_is_told_once() {
    let dir = project("worker");
    let (mut here, mut library) = loader(dir.path());
    let expected = here.material(&mut library, PATH).unwrap();
    let (mut loader, mut library) = loader(dir.path());
    let mut loads = Loads::default();
    loads.set_background(true);
    assert!(!loads.request(&mut loader, &mut library, PATH, Kind::Material));
    assert!(!loads.request(&mut loader, &mut library, "none.atl", Kind::Material));
    loads.finish(&mut loader, &mut library);
    let Status::Ready(name) = loads.status(PATH) else {
        panic!("not ready");
    };
    assert_eq!(name, expected);
    assert!(library.mips(&format!("{name}/t_mask")).is_some());
    assert!(matches!(loads.status("none.atl"), Status::Failed(Some(_))));
    assert!(matches!(loads.status("none.atl"), Status::Failed(None)));
}

#[test]
fn a_pack_gives_the_material_the_folder_gives() {
    let dir = project("pack");
    let (mut folder, mut library) = loader(dir.path());
    let expected = folder.material(&mut library, PATH).unwrap();
    let files = Project::open(dir.path()).unwrap();
    let picture = ProjectPath::new("face.png").unwrap();
    let kind = EntryKind::Picture;
    let cooked = cook_product(&files, &ImporterSet::standard(), &picture, kind);
    let entries: BTreeMap<String, Vec<u8>> = [
        ("stone.material-type.atl", TYPE.into()),
        (PATH, MATERIAL.into()),
        ("shaders/stone/face.wgsl", SURFACE.into()),
        ("shaders/noise.wgsl", NOISE.into()),
        ("face.png.picture", cooked.unwrap().unwrap()),
    ]
    .map(|(path, bytes)| (path.to_owned(), bytes))
    .into();
    let mut packed = ModelLoader::default();
    packed.set_products(Arc::new(move |path: &str| {
        let entry = entries.get(path).cloned();
        entry.ok_or_else(|| std::io::ErrorKind::NotFound.into())
    }));
    let mut library = MeshLibrary::default();
    assert_eq!(packed.material(&mut library, PATH).unwrap(), expected);
}

#[test]
fn the_table_gives_a_surface_its_texture_ids_and_frees_it_with_its_pictures() {
    let dir = project("table");
    let (mut loader, mut library) = loader(dir.path());
    let value = mesh(&[("material", Value::Str(PATH.into()))]);
    let mut models = Models::new(&mut loader, &mut library);
    let items = models.items("ent", &value, Mat4::IDENTITY).unwrap();
    let name = items[0].material.clone().unwrap();
    let mut table = DrawTable::default();
    let parts = table.resolve(&library, &items);
    let uploads = table.uploads(&library);
    let [(id, MaterialUpload::Surface(material))] = &uploads.materials[..] else {
        panic!("one material with its own surface: {:?}", uploads.materials);
    };
    assert_eq!(parts[0].material, Some(*id));
    let own = ["t_base", "t_mask"].map(|slot| table.texture_id_of(&format!("{name}/{slot}")));
    assert!(own[0].is_some() && own[0] != own[1]);
    assert_eq!(material.textures, own);
    table.keep_used(&library, &parts);
    assert_eq!(table.uploads(&library).textures.len(), 2, "still drawn");
    table.keep_used(&library, &[]);
    let after = table.uploads(&library);
    assert!(after.textures.is_empty() && after.materials.is_empty());
}

#[test]
fn a_job_reads_a_material_on_another_thread_and_the_loader_takes_it() {
    let dir = project("job");
    let (mut here, mut library) = loader(dir.path());
    let expected = here.material(&mut library, PATH).unwrap();
    let (mut loader, mut library) = loader(dir.path());
    let job = loader.material_job(PATH).unwrap();
    let files = job.reads();
    let read = std::thread::spawn(move || job.run()).join().unwrap();
    assert_eq!((read.path(), read.error().is_none()), (PATH, true));
    assert!(read.surface().is_some());
    for file in [PATH, "stone.material-type.atl", "shaders/noise.wgsl"] {
        assert!(
            files.contains(file) && read.reads().contains(file),
            "{file}"
        );
    }
    let name = loader.take_material(&mut library, read).unwrap();
    assert_eq!(name, expected);
    assert!(library.mips(&format!("{name}/t_mask")).is_some());
    // A fault leaves the library as it was; the file that comes back makes it again.
    std::fs::remove_file(dir.path().join("shaders/noise.wgsl")).unwrap();
    let read = loader.material_job(PATH).unwrap().run();
    assert!(read.surface().is_none() && read.error().is_some());
    assert!(loader.take_material(&mut library, read).is_err());
    assert!(library.surface(&name).is_some());
    assert_eq!(loader.dependents("shaders/noise.wgsl"), [PATH]);
}

#[test]
fn a_type_is_read_as_a_material_that_says_nothing() {
    const FILE: &str = "stone.material-type.atl";
    let dir = project("bare");
    let (mut loader, mut library) = loader(dir.path());
    let job = loader.type_job(FILE).unwrap();
    assert!(job.reads().contains("shaders/noise.wgsl"));
    assert!(!job.reads().contains("face.png"));
    let name = loader.take_material(&mut library, job.run()).unwrap();
    let data = library.surface(&name).unwrap();
    assert_eq!(data.params, [[1.0, 1.0, 1.0, 0.0]]);
    assert_eq!(data.textures, [None, None]);
    dir.write("shaders/noise.wgsl", b"fn grain(");
    let read = loader.type_job(FILE).unwrap().run();
    let error = read.error().unwrap().to_string();
    assert!(error.contains("shaders/noise.wgsl:1"), "{error}");
}

/// The type with a flag of the feature `moss`, which its surface reads by both ways.
fn with_moss(dir: &Dir) {
    let option =
        "options: [ { id: \"o_moss\", name: \"moss\", kind: \"bool\", feature: \"moss\" } ] }";
    let ty = TYPE.trim_end().strip_suffix('}').unwrap();
    dir.write(
        "stone.material-type.atl",
        format!("{ty}, {option}\n").as_bytes(),
    );
    let surface = SURFACE.replace(
        "    return out;",
        "    @if(moss) {\n        out.base_color.g = 1.0;\n    }\n    return out;",
    );
    dir.write("shaders/stone/face.wgsl", surface.as_bytes());
    let material = MATERIAL.trim_end().strip_suffix('}').unwrap();
    let material = format!("{material}, options: {{ o_moss: true }} }}\n");
    dir.write("mossy.atl", material.as_bytes());
}

#[test]
fn a_material_chooses_the_options_of_its_type() {
    let dir = project("options");
    with_moss(&dir);
    let (mut loader, mut library) = loader(dir.path());
    let [bare, mossy] = [PATH, "mossy.atl"].map(|path| {
        let name = loader.material(&mut library, path).unwrap();
        library.surface(&name).unwrap().clone()
    });
    assert_eq!((bare.options, mossy.options), (0, 1));
    assert!(Arc::ptr_eq(&bare.surface, &mossy.surface), "one type");
    // Both were composed here: nothing is left for the frame that draws them.
    assert_eq!(mossy.surface.variant_count(), 2);
    assert_eq!(mossy.resolve(&mut |_| None).options, 1);
    let read = loader.material_job("mossy.atl").unwrap().run();
    assert_eq!(read.options(), 1);
}

#[test]
fn a_feature_the_project_leaves_out_refuses_the_material_that_needs_it() {
    let dir = project("features");
    with_moss(&dir);
    let (mut loader, mut library) = loader(dir.path());
    let every = loader.material(&mut library, PATH).unwrap();
    // The same loader, once the project says no feature: another surface, without the option.
    let mut stripped = ModelLoader::default();
    stripped.set_shader_rules(atlas_shader::ShaderRules::new(Some(&[]), 64, 256));
    stripped.set_root(dir.path());
    let name = stripped.material(&mut library, PATH).unwrap();
    assert_ne!(name, every, "made from other rules");
    let ty = library.surface(&name).unwrap().surface.material_type();
    assert!(ty.options().is_empty());
    let read = stripped.material_job("mossy.atl").unwrap().run();
    let error = read.into_error().unwrap();
    assert_eq!(error.code().to_string(), "ATL-SHADER-0012");
    assert!(error.to_string().contains("mossy.atl"), "{error}");
}

#[test]
fn a_listed_variant_is_ready_before_a_material_asks_for_it() {
    const TYPE_FILE: &str = "stone.material-type.atl";
    let dir = project("warm");
    with_moss(&dir);
    let (mut loader, mut library) = loader(dir.path());
    let (told, surfaces) = mpsc::channel();
    let told = Mutex::new(told);
    let mut loads = Loads::default();
    loads.set_background(true);
    loads.set_hook(Some(Arc::new(move |step: Step<'_>| {
        if let Step::Surface(surface, options) = step {
            let _ = told.lock().unwrap().send((Arc::clone(surface), options));
        }
    })));
    // What names nothing of the project is passed over: a type that is gone, an old option.
    for (path, options) in [
        ("gone.material-type.atl", "-"),
        (TYPE_FILE, "o_snow=true"),
        (TYPE_FILE, "o_moss=true"),
    ] {
        loads.warm(&loader, path, options).unwrap();
    }
    let (surface, options) = surfaces.recv().unwrap();
    assert_eq!(options, 1);
    assert_eq!(surface.variant_count(), 1, "its shader is composed");
    drop(surface);
    // The material that comes later is of that surface, and composes nothing.
    let name = loader.material(&mut library, "mossy.atl").unwrap();
    let data = library.surface(&name).unwrap();
    assert_eq!((data.options, data.surface.variant_count()), (1, 1));
    assert!(loads.warm(&loader, "../out.atl", "-").is_err());
}

#[test]
fn a_library_lists_the_variants_it_is_given() {
    let dir = project("listed");
    with_moss(&dir);
    let (mut loader, mut library) = loader(dir.path());
    loader.material(&mut library, PATH).unwrap();
    let log = library.record_variants();
    loader.material(&mut library, "mossy.atl").unwrap();
    let list = log.list();
    let all: Vec<_> = list.iter().collect();
    let ty = "stone.material-type.atl";
    assert_eq!(all, [(ty, "o_moss=false"), (ty, "o_moss=true")]);
}
