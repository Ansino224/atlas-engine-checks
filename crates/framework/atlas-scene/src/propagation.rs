//! Transform propagation as a scheduled system: the world matrices are derived inside the tick,
//! by the simulation, instead of by a call each host makes after it.
//!
//! [`add_propagation`] registers the group [`TRANSFORM_GROUP`] and in it the system
//! [`PROPAGATE_SYSTEM`], which runs [`propagate_if_changed_on`] with a cache it keeps between ticks
//! and the threads of the simulation.
//! It has the lowest priority, so it ends the tick unless a constraint says otherwise: a system
//! that reads world matrices it wants current orders itself with
//! `.after(PROPAGATE_SYSTEM)`, and one that must move things first needs nothing. It declares no
//! access, so it runs alone and no other system is reported as ambiguous against it.

use std::collections::BTreeSet;

use atlas_core::{Diagnostic, Diagnostics, Result};
use atlas_ecs::Entity;
use atlas_sim::{Simulation, System, SystemGroup};

use crate::errors::NON_FINITE_TRANSFORM;
use crate::hierarchy::{propagate_if_changed_on, HierarchyCache, LocalTransform};

/// The group of the transform systems; disabling it stops propagation.
// fixed: a public name other systems order against
pub const TRANSFORM_GROUP: &str = "transform";

/// The name of the propagation system, for `before` and `after` constraints.
// fixed: a public name other systems order against
pub const PROPAGATE_SYSTEM: &str = "transform.propagate";

/// The propagation system, in [`TRANSFORM_GROUP`] (which the simulation must have; see
/// [`add_propagation`]). An entity whose local transform is refused as non-finite is named
/// once with `ATL-SCENE-0018` (a warning; the entity keeps its last world matrix).
#[must_use]
pub fn propagation_system() -> System {
    let mut cache = HierarchyCache::default();
    let mut named: BTreeSet<Entity> = BTreeSet::new();
    System::new(PROPAGATE_SYSTEM, move |ctx| {
        let report = propagate_if_changed_on(ctx.world, &mut cache, ctx.jobs)?;
        let refused = report.map(|r| r.non_finite).unwrap_or_default();
        if !refused.is_empty() {
            named.retain(|e| ctx.world.is_alive(*e));
            for entity in refused {
                if named.insert(entity) {
                    let what = ctx
                        .world
                        .get::<LocalTransform>(entity)
                        .and_then(LocalTransform::non_finite_part)
                        .unwrap_or("transform");
                    report_non_finite(ctx.diagnostics, entity, what, ctx.tick);
                }
            }
        }
        Ok(())
    })
    .in_group(TRANSFORM_GROUP)
    .priority(i32::MIN)
}

/// Reports the refused (non-finite) local transform of `entity` as `ATL-SCENE-0018`, a
/// warning naming the entity by slot (`3v1`, which a project run shows as its scene id) and
/// `what` part was not finite ([`LocalTransform::non_finite_part`]), with the tick in its
/// context.
pub fn report_non_finite(diagnostics: &Diagnostics, entity: Entity, what: &str, tick: u64) {
    let at = format!("{}v{}", entity.index(), entity.generation());
    diagnostics.report(
        Diagnostic::new(
            &NON_FINITE_TRANSFORM,
            &[("entity", at.clone()), ("what", what.to_owned())],
        )
        .with_context("tick", tick.to_string())
        .with_subject(format!("entity:{at}")),
    );
}

/// Registers [`TRANSFORM_GROUP`] and the propagation system in `sim`.
///
/// # Errors
/// `ATL-SIM-0012` if the simulation already has a group called [`TRANSFORM_GROUP`].
pub fn add_propagation(sim: &mut Simulation) -> Result<()> {
    sim.add_group(SystemGroup::new(TRANSFORM_GROUP))?;
    sim.add(propagation_system());
    Ok(())
}
