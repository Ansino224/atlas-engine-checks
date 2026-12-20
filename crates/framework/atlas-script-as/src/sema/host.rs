//! What bindings add to the analyser (slice S4): the system entry's component parameters, the
//! fields of those components, and the host functions. Each becomes an import of the module
//! (`get:Mover.count`, `set:Mover.count`, `action_down:jump`, `dt`) that the host links at load.

use atlas_lang::ir::{Import, ImportId, Inst, Local};
use atlas_lang::Type;
use atlas_vm::errors::{UNDECLARED_COMPONENT, UNDECLARED_WRITE};

use super::body::{Binding, Body, Lookup};
use super::expr::{val, Ex, Place};
use super::{Cx, Signature, Symbol, View};
use crate::bindings::{host_function_of, Param};
use crate::errors::{ARGUMENT_COUNT, BEYOND_L1, DUPLICATE, UNDEFINED_NAME};
use crate::syntax::{Node, NodeKind as N};
use crate::token::TokenKind as T;

impl Cx<'_> {
    /// The import called `name`, added on first use.
    fn import(&mut self, name: String, params: Vec<Type>, ret: Option<Type>) -> ImportId {
        if let Some(index) = self.imports.iter().position(|i| i.name == name) {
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
        let ret = self.resolve_type(decl.child(N::Type)?)?.0;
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
            let Some(component) = ty.tokens().find(|t| t.kind == T::Ident) else {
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
            .any(|s| crate::game::is_entry(&s.name));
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

    /// The view and field a member chain names (`m.offset.x`); `None` after reporting.
    fn field_ref(&mut self, node: &Node) -> Option<(usize, usize, Type)> {
        let mut segments = Vec::new();
        let mut at = node;
        while at.kind == N::Member {
            segments.push(self.cx.text(at.token(T::Ident)?).to_owned());
            at = at.nodes().next()?;
        }
        let beyond = |body: &mut Self, feature: &str| {
            let args = [("feature", feature.to_owned())];
            body.cx.error(&BEYOND_L1, &args, node.start, node.end);
            None
        };
        if at.kind != N::Name {
            return beyond(self, "Member access");
        }
        let base = self.cx.text(at.token(T::Ident)?).to_owned();
        let view = match self.lookup(&base) {
            Lookup::Local(Binding::View(view)) => view,
            Lookup::Local(Binding::Poisoned) | Lookup::File(Symbol::Poisoned) => return None,
            Lookup::Undefined => {
                self.undefined(at, &base);
                return None;
            }
            _ => return beyond(self, "Member access"),
        };
        segments.reverse();
        let path = segments.join(".");
        let component = self
            .cx
            .bindings
            .and_then(|b| b.component(&self.cx.views[view].component))?;
        if let Some(index) = component.fields.iter().position(|f| f.path == path) {
            return Some((view, index, component.fields[index].ty));
        }
        if component.is_struct(&path) {
            return beyond(self, "A struct value (read one of its number fields)");
        }
        let name = format!("{base}.{path}");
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

    /// A field read: `m.offset.x` as a value.
    pub(super) fn member(&mut self, node: &Node) -> Ex {
        match self.field_ref(node) {
            Some((view, field, ty)) => val(ty, self.read_field(view, field, ty)),
            None => Ex::Error,
        }
    }

    /// A field as the target of an assignment; a view declared read-only is refused.
    pub(super) fn member_place(&mut self, node: &Node) -> Option<Place> {
        let (view, field, ty) = self.field_ref(node)?;
        let declared = &self.cx.views[view];
        if !declared.write {
            let script = self.cx.tree.file.clone();
            let args = [
                ("script", script),
                ("component", declared.component.clone()),
            ];
            self.cx
                .error(&UNDECLARED_WRITE, &args, node.start, node.end);
            return None;
        }
        Some(Place::Field(view, field, ty))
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
    /// arguments. `None` when `name` is not one here (no bindings, or in the module initialiser).
    pub(super) fn host_call(&mut self, name: &str, args: &[&Node], list: &Node) -> Option<Ex> {
        self.cx.bindings?;
        let host = host_function_of(name, args.len()).filter(|_| self.host)?;
        if args.len() != host.params.len() {
            let args = [
                ("name", name.to_owned()),
                ("expected", host.params.len().to_string()),
                ("found", args.len().to_string()),
            ];
            self.cx.error(&ARGUMENT_COUNT, &args, list.start, list.end);
            return Some(Ex::Error);
        }
        let mut import = name.to_owned();
        let (mut types, mut locals, mut ok) = (Vec::new(), Vec::new(), true);
        for (arg, param) in args.iter().zip(host.params) {
            match param {
                Param::Name | Param::Layers => {
                    if let Some(text) = self.name_text(arg, *param == Param::Layers) {
                        import.push(':');
                        import.push_str(&text);
                    } else {
                        self.cx.mismatch("a name in quotes", "an expression", arg);
                        ok = false;
                    }
                }
                Param::Text => {
                    if let Some(text) = self.free_text(arg) {
                        import.push('\0');
                        import.push_str(&text);
                    } else {
                        self.cx.mismatch("a text in quotes", "an expression", arg);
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
        let import = self.cx.import(import, types, host.ret);
        let dst = host.ret.map(|ty| self.temp(ty));
        self.emit(Inst::Host {
            import,
            args: locals,
            dst,
        });
        Some(match (host.ret, dst) {
            (Some(ty), Some(dst)) => val(ty, dst),
            _ => Ex::Void,
        })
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

    /// The text of a string literal of any content: a heredoc (`"""..."""`) as written, a
    /// quoted one with `\\`, `\"`, `\'`, `\n` and `\t` read as the character they stand for
    /// (another `\` stays as written). A NUL is left out: it separates the text in the import.
    fn free_text(&self, arg: &Node) -> Option<String> {
        if arg.kind != N::Literal {
            return None;
        }
        let text = self.cx.text(arg.token(T::String)?);
        if let Some(inner) = text
            .strip_prefix("\"\"\"")
            .and_then(|t| t.strip_suffix("\"\"\""))
        {
            return Some(inner.replace('\0', ""));
        }
        let inner = text.get(1..text.len().checked_sub(1)?)?;
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(e @ ('\\' | '"' | '\'')) => out.push(e),
                    None | Some('\0') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                },
                '\0' => {}
                _ => out.push(c),
            }
        }
        Some(out)
    }
}
