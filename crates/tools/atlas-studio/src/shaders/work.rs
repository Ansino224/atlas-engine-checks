//! What the threads of [`super`] do: read and check the materials of the scene and make their
//! pipelines, and draw the preview of one asset (a sphere and an upright plane) on a renderer
//! that goes to the thread with the order and comes back with the picture.

use std::collections::BTreeSet;
use std::sync::Arc;

use atlas_core::{AtlasError, Result};
use atlas_math::{Mat4, Quat, Real, Vec3};
use atlas_render::{Camera, DrawItem, Renderer, Surface};
use atlas_rhi::{DeviceId, Gpu, Texture, TextureUsage};
use atlas_scene_render::{
    apply, DrawTable, GpuObjects, Ids, MaterialJob, MaterialRead, MeshLibrary, ModelLoader, Shape,
    SurfaceData, ViewItem,
};

use super::{Facts, Kind};
use crate::start::thumbnail::Picture;
use crate::task::Cancel;
use crate::viewport::environment::preview;
use crate::viewport::render::{CLEAR, FORMAT, SAMPLES};

/// The size of a preview.
const SIZE: (u32, u32) = (612, 344); // fixed: 16:9, the inspector's width at 200 percent
/// How far the eye of a preview is from what it looks at, metres, and its vertical angle, degrees.
const EYE: (Real, Real) = (3.4, 25.0); // fixed: both shapes fill the height with a margin
/// How far each shape is from the middle, metres.
const APART: Real = 0.62; // fixed: a hand between two shapes one metre wide
/// How far the plane turns towards the light, degrees.
const TURN: Real = -20.0; // fixed: its relief shows
/// How thick the plane is, metres.
const THIN: Real = 0.02; // fixed: no side of it shows

/// A surface whose preview was drawn, with the pipelines the preview did not need still to make.
pub(super) struct Rest {
    /// The asset previewed.
    pub(super) path: String,
    pub(super) surface: Arc<Surface>,
    pub(super) options: u32,
}

/// What a build makes.
pub(super) struct Order {
    /// The materials of the scene, each with the file that changed.
    pub(super) materials: Vec<(MaterialJob, String)>,
    /// The changed files the scene does not read, each with what may be made from it.
    pub(super) checks: Vec<(String, Vec<MaterialJob>)>,
    /// What the preview left.
    pub(super) rest: Option<Rest>,
    pub(super) gpu: Option<Gpu>,
}

/// One thing a build made.
pub(super) enum Built {
    /// A material of the scene; `refused` when the device does not take its pipelines.
    Material {
        read: MaterialRead,
        file: String,
        refused: Option<AtlasError>,
        #[cfg(test)]
        by: std::thread::ThreadId,
    },
    /// A file the scene does not read, with the first error of what is made from it.
    Check {
        file: String,
        error: Option<AtlasError>,
    },
    /// The other pipelines of the asset previewed, with the error of one the device refuses.
    Rest {
        path: String,
        error: Option<AtlasError>,
    },
}

/// Makes what `order` says, until `cancel` asks for the end.
pub(super) fn build(order: Order, cancel: &Cancel) -> Vec<Built> {
    let mut out = Vec::new();
    // What came of the pipelines of the rest, when a material of the scene has the same.
    let mut known = None;
    for (job, file) in order.materials {
        if cancel.cancelled() {
            return out;
        }
        let read = job.run();
        let made = read.surface().zip(order.gpu.as_ref());
        let refused =
            made.and_then(|(s, gpu)| s.prepare(gpu, (FORMAT, SAMPLES), read.options()).err());
        let same = |r: &Rest| {
            r.options == read.options() && made.is_some_and(|(s, _)| Arc::ptr_eq(s, &r.surface))
        };
        if order.rest.as_ref().is_some_and(same) {
            let copy = |e: &AtlasError| AtlasError::coded(e.to_diagnostic());
            known = Some(refused.as_ref().map(copy));
        }
        out.push(Built::Material {
            read,
            file,
            refused,
            #[cfg(test)]
            by: std::thread::current().id(),
        });
    }
    if let Some((rest, gpu)) = order.rest.zip(order.gpu.as_ref()) {
        if cancel.cancelled() {
            return out;
        }
        let make = || {
            let made = rest.surface.prepare(gpu, (FORMAT, SAMPLES), rest.options);
            made.err()
        };
        let error = known.unwrap_or_else(make);
        let path = rest.path;
        out.push(Built::Rest { path, error });
    }
    for (file, jobs) in order.checks {
        let mut error = None;
        for job in jobs {
            if cancel.cancelled() {
                return out;
            }
            if error.is_none() && job.reads().contains(&file) {
                error = job.run().into_error();
            }
        }
        out.push(Built::Check { file, error });
    }
    out
}

/// The preview to make.
pub(super) struct ShotOrder {
    pub(super) path: String,
    pub(super) kind: Kind,
    /// The material, or every type of the project.
    pub(super) jobs: Vec<MaterialJob>,
    pub(super) gpu: Option<Gpu>,
    pub(super) bench: Option<Box<Bench>>,
}

/// A preview, or why there is none.
pub(super) struct Shot {
    pub(super) path: String,
    pub(super) reads: BTreeSet<String>,
    /// The picture (none without a device, or of a shader nothing uses) and the facts.
    pub(super) made: Result<(Option<Picture>, Facts)>,
    pub(super) bench: Option<Box<Bench>>,
    /// What it left for a build.
    pub(super) rest: Option<Rest>,
    #[cfg(test)]
    pub(super) by: std::thread::ThreadId,
}

impl ShotOrder {
    /// Makes it.
    pub(super) fn take(mut self, cancel: &Cancel) -> Shot {
        let mut reads = BTreeSet::new();
        let mut rest = None;
        let made = self.make(&mut reads, &mut rest, cancel);
        let rest = rest.map(|(surface, options)| Rest {
            path: self.path.clone(),
            surface,
            options,
        });
        Shot {
            rest,
            path: self.path,
            reads,
            made,
            bench: self.bench,
            #[cfg(test)]
            by: std::thread::current().id(),
        }
    }

    fn make(
        &mut self,
        reads: &mut BTreeSet<String>,
        rest: &mut Option<(Arc<Surface>, u32)>,
        cancel: &Cancel,
    ) -> Result<(Option<Picture>, Facts)> {
        let (mut first, mut facts) = (None, Facts::default());
        for job in std::mem::take(&mut self.jobs) {
            if cancel.cancelled() {
                return Ok((None, facts));
            }
            if self.kind == Kind::Shader {
                let files = job.reads();
                let uses = files.contains(&self.path);
                reads.extend(files);
                if !uses {
                    continue;
                }
                facts.variants += 1;
            }
            let read = job.run();
            reads.extend(read.reads().iter().cloned());
            if read.surface().is_none() {
                return read.into_error().map_or(Ok((None, facts)), Err);
            }
            first = first.or(Some(read));
        }
        let Some(read) = first else {
            return Ok((None, facts));
        };
        if self.kind == Kind::Material {
            facts.shader = read.shader();
            facts.textures = read
                .surface()
                .map_or(0, |s| s.material_type().textures().len());
        }
        let Some(gpu) = self.gpu.take() else {
            return Ok((None, facts));
        };
        let mut bench = match self.bench.take() {
            Some(bench) => bench,
            None => Box::new(Bench::new(gpu)?),
        };
        *rest = read.surface().cloned().map(|s| (s, read.options()));
        let picture = bench.draw(read);
        self.bench = Some(bench);
        Ok((Some(picture?), facts))
    }
}

/// The renderer of the previews, with what it holds of the last one.
pub(super) struct Bench {
    renderer: Renderer,
    target: Texture,
    table: DrawTable,
    objects: GpuObjects,
    held: Ids,
    gpu: Gpu,
}

impl Bench {
    fn new(gpu: Gpu) -> Result<Self> {
        let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
        Ok(Self {
            renderer: Renderer::with_samples(&gpu, FORMAT, SAMPLES)?,
            target: gpu.create_texture("asset preview", SIZE.0, SIZE.1, FORMAT, usage)?,
            table: DrawTable::default(),
            objects: GpuObjects::default(),
            held: Ids::default(),
            gpu,
        })
    }

    /// The device it draws with.
    pub(super) fn device_id(&self) -> DeviceId {
        self.gpu.device_id()
    }

    /// Gives the renderer what the table holds now and frees what it no longer holds.
    fn upload(&mut self, library: &MeshLibrary) -> Result<()> {
        let changes = self.table.changes(&self.held, library);
        self.held = self.table.ids();
        self.objects.apply(&self.gpu, &mut self.renderer, &changes)
    }

    /// Draws a sphere and a plane of the material.
    fn draw(&mut self, read: MaterialRead) -> Result<Picture> {
        let mut library = MeshLibrary::default();
        let material = ModelLoader::default().take_material(&mut library, read)?;
        // The one pipeline both shapes need (closed, opaque, not mirrored): the others are made
        // after the picture shows ([`Rest`]).
        if let Some(whole) = library.surface(&material).cloned() {
            let target = (FORMAT, SAMPLES);
            let surface = whole.surface.first_look(&self.gpu, target, whole.options)?;
            library.add_surface(&material, SurfaceData { surface, ..whole });
        }
        let item = |shape, matrix| ViewItem {
            entity: String::new(),
            shape,
            matrix,
            color: [1.0; 4],
            texture: None,
            material: Some(material.clone()),
        };
        let plane = Mat4::from_scale_rotation_translation(
            Vec3::new(1.0, 1.0, THIN),
            Quat::from_rotation_y(TURN.to_radians()),
            Vec3::X * APART,
        );
        let items = [
            item(Shape::Sphere, Mat4::from_translation(Vec3::X * -APART)),
            item(Shape::Cuboid, plane),
        ];
        let parts = self.table.resolve(&library, &items);
        self.table.keep_used(&library, &parts);
        self.upload(&library)?;
        let mut drawn: Vec<DrawItem> = parts
            .iter()
            .map(|p| DrawItem {
                mesh: p.mesh,
                matrix: p.matrix,
                color: p.color,
                texture: p.texture,
                material: p.material,
            })
            .collect();
        self.objects.map(&mut drawn);
        let mut look = preview();
        look.lighting.sky = false;
        look.shadow = None; // neither shape is in the other's shadow
        apply(&mut self.renderer, Some(&look));
        let camera = Camera {
            fov_y: EYE.1.to_radians(),
            ..Camera::looking_at(Vec3::Z * EYE.0, Vec3::ZERO, Vec3::Y)
        };
        let (gpu, target) = (&self.gpu, &self.target);
        self.renderer
            .render(gpu, target, &camera, &look.light, &drawn, CLEAR)?;
        Ok(Picture {
            width: SIZE.0,
            height: SIZE.1,
            rgba: gpu.read_texture(target)?,
        })
    }

    /// The meshes, materials, shaders and textures it holds, and the pipelines it made itself.
    #[cfg(test)]
    pub(super) fn counts(&self) -> [usize; 5] {
        let r = &self.renderer;
        [
            r.mesh_count(),
            r.material_count(),
            r.surface_count(),
            r.texture_count(),
            r.surfaces_made(),
        ]
    }
}
