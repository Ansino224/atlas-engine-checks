//! Which units write only the components of the entity they run for (SRT-2), so the
//! runs for two entities cannot tell which was first and may go at the same time.
//!
//! Every function an entry can reach counts. Reading a module variable is allowed: nothing
//! writes it while such an entry runs. So is writing an exported field of a behaviour, which each
//! entity has its own of. An engine call is allowed unless its row says that it
//! reaches more than the entity ([`Kind::Single`]), which is what a row says by itself.

use std::collections::BTreeSet;

use crate::{Bindings, Kind};
use atlas_lang::ir::{GlobalId, Import, Inst, Module};
use atlas_reflect::FieldSchema;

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

/// What the functions an entry can reach touch.
#[derive(Debug, Default)]
pub(super) struct Touches<'m> {
    /// The module variables they read, by name.
    pub(super) read: BTreeSet<&'m str>,
    /// Those they write.
    pub(super) written: BTreeSet<&'m str>,
    /// Every host call stays inside the entity the entry runs for.
    own_calls: bool,
}

impl<'m> Touches<'m> {
    /// What the function `entry` of `module` can reach touches; `None` when there is none.
    pub(super) fn of(module: &'m Module, entry: &str, bindings: &Bindings) -> Option<Self> {
        let entry = module.functions.iter().position(|f| f.name == entry)?;
        let mut touches = Self {
            own_calls: true,
            ..Self::default()
        };
        let name = |global: &GlobalId| {
            let global = module.globals.get(global.0 as usize);
            global.map(|global| global.name.as_str())
        };
        let (mut seen, mut next) = (BTreeSet::from([entry]), vec![entry]);
        while let Some(index) = next.pop() {
            for inst in module
                .functions
                .get(index)?
                .blocks
                .iter()
                .flat_map(|b| &b.insts)
            {
                match inst {
                    Inst::Store { global, .. } => touches.written.extend(name(global)),
                    Inst::Load { global, .. } => touches.read.extend(name(global)),
                    Inst::Host { import, .. } => {
                        let import = module.imports.get(import.0 as usize);
                        touches.own_calls &= import.is_some_and(|i| own_call(bindings, i));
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
                    | Inst::Text { .. } => {}
                }
            }
        }
        Some(touches)
    }

    /// Whether nothing of it leaves the entity the entry runs for. The module variables `fields` are
    /// the entity's own: each call has the values of its entity.
    pub(super) fn stays_inside(&self, fields: &[FieldSchema]) -> bool {
        let of_entity = |name: &&str| fields.iter().any(|field| field.name == **name);
        self.own_calls && self.written.iter().all(of_entity)
    }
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
