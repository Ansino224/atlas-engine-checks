//! The maths calls of a script (`sin`, `cos`): the deterministic functions of `atlas-math`, so a
//! script that turns an entity gives the same bits on every machine and thread count.

use super::{get, load, load_error, mover, run};
use atlas_ecs::World;
use atlas_math::det;

#[test]
fn script_sin_and_cos_are_the_deterministic_ones() {
    let mut world = World::new();
    let angles = [0.0, 0.5, -1.25, std::f64::consts::FRAC_PI_2, 3.0, 1.0e6];
    let entities: Vec<_> = angles
        .iter()
        .map(|&a| world.spawn((mover(a, 0.0, 0),)).unwrap())
        .collect();
    let mut system = load(
        "void tick(Mover& m) {
            m.offset.x = sin(m.speed);
            m.offset.y = cos(m.speed);
            m.offset.z = sin(1) + cos(2);
        }",
    );
    assert!(run(&mut system, &mut world).is_empty());
    for (entity, angle) in entities.into_iter().zip(angles) {
        let m = get(&world, entity);
        assert_eq!(
            m.offset.x.to_bits(),
            det::sin(angle).to_bits(),
            "sin {angle}"
        );
        assert_eq!(
            m.offset.y.to_bits(),
            det::cos(angle).to_bits(),
            "cos {angle}"
        );
        assert_eq!(
            m.offset.z.to_bits(),
            (det::sin(1.0) + det::cos(2.0)).to_bits(),
            "a whole number is converted"
        );
    }
    // One number each: no other count loads.
    for text in [
        "void tick(Mover& m) { m.offset.x = sin(); }",
        "void tick(Mover& m) { m.offset.x = cos(1.0, 2.0); }",
    ] {
        let error = load_error(text);
        assert!(error.code().to_string().starts_with("ATL-"), "{error}");
    }
}
