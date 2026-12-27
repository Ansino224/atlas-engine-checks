//! The checked program as a module of the shared IR (`atlas-lang`). Nothing is joined, reordered
//! or simplified: an operation of the text is one of the module, so a constant worked out while
//! compiling and the same line in a run give the same bits.

use atlas_lang::ir::{
    Block, BlockId, CheckedOp, FuncId, Function as Lowered, Global, GlobalId, Import, ImportId,
    Inst, Local, LocalInfo, Mark, Module, Terminator,
};
use atlas_lang::{BinOp, CmpOp, TextOp, Type, UnOp, Value};

use crate::tree::{Checked, Do, Expr, Function, Kind, Rounding, Stmt, Ty};

/// The first `float` past every `int`: 2^63. Its negative is the least `int`.
const PAST_INT: f64 = 9_223_372_036_854_775_808.0; // fixed: 2^63, the range of an `i64`

/// The module of a checked file.
pub(crate) fn module(checked: &Checked) -> Module {
    let mut out = Out {
        checked,
        imports: Vec::new(),
    };
    let mut functions: Vec<_> = checked.functions.iter().map(|f| out.function(f)).collect();
    let mut init = None;
    if !checked.shared.is_empty() {
        init = Some(FuncId(functions.len() as u32));
        functions.push(start_values(checked));
    }
    let globals = checked.shared.iter().map(|s| Global {
        name: s.name.clone(),
        ty: s.keep.ir,
    });
    Module {
        globals: globals.collect(),
        imports: out.imports,
        functions,
        init,
    }
}

/// A module whose one function, `name`, gives `value`.
pub(crate) fn one_value(name: &str, value: Expr) -> Module {
    let function = Function {
        name: name.to_owned(),
        ret: Some(value.ty),
        line: value.line,
        body: vec![Stmt {
            line: value.line,
            kind: Do::Return(Some(value)),
        }],
        ..Function::default()
    };
    module(&Checked {
        functions: vec![function],
        ..Checked::default()
    })
}

/// The function that gives each `shared var` its first value. The space in its name keeps it
/// apart from every name of a file.
fn start_values(checked: &Checked) -> Lowered {
    let mut locals = Vec::new();
    let mut insts = Vec::new();
    for (i, shared) in checked.shared.iter().enumerate() {
        let src = Local(i as u32);
        locals.push(LocalInfo::temp(shared.keep.ir));
        insts.push(Inst::Const {
            dst: src,
            value: shared.value.clone(),
        });
        insts.push(Inst::Store {
            global: GlobalId(i as u32),
            src,
        });
    }
    Lowered {
        name: "shared values".to_owned(),
        params: 0,
        ret: None,
        locals,
        blocks: vec![Block {
            insts,
            marks: Vec::new(),
            term: Terminator::Return(None),
        }],
    }
}

/// What the functions of a module share.
struct Out<'a> {
    checked: &'a Checked,
    imports: Vec<Import>,
}

impl Out<'_> {
    fn import(&mut self, import: Import) -> ImportId {
        let place = self.imports.iter().position(|i| *i == import);
        ImportId(place.unwrap_or_else(|| {
            self.imports.push(import);
            self.imports.len() - 1
        }) as u32)
    }

    fn function(&mut self, function: &Function) -> Lowered {
        let named = |(ty, name): &(Ty, String)| LocalInfo::named(ty.ir(), name);
        let mut b = Body {
            out: self,
            locals: function.slots.iter().map(named).collect(),
            blocks: vec![Block {
                insts: Vec::new(),
                marks: Vec::new(),
                term: Terminator::Return(None),
            }],
            at: 0,
            open: true,
            loops: Vec::new(),
            line: function.line,
        };
        b.lines(&function.body);
        if b.open {
            // Of a function with a result, only a place no way leads to is still open.
            let value = function.ret.map(|ty| b.constant(zero(ty), None));
            b.end(Terminator::Return(value));
        }
        Lowered {
            name: function.name.clone(),
            params: function.params as u32,
            ret: function.ret.map(Ty::ir),
            locals: b.locals,
            blocks: b.blocks,
        }
    }
}

fn zero(ty: Ty) -> Value {
    match ty {
        Ty::Bool => Value::Bool(false),
        Ty::Int | Ty::Nothing => Value::I64(0),
        Ty::Float | Ty::Time => Value::F64(0.0),
        Ty::U64 => Value::U64(0),
        Ty::Text => Value::Str("".into()),
    }
}

/// One function while it is written.
struct Body<'a, 'b> {
    out: &'a mut Out<'b>,
    locals: Vec<LocalInfo>,
    blocks: Vec<Block>,
    /// The block that is being written.
    at: usize,
    /// That block has no end yet.
    open: bool,
    /// Where `stop` and `skip` go, the nearest loop last.
    loops: Vec<(BlockId, BlockId)>,
    line: u32,
}

impl Body<'_, '_> {
    fn temp(&mut self, ty: Type) -> Local {
        self.locals.push(LocalInfo::temp(ty));
        Local(self.locals.len() as u32 - 1)
    }

    fn type_of(&self, local: Local) -> Type {
        self.locals
            .get(local.0 as usize)
            .map_or(Type::I64, |l| l.ty)
    }

    fn block(&mut self) -> BlockId {
        self.blocks.push(Block {
            insts: Vec::new(),
            marks: Vec::new(),
            term: Terminator::Return(None),
        });
        BlockId(self.blocks.len() as u32 - 1)
    }

    /// Notes the line for what comes next in the block.
    fn mark(&mut self) {
        let line = self.line;
        if let Some(block) = self.blocks.get_mut(self.at) {
            if block.marks.last().is_none_or(|m| m.line != line) {
                let at = block.insts.len() as u32;
                block.marks.push(Mark { at, line });
            }
        }
    }

    fn push(&mut self, inst: Inst) {
        self.mark();
        if let Some(block) = self.blocks.get_mut(self.at) {
            block.insts.push(inst);
        }
    }

    /// Ends the block.
    fn end(&mut self, term: Terminator) {
        if self.open {
            self.mark();
            if let Some(block) = self.blocks.get_mut(self.at) {
                block.term = term;
            }
        }
        self.open = false;
    }

    fn jump(&mut self, to: BlockId) {
        self.end(Terminator::Jump(to));
    }

    fn branch(&mut self, cond: Local, yes: BlockId, no: BlockId) {
        self.end(Terminator::Branch {
            cond,
            then: yes,
            otherwise: no,
        });
    }

    /// Goes on in `block`.
    fn go(&mut self, block: BlockId) {
        self.at = block.0 as usize;
        self.open = true;
    }

    fn lines(&mut self, lines: &[Stmt]) {
        for line in lines {
            if !self.open {
                // No way leads here, and a block still needs an end.
                return;
            }
            self.line = line.line;
            self.statement(&line.kind);
        }
    }

    fn statement(&mut self, what: &Do) {
        match what {
            Do::Set(slot, value) => {
                self.expr(value, Some(Local(*slot as u32)));
            }
            Do::SetShared(shared, value) => {
                let src = self.expr(value, None);
                self.push(Inst::Store {
                    global: GlobalId(*shared as u32),
                    src,
                });
            }
            Do::SetField(field, value) => {
                let src = self.expr(value, None);
                let Some(field) = self.out.checked.fields.get(*field) else {
                    return;
                };
                let kind = if field.ir.is_float() { "put" } else { "set" };
                let name = format!("{kind}:{}", field.name);
                self.host(name, vec![src], None, None);
            }
            Do::If(arms, other) => {
                let after = self.block();
                for (condition, body) in arms {
                    let (yes, no) = (self.block(), self.block());
                    self.line = condition.line;
                    let cond = self.expr(condition, None);
                    self.branch(cond, yes, no);
                    self.go(yes);
                    self.lines(body);
                    self.jump(after);
                    self.go(no);
                }
                self.lines(other);
                self.jump(after);
                self.go(after);
            }
            Do::While(condition, body) => {
                let (head, inside, after) = (self.block(), self.block(), self.block());
                self.jump(head);
                self.go(head);
                let cond = self.expr(condition, None);
                self.branch(cond, inside, after);
                self.turn(inside, body, (after, head));
                self.jump(head);
                self.go(after);
            }
            Do::For(slot, from, to, body) => {
                let count = Local(*slot as u32);
                // Both ends are worked out before the count gets its first value.
                let from = self.expr(from, None);
                // The end is kept: the lines may change the value it was read from.
                let end = self.temp(Type::I64);
                let to = self.expr(to, Some(end));
                self.push(Inst::Copy {
                    dst: count,
                    src: from,
                });
                let line = self.line;
                let (head, inside) = (self.block(), self.block());
                let (next, after) = (self.block(), self.block());
                self.jump(head);
                self.go(head);
                let more = self.compare(CmpOp::Lt, Type::I64, count, to, None);
                self.branch(more, inside, after);
                self.turn(inside, body, (after, next));
                self.jump(next);
                self.go(next);
                self.line = line;
                let one = self.constant(Value::I64(1), None);
                // It is below `to`, so one more fits.
                self.binary(BinOp::Add, count, one, Some(count));
                self.jump(head);
                self.go(after);
            }
            Do::Return(value) => {
                let value = value.as_ref().map(|value| self.expr(value, None));
                self.end(Terminator::Return(value));
            }
            Do::Stop | Do::Skip => {
                if let Some((stop, skip)) = self.loops.last().copied() {
                    let stops = matches!(what, Do::Stop);
                    self.jump(if stops { stop } else { skip });
                }
            }
            Do::Call(value) => {
                self.expr(value, None);
            }
        }
    }

    fn turn(&mut self, inside: BlockId, body: &[Stmt], leave: (BlockId, BlockId)) {
        self.go(inside);
        self.loops.push(leave);
        self.lines(body);
        self.loops.pop();
    }

    fn constant(&mut self, value: Value, into: Option<Local>) -> Local {
        let dst = into.unwrap_or_else(|| self.temp(value.ty()));
        self.push(Inst::Const { dst, value });
        dst
    }

    fn binary(&mut self, op: BinOp, a: Local, b: Local, into: Option<Local>) -> Local {
        let ty = self.type_of(a);
        let dst = into.unwrap_or_else(|| self.temp(ty));
        self.push(Inst::Binary { op, ty, dst, a, b });
        dst
    }

    fn checked(&mut self, op: CheckedOp, a: Local, b: Local, into: Option<Local>) -> Local {
        let ty = Type::I64;
        let dst = into.unwrap_or_else(|| self.temp(ty));
        let line = self.line;
        self.push(Inst::Checked {
            op,
            ty,
            dst,
            a,
            b,
            line,
        });
        dst
    }

    fn compare(&mut self, op: CmpOp, ty: Type, a: Local, b: Local, into: Option<Local>) -> Local {
        let dst = into.unwrap_or_else(|| self.temp(Type::Bool));
        self.push(Inst::Compare { op, ty, dst, a, b });
        dst
    }

    fn convert(&mut self, src: Local, to: Type, into: Option<Local>) -> Local {
        let from = self.type_of(src);
        let dst = into.unwrap_or_else(|| self.temp(to));
        self.push(Inst::Convert { from, to, dst, src });
        dst
    }

    fn text(&mut self, op: TextOp, args: Vec<Local>, into: Option<Local>) -> Local {
        let dst = into.unwrap_or_else(|| self.temp(op.ret()));
        self.push(Inst::Text { op, args, dst });
        dst
    }

    /// The value of `src`, in the slot that wants it.
    fn keep(&mut self, src: Local, into: Option<Local>) -> Local {
        match into {
            Some(dst) if dst != src => {
                self.push(Inst::Copy { dst, src });
                dst
            }
            _ => src,
        }
    }

    fn host(
        &mut self,
        name: String,
        args: Vec<Local>,
        ret: Option<Type>,
        into: Option<Local>,
    ) -> Local {
        let import = self.out.import(Import {
            name,
            params: args.iter().map(|arg| self.type_of(*arg)).collect(),
            ret,
        });
        let dst = ret.map(|ty| into.unwrap_or_else(|| self.temp(ty)));
        self.push(Inst::Host { import, args, dst });
        dst.unwrap_or(Local(0))
    }

    /// Ends the call with `reason` unless `fine` holds.
    fn unless(&mut self, fine: Local, reason: &str, args: Vec<Local>) {
        let (after, fault) = (self.block(), self.block());
        self.branch(fine, after, fault);
        self.go(fault);
        self.host(format!("fault:{reason}"), args, None, None);
        self.jump(after);
        self.go(after);
    }

    /// The local that holds `value`: `into` when it is given.
    fn expr(&mut self, value: &Expr, into: Option<Local>) -> Local {
        let ty = value.ty.ir();
        let at = value.line;
        match &value.kind {
            Kind::Const(value) => {
                self.line = at;
                self.constant(value.clone(), into)
            }
            // The checker gave each one the type of its place.
            Kind::Whole(n) => self.constant(Value::I64(*n as i64), into),
            Kind::Slot(slot) => self.keep(Local(*slot as u32), into),
            Kind::Shared(shared) => self.shared(*shared, ty, into),
            Kind::Field(field) => {
                self.line = at;
                self.field(*field, into)
            }
            Kind::Convert(to, x) => {
                let src = self.expr(x, None);
                self.convert(src, *to, into)
            }
            Kind::Fits {
                value,
                from,
                span,
                what,
            } => {
                let x = self.expr(value, into);
                self.line = at;
                self.fits(x, *from, *span, what)
            }
            Kind::Number { value, what } => {
                let x = self.expr(value, into);
                self.line = at;
                let fine = self.compare(CmpOp::Eq, Type::F64, x, x, None);
                self.unless(fine, &format!("nan:{what}"), vec![]);
                x
            }
            Kind::ToInt(how, x) => {
                let x = self.expr(x, None);
                self.line = at;
                self.rounded(*how, x, into)
            }
            Kind::Negate(x) | Kind::Not(x) => {
                let src = self.expr(x, None);
                let not = matches!(value.kind, Kind::Not(_));
                let op = if not { UnOp::Not } else { UnOp::Neg };
                let dst = into.unwrap_or_else(|| self.temp(ty));
                self.push(Inst::Unary { op, ty, dst, src });
                dst
            }
            Kind::CheckedNegate(x) => {
                let src = self.expr(x, None);
                self.line = at;
                self.negate(src, into)
            }
            Kind::Abs(x) => {
                let x = self.expr(x, None);
                self.line = at;
                self.absolute(x, into)
            }
            Kind::Binary(op, a, b) => {
                let (a, b) = (self.expr(a, None), self.expr(b, None));
                self.line = at;
                self.binary(*op, a, b, into)
            }
            Kind::Checked(op, a, b) => {
                let (a, b) = (self.expr(a, None), self.expr(b, None));
                self.line = at;
                self.checked(*op, a, b, into)
            }
            Kind::Compare(op, a, b) => {
                let (a, b) = (self.expr(a, None), self.expr(b, None));
                self.line = at;
                self.compare_values(*op, a, b, into)
            }
            Kind::And(parts) => self.each(parts, true, into),
            Kind::Or(parts) => self.each(parts, false, into),
            Kind::Choice(parts) => self.choice(parts, ty, into),
            Kind::Join(parts) => self.join(parts, into),
            Kind::Call(function, args) => {
                let args = args.iter().map(|arg| self.expr(arg, None)).collect();
                self.line = at;
                let called = self.out.checked.functions.get(*function);
                let ret = called.and_then(|f| f.ret);
                let dst = ret.map(|ty| into.unwrap_or_else(|| self.temp(ty.ir())));
                let func = FuncId(*function as u32);
                self.push(Inst::Call { func, args, dst });
                dst.unwrap_or(Local(0))
            }
            Kind::Engine { import, args, ret } => {
                let args = args.iter().map(|arg| self.expr(arg, None)).collect();
                self.line = at;
                self.host(import.clone(), args, *ret, into)
            }
        }
    }

    /// The shared value `index`, a `ty` when nothing says more.
    fn shared(&mut self, index: usize, ty: Type, into: Option<Local>) -> Local {
        let place = self.out.checked.shared.get(index);
        let ty = place.map_or(ty, |s| s.keep.ir);
        let dst = into.unwrap_or_else(|| self.temp(ty));
        self.push(Inst::Load {
            dst,
            global: GlobalId(index as u32),
        });
        dst
    }

    /// The field `index` of the entity, asked for from the engine.
    fn field(&mut self, index: usize, into: Option<Local>) -> Local {
        let Some(field) = self.out.checked.fields.get(index) else {
            return Local(0);
        };
        self.host(format!("get:{}", field.name), vec![], Some(field.ir), into)
    }

    /// `x`, a whole number, or the end of the call when it is not one of the `span` + 1 numbers
    /// from `from`.
    fn fits(&mut self, x: Local, from: i64, span: u64, what: &str) -> Local {
        let low = self.constant(Value::I64(from), None);
        let past = self.binary(BinOp::Sub, x, low, None);
        let past = self.convert(past, Type::U64, None);
        let span = self.constant(Value::U64(span), None);
        let fine = self.compare(CmpOp::Le, Type::U64, past, span, None);
        self.unless(fine, &format!("fit:{what}"), vec![x]);
        x
    }

    /// How far `x`, an `int`, is from 0.
    fn absolute(&mut self, x: Local, into: Option<Local>) -> Local {
        let ty = Type::I64;
        let dst = self.temp(ty);
        self.push(Inst::Copy { dst, src: x });
        let zero = self.constant(Value::I64(0), None);
        let below = self.compare(CmpOp::Lt, ty, x, zero, None);
        let (turned, after) = (self.block(), self.block());
        self.branch(below, turned, after);
        self.go(turned);
        self.negate(x, Some(dst));
        self.jump(after);
        self.go(after);
        self.keep(dst, into)
    }

    /// `a op b` of two values of one type; texts are compared by their letters.
    fn compare_values(
        &mut self,
        op: CmpOp,
        mut a: Local,
        mut b: Local,
        into: Option<Local>,
    ) -> Local {
        let mut of = self.type_of(a);
        if of == Type::Str {
            a = self.text(TextOp::Compare, vec![a, b], None);
            b = self.constant(Value::I32(0), None);
            of = Type::I32;
        }
        self.compare(op, of, a, b, into)
    }

    /// Whether `all` of the `parts` hold, or any of them; what needs no answer does not run.
    fn each(&mut self, parts: &[Expr], all: bool, into: Option<Local>) -> Local {
        let dst = self.temp(Type::Bool);
        let after = self.block();
        for (i, part) in parts.iter().enumerate() {
            self.expr(part, Some(dst));
            if i + 1 < parts.len() {
                let next = self.block();
                let (yes, no) = if all { (next, after) } else { (after, next) };
                self.branch(dst, yes, no);
                self.go(next);
            }
        }
        self.jump(after);
        self.go(after);
        self.keep(dst, into)
    }

    /// One of two values of type `ty`, by the condition before them.
    fn choice(&mut self, parts: &[Expr; 3], ty: Type, into: Option<Local>) -> Local {
        let [condition, yes, no] = parts;
        let cond = self.expr(condition, None);
        let dst = self.temp(ty);
        let (first, second, after) = (self.block(), self.block(), self.block());
        self.branch(cond, first, second);
        for (block, part) in [(first, yes), (second, no)] {
            self.go(block);
            self.expr(part, Some(dst));
            self.jump(after);
        }
        self.go(after);
        self.keep(dst, into)
    }

    /// The text of the `parts`, one after the other.
    fn join(&mut self, parts: &[Expr], into: Option<Local>) -> Local {
        let mut so_far = None;
        for part in parts {
            let part = self.expr(part, None);
            so_far = Some(match so_far {
                None => part,
                Some(before) => self.text(TextOp::Join, vec![before, part], None),
            });
        }
        match so_far {
            Some(text) => self.keep(text, into),
            None => self.constant(zero(Ty::Text), into),
        }
    }

    fn negate(&mut self, src: Local, into: Option<Local>) -> Local {
        let (ty, line) = (Type::I64, self.line);
        let dst = into.unwrap_or_else(|| self.temp(ty));
        self.push(Inst::CheckedNeg { ty, dst, src, line });
        dst
    }

    /// The whole number of `x`: the conversion of the machine goes toward zero, and one step puts
    /// the others right. It is exact: a `float` past 2^53 has no fraction.
    fn rounded(&mut self, how: Rounding, x: Local, into: Option<Local>) -> Local {
        if self.type_of(x) == Type::U64 {
            let most = self.constant(Value::U64(u64::MAX >> 1), None);
            let fine = self.compare(CmpOp::Le, Type::U64, x, most, None);
            self.unless(fine, "fit:an `int`", vec![x]);
            return self.convert(x, Type::I64, into);
        }
        let low = self.constant(Value::F64(-PAST_INT), None);
        let above = self.compare(CmpOp::Ge, Type::F64, x, low, None);
        self.unless(above, "fit:an `int`", vec![x]);
        let high = self.constant(Value::F64(PAST_INT), None);
        let below = self.compare(CmpOp::Lt, Type::F64, x, high, None);
        self.unless(below, "fit:an `int`", vec![x]);
        let whole = self.convert(x, Type::I64, None);
        if how == Rounding::Zero {
            return self.keep(whole, into);
        }
        let back = self.convert(whole, Type::F64, None);
        match how {
            Rounding::Zero => {}
            Rounding::Floor => self.step(CmpOp::Gt, back, x, whole, BinOp::Sub),
            Rounding::Ceil => self.step(CmpOp::Lt, back, x, whole, BinOp::Add),
            Rounding::Nearest => {
                let rest = self.binary(BinOp::Sub, x, back, None);
                let half = self.constant(Value::F64(0.5), None);
                self.step(CmpOp::Ge, rest, half, whole, BinOp::Add);
                let half = self.constant(Value::F64(-0.5), None);
                self.step(CmpOp::Le, rest, half, whole, BinOp::Sub);
            }
        }
        self.keep(whole, into)
    }

    /// Moves `whole` by one when `a op b`.
    fn step(&mut self, op: CmpOp, a: Local, b: Local, whole: Local, by: BinOp) {
        let holds = self.compare(op, Type::F64, a, b, None);
        let (moved, after) = (self.block(), self.block());
        self.branch(holds, moved, after);
        self.go(moved);
        let one = self.constant(Value::I64(1), None);
        self.binary(by, whole, one, Some(whole));
        self.jump(after);
        self.go(after);
    }
}
