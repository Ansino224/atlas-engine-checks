//! Which units write only the components of the entity they run for (SRT-2), so the
//! runs for two entities cannot tell which was first and may go at the same time.
//!
//! Every function an entry can reach counts. Reading a module variable is allowed: nothing
//! writes it while such an entry runs. An engine call is allowed unless its row says that it
//! reaches more than the entity ([`Kind::Single`]), which is what a row says by itself.

use std::collections::BTreeSet;

use crate::{Bindings, Kind};
use atlas_lang::ir::{Import, Inst, Module};

/// Whether the host call linked as `import` stays inside the entity.
fn own_call(bindings: &Bindings, import: &Import) -> bool {
    // A field of the entity, or the end of the call.
    let kind = import.name.split(':').next().unwrap_or_default();
    if ["get", "set", "put", "fault"].contains(&kind) {
        return true;
    }
    let call = bindings.linked(&import.name, &import.params, import.ret);
    call.is_some_and(|(call, _)| call.kind() != Kind::Single)
}

/// Whether nothing the function `entry` of `module` can reach leaves the entity it runs for.
pub(super) fn stays_inside(module: &Module, entry: &str, bindings: &Bindings) -> bool {
    let Some(entry) = module.functions.iter().position(|f| f.name == entry) else {
        return false;
    };
    let (mut seen, mut next) = (BTreeSet::from([entry]), vec![entry]);
    while let Some(index) = next.pop() {
        let Some(function) = module.functions.get(index) else {
            return false;
        };
        for inst in function.blocks.iter().flat_map(|b| &b.insts) {
            match inst {
                Inst::Store { .. } => return false,
                Inst::Host { import, .. } => {
                    let import = module.imports.get(import.0 as usize);
                    if !import.is_some_and(|i| own_call(bindings, i)) {
                        return false;
                    }
                }
                Inst::Call { func, .. } => {
                    let callee = func.0 as usize;
                    if seen.insert(callee) {
                        next.push(callee);
                    }
                }
                Inst::Const { .. }
                | Inst::Copy { .. }
                | Inst::Unary { .. }
                | Inst::Binary { .. }
                | Inst::Checked { .. }
                | Inst::CheckedNeg { .. }
                | Inst::Compare { .. }
                | Inst::Convert { .. }
                | Inst::Text { .. }
                | Inst::Load { .. } => {}
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::own_call;
    use crate::Bindings;
    use atlas_lang::ir::Import;
    use atlas_lang::Type;

    #[test]
    fn a_call_nobody_knows_keeps_one_thread() {
        let own = |name: &str, params: &[Type], ret| {
            let import = Import {
                name: name.to_owned(),
                params: params.to_vec(),
                ret,
            };
            own_call(&Bindings::default(), &import)
        };
        let number = Some(Type::F64);
        assert!(own("sin", &[Type::F64], number) && own("get:Mover.speed", &[], number));
        assert!(own("log_info:ai", &[Type::Str], None));
        assert!(own("put:Mover.speed", &[Type::F64], None) && own("fault:nan:x", &[], None));
        for (new, ret) in [
            ("spin", None),
            ("spin:Mover.speed", number),
            ("say:ai", None),
            ("log_enabled", Some(Type::Bool)),
            ("log_enabled:debug", Some(Type::Bool)),
        ] {
            assert!(!own(new, &[], ret), "{new}");
        }
    }
}
