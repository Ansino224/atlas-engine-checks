//! The bytecode verifier (script-vm-and-runtime section 3.4): every module is checked once at
//! load, whatever its origin. Registers in range, operand types agree with each instruction's
//! type, jump targets inside the function, no fall-through past the end, constants in slot form,
//! calls and returns match the signatures. It also computes the step cost of each basic block.

use atlas_core::Result;
use atlas_lang::ir::CheckedOp;
use atlas_lang::{Type, Value};

use crate::errors::{BAD_CONSTANT, BAD_JUMP, BAD_OPERAND, BAD_SIGNATURE, BAD_TYPE};
use crate::program::{refuse, Code, GlobalSlot, ImportSlot, Instr, Reg, NONE};

/// Checks a whole program; returns the block costs of each function.
pub(crate) fn verify(
    globals: &[GlobalSlot],
    imports: &[ImportSlot],
    texts: usize,
    functions: &[Code],
    init: Option<u32>,
) -> Result<Vec<Vec<u32>>> {
    if let Some(index) = init {
        let Some(code) = functions.get(index as usize) else {
            return Err(refuse(
                &BAD_OPERAND,
                &[
                    ("function", "the module".to_owned()),
                    ("what", "initialiser".to_owned()),
                    ("index", index.to_string()),
                ],
            ));
        };
        if code.params != 0 || code.ret.is_some() {
            return Err(refuse(
                &BAD_SIGNATURE,
                &[
                    ("function", code.name.clone()),
                    ("pc", "0".to_owned()),
                    ("callee", "an initialiser".to_owned()),
                ],
            ));
        }
    }
    functions
        .iter()
        .map(|code| {
            Checker {
                globals,
                imports,
                texts,
                functions,
                code,
            }
            .function()
        })
        .collect()
}

struct Checker<'a> {
    globals: &'a [GlobalSlot],
    imports: &'a [ImportSlot],
    /// How many texts the program has.
    texts: usize,
    functions: &'a [Code],
    code: &'a Code,
}

impl Checker<'_> {
    fn name(&self) -> String {
        self.code.name.clone()
    }

    fn out_of_range(&self, what: &str, index: usize) -> atlas_core::AtlasError {
        refuse(
            &BAD_OPERAND,
            &[
                ("function", self.name()),
                ("what", what.to_owned()),
                ("index", index.to_string()),
            ],
        )
    }

    fn at(&self, info: &atlas_core::ErrorInfo, pc: usize) -> atlas_core::AtlasError {
        refuse(info, &[("function", self.name()), ("pc", pc.to_string())])
    }

    fn reg(&self, r: Reg) -> Result<Type> {
        self.code
            .regs
            .get(usize::from(r))
            .copied()
            .ok_or_else(|| self.out_of_range("register", usize::from(r)))
    }

    /// Every register in `regs` has type `ty`.
    fn typed(&self, pc: usize, ty: Type, regs: &[Reg]) -> Result<()> {
        for &r in regs {
            if self.reg(r)? != ty {
                return Err(self.at(&BAD_TYPE, pc));
            }
        }
        Ok(())
    }

    /// The registers of a checked operation on `ty`.
    fn checked(&self, pc: usize, ty: Type, regs: &[Reg]) -> Result<()> {
        if !CheckedOp::accepts(ty) {
            return Err(self.at(&BAD_TYPE, pc));
        }
        self.typed(pc, ty, regs)
    }

    fn global(&self, index: u32) -> Result<Type> {
        self.globals
            .get(index as usize)
            .map(|g| g.ty)
            .ok_or_else(|| self.out_of_range("global", index as usize))
    }

    fn target(&self, pc: usize, to: u32) -> Result<()> {
        if (to as usize) < self.code.instrs.len() {
            Ok(())
        } else {
            Err(self.at(&BAD_JUMP, pc))
        }
    }

    fn signature(&self, pc: usize, callee: &str) -> atlas_core::AtlasError {
        refuse(
            &BAD_SIGNATURE,
            &[
                ("function", self.name()),
                ("pc", pc.to_string()),
                ("callee", callee.to_owned()),
            ],
        )
    }

    /// A result register against a declared result type.
    fn result(&self, pc: usize, callee: &str, reg: Option<Reg>, ty: Option<Type>) -> Result<()> {
        let matches = match (reg, ty) {
            (None, None) => true,
            (Some(r), Some(t)) => self.reg(r)? == t,
            _ => false,
        };
        if matches {
            Ok(())
        } else {
            Err(self.signature(pc, callee))
        }
    }

    /// Arguments against declared parameter types.
    fn arguments(&self, pc: usize, callee: &str, args: &[Reg], params: &[Type]) -> Result<()> {
        if args.len() != params.len() {
            return Err(self.signature(pc, callee));
        }
        for (&arg, &ty) in args.iter().zip(params) {
            if self.reg(arg)? != ty {
                return Err(self.signature(pc, callee));
            }
        }
        Ok(())
    }

    fn function(&self) -> Result<Vec<u32>> {
        let code = self.code;
        if code.regs.len() >= usize::from(NONE) {
            return Err(self.out_of_range("register count", code.regs.len()));
        }
        if usize::from(code.params) > code.regs.len() {
            return Err(self.out_of_range("parameter count", usize::from(code.params)));
        }
        let ends = matches!(
            code.instrs.last(),
            Some(Instr::Jump { .. } | Instr::Ret { .. })
        );
        if !ends {
            return Err(self.at(&BAD_JUMP, code.instrs.len()));
        }
        for (pc, instr) in code.instrs.iter().enumerate() {
            self.instr(pc, instr)?;
        }
        Ok(block_costs(&code.instrs))
    }

    fn instr(&self, pc: usize, instr: &Instr) -> Result<()> {
        match instr {
            Instr::Const { dst, bits } => {
                if !Value::is_canonical(self.reg(*dst)?, *bits) {
                    return Err(self.at(&BAD_CONSTANT, pc));
                }
            }
            Instr::Mov { dst, src } => self.typed(pc, self.reg(*src)?, &[*dst])?,
            Instr::Unary { op, ty, dst, src } => {
                if !op.accepts(*ty) {
                    return Err(self.at(&BAD_TYPE, pc));
                }
                self.typed(pc, *ty, &[*dst, *src])?;
            }
            Instr::Binary { op, ty, dst, a, b } => {
                if !op.accepts(*ty) {
                    return Err(self.at(&BAD_TYPE, pc));
                }
                self.typed(pc, *ty, &[*dst, *a, *b])?;
            }
            Instr::Checked { ty, dst, a, b, .. } => self.checked(pc, *ty, &[*dst, *a, *b])?,
            Instr::CheckedNeg { ty, dst, src, .. } => self.checked(pc, *ty, &[*dst, *src])?,
            Instr::Compare { op, ty, dst, a, b } => {
                if !op.accepts(*ty) {
                    return Err(self.at(&BAD_TYPE, pc));
                }
                self.typed(pc, *ty, &[*a, *b])?;
                self.typed(pc, Type::Bool, &[*dst])?;
            }
            Instr::Convert { from, to, dst, src } => {
                let both = |ty| *from == ty && *to == ty;
                if !(both(Type::Bool) || (from.is_numeric() && to.is_numeric())) {
                    return Err(self.at(&BAD_TYPE, pc));
                }
                self.typed(pc, *from, &[*src])?;
                self.typed(pc, *to, &[*dst])?;
            }
            Instr::Load { dst, global } => self.typed(pc, self.global(*global)?, &[*dst])?,
            Instr::Store { global, src } => self.typed(pc, self.global(*global)?, &[*src])?,
            Instr::Jump { to } => self.target(pc, *to)?,
            Instr::JumpIf { cond, to } => {
                self.typed(pc, Type::Bool, &[*cond])?;
                self.target(pc, *to)?;
            }
            Instr::Call { func, args, dst } => {
                let callee = self
                    .functions
                    .get(*func as usize)
                    .ok_or_else(|| self.out_of_range("function", *func as usize))?;
                let params = callee.param_types();
                if params.len() != usize::from(callee.params) {
                    return Err(self.signature(pc, &callee.name));
                }
                self.arguments(pc, &callee.name, args, params)?;
                self.result(pc, &callee.name, *dst, callee.ret)?;
            }
            Instr::Host { import, args, dst } => {
                let callee = self
                    .imports
                    .get(*import as usize)
                    .ok_or_else(|| self.out_of_range("import", *import as usize))?;
                self.arguments(pc, &callee.name, args, &callee.params)?;
                self.result(pc, &callee.name, *dst, callee.ret)?;
            }
            Instr::Str { dst, text } => {
                if *text as usize >= self.texts {
                    return Err(self.out_of_range("text", *text as usize));
                }
                self.typed(pc, Type::Str, &[*dst])?;
            }
            Instr::Text { op, args, dst } => {
                self.arguments(pc, op.name(), args, op.params())?;
                self.result(pc, op.name(), Some(*dst), Some(op.ret()))?;
            }
            Instr::Ret { src } => self.result(pc, &self.code.name, *src, self.code.ret)?,
        }
        Ok(())
    }
}

/// The steps charged at each instruction: a basic block's total cost at its first instruction,
/// 0 elsewhere. A block starts at the entry, at every jump target and after every jump or
/// return; a call does not end a block (its own cost is part of the block's).
pub(crate) fn block_costs(instrs: &[Instr]) -> Vec<u32> {
    let mut leader = vec![false; instrs.len()];
    if let Some(first) = leader.first_mut() {
        *first = true;
    }
    for (pc, instr) in instrs.iter().enumerate() {
        let to = match instr {
            Instr::Jump { to } | Instr::JumpIf { to, .. } => Some(*to as usize),
            Instr::Ret { .. } => None,
            _ => continue,
        };
        for at in to.into_iter().chain(Some(pc + 1)) {
            if let Some(slot) = leader.get_mut(at) {
                *slot = true;
            }
        }
    }
    let mut costs = vec![0; instrs.len()];
    let mut start = 0;
    for (pc, instr) in instrs.iter().enumerate() {
        if leader[pc] {
            start = pc;
        }
        costs[start] += instr.cost();
    }
    costs
}
