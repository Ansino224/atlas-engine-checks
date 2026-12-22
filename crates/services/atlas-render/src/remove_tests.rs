//! Removing meshes, textures and materials (RO-1): the counts come back to where they were, an
//! id used after its removal is refused and never names the object that took its place, and what
//! a frame still in flight uses stays until that frame is drawn. Rendering tests need a GPU
//! adapter and skip with a message without one.

use atlas_core::Result;
use atlas_math::Vec3;
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};

use crate::skin_tests::{bend, cylinder};
use crate::tests::{camera_at, front_light, gpu, item, pixel, CLEAR, SIZE};
use crate::{
    Camera, CameraStack, DrawItem, GpuBackend, Material, MeshData, NullRenderer, Outline,
    RenderBackend, Renderer, SkinPath, ViewSize, ViewTexture,
};

const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const WHITE: [f32; 4] = [1.0; 4];

fn target(gpu: &Gpu) -> Texture {
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
    gpu.create_texture("target", SIZE, SIZE, FORMAT, usage)
        .unwrap()
}

fn front() -> Camera {
    camera_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO)
}

/// A white cube in the middle, drawn with the texture and the material given.
fn textured(mesh: usize, texture: Option<usize>, material: Option<usize>) -> DrawItem {
    DrawItem {
        texture,
        material,
        ..item(mesh, Vec3::ZERO, WHITE)
    }
}

fn clean(gpu: &Gpu) {
    let errors = gpu.take_errors();
    assert!(
        errors.is_empty(),
        "GPU validation must be clean: {errors:?}"
    );
}

/// The mesh, texture and material counts.
fn counts(r: &Renderer) -> (usize, usize, usize) {
    (r.mesh_count(), r.texture_count(), r.material_count())
}

#[test]
fn a_removed_mesh_id_is_refused() {
    fn codes(b: &mut impl RenderBackend) -> Result<Vec<String>> {
        let draw = |b: &mut dyn FnMut(&DrawItem) -> Result<()>, i: DrawItem| {
            b(&i).map_or_else(|e| e.code().to_string(), |()| "drawn".to_owned())
        };
        let mut out = Vec::new();
        let mesh = b.add_mesh(&MeshData::cuboid([0.5; 3]))?;
        let keep = b.add_mesh(&MeshData::cuboid([0.5; 3]))?;
        let texture = b.add_texture(1, 1, &[255; 4], true)?;
        let material = b.add_material(&Material::default())?;
        b.remove_mesh(mesh)?;
        b.remove_texture(texture)?;
        b.remove_material(material)?;
        // The places are taken again: the old ids still name nothing.
        let mesh_2 = b.add_mesh(&MeshData::uv_sphere(0.5, 8))?;
        let texture_2 = b.add_texture(1, 1, &[255; 4], true)?;
        let material_2 = b.add_material(&Material::default())?;
        assert!(mesh_2 != mesh && texture_2 != texture && material_2 != material);
        assert_ne!(mesh_2, keep);
        let mut render = |i: &DrawItem| b.render(&front(), &front_light(), &[*i], CLEAR).map(drop);
        out.push(draw(&mut render, textured(mesh, None, None)));
        out.push(draw(&mut render, textured(keep, Some(texture), None)));
        out.push(draw(&mut render, textured(keep, None, Some(material))));
        let now = textured(mesh_2, Some(texture_2), Some(material_2));
        out.push(draw(&mut render, now));
        for again in [
            b.remove_mesh(mesh),
            b.remove_texture(texture),
            b.remove_material(material),
            b.add_material(&Material {
                normal_texture: Some(texture),
                ..Material::default()
            })
            .map(drop),
        ] {
            out.push(again.unwrap_err().code().to_string());
        }
        Ok(out)
    }
    let want = [
        "ATL-RENDER-0003",
        "ATL-RENDER-0011",
        "ATL-RENDER-0015",
        "drawn",
        "ATL-RENDER-0003",
        "ATL-RENDER-0011",
        "ATL-RENDER-0015",
        "ATL-RENDER-0014",
    ];
    assert_eq!(codes(&mut NullRenderer::new(FORMAT)).unwrap(), want);
    let Some(gpu) = gpu() else { return };
    let mut on_gpu = GpuBackend::new(&gpu, SIZE, SIZE, FORMAT).unwrap();
    assert_eq!(codes(&mut on_gpu).unwrap(), want);
    clean(&gpu);
}

#[test]
fn a_texture_a_material_uses_is_kept() {
    fn check(b: &mut impl RenderBackend) -> Result<()> {
        let texture = b.add_texture(1, 1, &[255; 4], false)?;
        let material = b.add_material(&Material {
            normal_texture: Some(texture),
            ..Material::default()
        })?;
        let refused = b.remove_texture(texture).unwrap_err();
        assert_eq!(refused.code().to_string(), "ATL-RENDER-0019");
        b.remove_material(material)?;
        b.remove_texture(texture)
    }
    check(&mut NullRenderer::new(FORMAT)).unwrap();
    let Some(gpu) = gpu() else { return };
    check(&mut GpuBackend::new(&gpu, SIZE, SIZE, FORMAT).unwrap()).unwrap();
}

#[test]
fn objects_added_and_removed_100_times_keep_the_counts() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, FORMAT).unwrap();
    let t = target(&gpu);
    let cube = r.add_mesh(&gpu, &MeshData::cuboid([1.0; 3])).unwrap();
    let start = counts(&r);
    let mut first = None;
    for _ in 0..100 {
        let mesh = r.add_mesh(&gpu, &MeshData::cuboid([1.0; 3])).unwrap();
        let skinned = r.add_mesh(&gpu, &cylinder(5, 6)).unwrap();
        r.set_skin_palette(skinned, &bend(0.5)).unwrap();
        let texture = r.add_texture(&gpu, 1, 1, &[0, 255, 0, 255], true).unwrap();
        let material = r
            .add_material(
                &gpu,
                &Material {
                    emissive_texture: Some(texture),
                    ..Material::default()
                },
            )
            .unwrap();
        let items = [
            textured(mesh, Some(texture), Some(material)),
            textured(skinned, Some(texture), None),
            textured(cube, Some(texture), None),
        ];
        r.render(&gpu, &t, &front(), &front_light(), &items, CLEAR)
            .unwrap();
        let picture = gpu.read_texture(&t).unwrap();
        assert_eq!(*first.get_or_insert_with(|| picture.clone()), picture);
        r.remove_material(material).unwrap();
        r.remove_texture(texture).unwrap();
        r.remove_mesh(mesh).unwrap();
        r.remove_mesh(skinned).unwrap();
        assert_eq!(counts(&r), start);
        assert_eq!(r.skin_matrices(), 0, "its palette goes with it");
        assert_eq!(r.material_groups(), 0, "its bind groups go with it");
    }
    clean(&gpu);
}

/// The frame was submitted and not waited for: its picture is the one of a renderer that
/// removed nothing.
#[test]
fn removing_what_a_frame_in_flight_uses_is_safe() {
    let Some(gpu) = gpu() else { return };
    let draw = |remove: bool| {
        let mut r = Renderer::new(&gpu, FORMAT).unwrap();
        let t = target(&gpu);
        let mesh = r.add_mesh(&gpu, &MeshData::cuboid([1.0; 3])).unwrap();
        let texture = r.add_texture(&gpu, 1, 1, &[255, 0, 0, 255], true).unwrap();
        let material = r.add_material(&gpu, &Material::default()).unwrap();
        let items = [textured(mesh, Some(texture), Some(material))];
        r.render(&gpu, &t, &front(), &front_light(), &items, CLEAR)
            .unwrap();
        if remove {
            r.remove_material(material).unwrap();
            r.remove_texture(texture).unwrap();
            r.remove_mesh(mesh).unwrap();
            // What takes the places is not seen by the frame before.
            r.add_mesh(&gpu, &MeshData::cuboid([0.1; 3])).unwrap();
            r.add_texture(&gpu, 1, 1, &[0, 0, 255, 255], true).unwrap();
        }
        let picture = gpu.read_texture(&t).unwrap();
        clean(&gpu);
        picture
    };
    let kept = draw(false);
    assert!(pixel(&kept, 64, 64)[0] > 100, "the red cube is drawn");
    assert_eq!(draw(true), kept);
}

/// The palettes of the meshes left are moved together when one goes: each still bends by its
/// own, set before the removal or after it.
#[test]
fn a_skinned_mesh_keeps_its_shape_when_another_is_removed() {
    let Some(gpu) = gpu() else { return };
    let t = target(&gpu);
    let mesh = cylinder(9, 8);
    let render = |r: &mut Renderer, id: usize| {
        let items = [item(id, Vec3::new(0.0, -1.0, 0.0), RED)];
        r.render(&gpu, &t, &front(), &front_light(), &items, CLEAR)
            .unwrap();
        clean(&gpu);
        r.skinned_vertices(&gpu, id).unwrap()
    };
    for path in [SkinPath::Gpu, SkinPath::Cpu] {
        let alone = |angle: f32| {
            let mut r = Renderer::new(&gpu, FORMAT).unwrap();
            r.set_skinning(path);
            let id = r.add_mesh(&gpu, &mesh).unwrap();
            r.set_skin_palette(id, &bend(angle)).unwrap();
            render(&mut r, id)
        };
        let mut r = Renderer::new(&gpu, FORMAT).unwrap();
        r.set_skinning(path);
        let gone = r.add_mesh(&gpu, &mesh).unwrap();
        let kept = r.add_mesh(&gpu, &mesh).unwrap();
        r.set_skin_palette(gone, &bend(1.2)).unwrap();
        r.set_skin_palette(kept, &bend(0.7)).unwrap();
        r.remove_mesh(gone).unwrap();
        assert!(render(&mut r, kept) == alone(0.7), "{path:?}: set before");
        r.set_skin_palette(kept, &bend(-0.4)).unwrap();
        assert!(render(&mut r, kept) == alone(-0.4), "{path:?}: set after");
        assert_eq!(
            r.set_skin_palette(gone, &bend(0.1))
                .unwrap_err()
                .code()
                .to_string(),
            "ATL-RENDER-0003"
        );
    }
}

/// The texture whose place a live view has: the view goes with it, and its id is refused after.
#[test]
fn a_removed_texture_frees_the_view_in_its_place() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, FORMAT).unwrap();
    let t = target(&gpu);
    let cube = r.add_mesh(&gpu, &MeshData::cuboid([1.0; 3])).unwrap();
    let texture = r.add_texture(&gpu, 1, 1, &[0, 0, 0, 255], true).unwrap();
    let view = ViewTexture {
        name: "map",
        texture: Some(texture),
        size: ViewSize::Fixed(16, 16),
        camera: front(),
        stack: CameraStack::default(),
    };
    let items = [item(cube, Vec3::ZERO, RED)];
    let draw = |r: &mut Renderer| r.render_views(&gpu, &t, &[view], &front_light(), &items, CLEAR);
    draw(&mut r).unwrap();
    assert_eq!(r.view_count(), 1);
    r.remove_texture(texture).unwrap();
    assert_eq!((r.view_count(), r.texture_count()), (0, 0));
    let other = r.add_texture(&gpu, 1, 1, &[9, 9, 9, 255], true).unwrap();
    let error = draw(&mut r).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-RENDER-0011");
    assert_eq!(r.texture_size(other), Some((1, 1, 1)), "left as it is");
    assert_eq!(r.texture_size(texture), None);
    clean(&gpu);
}

/// An outline queued for a mesh removed before the frame draws nothing, also when another mesh
/// took its place.
#[test]
fn an_outline_of_a_removed_mesh_draws_nothing() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(&gpu, FORMAT).unwrap();
    let t = target(&gpu);
    let mesh = r.add_mesh(&gpu, &MeshData::cuboid([1.0; 3])).unwrap();
    let outline = Outline {
        mesh,
        matrix: atlas_math::Mat4::IDENTITY,
        color: [1.0; 3],
        width: 3.0,
    };
    r.outline(outline).unwrap();
    r.remove_mesh(mesh).unwrap();
    r.add_mesh(&gpu, &MeshData::cuboid([1.0; 3])).unwrap();
    r.render(&gpu, &t, &front(), &front_light(), &[], CLEAR)
        .unwrap();
    clean(&gpu);
    let picture = gpu.read_texture(&t).unwrap();
    assert!(picture.chunks_exact(4).all(|p| p == [0, 0, 0, 255]));
    assert!(r.outline(outline).is_err(), "a removed id is refused");
}
