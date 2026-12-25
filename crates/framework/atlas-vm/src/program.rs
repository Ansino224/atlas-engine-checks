//! The bytecode: register instructions over typed 64-bit slots (script-vm-and-runtime section 3,
//! decision D1), and the verified program the machine runs.

use std::collections::BTreeMap;

use atlas_core::{AtlasError, Diagnostic, ErrorInfo, Result};
use atlas_lang::ir::CheckedOp;
use atlas_lang::{BinOp, CmpOp, Text, TextOp, Type, UnOp, Value};

use crate::verify::verify;

/// A register: a slot of the current function's window.
pub(crate) type Reg = u16;

/// The register number that means "no register" in the encoded form.
pub(crate) const NONE: Reg = u16::MAX; // fixed: the one value the encoding reserves

/// One instruction. Every arithmetic, comparison and conversion names its type; there is no
/// generic operation and no tag check at run time (the verifier checked the types once).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Instr {
    Const {
        dst: Reg,
        bits: u64,
    },
    Mov {
        dst: Reg,
        src: Reg,
    },
    Unary {
        op: UnOp,
        ty: Type,
        dst: Reg,
        src: Reg,
    },
    Binary {
        op: BinOp,
        ty: Type,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    /// `line` is the line of the source that a refusal names.
    Checked {
        op: CheckedOp,
        ty: Type,
        dst: Reg,
        a: Reg,
        b: Reg,
        line: u32,
    },
    CheckedNeg {
        ty: Type,
        dst: Reg,
        src: Reg,
        line: u32,
    },
    Compare {
        op: CmpOp,
        ty: Type,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    Convert {
        from: Type,
        to: Type,
        dst: Reg,
        src: Reg,
    },
    Load {
        dst: Reg,
        global: u32,
    },
    Store {
        global: u32,
        src: Reg,
    },
    Jump {
        to: u32,
    },
    JumpIf {
        cond: Reg,
        to: u32,
    },
    Call {
        func: u32,
        args: Vec<Reg>,
        dst: Option<Reg>,
    },
    Ret {
        src: Option<Reg>,
    },
    Host {
        import: u32,
        args: Vec<Reg>,
        dst: Option<Reg>,
    },
    /// The program's text at this index.
    Str {
        dst: Reg,
        text: u32,
    },
    Text {
        op: TextOp,
        args: Vec<Reg>,
        dst: Reg,
    },
}

impl Instr {
    /// The cost in steps of the instruction (the table of the module page).
    pub(crate) fn cost(&self) -> u32 {
        match self {
            Self::Call { .. } => CALL_COST,
            Self::Host { .. } => HOST_COST,
            Self::Text { .. } => TEXT_COST,
            _ => 1,
        }
    }
}

/// The step cost of a call: the frame set-up, on top of the callee's own blocks.
pub(crate) const CALL_COST: u32 = 5; // fixed: cost table of the module page (simple ops 1, calls more)
/// The step cost of a host call (a component field, an input action, the tick length).
pub(crate) const HOST_COST: u32 = 2; // fixed: cost table of the module page (a host call runs no script)

/// The step cost of an operation on texts, before what its bytes add (`text::steps`).
pub(crate) const TEXT_COST: u32 = 2; // fixed: cost table of the module page (it may take memory)

/// One function of a program.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Code {
    pub(crate) name: String,
    /// How many of the first registers are parameters.
    pub(crate) params: u16,
    pub(crate) ret: Option<Type>,
    /// The type of every register.
    pub(crate) regs: Vec<Type>,
    pub(crate) instrs: Vec<Instr>,
    /// Steps charged when execution reaches each instruction: the cost of the basic block that
    /// starts there, 0 inside a block. Filled by the verifier.
    pub(crate) costs: Vec<u32>,
    /// The line of the source of each instruction, 0 for none, or empty (`lines.rs`). Not in the
    /// encoded program.
    pub(crate) lines: Vec<u32>,
}

impl Code {
    /// The parameter types.
    pub(crate) fn param_types(&self) -> &[Type] {
        self.regs.get(..usize::from(self.params)).unwrap_or(&[])
    }
}

/// A module variable of a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GlobalSlot {
    pub(crate) name: String,
    pub(crate) ty: Type,
}

/// A host function a program calls: its name and signature, linked by the host at load.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportSlot {
    /// Name, such as `get:LocalTransform.translation.x` or `dt`.
    pub name: String,
    /// Parameter types.
    pub params: Vec<Type>,
    /// Result type, `None` for `void`.
    pub ret: Option<Type>,
}

/// A function of a program to call, found once by name and parameter types
/// ([`Program::entry`]) so a caller that calls it often skips the lookup
/// ([`Machine::call_entry`](crate::Machine::call_entry)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry(pub(crate) u32);

/// A verified program: every register, jump, call and constant was checked, so running it cannot
/// read outside its frame or the module, whatever bytes it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub(crate) globals: Vec<GlobalSlot>,
    pub(crate) imports: Vec<ImportSlot>,
    /// The texts its code names, each once.
    pub(crate) texts: Vec<Text>,
    pub(crate) functions: Vec<Code>,
    pub(crate) init: Option<u32>,
    /// The module variables that hold a text, by index.
    pub(crate) text_globals: Vec<usize>,
    /// The functions of each name, in order, built at load.
    entries: BTreeMap<String, Vec<u32>>,
}

impl Program {
    /// Verifies the parts and computes the block costs.
    pub(crate) fn verified(
        globals: Vec<GlobalSlot>,
        imports: Vec<ImportSlot>,
        texts: Vec<Text>,
        mut functions: Vec<Code>,
        init: Option<u32>,
    ) -> Result<Self> {
        let costs = verify(&globals, &imports, texts.len(), &functions, init)?;
        for (code, costs) in functions.iter_mut().zip(costs) {
            code.costs = costs;
        }
        let mut entries: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        for (i, code) in (0_u32..).zip(&functions) {
            entries.entry(code.name.clone()).or_default().push(i);
        }
        let holds = globals.iter().enumerate();
        let holds = holds.filter(|(_, g)| g.ty == Type::Str).map(|(i, _)| i);
        Ok(Self {
            text_globals: holds.collect(),
            globals,
            imports,
            texts,
            functions,
            init,
            entries,
        })
    }

    /// The function called `name` whose parameters are `params`.
    #[must_use]
    pub fn entry(&self, name: &str, params: &[Type]) -> Option<Entry> {
        self.find(name, |types| types == params)
    }

    /// The function called `name` that takes `args`.
    pub(crate) fn entry_for(&self, name: &str, args: &[Value]) -> Option<Entry> {
        self.find(name, |types| {
            types.len() == args.len() && types.iter().zip(args).all(|(t, a)| *t == a.ty())
        })
    }

    fn find(&self, name: &str, fits: impl Fn(&[Type]) -> bool) -> Option<Entry> {
        let found = self.entries.get(name)?.iter().find(|&&i| {
            self.functions
                .get(i as usize)
                .is_some_and(|code| fits(code.param_types()))
        });
        found.map(|&i| Entry(i))
    }

    /// Lowers an IR module to bytecode and verifies it.
    ///
    /// # Errors
    /// `ATL-SCR-0070` to `0079` when the module is not well typed or refers outside itself.
    pub fn from_module(module: &atlas_lang::ir::Module) -> Result<Self> {
        crate::lower::lower(module)
    }

    /// The names of the functions, in order.
    pub fn function_names(&self) -> impl Iterator<Item = &str> {
        self.functions.iter().map(|f| f.name.as_str())
    }

    /// The host functions the program calls, in import order (the index a [`Host`](crate::Host)
    /// receives).
    #[must_use]
    pub fn imports(&self) -> &[ImportSlot] {
        &self.imports
    }

    /// The parameter and result types of the function called `name`.
    #[must_use]
    pub fn signature(&self, name: &str) -> Option<(Vec<Type>, Option<Type>)> {
        let code = self.functions.iter().find(|f| f.name == name)?;
        Some((code.param_types().to_vec(), code.ret))
    }
}

/// A coded error from an entry of the registry.
pub(crate) fn refuse(info: &ErrorInfo, args: &[(&str, String)]) -> AtlasError {
    AtlasError::coded(Diagnostic::new(info, args))
}
