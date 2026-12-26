//! The engine's values of several numbers that a script holds whole (ASL-6): one table for every
//! language, which a test compares with what the types themselves say in reflection.

use atlas_lang::Type;

/// How many numbers a value has at most.
pub const MAX_PARTS: usize = 4; // fixed: the parts of `Vec4` and `Color`

/// A value of several numbers of one type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValueType {
    /// The name, in reflection and in a script.
    pub name: &'static str,
    /// The names of its numbers, in order; at most [`MAX_PARTS`].
    pub parts: &'static [&'static str],
    /// The script type of each number: `Real` is `double` in every build.
    pub part: Type,
}

/// The value types. The rotations and the matrices are not values of a script yet.
// fixed: the maths types of the engine
pub const VALUE_TYPES: &[ValueType] = &[
    ValueType {
        name: "Vec2",
        parts: &["x", "y"],
        part: Type::F64,
    },
    ValueType {
        name: "Vec3",
        parts: &["x", "y", "z"],
        part: Type::F64,
    },
    ValueType {
        name: "Vec4",
        parts: &["x", "y", "z", "w"],
        part: Type::F64,
    },
    ValueType {
        name: "Color",
        parts: &["r", "g", "b", "a"],
        part: Type::F32,
    },
];

impl ValueType {
    /// The value type called `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<&'static Self> {
        VALUE_TYPES.iter().find(|of| of.name == name)
    }
}

#[cfg(test)]
mod tests {
    use atlas_math::{Color, Real, Vec3};
    use atlas_reflect::{reflect, TypeRegistry};

    use super::{ValueType, MAX_PARTS, VALUE_TYPES};
    use crate::{register_math, Bindings, BoundWhole};

    #[test]
    fn the_value_types_are_the_reflected_ones() {
        let mut types = TypeRegistry::new();
        register_math(&mut types).unwrap();
        for of in VALUE_TYPES {
            let info = &types.get(of.name).unwrap().info;
            let names: Vec<&str> = info.fields.iter().map(|f| f.name).collect();
            assert_eq!(names, of.parts, "{}", of.name);
            assert!(of.parts.len() <= MAX_PARTS);
            let real = if of.name == "Color" { "f32" } else { "Real" };
            assert!(info.fields.iter().all(|f| f.type_name == real));
            assert_eq!(ValueType::named(of.name), Some(of));
        }
        assert_eq!(ValueType::named("Quat"), None);
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    struct Inner {
        tint: Color,
        last: Real,
    }
    reflect!(Inner {
        tint: Color,
        last: Real
    });

    #[derive(Clone, Debug, Default, PartialEq)]
    struct Outer {
        first: bool,
        at: Vec3,
        inner: Inner,
    }
    reflect!(Outer {
        first: bool,
        at: Vec3,
        inner: Inner
    });

    /// Another type with the name of a value type and other numbers.
    mod own {
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct Color {
            pub r: f32,
            pub g: f32,
        }
        atlas_reflect::reflect!(Color { r: f32, g: f32 });
    }

    #[test]
    fn a_component_lists_its_whole_values_by_path() {
        let mut types = TypeRegistry::new();
        register_math(&mut types).unwrap();
        types.register::<Inner>().unwrap();
        types.register_component::<Outer>().unwrap();
        let whole = |path: &str, of: &str, first| BoundWhole {
            path: path.to_owned(),
            of: ValueType::named(of).unwrap(),
            first,
        };
        let bindings = Bindings::from_registry(&types);
        let outer = bindings.component("Outer").unwrap();
        let expected = [whole("at", "Vec3", 1), whole("inner.tint", "Color", 4)];
        assert_eq!(outer.wholes, expected);
        assert_eq!(outer.fields[1].path, "at.x");
        assert_eq!(outer.fields[4].path, "inner.tint.r");
        assert_eq!(outer.whole("inner.tint"), Some(&expected[1]));
        assert_eq!(outer.whole("inner"), None);

        // The name alone does not make a value type, and a project keeps its own `Color`.
        let mut types = TypeRegistry::new();
        types.register::<own::Color>().unwrap();
        register_math(&mut types).unwrap();
        types.register::<Inner>().unwrap();
        types.register_component::<Outer>().unwrap();
        let bindings = Bindings::from_registry(&types);
        let outer = bindings.component("Outer").unwrap();
        assert_eq!(outer.wholes, [whole("at", "Vec3", 1)]);
        assert!(outer.field("inner.tint.g").is_some());
    }
}
