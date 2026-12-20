//! Hash of the registered type schema, exchanged in handshakes and stored in snapshots.

use atlas_math::Fnv1a64;
use atlas_reflect::{FieldInfo, TypeInfo, TypeRegistry, VariantKind};

/// Returns a stable hash of every registered type, its fields (names and declared types) and,
/// for an enum, its variants (name, kind and fields, in order).
///
/// Two registries have the same hash exactly when they describe the same types, whatever the
/// order of registration. It detects incompatible data early (network handshake, saves, replays);
/// it is not a security measure. A struct hashes as it did before variants were added (they are
/// written only for an enum, L-reflect-05).
#[must_use]
pub fn schema_hash(registry: &TypeRegistry) -> u64 {
    let mut names: Vec<&'static str> = registry.names().collect();
    names.sort_unstable();
    let mut hasher = Fnv1a64::new();
    for name in names {
        let Some(registration) = registry.get(name) else {
            continue;
        };
        write_info(&mut hasher, name, &registration.info);
    }
    hasher.finish()
}

/// The hash of one type description alone (what [`schema_hash`] adds for it).
#[cfg(test)]
pub(crate) fn info_hash(info: &TypeInfo) -> u64 {
    let mut hasher = Fnv1a64::new();
    write_info(&mut hasher, info.name, info);
    hasher.finish()
}

fn write_fields(hasher: &mut Fnv1a64, fields: &[FieldInfo]) {
    for field in fields {
        hasher.write(field.name.as_bytes());
        hasher.write(&[0]);
        hasher.write(field.type_name.as_bytes());
        hasher.write(&[0]);
    }
}

fn write_info(hasher: &mut Fnv1a64, name: &str, info: &TypeInfo) {
    hasher.write(name.as_bytes());
    hasher.write(&[0]);
    write_fields(hasher, &info.fields);
    // 0xfe never occurs in UTF-8, so a variant cannot be confused with a field.
    for variant in &info.variants {
        let kind = match variant.kind {
            VariantKind::Unit => 0,
            VariantKind::Tuple => 1,
            VariantKind::Struct => 2,
        };
        hasher.write(&[0xfe]);
        hasher.write(variant.name.as_bytes());
        hasher.write(&[0, kind]);
        write_fields(hasher, &variant.fields);
    }
    hasher.write(&[0xff]);
}
