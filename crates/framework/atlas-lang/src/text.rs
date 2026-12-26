//! The stable text form of the IR (for tests, the debugger and `atlas check --ir` later).
//!
//! ```text
//! global @0 counter: i32
//! import h0 dt() -> f64
//! fn fib(%0 n: i32) -> i32 {
//!     let %1: i32
//! b0:
//!     %1 = const i32 2
//!     ...
//!     br %2, b1, b2
//! }
//! ```

use std::fmt::Write as _;

use crate::ir::{Function, Inst, Local, LocalInfo, Module, Terminator};

impl Module {
    /// The text form: globals, then each function in order.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for (i, global) in self.globals.iter().enumerate() {
            let _ = writeln!(out, "global @{i} {}: {}", global.name, global.ty);
        }
        for (i, import) in self.imports.iter().enumerate() {
            let params: Vec<&str> = import.params.iter().map(|t| t.name()).collect();
            let _ = write!(out, "import h{i} {}({})", import.name, params.join(", "));
            if let Some(ret) = import.ret {
                let _ = write!(out, " -> {ret}");
            }
            out.push('\n');
        }
        if let Some(init) = self.init {
            let _ = writeln!(out, "init f{}", init.0);
        }
        for function in &self.functions {
            out.push_str(&function.to_text());
        }
        out
    }
}

fn local(out: &mut String, index: usize, info: &LocalInfo) {
    match &info.name {
        Some(name) => {
            let _ = write!(out, "%{index} {name}: {}", info.ty);
        }
        None => {
            let _ = write!(out, "%{index}: {}", info.ty);
        }
    }
}

impl Function {
    /// The text form of one function.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let _ = write!(out, "fn {}(", self.name);
        let params = self.params as usize;
        for (i, info) in self.locals.iter().take(params).enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            local(&mut out, i, info);
        }
        out.push(')');
        if let Some(ret) = self.ret {
            let _ = write!(out, " -> {ret}");
        }
        out.push_str(" {\n");
        for (i, info) in self.locals.iter().enumerate().skip(params) {
            out.push_str("    let ");
            local(&mut out, i, info);
            out.push('\n');
        }
        for (b, block) in self.blocks.iter().enumerate() {
            let _ = writeln!(out, "b{b}:");
            for inst in &block.insts {
                out.push_str("    ");
                inst_text(&mut out, inst);
                out.push('\n');
            }
            out.push_str("    ");
            match &block.term {
                Terminator::Jump(to) => {
                    let _ = write!(out, "jmp b{}", to.0);
                }
                Terminator::Branch {
                    cond,
                    then,
                    otherwise,
                } => {
                    let _ = write!(out, "br %{}, b{}, b{}", cond.0, then.0, otherwise.0);
                }
                Terminator::Return(Some(value)) => {
                    let _ = write!(out, "ret %{}", value.0);
                }
                Terminator::Return(None) => out.push_str("ret"),
            }
            out.push('\n');
        }
        out.push_str("}\n");
        out
    }
}

fn call_text(out: &mut String, what: &str, args: &[Local], dst: Option<Local>) -> std::fmt::Result {
    if let Some(dst) = dst {
        let _ = write!(out, "%{} = ", dst.0);
    }
    let _ = write!(out, "{what}(");
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        let _ = write!(out, "%{}", arg.0);
    }
    write!(out, ")")
}

fn inst_text(out: &mut String, inst: &Inst) {
    let _ = match inst {
        Inst::Const { dst, value } => write!(out, "%{} = const {value}", dst.0),
        Inst::Copy { dst, src } => write!(out, "%{} = copy %{}", dst.0, src.0),
        Inst::Unary { op, ty, dst, src } => {
            write!(out, "%{} = {}.{ty} %{}", dst.0, op.name(), src.0)
        }
        Inst::Binary { op, ty, dst, a, b } => {
            write!(out, "%{} = {}.{ty} %{}, %{}", dst.0, op.name(), a.0, b.0)
        }
        Inst::Checked {
            op,
            ty,
            dst,
            a,
            b,
            line,
        } => {
            let (dst, op) = (dst.0, op.name());
            write!(
                out,
                "%{dst} = checked.{op}.{ty} %{}, %{} line {line}",
                a.0, b.0
            )
        }
        Inst::CheckedNeg { ty, dst, src, line } => {
            write!(out, "%{} = checked.neg.{ty} %{} line {line}", dst.0, src.0)
        }
        Inst::Compare { op, ty, dst, a, b } => {
            write!(out, "%{} = {}.{ty} %{}, %{}", dst.0, op.name(), a.0, b.0)
        }
        Inst::Convert { from, to, dst, src } => {
            write!(out, "%{} = conv.{from}.{to} %{}", dst.0, src.0)
        }
        Inst::Text { op, args, dst } => {
            call_text(out, &format!("text.{}", op.name()), args, Some(*dst))
        }
        Inst::Call { func, args, dst } => call_text(out, &format!("call f{}", func.0), args, *dst),
        Inst::Host { import, args, dst } => {
            call_text(out, &format!("host h{}", import.0), args, *dst)
        }
        Inst::Load { dst, global } => write!(out, "%{} = load @{}", dst.0, global.0),
        Inst::Store { global, src } => write!(out, "store @{}, %{}", global.0, src.0),
    };
}
