//! Modules, functions, basic blocks and instructions of the typed IR.
//!
//! A function owns typed locals (its parameters first) and a list of basic blocks; block 0 is the
//! entry. Every instruction names its operation type, so a typed add is a different instruction
//! from another typed add (`add.i32`, `add.f64`). The text form ([`Module::to_text`]) is stable:
//! the same module always prints the same text.

use crate::{BinOp, CmpOp, TextOp, Type, UnOp, Value};

/// A local of a function (an index into [`Function::locals`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Local(pub u32);

/// A basic block of a function (an index into [`Function::blocks`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockId(pub u32);

/// A function of a module (an index into [`Module::functions`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FuncId(pub u32);

/// A module variable (an index into [`Module::globals`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlobalId(pub u32);

/// A host function the module calls (an index into [`Module::imports`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImportId(pub u32);

/// An operation on signed whole numbers that gives the exact result or stops the call: what does
/// not fit in the type is never wrapped ([`BinOp`] wraps). Division goes **down**, so the rest has
/// the sign of the divisor: `-7` by `2` is `-4` and leaves `1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CheckedOp {
    /// `+`.
    Add,
    /// `-`.
    Sub,
    /// `*`.
    Mul,
    /// `//`, the quotient rounded down; zero is an arithmetic error.
    FloorDiv,
    /// `%`, the rest of [`CheckedOp::FloorDiv`]; zero is an arithmetic error.
    FloorRem,
}

/// Every checked operation, in code order.
const CHECKED_OPS: [CheckedOp; 5] = [
    CheckedOp::Add,
    CheckedOp::Sub,
    CheckedOp::Mul,
    CheckedOp::FloorDiv,
    CheckedOp::FloorRem,
]; // fixed: the variants of `CheckedOp`, indexed by their code

impl CheckedOp {
    /// The name used in the IR text.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Sub => "sub",
            Self::Mul => "mul",
            Self::FloorDiv => "floordiv",
            Self::FloorRem => "floorrem",
        }
    }

    /// The stable one-byte code (bytecode).
    #[must_use]
    pub fn code(self) -> u8 {
        self as u8
    }

    /// The operation of a code, if it is one.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        CHECKED_OPS.get(usize::from(code)).copied()
    }

    /// Whether the checked operations, [`Inst::CheckedNeg`] included, are defined on `ty`: the
    /// signed whole numbers.
    #[must_use]
    pub fn accepts(ty: Type) -> bool {
        ty.is_signed()
    }
}

/// One instruction.
#[derive(Clone, Debug, PartialEq)]
pub enum Inst {
    /// `dst = value`.
    Const {
        /// Destination.
        dst: Local,
        /// The constant.
        value: Value,
    },
    /// `dst = src` (same type).
    Copy {
        /// Destination.
        dst: Local,
        /// Source.
        src: Local,
    },
    /// `dst = op src`.
    Unary {
        /// Operation.
        op: UnOp,
        /// Operand and result type.
        ty: Type,
        /// Destination.
        dst: Local,
        /// Operand.
        src: Local,
    },
    /// `dst = a op b`.
    Binary {
        /// Operation.
        op: BinOp,
        /// Operand and result type.
        ty: Type,
        /// Destination.
        dst: Local,
        /// Left operand.
        a: Local,
        /// Right operand.
        b: Local,
    },
    /// `dst = a op b`, exact or an arithmetic error that names the line.
    Checked {
        /// Operation.
        op: CheckedOp,
        /// Operand and result type.
        ty: Type,
        /// Destination.
        dst: Local,
        /// Left operand.
        a: Local,
        /// Right operand.
        b: Local,
        /// Line of the source, from 1.
        line: u32,
    },
    /// `dst = -src`, exact or an arithmetic error that names the line.
    CheckedNeg {
        /// Operand and result type.
        ty: Type,
        /// Destination.
        dst: Local,
        /// Operand.
        src: Local,
        /// Line of the source, from 1.
        line: u32,
    },
    /// `dst = a op b` with a `bool` result.
    Compare {
        /// Comparison.
        op: CmpOp,
        /// Operand type.
        ty: Type,
        /// Destination (`bool`).
        dst: Local,
        /// Left operand.
        a: Local,
        /// Right operand.
        b: Local,
    },
    /// `dst = src` converted: integers wrap, float to integer saturates and NaN gives 0,
    /// integer to float and `f64` to `f32` round to nearest even.
    Convert {
        /// Source type.
        from: Type,
        /// Destination type.
        to: Type,
        /// Destination.
        dst: Local,
        /// Source.
        src: Local,
    },
    /// `dst = op(args)`, an operation on texts: operands of the types of [`TextOp::params`].
    Text {
        /// Operation.
        op: TextOp,
        /// Its operands.
        args: Vec<Local>,
        /// Destination, of the type [`TextOp::ret`].
        dst: Local,
    },
    /// A call of a function of the same module; arguments are copied into its parameters.
    Call {
        /// Callee.
        func: FuncId,
        /// Arguments, one per parameter.
        args: Vec<Local>,
        /// Where the result goes (`None` for a `void` callee).
        dst: Option<Local>,
    },
    /// `dst = global`.
    Load {
        /// Destination.
        dst: Local,
        /// Module variable.
        global: GlobalId,
    },
    /// `global = src`.
    Store {
        /// Module variable.
        global: GlobalId,
        /// Source.
        src: Local,
    },
    /// A call of a host function (a field of a component, an input action, the tick length):
    /// arguments are passed by value, the host gives the result.
    Host {
        /// The host function.
        import: ImportId,
        /// Arguments, one per parameter of the import.
        args: Vec<Local>,
        /// Where the result goes (`None` for a `void` import).
        dst: Option<Local>,
    },
}

/// How a block ends.
#[derive(Clone, Debug, PartialEq)]
pub enum Terminator {
    /// Continue at a block.
    Jump(BlockId),
    /// Continue at `then` when `cond` is true, else at `otherwise`.
    Branch {
        /// A `bool` local.
        cond: Local,
        /// Taken when true.
        then: BlockId,
        /// Taken when false.
        otherwise: BlockId,
    },
    /// Return from the function, with a value unless it is `void`.
    Return(Option<Local>),
}

/// Where a line of the source starts in a block: its instructions from `at` on, up to the next
/// mark or the end of the block. The terminator comes after the last instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    /// The first instruction of the line (an index into [`Block::insts`], or its length for the
    /// terminator).
    pub at: u32,
    /// Line of the source, from 1.
    pub line: u32,
}

/// A basic block: straight-line instructions and one terminator.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// Instructions in order.
    pub insts: Vec<Inst>,
    /// The lines of the source, by instruction in order; empty when nobody knows them. What a
    /// failure names, and nothing the program does.
    pub marks: Vec<Mark>,
    /// How the block ends.
    pub term: Terminator,
}

/// A local's type and, for a source variable, its name (for the debugger's variable table).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalInfo {
    /// Type.
    pub ty: Type,
    /// Source name, `None` for a temporary.
    pub name: Option<String>,
}

impl LocalInfo {
    /// A named local.
    #[must_use]
    pub fn named(ty: Type, name: &str) -> Self {
        Self {
            ty,
            name: Some(name.to_owned()),
        }
    }

    /// A temporary.
    #[must_use]
    pub fn temp(ty: Type) -> Self {
        Self { ty, name: None }
    }
}

/// A function.
#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    /// Name (unique in the module).
    pub name: String,
    /// How many of the first locals are parameters.
    pub params: u32,
    /// Result type, `None` for `void`.
    pub ret: Option<Type>,
    /// Every local, parameters first.
    pub locals: Vec<LocalInfo>,
    /// Blocks; block 0 is the entry.
    pub blocks: Vec<Block>,
}

/// A module variable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Global {
    /// Name.
    pub name: String,
    /// Type; it starts as the zero of the type, then the module's initialiser runs.
    pub ty: Type,
}

/// A host function a module needs, by name and signature; the host links it at load.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    /// Name, such as `get:LocalTransform.translation.x` or `dt`. With the parameter types it is
    /// unique in the module: `min` of two `i32` and `min` of two `f64` are two imports.
    pub name: String,
    /// Parameter types.
    pub params: Vec<Type>,
    /// Result type, `None` for `void`.
    pub ret: Option<Type>,
}

/// A compiled module.
#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    /// Module variables.
    pub globals: Vec<Global>,
    /// Host functions the module calls.
    pub imports: Vec<Import>,
    /// Functions.
    pub functions: Vec<Function>,
    /// The function that initialises the module variables (no parameters, `void`), if any.
    pub init: Option<FuncId>,
}

impl Module {
    /// The function called `name`, if any.
    #[must_use]
    pub fn function(&self, name: &str) -> Option<&Function> {
        self.functions.iter().find(|f| f.name == name)
    }
}
