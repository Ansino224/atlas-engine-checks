//! What the graphics card holds for both ways, and one picture off screen.

use std::time::{Duration, Instant};

use atlas_core::{AtlasError, Result};
use atlas_jobs::JobSystem;
use atlas_math::Vec3;
use atlas_rhi::{
    BindGroup, BindLayout, Binding, BlendMode, Buffer, BufferUsage, ColorAttachment, CullMode,
    DepthAttachment, DepthLoad, DepthMode, Gpu, LoadOp, PassTimer, PipelineDesc, PipelineState,
    PrimitiveTopology, RenderPassDesc, RenderPipeline, Resource, Stages, StepMode, Texture,
    TextureFormat, TextureUsage, VertexAttribute, VertexFormat, VertexLayout,
};

use crate::bake::{bake, Mesh, ERRORS, TILE};
use crate::field::{Field, BLOCK, STEP};
use crate::grid::{grid_indices, patches, Patch, QUADS, START};
use crate::view::{Bounds, View, NEAR};

/// Most patches of one picture.
// fixed: a spike; a picture that needs more is refused
const MOST_PATCHES: usize = 1 << 16;
/// Tiles baked before their upload, so that few are in memory at once.
// fixed: a spike
const BATCH: usize = 32;

/// The two ways to draw the ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// (a) the CDLOD grid.
    Grid,
    /// (b) the baked tiles.
    Tiles,
}

impl Way {
    /// Both, in the order of the report.
    // fixed: the two ways
    pub const BOTH: [Self; 2] = [Self::Grid, Self::Tiles];
}

/// What one picture took on the CPU, and what it drew.
#[derive(Clone, Copy, Default)]
pub struct Drawn {
    /// Triangles sent.
    pub triangles: usize,
    /// Draw calls.
    pub draws: usize,
    /// Picking, recording and submitting.
    pub cpu: Duration,
}

/// A level of a tile on the card: its indices (none for level 0, whose indices all tiles share)
/// and how many.
type TileLevel = (Option<Buffer>, u32);

/// One baked tile on the card.
struct TileMesh {
    vertices: Buffer,
    /// The levels of [`ERRORS`] from `Tiles::first` on.
    levels: Vec<TileLevel>,
}

/// Way (b) on the card.
pub struct Tiles {
    meshes: Vec<TileMesh>,
    origins: Buffer,
    /// The indices of level 0.
    shared: Option<Buffer>,
    first: usize,
    /// The finest level a picture may use.
    pub finest: usize,
    /// Pixels a level's error may cover.
    pub pixels: f64,
    /// Error, triangles, and megabytes of a mesh with that level alone, for each level.
    pub table: Vec<[f64; 3]>,
    /// Time to bake, and time to bring it to the card.
    pub took: [Duration; 2],
}

impl Tiles {
    /// Bakes and uploads every tile with the levels from `first` on.
    pub fn new(
        gpu: &Gpu,
        field: &Field,
        first: usize,
        skirts: bool,
        jobs: &JobSystem,
    ) -> Result<Self> {
        let side = field.cells() / TILE;
        let all: Vec<[usize; 2]> = (0..side * side).map(|i| [i % side, i / side]).collect();
        let mut meshes = Vec::with_capacity(all.len());
        let mut shared = None;
        let mut table: Vec<[f64; 3]> = ERRORS[first..].iter().map(|e| [*e, 0.0, 0.0]).collect();
        let mut took = [Duration::ZERO; 2];
        for batch in all.chunks(BATCH) {
            let started = Instant::now();
            let baked = jobs.parallel_map(batch, 1, |_, tile| bake(field, *tile, first, skirts));
            took[0] += started.elapsed();
            let started = Instant::now();
            if first == 0 && shared.is_none() {
                shared = baked.first().map(|m| indices(gpu, &m.levels[0].indices));
            }
            meshes.extend(baked.iter().map(|mesh| upload(gpu, mesh, first)));
            finish(gpu)?;
            took[1] += started.elapsed();
            for (i, level) in baked.iter().flat_map(|m| m.levels.iter().enumerate()) {
                let mut used = level.indices.clone();
                used.sort_unstable();
                used.dedup();
                table[i][1] += (level.indices.len() / 3) as f64;
                table[i][2] += ((level.indices.len() + used.len()) * 4) as f64 / 1.0e6;
            }
        }
        let origins = all.iter().map(|[x, z]| ((x | z << 16) * TILE) as u32);
        Ok(Self {
            meshes,
            origins: gpu.create_buffer_with(
                "tile origins",
                BufferUsage::VERTEX,
                &bytes(&origins.collect::<Vec<u32>>()),
            ),
            shared,
            first,
            finest: first,
            pixels: 1.0,
            table,
            took,
        })
    }

    /// Bakes the tiles that hold the samples `from..=to` again.
    pub fn change(
        &mut self,
        gpu: &Gpu,
        field: &Field,
        [from, to]: [[usize; 2]; 2],
        jobs: &JobSystem,
    ) {
        let side = field.cells() / TILE;
        // A sample on the edge belongs to both tiles.
        let from = from.map(|v| v.saturating_sub(1) / TILE);
        let to = to.map(|v| (v / TILE).min(side - 1));
        let touched: Vec<[usize; 2]> = (from[1]..=to[1])
            .flat_map(|z| (from[0]..=to[0]).map(move |x| [x, z]))
            .collect();
        let first = self.first;
        let baked = jobs.parallel_map(&touched, 1, |_, tile| bake(field, *tile, first, true));
        for ([x, z], mesh) in touched.iter().zip(&baked) {
            self.meshes[z * side + x] = upload(gpu, mesh, first);
        }
    }

    /// Bytes of vertices and of indices on the card.
    pub fn bytes(&self) -> [u64; 2] {
        let levels = self.meshes.iter().flat_map(|m| &m.levels);
        [
            self.meshes.iter().map(|m| m.vertices.size()).sum(),
            levels
                .filter_map(|l| l.0.as_ref())
                .chain(&self.shared)
                .map(Buffer::size)
                .sum(),
        ]
    }

    /// The tiles in the picture and the level of each: the coarsest whose error stays small.
    fn pick(&self, field: &Field, view: &View, lod: Vec3) -> Vec<(usize, usize)> {
        let side = field.cells() / TILE;
        let level = (TILE / BLOCK).ilog2() as usize;
        let mut found = Vec::new();
        for tile in 0..side * side {
            let bounds = Bounds::of_block(field, level, tile % side, tile / side);
            if view.sees(&bounds) {
                let allowed = self.pixels * bounds.distance(lod) / view.focal();
                let coarse = ERRORS.iter().rposition(|e| *e <= allowed).unwrap_or(0);
                found.push((tile, coarse.max(self.finest) - self.first));
            }
        }
        found
    }
}

fn indices(gpu: &Gpu, indices: &[u32]) -> Buffer {
    gpu.create_buffer_with("indices", BufferUsage::INDEX, &bytes(indices))
}

fn upload(gpu: &Gpu, mesh: &Mesh, first: usize) -> TileMesh {
    let levels = (first..).zip(&mesh.levels).map(|(number, level)| {
        let own = (number > 0).then(|| indices(gpu, &level.indices));
        (own, level.indices.len() as u32)
    });
    TileMesh {
        levels: levels.collect(),
        vertices: gpu.create_buffer_with("tile", BufferUsage::VERTEX, &bytes(&mesh.vertices)),
    }
}

/// Waits until the card has done everything it was sent.
pub fn finish(gpu: &Gpu) -> Result<()> {
    let mark = gpu.create_buffer_with("mark", BufferUsage::COPY_SRC, &[0; 4]);
    gpu.read_buffer(&mark).map(drop)
}

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A picture is for the eye (and for the times) or for the score.
type Pipelines = [RenderPipeline; 2];

/// The pipelines, the targets and way (a) on the card.
pub struct Painter {
    grid: Pipelines,
    tiles: Pipelines,
    colour: Texture,
    depth: Texture,
    frame: Buffer,
    heights: Buffer,
    patches: Buffer,
    patch_indices: Buffer,
    grid_group: BindGroup,
    tiles_group: BindGroup,
    /// Metres up to which level 0 of the grid is used.
    pub range: f64,
}

impl Painter {
    /// Brings the heights to the card and makes everything a picture of `size` needs.
    pub fn new(gpu: &Gpu, field: &Field, size: (u32, u32)) -> Result<Self> {
        let heights = gpu.create_buffer_with(
            "heights",
            BufferUsage::STORAGE,
            &field.row_bytes(0, field.cells()),
        );
        let frame = gpu.create_buffer_with("frame", BufferUsage::UNIFORM, &[0; 96]);
        let grid_layout = gpu.create_bind_layout(
            "grid",
            &[
                Binding::uniform(0),
                Binding::storage(1, true).seen_by(Stages::VERTEX),
            ],
        )?;
        let tiles_layout = gpu.create_bind_layout("tiles", &[Binding::uniform(0)])?;
        let of_frame = Resource::Buffer(&frame);
        let grid_group =
            gpu.create_bind_group_for(&grid_layout, &[of_frame, Resource::Buffer(&heights)])?;
        let tiles_group = gpu.create_bind_group_for(&tiles_layout, &[Resource::Buffer(&frame)])?;
        let word = |location, step| VertexLayout {
            stride: 4,
            step,
            attributes: vec![VertexAttribute {
                location,
                offset: 0,
                format: VertexFormat::Uint32,
            }],
        };
        let per_patch = [word(0, StepMode::Instance)];
        let per_tile = [word(0, StepMode::Vertex), word(1, StepMode::Instance)];
        let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
        let (width, height) = size;
        Ok(Self {
            grid: pipelines(gpu, "vs_grid", &per_patch, &grid_layout)?,
            tiles: pipelines(gpu, "vs_tile", &per_tile, &tiles_layout)?,
            colour: gpu.create_texture("ground", width, height, COLOUR, usage)?,
            depth: gpu.create_texture(
                "depth",
                width,
                height,
                TextureFormat::Depth32Float,
                TextureUsage::RENDER_TARGET,
            )?,
            patches: gpu.create_buffer_with(
                "patches",
                BufferUsage::VERTEX,
                &vec![0; MOST_PATCHES * 4],
            ),
            patch_indices: gpu.create_buffer_with(
                "patch indices",
                BufferUsage::INDEX,
                &bytes(&grid_indices(QUADS)),
            ),
            frame,
            heights,
            grid_group,
            tiles_group,
            range: 1.0,
        })
    }

    /// Bytes of way (a) on the card.
    pub fn grid_bytes(&self) -> u64 {
        self.heights.size() + self.patches.size() + self.patch_indices.size()
    }

    /// Brings the rows of changed samples to the card.
    pub fn change(&self, gpu: &Gpu, field: &Field, [from, to]: [[usize; 2]; 2]) {
        let offset = from[1] * field.stride() * size_of::<u16>();
        gpu.write_buffer(
            &self.heights,
            offset as u64,
            &field.row_bytes(from[1], to[1]),
        );
    }

    /// Draws the ground seen by `view`, with the levels that an eye at `lod` picks.
    pub fn paint(
        &self,
        gpu: &Gpu,
        field: &Field,
        tiles: Option<&Tiles>,
        (view, lod): (&View, Vec3),
        score: bool,
        timer: Option<&PassTimer>,
    ) -> Result<Drawn> {
        let started = Instant::now();
        let mut drawn = Drawn::default();
        gpu.write_buffer(&self.frame, 0, &self.frame_bytes(field, view, lod));
        let mut frame = gpu.begin_frame();
        {
            let colors = [ColorAttachment {
                texture: &self.colour,
                load: LoadOp::Clear([0.0; 4]),
                resolve: None,
            }];
            let desc = RenderPassDesc {
                colors: &colors,
                depth: Some(DepthAttachment {
                    texture: &self.depth,
                    load: DepthLoad::Clear(0.0),
                }),
            };
            let slot = timer.and_then(|t| t.slot(0));
            let mut pass = match &slot {
                Some(slot) => frame.begin_pass_timed(gpu, &desc, slot)?,
                None => frame.begin_pass(gpu, &desc)?,
            };
            if let Some(tiles) = tiles {
                pass.set_pipeline(&self.tiles[usize::from(score)]);
                pass.set_bind_group(&self.tiles_group);
                pass.set_vertex_buffer(1, &tiles.origins);
                for (tile, level) in tiles.pick(field, view, lod) {
                    let mesh = &tiles.meshes[tile];
                    let (own, count) = &mesh.levels[level];
                    pass.set_vertex_buffer(0, &mesh.vertices);
                    if let Some(indices) = own.as_ref().or(tiles.shared.as_ref()) {
                        pass.set_index_buffer(indices);
                    }
                    pass.draw_indexed(*count, tile as u32..tile as u32 + 1);
                    drawn.triangles += *count as usize / 3;
                    drawn.draws += 1;
                }
            } else {
                let found = patches(field, Some(view), lod, self.range);
                let packed: Vec<u32> = found.into_iter().map(Patch::pack).collect();
                if packed.len() > MOST_PATCHES {
                    let detail = format!("{} patches in one picture", packed.len());
                    return Err(AtlasError::InvalidArgument(detail));
                }
                gpu.write_buffer(&self.patches, 0, &bytes(&packed));
                pass.set_pipeline(&self.grid[usize::from(score)]);
                pass.set_bind_group(&self.grid_group);
                pass.set_vertex_buffer(0, &self.patches);
                pass.set_index_buffer(&self.patch_indices);
                pass.draw_indexed((QUADS * QUADS * 6) as u32, 0..packed.len() as u32);
                drawn.triangles = packed.len() * QUADS * QUADS * 2;
                drawn.draws = 1;
            }
        }
        if let Some(timer) = timer {
            frame.resolve_timer(timer, 1);
        }
        gpu.submit(frame);
        drawn.cpu = started.elapsed();
        Ok(drawn)
    }

    /// The last picture, four bytes a pixel.
    pub fn read(&self, gpu: &Gpu) -> Result<Vec<u8>> {
        gpu.read_texture(&self.colour)
    }

    fn frame_bytes(&self, field: &Field, view: &View, lod: Vec3) -> Vec<u8> {
        let eye = view.eye;
        let cell = [eye.x.floor(), eye.z.floor()];
        let f = view.focal() * 2.0;
        let right = view.right * (f / f64::from(view.size.0));
        let up = view.up * (f / f64::from(view.size.1));
        let (ahead, away) = (view.forward, eye - lod);
        [
            [cell[0], cell[1], field.stride() as f64, STEP],
            [eye.x - cell[0], eye.y, eye.z - cell[1], START],
            [right.x, right.y, right.z, 0.0],
            [up.x, up.y, up.z, 0.0],
            [ahead.x, ahead.y, ahead.z, NEAR],
            [away.x, away.y, away.z, self.range],
        ]
        .iter()
        .flatten()
        .flat_map(|v| (*v as f32).to_le_bytes())
        .collect()
    }
}

/// The colour format of both pictures.
// fixed: `fs_distance` packs a number into four bytes
const COLOUR: TextureFormat = TextureFormat::Rgba8Unorm;

fn pipelines(
    gpu: &Gpu,
    vertex_entry: &str,
    vertex_buffers: &[VertexLayout],
    layout: &BindLayout,
) -> Result<Pipelines> {
    let shader = gpu.create_shader("terrain", include_str!("terrain.wgsl"))?;
    let make = |fragment_entry| {
        gpu.create_pipeline_with(
            &PipelineDesc {
                label: vertex_entry,
                shader: &shader,
                vertex_entry,
                fragment_entry,
                vertex_buffers,
                color_format: COLOUR,
                depth_format: Some(TextureFormat::Depth32Float),
                topology: PrimitiveTopology::TriangleList,
                cull: CullMode::Back,
                uniform_buffers: 0,
                bind_layout: Some(layout),
                blend: BlendMode::Opaque,
                samples: 1,
            },
            &PipelineState {
                depth: DepthMode::Write.reversed(),
                targets: None,
            },
        )
    };
    Ok([make("fs_shade")?, make("fs_distance")?])
}
