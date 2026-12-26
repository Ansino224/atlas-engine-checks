//! IR to bytecode: one register per IR local, blocks laid out in order, a branch as a conditional
//! jump to its `then` block followed by a jump to its `otherwise` block. The result goes through
//! the verifier like any bytecode from outside.

use std::collections::BTreeMap;

use atlas_core::{AtlasError, Result};
use atlas_lang::ir::{Block, BlockId, Function, Inst, Local, Module, Terminator};
use atlas_lang::{Text, Value};

use crate::errors::{BAD_JUMP, BAD_OPERAND, BAD_TYPE};
use crate::lines;
use crate::program::{refuse, Code, GlobalSlot, ImportSlot, Instr, Program, Reg, NONE};

/// Lowers and verifies a module.
pub(crate) fn lower(module: &Module) -> Result<Program> {
    let globals = module
        .globals
        .iter()
        .map(|g| GlobalSlot {
            name: g.name.clone(),
            ty: g.ty,
        })
        .collect();
    let imports = module
        .imports
        .iter()
        .map(|i| ImportSlot {
            name: i.name.clone(),
            params: i.params.clone(),
            ret: i.ret,
        })
        .collect();
    let mut texts = Texts::default();
    let functions = module
        .functions
        .iter()
        .map(|f| lower_function(f, &mut texts))
        .collect::<Result<Vec<_>>>()?;
    let init = module.init.map(|f| f.0);
    Program::verified(globals, imports, texts.list, functions, init)
}

/// The texts of a program, each once, by first use.
#[derive(Default)]
struct Texts {
    list: Vec<Text>,
    known: BTreeMap<String, u32>,
}

impl Texts {
    fn index(&mut self, text: &Text) -> u32 {
        if let Some(&index) = self.known.get(text.as_str()) {
            return index;
        }
        let index = self.list.len() as u32;
        self.list.push(text.clone());
        self.known.insert(text.as_str().to_owned(), index);
        index
    }
}

/// How many instructions a block becomes: a branch is two.
fn block_len(block: &Block) -> usize {
    let term = match block.term {
        Terminator::Branch { .. } => 2,
        _ => 1,
    };
    block.insts.len() + term
}

struct Lowerer<'a> {
    function: &'a Function,
    /// The first instruction of each block.
    starts: Vec<usize>,
}

impl Lowerer<'_> {
    fn out_of_range(&self, what: &str, index: usize) -> AtlasError {
        refuse(
            &BAD_OPERAND,
            &[
                ("function", self.function.name.clone()),
                ("what", what.to_owned()),
                ("index", index.to_string()),
            ],
        )
    }

    fn reg(&self, local: Local) -> Result<Reg> {
        u16::try_from(local.0)
            .ok()
            .filter(|&r| usize::from(r) < self.function.locals.len())
            .ok_or_else(|| self.out_of_range("local", local.0 as usize))
    }

    fn target(&self, block: BlockId, pc: usize) -> Result<u32> {
        self.starts
            .get(block.0 as usize)
            .map(|&s| s as u32)
            .ok_or_else(|| {
                refuse(
                    &BAD_JUMP,
                    &[
                        ("function", self.function.name.clone()),
                        ("pc", pc.to_string()),
                    ],
                )
            })
    }

    fn inst(&self, inst: &Inst, pc: usize, texts: &mut Texts) -> Result<Instr> {
        Ok(match inst {
            Inst::Const { dst, value } => {
                let declared = self.function.locals.get(dst.0 as usize).map(|l| l.ty);
                if declared != Some(value.ty()) {
                    return Err(refuse(
                        &BAD_TYPE,
                        &[
                            ("function", self.function.name.clone()),
                            ("pc", pc.to_string()),
                        ],
                    ));
                }
                let dst = self.reg(*dst)?;
                match value {
                    Value::Str(text) if !text.is_empty() => Instr::Str {
                        dst,
                        text: texts.index(text),
                    },
                    _ => Instr::Const {
                        dst,
                        bits: value.to_bits(),
                    },
                }
            }
            Inst::Copy { dst, src } => Instr::Mov {
                dst: self.reg(*dst)?,
                src: self.reg(*src)?,
            },
            Inst::Unary { op, ty, dst, src } => Instr::Unary {
                op: *op,
                ty: *ty,
                dst: self.reg(*dst)?,
                src: self.reg(*src)?,
            },
            Inst::Binary { op, ty, dst, a, b } => Instr::Binary {
                op: *op,
                ty: *ty,
                dst: self.reg(*dst)?,
                a: self.reg(*a)?,
                b: self.reg(*b)?,
            },
            Inst::Checked {
                op,
                ty,
                dst,
                a,
                b,
                line,
            } => Instr::Checked {
                op: *op,
                ty: *ty,
                dst: self.reg(*dst)?,
                a: self.reg(*a)?,
                b: self.reg(*b)?,
                line: *line,
            },
            Inst::CheckedNeg { ty, dst, src, line } => Instr::CheckedNeg {
                ty: *ty,
                dst: self.reg(*dst)?,
                src: self.reg(*src)?,
                line: *line,
            },
            Inst::Compare { op, ty, dst, a, b } => Instr::Compare {
                op: *op,
                ty: *ty,
                dst: self.reg(*dst)?,
                a: self.reg(*a)?,
                b: self.reg(*b)?,
            },
            Inst::Convert { from, to, dst, src } => Instr::Convert {
                from: *from,
                to: *to,
                dst: self.reg(*dst)?,
                src: self.reg(*src)?,
            },
            Inst::Text { op, args, dst } => Instr::Text {
                op: *op,
                args: args.iter().map(|a| self.reg(*a)).collect::<Result<_>>()?,
                dst: self.reg(*dst)?,
            },
            Inst::Call { func, args, dst } => Instr::Call {
                func: func.0,
                args: args.iter().map(|a| self.reg(*a)).collect::<Result<_>>()?,
                dst: dst.map(|d| self.reg(d)).transpose()?,
            },
            Inst::Load { dst, global } => Instr::Load {
                dst: self.reg(*dst)?,
                global: global.0,
            },
            Inst::Store { global, src } => Instr::Store {
                global: global.0,
                src: self.reg(*src)?,
            },
            Inst::Host { import, args, dst } => Instr::Host {
                import: import.0,
                args: args.iter().map(|a| self.reg(*a)).collect::<Result<_>>()?,
                dst: dst.map(|d| self.reg(d)).transpose()?,
            },
        })
    }
}

fn lower_function(function: &Function, texts: &mut Texts) -> Result<Code> {
    let mut starts = Vec::with_capacity(function.blocks.len());
    let mut at = 0;
    for block in &function.blocks {
        starts.push(at);
        at += block_len(block);
    }
    let lowerer = Lowerer { function, starts };
    if function.locals.len() >= usize::from(NONE) {
        return Err(lowerer.out_of_range("local count", function.locals.len()));
    }
    let params = u16::try_from(function.params)
        .ok()
        .filter(|&p| usize::from(p) <= function.locals.len())
        .ok_or_else(|| lowerer.out_of_range("parameter count", function.params as usize))?;
    let mut instrs = Vec::with_capacity(at);
    for block in &function.blocks {
        for inst in &block.insts {
            instrs.push(lowerer.inst(inst, instrs.len(), texts)?);
        }
        let pc = instrs.len();
        match &block.term {
            Terminator::Jump(to) => instrs.push(Instr::Jump {
                to: lowerer.target(*to, pc)?,
            }),
            Terminator::Branch {
                cond,
                then,
                otherwise,
            } => {
                instrs.push(Instr::JumpIf {
                    cond: lowerer.reg(*cond)?,
                    to: lowerer.target(*then, pc)?,
                });
                instrs.push(Instr::Jump {
                    to: lowerer.target(*otherwise, pc + 1)?,
                });
            }
            Terminator::Return(value) => instrs.push(Instr::Ret {
                src: value.map(|v| lowerer.reg(v)).transpose()?,
            }),
        }
    }
    Ok(Code {
        name: function.name.clone(),
        params,
        ret: function.ret,
        regs: function.locals.iter().map(|l| l.ty).collect(),
        instrs,
        costs: Vec::new(),
        lines: lines::of(function, block_len),
    })
}
