//! Pipelines made while the frames go on (SH-6): a renderer told to
//! ([`crate::Renderer::make_pipelines_behind`]) never makes the pipelines of a material type on
//! the thread that draws. It asks a worker, draws the materials that wait as [`Pending`] says and
//! takes the finished ones at the start of a frame. The worker starts with the first of them, so
//! a scene with the standard type only has none.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use atlas_core::{AtlasError, Result};
use atlas_jobs::{Background, Ticket};
use atlas_rhi::{Gpu, TextureFormat};
use atlas_shader::errors::PIPELINES_FAILED;

use crate::surface::{Surface, Variant, VariantKey};

/// What is drawn while the pipelines of a material are made (`render.shader.pending`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pending {
    /// The variant of the type that reads its options from the material, once there is one: it is
    /// made with the second variant of a type, and until then nothing is drawn.
    #[default]
    Ubershader,
    /// Nothing.
    Skip,
    /// The plain lit model with the colour of the item: easy to see while a game is made.
    Placeholder,
}

impl Pending {
    /// Every choice.
    pub const ALL: [Self; 3] = [Self::Ubershader, Self::Skip, Self::Placeholder]; // fixed: the variants

    /// Its name in the settings.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ubershader => "ubershader",
            Self::Skip => "skip",
            Self::Placeholder => "placeholder",
        }
    }

    /// The choice named `name`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }
}

/// How the pipelines of the materials of a renderer are doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PipelineStats {
    /// Variants whose pipelines are asked for and not there.
    pub waiting: usize,
    /// Variants the device refused.
    pub failed: usize,
    /// Draws since the start of a material whose own pipelines were not there: 0 when all of
    /// them were made ahead.
    pub miss_draws: u64,
}

/// Makes pipelines ahead for one renderer, on any thread ([`crate::Renderer::pipeline_maker`]).
pub struct PipelineMaker {
    pub(crate) gpu: Gpu,
    pub(crate) target: (TextureFormat, u32),
}

impl PipelineMaker {
    /// Makes the pipelines of a material of `surface` whose choices are `options`, on the thread
    /// that calls it; the renderer takes them with the first such material. Does nothing when
    /// there are some.
    ///
    /// # Errors
    /// As [`Surface::prepare`].
    pub fn make(&self, surface: &Surface, options: u32) -> Result<()> {
        let variant = surface.variant(options)?;
        surface.make_ahead(&self.gpu, self.target, &variant)
    }
}

impl std::fmt::Debug for PipelineMaker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PipelineMaker")
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

/// The pipelines of a variant asked for.
struct Build {
    surface: Arc<Surface>,
    variant: Arc<Variant>,
    /// `None` until the frame that starts it.
    ticket: Option<Ticket<Result<()>>>,
}

/// The builds of a renderer.
pub(crate) struct Behind {
    pub(crate) pending: Pending,
    maker: Arc<PipelineMaker>,
    lane: Option<Arc<Background>>,
    builds: Vec<Build>,
    failed: BTreeSet<VariantKey>,
    warnings: Vec<AtlasError>,
    /// Set when the renderer goes: what the worker has not started is not made.
    cancel: Arc<AtomicBool>,
    pub(crate) miss_draws: u64,
}

impl Drop for Behind {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Behind {
    pub(crate) fn new(gpu: &Gpu, target: (TextureFormat, u32), pending: Pending) -> Self {
        let gpu = gpu.for_worker();
        Self {
            pending,
            maker: Arc::new(PipelineMaker { gpu, target }),
            lane: None,
            builds: Vec::new(),
            failed: BTreeSet::new(),
            warnings: Vec::new(),
            cancel: Arc::default(),
            miss_draws: 0,
        }
    }

    /// Builds on `lane` instead of a worker of its own.
    #[cfg(test)]
    pub(crate) fn build_on(&mut self, lane: Arc<Background>) {
        self.lane = Some(lane);
    }

    /// The device its pipelines are made with, for a test that has it refuse one.
    #[cfg(test)]
    pub(crate) fn gpu(&self) -> &Gpu {
        &self.maker.gpu
    }

    /// Whether the pipelines of `key` are asked for and not there.
    pub(crate) fn waits(&self, key: VariantKey) -> bool {
        self.builds.iter().any(|b| b.variant.key == key)
    }

    /// Whether the device refused the pipelines of `key`.
    pub(crate) fn refused(&self, key: VariantKey) -> bool {
        self.failed.contains(&key)
    }

    /// Asks for the pipelines of `variant`, unless they were asked for before. Nothing starts
    /// until the next frame, so what a host makes while it opens (its interface) comes first.
    pub(crate) fn ask(&mut self, surface: &Arc<Surface>, variant: &Arc<Variant>) {
        if !self.waits(variant.key) && !self.refused(variant.key) {
            self.builds.push(Build {
                surface: Arc::clone(surface),
                variant: Arc::clone(variant),
                ticket: None,
            });
        }
    }

    /// Starts what was asked for since the last frame and returns the variants that are ready (in
    /// their surface, [`Surface::take_made`]); it waits for none. The root comes in the place of a
    /// variant the device refused: at once when the renderer `has` its pipelines, else once they
    /// are made.
    ///
    /// # Errors
    /// `Internal` when the worker cannot be started.
    pub(crate) fn frame(
        &mut self,
        has: impl Fn(VariantKey) -> bool,
    ) -> Result<Vec<(Arc<Surface>, Arc<Variant>)>> {
        let mut ready = Vec::new();
        for mut build in std::mem::take(&mut self.builds) {
            match build.ticket.take() {
                None => build.ticket = Some(self.start(&build)?),
                Some(ticket) if !ticket.is_done() => build.ticket = Some(ticket),
                Some(ticket) => {
                    match ticket.wait().flatten() {
                        Ok(()) => ready.push((build.surface, build.variant)),
                        Err(error) => {
                            self.failed.insert(build.variant.key);
                            let root = build.surface.root();
                            if self.pending == Pending::Ubershader && has(root.key) {
                                ready.push((Arc::clone(&build.surface), Arc::clone(root)));
                            } else if self.pending == Pending::Ubershader {
                                self.ask(&build.surface, root);
                            }
                            let path = build.surface.material_type().file();
                            let said =
                                atlas_core::err!(PIPELINES_FAILED, path = path, reason = error);
                            self.warnings.push(said);
                        }
                    }
                    continue;
                }
            }
            self.builds.push(build);
        }
        Ok(ready)
    }

    fn start(&mut self, build: &Build) -> Result<Ticket<Result<()>>> {
        let lane = match &self.lane {
            Some(lane) => Arc::clone(lane),
            // One: DirectX 12 makes one pipeline at a time whatever asks (`Gpu`).
            None => Arc::clone(self.lane.insert(Arc::new(Background::new(1)?))),
        };
        let (surface, variant) = (Arc::clone(&build.surface), Arc::clone(&build.variant));
        let (maker, cancel) = (Arc::clone(&self.maker), Arc::clone(&self.cancel));
        Ok(lane.submit(move || {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            surface.make_ahead(&maker.gpu, maker.target, &variant)
        }))
    }

    pub(crate) fn stats(&self) -> PipelineStats {
        PipelineStats {
            waiting: self.builds.len(),
            failed: self.failed.len(),
            miss_draws: self.miss_draws,
        }
    }

    /// The warnings of the variants the device refused, until a host takes them.
    pub(crate) fn take_warnings(&mut self) -> Vec<AtlasError> {
        std::mem::take(&mut self.warnings)
    }
}
