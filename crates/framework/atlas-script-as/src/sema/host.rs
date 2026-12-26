//! What bindings add to the analyser (slice S4): the system entry's component parameters, the
//! fields of those components, and the host functions. Each becomes an import of the module
//! (`get:Mover.count`, `set:Mover.count`, `action_down:jump`, `dt`) that the host links at load.

use atlas_lang::ir::{Import, ImportId, Inst, Local};
use atlas_lang::Type;
use atlas_script::errors::refused;
use atlas_script::{Param, View};
use atlas_vm::errors::UNDECLARED_COMPONENT;

use super::body::Body;
use super::expr::{val, Ex, Val};
use super::place::{Place, Root};
use super::rules::{implicit, Ty};
use super::{text, Cx, Signature};
use crate::errors::{ARGUMENT_COUNT, BEYOND_L1, DUPLICATE, UNDEFINED_NAME};
use crate::syntax::{Node, NodeKind as N};
use crate::token::TokenKind as T;

impl Cx<'_> {
    /// The import called `name` with these parameters, added on first use.
    fn import(&mut self, name: String, params: Vec<Type>, ret: Option<Type>) -> ImportId {
        let known = |i: &Import| i.name == name && i.params == params;
        if let Some(index) = self.imports.iter().position(known) {
            return ImportId(index as u32);
        }
        self.imports.push(Import { name, params, ret });
        ImportId(self.imports.len() as u32 - 1)
    }

    /// The signature of a system entry (`tick` or `tick_paused`): a parameter whose type names a
    /// bound component is a view (`const T& name` reads, `T& name` writes) and is not a
    /// parameter of the function; the others are ordinary parameters (the loader then refuses
    /// the entry). The second entry of a script declares the same views as the first.
    pub(super) fn entry_signature(&mut self, decl: &Node) -> Option<Signature> {
        let bindings = self.bindings?;
        let ret = self.result_type(decl)?;
        let name = self.text(decl.token(T::Ident)?).to_owned();
        let mut params = Vec::new();
        let mut views: Vec<View> = Vec::new();
        let mut ok = true;
        for param in decl.child(N::ParamList)?.nodes() {
            let pname = param
                .token(T::Ident)
                .map_or("", |t| self.text(t))
                .to_owned();
            let Some(ty) = param.child(N::Type) else {
                ok = false;
                continue;
            };
            // A component wins over a value type of its name.
            let is_component = |name: &str| {
                bindings.component(name).is_some()
                    || (name != text::TYPE && self.whole_type(name).is_none())
            };
            let Some(component) = ty
                .tokens()
                .find(|t| t.kind == T::Ident && is_component(self.text(t)))
            else {
                if let Some(amp) = param.token(T::Amp) {
                    let feature = "A reference parameter".to_owned();
                    self.error(&BEYOND_L1, &[("feature", feature)], amp.start, amp.end);
                    ok = false;
                } else if let Some((ty, constant)) = self.value_type(ty) {
                    params.push((pname, ty, constant));
                } else {
                    ok = false;
                }
                continue;
            };
            let simple = ty.nodes().next().is_none()
                && ty
                    .tokens()
                    .all(|t| std::ptr::eq(t, component) || t.kind == T::Const);
            let cname = self.text(component).to_owned();
            ok = false;
            if !simple {
                let feature = "This type".to_owned();
                self.error(&BEYOND_L1, &[("feature", feature)], ty.start, ty.end);
            } else if bindings.component(&cname).is_none() {
                let (start, end) = (component.start, component.end);
                self.error(&UNDEFINED_NAME, &[("name", cname)], start, end);
            } else if param.token(T::Amp).is_none() {
                self.mismatch(&format!("a reference ({cname}& name)"), "a value", param);
            } else if views.iter().any(|v| v.component == cname) {
                self.error(&DUPLICATE, &[("name", cname)], ty.start, ty.end);
            } else {
                let write = ty.token(T::Const).is_none() && param.token(T::In).is_none();
                views.push(View {
                    name: pname,
                    component: cname,
                    write,
                });
                ok = true;
            }
        }
        let first = !self
            .signatures
            .iter()
            .any(|s| atlas_script::is_entry(&s.name));
        if first {
            self.views = views;
        } else if ok && views != self.views {
            let list = decl.child(N::ParamList)?;
            self.mismatch(
                "the component parameters of the other entry",
                "others",
                list,
            );
            ok = false;
        }
        ok.then_some(Signature { name, params, ret })
    }
}

impl Body<'_, '_> {
    /// Reports `name` as a component the entry does not declare; `false` when it is not a
    /// bound component.
    pub(super) fn undeclared(&mut self, node: &Node, name: &str) -> bool {
        let bound = self.cx.bindings.and_then(|b| b.component(name)).is_some();
        if bound {
            let script = self.cx.tree.file.clone();
            let args = [("script", script), ("component", name.to_owned())];
            self.cx
                .error(&UNDECLARED_COMPONENT, &args, node.start, node.end);
        }
        bound
    }

    /// The field a member chain on the component `view` names (`m.offset.x`), or a whole value
    /// (`m.offset`); `None` after reporting.
    pub(super) fn field_ref(&mut self, node: &Node, view: usize) -> Option<Place> {
        let mut segments = Vec::new();
        let mut at = node;
        while at.kind == N::Member {
            segments.push(self.cx.text(at.token(T::Ident)?));
            at = at.nodes().next()?;
        }
        segments.reverse();
        let path = segments.join(".");
        let component = self
            .cx
            .bindings
            .and_then(|b| b.component(&self.cx.views[view].component))?;
        let field = |index, ty| {
            Some(Place {
                root: Root::Field(view, index),
                ty,
                constant: false,
            })
        };
        if let Some(index) = component.fields.iter().position(|f| f.path == path) {
            return field(index, Ty::One(component.fields[index].ty));
        }
        if let Some(whole) = component.whole(&path) {
            return field(whole.first, Ty::Whole(whole.of));
        }
        if component.is_struct(&path) {
            let feature = "A struct value (read one of its number fields)".to_owned();
            self.cx
                .error(&BEYOND_L1, &[("feature", feature)], node.start, node.end);
            return None;
        }
        let name = format!("{}.{path}", self.cx.text(at.token(T::Ident)?));
        self.cx
            .error(&UNDEFINED_NAME, &[("name", name)], node.start, node.end);
        None
    }

    /// The component and the field path of a view's field.
    fn field_name(&self, view: usize, field: usize) -> Option<String> {
        let component = &self.cx.views[view].component;
        let bound = self.cx.bindings?.component(component)?;
        Some(format!("{component}.{}", bound.fields.get(field)?.path))
    }

    pub(super) fn read_field(&mut self, view: usize, field: usize, ty: Type) -> Local {
        let dst = self.temp(ty);
        if let Some(name) = self.field_name(view, field) {
            let import = self.cx.import(format!("get:{name}"), Vec::new(), Some(ty));
            self.emit(Inst::Host {
                import,
                args: Vec::new(),
                dst: Some(dst),
            });
        }
        dst
    }

    pub(super) fn write_field(&mut self, view: usize, field: usize, ty: Type, src: Local) {
        if let Some(name) = self.field_name(view, field) {
            let import = self.cx.import(format!("set:{name}"), vec![ty], None);
            self.emit(Inst::Host {
                import,
                args: vec![src],
                dst: None,
            });
        }
    }

    /// A call of a host function (`dt()`, `action_down("jump")`, `sound_volume(h, 0.5)`): its
    /// names join the import's name (`action_down:jump`), its values are the import's
    /// arguments. A call the script may not make is refused here. `None` when `name` is not one
    /// here (no bindings, or in the module initialiser).
    pub(super) fn host_call(&mut self, name: &str, args: &[&Node], list: &Node) -> Option<Ex> {
        let bindings = self.cx.bindings?;
        let host = bindings.call(name, args.len()).filter(|_| self.host)?;
        if let Some((why, args)) = refused(bindings.permissions(), &self.cx.tree.file, host) {
            self.cx.error(why, &args, list.start, list.end);
            return Some(Ex::Error);
        }
        if args.len() != host.params.len() {
            let args = [
                ("name", name.to_owned()),
                ("expected", host.params.len().to_string()),
                ("found", args.len().to_string()),
            ];
            self.cx.error(&ARGUMENT_COUNT, &args, list.start, list.end);
            return Some(Ex::Error);
        }
        if bindings.forms(name, args.len()).nth(1).is_some() {
            return Some(self.host_form(name, args));
        }
        let mut import = name.to_owned();
        let (mut types, mut locals, mut ok) = (Vec::new(), Vec::new(), true);
        for (arg, param) in args.iter().zip(host.params) {
            match &param.takes {
                Param::Name | Param::Layers => {
                    if let Some(text) = self.name_text(arg, param.takes == Param::Layers) {
                        import.push(':');
                        import.push_str(&text);
                    } else {
                        self.cx.mismatch("a name in quotes", "an expression", arg);
                        ok = false;
                    }
                }
                Param::Value(ty) => match self.value_as(arg, *ty) {
                    Some(local) => {
                        types.push(*ty);
                        locals.push(local);
                    }
                    None => ok = false,
                },
            }
        }
        if !ok {
            return Some(Ex::Error);
        }
        Some(self.host_emit(import, types, locals, host.ret))
    }

    /// A call with several forms of as many arguments (`min` of `int`, `int64` and `double`),
    /// all of them values: the first form every value converts to by itself, else the last, whose
    /// mismatch is reported.
    fn host_form(&mut self, name: &str, args: &[&Node]) -> Ex {
        let values: Vec<Option<Val>> = args.iter().map(|arg| self.value(arg)).collect();
        let Some(values) = values.into_iter().collect::<Option<Vec<_>>>() else {
            return Ex::Error;
        };
        let Some(bindings) = self.cx.bindings else {
            return Ex::Error;
        };
        let fits = |takes: Param, v: &Val| match takes {
            Param::Value(ty) => implicit(v.ty, ty, v.constant),
            Param::Name | Param::Layers => false,
        };
        let mut forms = bindings.forms(name, args.len());
        let last = forms.clone().next_back();
        let form = forms.find(|form| {
            form.params
                .iter()
                .zip(&values)
                .all(|(p, v)| fits(p.takes, v))
        });
        let Some(form) = form.or(last) else {
            return Ex::Error;
        };
        let (mut types, mut locals) = (Vec::new(), Vec::new());
        for ((param, value), arg) in form.params.iter().zip(values).zip(args) {
            let Param::Value(ty) = param.takes else {
                return Ex::Error;
            };
            types.push(ty);
            locals.push(self.coerce(value, ty, arg));
        }
        match locals.into_iter().collect() {
            Some(locals) => self.host_emit(name.to_owned(), types, locals, form.ret),
            None => Ex::Error,
        }
    }

    /// Writes the call of the import with these arguments.
    fn host_emit(
        &mut self,
        import: String,
        types: Vec<Type>,
        args: Vec<Local>,
        ret: Option<Type>,
    ) -> Ex {
        let import = self.cx.import(import, types, ret);
        let dst = ret.map(|ty| self.temp(ty));
        self.emit(Inst::Host { import, args, dst });
        match (ret, dst) {
            (Some(ty), Some(dst)) => val(ty, dst),
            _ => Ex::Void,
        }
    }

    /// The text of a string literal without its quotes, when it is a plain name (letters,
    /// digits, `_`, `-`, `.` and `/`, so a sound path is one) or, with `list`, several of them
    /// with commas and spaces between, or none.
    fn name_text(&self, arg: &Node, list: bool) -> Option<String> {
        if arg.kind != N::Literal {
            return None;
        }
        let token = arg.token(T::String)?;
        let text = self.cx.text(token);
        let inner = text.get(1..text.len().checked_sub(1)?)?;
        let plain = (list || !inner.is_empty())
            && inner.bytes().all(|b| {
                b.is_ascii_alphanumeric()
                    || matches!(b, b'_' | b'-' | b'.' | b'/')
                    || (list && matches!(b, b',' | b' '))
            });
        plain.then(|| inner.to_owned())
    }
}
