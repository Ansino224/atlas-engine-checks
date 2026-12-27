//! The local transform as a reflected component, so scripts and tools read and write it by name:
//! `LocalTransform` with the fields `translation` (`Vec3`), `rotation` (`Quat`) and `scale`
//! (`Vec3`), whose own fields are reflected by `atlas-reflect`. Its default is the identity.

use std::any::Any;

use atlas_core::{AtlasError, Result};
use atlas_math::Transform;
use atlas_reflect::{private, Describe, FieldInfo, Reflect, TypeInfo, Value};

use crate::hierarchy::LocalTransform;

/// The reflected fields, in order.
const FIELDS: [&str; 3] = ["translation", "rotation", "scale"]; // fixed: the fields of `Transform`

impl Default for LocalTransform {
    /// The identity: at the origin, not rotated, scale one.
    fn default() -> Self {
        Self(Transform::default())
    }
}

impl Reflect for LocalTransform {
    fn to_value(&self) -> Value {
        Value::Struct(vec![
            ("translation".to_owned(), self.0.translation.to_value()),
            ("rotation".to_owned(), self.0.rotation.to_value()),
            ("scale".to_owned(), self.0.scale.to_value()),
        ])
    }

    fn apply(&mut self, value: &Value) -> Result<()> {
        let Value::Struct(fields) = value else {
            return Err(AtlasError::InvalidArgument(format!(
                "expected a struct for LocalTransform, got {value:?}"
            )));
        };
        if let Some((name, _)) = fields.iter().find(|(n, _)| !FIELDS.contains(&n.as_str())) {
            return Err(AtlasError::NotFound(format!(
                "LocalTransform has no field `{name}`"
            )));
        }
        for (name, field) in fields {
            if let Some(target) = self.field_mut(name) {
                target.apply(field)?;
            }
        }
        Ok(())
    }

    fn field(&self, name: &str) -> Option<&dyn Reflect> {
        match name {
            "translation" => Some(&self.0.translation),
            "rotation" => Some(&self.0.rotation),
            "scale" => Some(&self.0.scale),
            _ => None,
        }
    }

    fn field_mut(&mut self, name: &str) -> Option<&mut dyn Reflect> {
        match name {
            "translation" => Some(&mut self.0.translation),
            "rotation" => Some(&mut self.0.rotation),
            "scale" => Some(&mut self.0.scale),
            _ => None,
        }
    }

    fn place(&self, name: &str) -> Option<usize> {
        FIELDS.iter().position(|field| *field == name)
    }

    fn bits(&self, path: &[usize]) -> Option<u64> {
        let (place, rest) = path.split_first()?;
        match *place {
            0 => self.0.translation.bits(rest),
            1 => self.0.rotation.bits(rest),
            2 => self.0.scale.bits(rest),
            _ => None,
        }
    }

    fn set_bits(&mut self, path: &[usize], bits: u64) -> bool {
        let Some((place, rest)) = path.split_first() else {
            return false;
        };
        match *place {
            0 => self.0.translation.set_bits(rest, bits),
            1 => self.0.rotation.set_bits(rest, bits),
            2 => self.0.scale.set_bits(rest, bits),
            _ => false,
        }
    }

    #[inline]
    fn at_leaf<C, L: private::LeafLoop<C>>(
        path: &[usize],
        get: impl Fn(&C) -> &Self + Copy,
        get_mut: impl Fn(&mut C) -> &mut Self + Copy,
        run: L,
    ) -> L::Out {
        use private::at_leaf_of;
        match path.split_first() {
            Some((0, rest)) => at_leaf_of(
                rest,
                move |row| &get(row).0.translation,
                move |row| &mut get_mut(row).0.translation,
                run,
            ),
            Some((1, rest)) => at_leaf_of(
                rest,
                move |row| &get(row).0.rotation,
                move |row| &mut get_mut(row).0.rotation,
                run,
            ),
            Some((2, rest)) => at_leaf_of(
                rest,
                move |row| &get(row).0.scale,
                move |row| &mut get_mut(row).0.scale,
                run,
            ),
            _ => run.run(|_| None, |_, _| None),
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl Describe for LocalTransform {
    const PERSISTENCE: atlas_reflect::Persistence = atlas_reflect::Persistence::Persisted;

    fn type_info() -> TypeInfo {
        TypeInfo::new(
            "LocalTransform",
            vec![
                FieldInfo::new("translation", "Vec3").unit("m"),
                // An editor shows the rotation as Euler angles in degrees.
                FieldInfo::new("rotation", "Quat").unit("deg"),
                FieldInfo::new("scale", "Vec3"),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use atlas_math::{Transform, Vec3};
    use atlas_reflect::{get_path, set_path, Describe, Reflect, Value};

    use crate::LocalTransform;

    #[test]
    fn local_transform_reads_and_writes_by_path() {
        let mut local = LocalTransform::default();
        assert_eq!(local.0, Transform::default());
        set_path(&mut local, "translation.x", &Value::Float(2.5)).unwrap();
        set_path(&mut local, "scale.z", &Value::Float(3.0)).unwrap();
        assert_eq!(local.0.translation, Vec3::new(2.5, 0.0, 0.0));
        assert_eq!(local.0.scale, Vec3::new(1.0, 1.0, 3.0));
        assert_eq!(get_path(&local, "rotation.w").unwrap(), Value::Float(1.0));
        let names: Vec<&str> = LocalTransform::type_info()
            .fields
            .iter()
            .map(|f| f.name)
            .collect();
        assert_eq!(names, ["translation", "rotation", "scale"]);
        let mut copy = LocalTransform::default();
        copy.apply(&local.to_value()).unwrap();
        assert_eq!(copy, local);
        assert!(copy
            .apply(&Value::Struct(vec![("skew".to_owned(), Value::Null)]))
            .is_err());
        assert!(copy.apply(&Value::Int(1)).is_err());
        assert_eq!(copy, local, "a refused value changes nothing");
        assert!(copy.field("rotation").is_some() && copy.field("skew").is_none());
    }

    #[test]
    fn a_transform_field_reads_and_writes_like_the_path() {
        let mut registry = atlas_reflect::TypeRegistry::new();
        registry.register_component::<LocalTransform>().unwrap();
        let handle = registry.get("LocalTransform").unwrap();
        let mut local = LocalTransform::default();
        let fields: [(&str, &[&str]); 3] = [
            ("translation", &["x", "y", "z"]),
            ("rotation", &["x", "y", "z", "w"]),
            ("scale", &["x", "y", "z"]),
        ];
        let mut written = Vec::new();
        for (field, axes) in fields {
            for axis in axes {
                let (path, _) = handle.bits_path(&[field, axis]).unwrap();
                let value = 0.5 + written.len() as f64;
                let name = format!("{field}.{axis}");
                set_path(&mut local, &name, &Value::Float(value)).unwrap();
                // The bits of the value in the type the build keeps numbers in.
                let bits = local.bits(&path).unwrap();
                let mut other = LocalTransform::default();
                assert!(other.set_bits(&path, bits));
                assert_eq!(get_path(&other, &name).unwrap(), Value::Float(value));
                written.push((name, path, value));
            }
        }
        for (name, path, value) in &written {
            assert_eq!(get_path(&local, name).unwrap(), Value::Float(*value));
            assert!(local.bits(path).is_some());
        }
        for path in [&[][..], &[0], &[0, 3], &[1, 4], &[3, 0], &[0, 0, 0]] {
            assert_eq!(local.bits(path), None, "{path:?}");
            assert!(!local.set_bits(path, 0), "{path:?}");
        }
        assert_eq!(local.place("rotation"), Some(1));
        assert_eq!(local.place("skew"), None);
    }

    /// The loops of a column find each number where `bits` of a row does.
    #[test]
    fn a_column_of_transforms_has_the_bits_of_each_row() {
        use atlas_reflect::{ComponentRows, RowSet};
        let paths: Vec<[usize; 2]> = [(0, 3), (1, 4), (2, 3)]
            .into_iter()
            .flat_map(|(field, axes)| (0..axes).map(move |axis| [field, axis]))
            .collect();
        let row = |row: usize| {
            let mut local = LocalTransform::default();
            for (at, path) in paths.iter().enumerate() {
                let value = (row * 10 + at) as f64;
                let mut field = Value::Float(value);
                let bits = {
                    let mut real = atlas_math::Real::default();
                    real.apply(&field).unwrap();
                    field = real.to_value();
                    real.bits(&[]).unwrap()
                };
                assert!(local.set_bits(path, bits), "{field:?}");
            }
            local
        };
        let mut rows: Vec<LocalTransform> = (0..300).map(row).collect();
        let list = [299, 0, 7];
        for path in &paths {
            for set in [RowSet::Range(3..290), RowSet::List(&list)] {
                let mut bits = vec![0; set.len()];
                assert!(rows.fill_bits(&set, path, &mut bits));
                let one: Vec<u64> = set.iter().map(|r| rows[r].bits(path).unwrap()).collect();
                assert_eq!(bits, one, "{path:?}");
                assert_eq!(rows.store_bits(&set, path, &bits), Some(false));
                bits.reverse();
                assert_eq!(rows.store_bits(&set, path, &bits), Some(true));
                let one: Vec<u64> = set.iter().map(|r| rows[r].bits(path).unwrap()).collect();
                assert_eq!(bits, one, "{path:?}");
            }
        }
        for path in [&[][..], &[0], &[0, 3], &[3, 0]] {
            assert!(
                !rows.fill_bits(&RowSet::Range(0..1), path, &mut [0]),
                "{path:?}"
            );
            assert_eq!(rows.store_bits(&RowSet::Range(0..1), path, &[1]), None);
        }
    }
}
