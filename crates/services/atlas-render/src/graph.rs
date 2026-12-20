//! The frame graph: passes declared as data, compiled into an order, render-pass groups and a
//! pool plan before anything touches the GPU ([design](../../../../docs/design/rendering/frame-graph-api.md)).
//!
//! A pass declares what it **samples**, which **colour** and **depth** attachments it draws into
//! and which target it **resolves** into; nothing else. [`FrameGraph::compile`] then:
//!
//! 1. substitutes passes the device cannot run (missing [`Capabilities`] or a [`Tier`] below the
//!    pass's minimum) by their declared fallback, which must write what the original writes and
//!    read nothing more;
//! 2. derives the order from the resources: for each resource, the passes that write it (in the
//!    order they were declared, which is how layered drawing says "after") come before the passes
//!    that only sample it; a *history* resource reverses that (its readers see the previous
//!    frame's contents, so they come before its writers);
//! 3. drops passes nobody needs: a pass is kept only if it writes a marked output or a history
//!    resource, has a side effect, or something kept depends on it;
//! 4. computes the lifetime of each transient resource and assigns **pool slots**: resources that
//!    are not alive together and have the same description share one slot;
//! 5. groups consecutive passes that draw into the same attachments, so they share one GPU
//!    render pass.
//!
//! The result is inspectable ([`Compiled::to_json`]) and deterministic: the same graph always
//! gives the same text, and ties between independent passes are broken by declaration order.

mod compile;

use std::ops::BitOr;

use atlas_core::{err, Result};
use atlas_rhi::TextureFormat;

use crate::errors::DUPLICATE_PASS;

/// What a device can do, as a set of flags (combine with `|`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities(u32);

impl Capabilities {
    /// Nothing beyond drawing.
    pub const NONE: Self = Self(0);
    /// Compute shaders.
    pub const COMPUTE: Self = Self(1);
    /// Timestamp queries (per-pass GPU timings).
    pub const TIMESTAMP_QUERY: Self = Self(2);
    /// Four-sample multisampling.
    pub const MSAA: Self = Self(4);
    /// Everything above.
    pub const ALL: Self = Self(7);

    /// Whether every flag of `other` is set.
    #[must_use]
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    fn names(self) -> String {
        let all = [
            (Self::COMPUTE, "compute"),
            (Self::TIMESTAMP_QUERY, "timestamp-query"),
            (Self::MSAA, "msaa"),
        ];
        let named: Vec<&str> = all
            .iter()
            .filter(|(flag, _)| self.contains(*flag))
            .map(|(_, name)| *name)
            .collect();
        named.join(" and ")
    }
}

impl BitOr for Capabilities {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// Quality tier of a device, from the simplest (`T0`) to the reference one (`T4`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// The simplest hardware.
    T0,
    /// Basic features.
    T1,
    /// Mainstream features.
    T2,
    /// High-end features.
    T3,
    /// Everything, the reference tier.
    T4,
}

/// The capabilities and tier a graph is compiled for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceCaps {
    capabilities: Capabilities,
    tier: Tier,
}

impl DeviceCaps {
    /// A device with these capabilities and this tier.
    #[must_use]
    pub fn new(capabilities: Capabilities, tier: Tier) -> Self {
        Self { capabilities, tier }
    }
}

/// How big a transient texture is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// The size of the output.
    Target,
    /// The render size: the output's size times the render scale (`render.scale`), the size the
    /// 3D scene is drawn at before it is brought to the output.
    Scaled,
    /// A fixed size in pixels.
    Fixed(u32, u32),
}

/// What a texture resource is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexDesc {
    /// Pixel format.
    pub format: TextureFormat,
    /// Size rule.
    pub size: Size,
    /// Samples per pixel (1, 2, 4 or 8).
    pub samples: u32,
}

impl TexDesc {
    /// A description.
    #[must_use]
    pub fn new(format: TextureFormat, size: Size, samples: u32) -> Self {
        Self {
            format,
            size,
            samples,
        }
    }
}

/// A resource of a graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceId(usize);

/// A pass of a graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PassId(usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Transient,
    Imported,
    History,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Transient => "transient",
            Self::Imported => "imported",
            Self::History => "history",
        }
    }
}

struct Resource {
    name: String,
    desc: TexDesc,
    kind: Kind,
}

struct PassDecl {
    name: String,
    requires: Capabilities,
    min_tier: Tier,
    side_effect: bool,
    fallback_of: Option<String>,
    samples: Vec<ResourceId>,
    colors: Vec<ResourceId>,
    depth: Option<ResourceId>,
    resolve: Option<ResourceId>,
}

impl PassDecl {
    /// Every resource the pass writes: its attachments and its resolve target.
    fn writes(&self) -> Vec<ResourceId> {
        let mut all = self.colors.clone();
        all.extend(self.depth);
        all.extend(self.resolve);
        all
    }

    fn unsupported(&self, device: DeviceCaps) -> Option<String> {
        if !device.capabilities.contains(self.requires) {
            return Some(self.requires.names());
        }
        (device.tier < self.min_tier)
            .then(|| format!("tier {:?} (the device is {:?})", self.min_tier, device.tier))
    }
}

/// The passes and resources of one frame.
#[derive(Default)]
pub struct FrameGraph {
    resources: Vec<Resource>,
    passes: Vec<PassDecl>,
    outputs: Vec<ResourceId>,
}

/// Declares one pass; finish with [`PassBuilder::add`].
pub struct PassBuilder<'g> {
    graph: &'g mut FrameGraph,
    pass: PassDecl,
}

impl FrameGraph {
    /// An empty graph.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn resource(&mut self, name: &str, desc: TexDesc, kind: Kind) -> ResourceId {
        self.resources.push(Resource {
            name: name.to_owned(),
            desc,
            kind,
        });
        ResourceId(self.resources.len() - 1)
    }

    /// A texture that lives for this frame only and is taken from the pool.
    pub fn transient(&mut self, name: &str, desc: TexDesc) -> ResourceId {
        self.resource(name, desc, Kind::Transient)
    }

    /// A texture that already exists (the swapchain image, a target the caller owns).
    pub fn import(&mut self, name: &str, desc: TexDesc) -> ResourceId {
        self.resource(name, desc, Kind::Imported)
    }

    /// A texture that keeps its contents from one frame to the next (temporal history): its
    /// readers see the previous frame's contents, so they run before its writers, and a pass that
    /// writes it is always kept.
    pub fn import_history(&mut self, name: &str, desc: TexDesc) -> ResourceId {
        self.resource(name, desc, Kind::History)
    }

    /// Marks a resource as a result of the frame: the passes that write it are kept.
    pub fn mark_output(&mut self, resource: ResourceId) {
        self.outputs.push(resource);
    }

    /// Starts declaring a pass.
    pub fn pass(&mut self, name: &str) -> PassBuilder<'_> {
        PassBuilder {
            graph: self,
            pass: PassDecl {
                name: name.to_owned(),
                requires: Capabilities::NONE,
                min_tier: Tier::T0,
                side_effect: false,
                fallback_of: None,
                samples: Vec::new(),
                colors: Vec::new(),
                depth: None,
                resolve: None,
            },
        }
    }
}

impl PassBuilder<'_> {
    /// The pass reads this texture in a shader.
    #[must_use]
    pub fn sample(mut self, resource: ResourceId) -> Self {
        self.pass.samples.push(resource);
        self
    }

    /// The pass draws into this colour attachment.
    #[must_use]
    pub fn color(mut self, resource: ResourceId) -> Self {
        self.pass.colors.push(resource);
        self
    }

    /// The pass draws into this depth attachment.
    #[must_use]
    pub fn depth(mut self, resource: ResourceId) -> Self {
        self.pass.depth = Some(resource);
        self
    }

    /// The multisampled colour attachment is resolved into this texture.
    #[must_use]
    pub fn resolve(mut self, resource: ResourceId) -> Self {
        self.pass.resolve = Some(resource);
        self
    }

    /// The pass needs these device capabilities.
    #[must_use]
    pub fn requires(mut self, capabilities: Capabilities) -> Self {
        self.pass.requires = capabilities;
        self
    }

    /// The pass needs at least this tier.
    #[must_use]
    pub fn min_tier(mut self, tier: Tier) -> Self {
        self.pass.min_tier = tier;
        self
    }

    /// The pass is kept even if no output depends on it (a capture, a readback).
    #[must_use]
    pub fn side_effect(mut self) -> Self {
        self.pass.side_effect = true;
        self
    }

    /// The pass replaces the pass named `primary` when the device cannot run it. It is not part
    /// of the graph otherwise.
    #[must_use]
    pub fn fallback_of(mut self, primary: &str) -> Self {
        self.pass.fallback_of = Some(primary.to_owned());
        self
    }

    /// Adds the pass.
    ///
    /// # Errors
    /// `ATL-RENDER-0008` if a pass with this name exists.
    pub fn add(self) -> Result<PassId> {
        if self.graph.passes.iter().any(|p| p.name == self.pass.name) {
            return Err(err!(DUPLICATE_PASS, pass = self.pass.name));
        }
        self.graph.passes.push(self.pass);
        Ok(PassId(self.graph.passes.len() - 1))
    }
}

/// Passes that share one GPU render pass: the same attachments, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    passes: Vec<PassId>,
    colors: Vec<ResourceId>,
    depth: Option<ResourceId>,
    resolve: Option<ResourceId>,
}

impl Group {
    /// The passes, in execution order.
    #[must_use]
    pub fn passes(&self) -> &[PassId] {
        &self.passes
    }

    /// The colour attachments.
    #[must_use]
    pub fn colors(&self) -> &[ResourceId] {
        &self.colors
    }

    /// The depth attachment.
    #[must_use]
    pub fn depth(&self) -> Option<ResourceId> {
        self.depth
    }

    /// The resolve target.
    #[must_use]
    pub fn resolve(&self) -> Option<ResourceId> {
        self.resolve
    }
}

/// What [`FrameGraph::compile`] decided.
#[derive(Debug)]
pub struct Compiled {
    pass_names: Vec<String>,
    order: Vec<PassId>,
    culled: Vec<String>,
    substitutions: Vec<(String, String)>,
    groups: Vec<Group>,
    resources: Vec<ResourceInfo>,
    slot_count: usize,
    json: String,
}

#[derive(Debug)]
struct ResourceInfo {
    lifetime: Option<(usize, usize)>,
    slot: Option<usize>,
}

impl Compiled {
    /// The names of the passes that run, in execution order.
    #[must_use]
    pub fn pass_order(&self) -> Vec<&str> {
        self.order
            .iter()
            .map(|p| self.pass_names[p.0].as_str())
            .collect()
    }

    /// The passes that run, in execution order.
    #[must_use]
    pub fn order(&self) -> &[PassId] {
        &self.order
    }

    /// The name of a pass.
    #[must_use]
    pub fn pass_name(&self, pass: PassId) -> &str {
        &self.pass_names[pass.0]
    }

    /// The passes that were dropped because nothing needs them, in declaration order.
    #[must_use]
    pub fn culled(&self) -> Vec<&str> {
        self.culled.iter().map(String::as_str).collect()
    }

    /// The passes that were replaced: (original, fallback).
    #[must_use]
    pub fn substitutions(&self) -> Vec<(&str, &str)> {
        self.substitutions
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect()
    }

    /// The render-pass groups, in execution order.
    #[must_use]
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    /// The names of the passes of a group.
    #[must_use]
    pub fn group_names(&self, group: &Group) -> Vec<&str> {
        group.passes.iter().map(|p| self.pass_name(*p)).collect()
    }

    /// The first and last position (in the execution order) at which a transient is used.
    #[must_use]
    pub fn lifetime(&self, resource: ResourceId) -> Option<(usize, usize)> {
        self.resources[resource.0].lifetime
    }

    /// The pool slot of a transient that is used.
    #[must_use]
    pub fn slot(&self, resource: ResourceId) -> Option<usize> {
        self.resources[resource.0].slot
    }

    /// How many pool slots the frame needs.
    #[must_use]
    pub fn slot_count(&self) -> usize {
        self.slot_count
    }

    /// A text with everything above, in a stable order, for logs and snapshot tests.
    #[must_use]
    pub fn to_json(&self) -> String {
        self.json.clone()
    }
}
