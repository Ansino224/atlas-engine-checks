//! Atlas collisions, generic over the dimension: shapes, broadphase, narrowphase and queries.

mod broadphase;
mod contact;
mod contact_posed;
mod epa;
pub mod errors;
mod fit;
mod flat_manifold;
mod geometry;
mod gjk;
mod hull;
mod manifold;
mod penetration;
#[cfg(test)]
mod penetration_tests;
mod polygon;
mod precision;
mod response;
mod rotation;
mod settings;
#[cfg(test)]
mod settings_tests;
mod shape;
mod shape_data;
mod shape_posed;
mod solid;
mod sweep;
#[cfg(test)]
mod test_real;
#[cfg(test)]
mod tolerance_tests;
mod world;

pub use atlas_spatial::{BoxN, Bvh, Ray, RayHit};
pub use broadphase::Broadphase;
pub use contact::{contact, Contact};
pub use contact_posed::{contact_between, contact_posed};
pub use fit::{fit_ball, fit_box, fit_capsule, fit_cylinder, Fit, Fitted};
pub use flat_manifold::{flat_manifold, FlatManifold, FlatSpot};
pub use hull::{ConvexHull, HullEdge, HullFace};
pub use manifold::{manifold, Manifold, Spot};
pub use penetration::{Outcome, Penetration, PenetrationHit, Surface, SurfaceTable};
pub use polygon::{FlatMass, Polygon};
pub use response::{Response, ResponseMatrix};
pub use rotation::Rotation;
pub use settings::CollisionSettings;
pub use shape::{Collider, Shape};
pub use shape_data::{Cylinder, Heightfield, TriangleMesh};
pub use solid::{separation, Rounded, Separation, Solid};
pub use sweep::{sweep, Swept};
pub use world::{CollisionWorld, ContactPair, QueryFilter, SensorEvent, SensorEventKind};
