//! What acts on a body besides gravity (OWN-22): the component `Load` says it with plain numbers,
//! and one system gives the sums to the physics backend before each step.
//!
//! The fields are numbers and not vectors on purpose: a behaviour script exports numbers, so a
//! script `scripts/Load.as` with these fields can take the place of this file, with the same
//! scene, once the scripts have the calls for loads (L-script-08).

use atlas_core::Result;
use atlas_math::Vec3;
use atlas_physics::BodyLoad;
use atlas_runtime::project::{reflect, Project, SimContext, System};
use atlas_runtime::Physics;

/// What acts on the body of its entity, for as long as the entity carries it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Load {
    /// A force at the centre of the body.
    pub force_x: f64,
    /// The force upwards.
    pub force_y: f64,
    /// The force along z.
    pub force_z: f64,
    /// A torque about the axes of the world.
    pub torque_x: f64,
    /// The torque about the vertical.
    pub torque_y: f64,
    /// The torque about z.
    pub torque_z: f64,
    /// How strongly the air or the water around the body takes it along.
    pub drag: f64,
    /// How fast that air or water goes.
    pub medium_x: f64,
    /// Its speed upwards.
    pub medium_y: f64,
    /// Its speed along z.
    pub medium_z: f64,
    /// How strongly it takes the turning of the body along.
    pub angular_drag: f64,
    /// How fast it turns.
    pub spin_x: f64,
    /// Its turning about the vertical.
    pub spin_y: f64,
    /// Its turning about z.
    pub spin_z: f64,
    /// Seconds after which all of it goes the other way, the first time after half of them.
    /// 0: never.
    pub turns_every: f64,
}
reflect!(Load {
    force_x: f64 [unit("N"), default(0.0)],
    force_y: f64 [unit("N"), default(0.0)],
    force_z: f64 [unit("N"), default(0.0)],
    torque_x: f64 [unit("N m"), default(0.0)],
    torque_y: f64 [unit("N m"), default(0.0)],
    torque_z: f64 [unit("N m"), default(0.0)],
    drag: f64 [range(0.0, 1000.0), unit("N s/m"), default(0.0)],
    medium_x: f64 [unit("m/s"), default(0.0)],
    medium_y: f64 [unit("m/s"), default(0.0)],
    medium_z: f64 [unit("m/s"), default(0.0)],
    angular_drag: f64 [range(0.0, 1000.0), unit("N m s"), default(0.0)],
    spin_x: f64 [unit("rad/s"), default(0.0)],
    spin_y: f64 [unit("rad/s"), default(0.0)],
    spin_z: f64 [unit("rad/s"), default(0.0)],
    turns_every: f64 [range(0.0, 60.0), unit("s"), default(0.0)],
});

impl Load {
    /// What the body gets in the step that begins at `time` seconds.
    fn at(&self, time: f64) -> BodyLoad {
        let turned =
            self.turns_every > 0.0 && (time / self.turns_every + 0.5).rem_euclid(2.0) >= 1.0;
        let way = if turned { -1.0 } else { 1.0 };
        BodyLoad::default()
            .with_force(Vec3::new(self.force_x, self.force_y, self.force_z) * way)
            .with_torque(Vec3::new(self.torque_x, self.torque_y, self.torque_z) * way)
            .with_drag(
                self.drag,
                Vec3::new(self.medium_x, self.medium_y, self.medium_z) * way,
            )
            .with_angular_drag(
                self.angular_drag,
                Vec3::new(self.spin_x, self.spin_y, self.spin_z) * way,
            )
    }
}

/// The project's component and its system.
pub fn setup(project: &mut Project) {
    project.register::<Load>();
    project.add(System::new("loads", give_loads));
}

/// Gives every body its load for the step that ends this tick.
fn give_loads(ctx: &mut SimContext<'_>) -> Result<()> {
    let time = ctx.tick as f64 * ctx.dt;
    let Some(physics) = ctx.resources.get_mut::<Physics>() else {
        return Ok(());
    };
    let mut loads = Vec::new();
    ctx.world.for_each::<(&Load,)>(|entity, (load,)| {
        // The bodies are made in the first step, after this system.
        if let Some(body) = physics.body_of(entity) {
            loads.push((body, load.at(time)));
        }
    })?;
    physics.backend_mut().add_loads(&loads)
}
