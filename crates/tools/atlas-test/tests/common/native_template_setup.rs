/// Drifts its entity along x at `speed` metres per second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drift {
    /// Metres per second along x.
    pub speed: f64,
}
reflect!(Drift { speed: f64 });

/// Walks its entity on the ground where the action `move` points, at `speed` metres per
/// second, and lifts it `jump` metres while the action `jump` is held.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Walker {
    /// Metres per second.
    pub speed: f64,
    /// Metres above the ground while `jump` is held.
    pub jump: f64,
}
reflect!(Walker {
    speed: f64,
    jump: f64
});

/// The project's components and systems.
fn setup(project: &mut Project) {
    project.register::<Drift>().register::<Walker>();
    project.add(System::new("gameplay", |ctx| {
        let dt = ctx.dt;
        let (walk, up) = ctx
            .resources
            .get::<TickInput>()
            .map_or(([0.0; 2], false), |input| {
                (input.vector("move"), input.down("jump"))
            });
        ctx.world
            .for_each::<(&Drift, &mut LocalTransform)>(|_, (drift, local)| {
                local.0.translation.x += drift.speed * dt;
            })?;
        ctx.world
            .for_each::<(&Walker, &mut LocalTransform)>(|_, (walker, local)| {
                local.0.translation.x += walker.speed * walk[0] * dt;
                local.0.translation.z -= walker.speed * walk[1] * dt;
                local.0.translation.y = if up { walker.jump } else { 0.0 };
            })
    }));
}
