//! The checked program: every name found, every value with its type, every conversion written
//! down. `check` makes it from the syntax tree and `lower` turns it into the shared IR.

use atlas_lang::ir::CheckedOp;
use atlas_lang::{BinOp, CmpOp, Type, Value};
use atlas_script::{OwnComponent, Unit};

/// The type of a value in a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ty {
    Bool,
    Int,
    Float,
    /// A whole number without sign, for ids and hashes: it does not mix with `int`.
    U64,
    Text,
    /// What a call without an answer gives, and the type of a name whose declaration has a
    /// message: never the type of a value.
    Nothing,
    /// A length of time. Until ATS-4 only the length of the step is one, in seconds.
    Time,
}

impl Ty {
    /// The type as a message says it.
    pub(crate) fn a(self) -> &'static str {
        match self {
            Self::Bool => "a `bool`",
            Self::Int => "an `int`",
            Self::Float => "a `float`",
            Self::U64 => "a `u64`",
            Self::Text => "a `text`",
            Self::Nothing => "nothing",
            Self::Time => "a `duration`",
        }
    }

    /// The IR type that holds it.
    pub(crate) fn ir(self) -> Type {
        match self {
            Self::Bool => Type::Bool,
            Self::Int | Self::Nothing => Type::I64,
            Self::Float | Self::Time => Type::F64,
            Self::U64 => Type::U64,
            Self::Text => Type::Str,
        }
    }

    /// The type a value of the IR type `ty` has in a program.
    pub(crate) fn of(ty: Type) -> Self {
        match ty {
            Type::Bool => Self::Bool,
            Type::I32 | Type::I64 | Type::U32 => Self::Int,
            Type::U64 => Self::U64,
            Type::F32 | Type::F64 => Self::Float,
            Type::Str => Self::Text,
        }
    }
}

/// How a field or a `shared var` keeps its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Keep {
    pub(crate) ir: Type,
    /// The whole numbers it holds, when they are fewer than those of an `int`: from the first, so
    /// many more.
    pub(crate) range: Option<(i64, u64)>,
}

impl Keep {
    /// The way a field of the IR type `ir` keeps its value.
    pub(crate) fn of(ir: Type) -> Self {
        let range = match ir {
            Type::I32 => Some((i64::from(i32::MIN), u64::from(u32::MAX))),
            Type::U32 => Some((0, u64::from(u32::MAX))),
            _ => None,
        };
        Self { ir, range }
    }
}

/// A value.
#[derive(Clone, Debug)]
pub(crate) struct Expr {
    pub(crate) kind: Kind,
    pub(crate) ty: Ty,
    /// The line it is on, from 1.
    pub(crate) line: u32,
    /// How deep it is, so that nothing that walks it runs out of stack.
    pub(crate) depth: usize,
}

/// How a `float` becomes an `int`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rounding {
    /// `int(x)`: toward zero.
    Zero,
    Floor,
    Ceil,
    /// `round(x)`: to the nearest, a half away from zero.
    Nearest,
}

/// What a value is.
#[derive(Clone, Debug)]
pub(crate) enum Kind {
    Const(Value),
    /// A whole number of the text, which takes the type of the place it goes to.
    Whole(i128),
    Slot(usize),
    Shared(usize),
    /// A field of [`Checked::fields`], as it is kept.
    Field(usize),
    /// The same number in another IR type, exact or to the nearest.
    Convert(Type, Box<Expr>),
    /// The same whole number; one outside the range ends the call, which names `what`.
    Fits {
        value: Box<Expr>,
        from: i64,
        span: u64,
        what: String,
    },
    /// The same number; a `NaN` ends the call, which names `what`.
    Number {
        value: Box<Expr>,
        what: String,
    },
    /// The whole number of a `float`; one that is no `int` ends the call.
    ToInt(Rounding, Box<Expr>),
    /// `-x` of a `float`.
    Negate(Box<Expr>),
    /// `-x` of an `int`.
    CheckedNegate(Box<Expr>),
    /// `abs(x)` of an `int`.
    Abs(Box<Expr>),
    Not(Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Checked(CheckedOp, Box<Expr>, Box<Expr>),
    /// A comparison of two values of one type.
    Compare(CmpOp, Box<Expr>, Box<Expr>),
    And(Vec<Expr>),
    Or(Vec<Expr>),
    Choice(Box<[Expr; 3]>),
    /// Texts one after the other.
    Join(Vec<Expr>),
    /// A function of [`Checked::functions`].
    Call(usize, Vec<Expr>),
    /// An engine call by the name of its import.
    Engine {
        import: String,
        args: Vec<Expr>,
        ret: Option<Type>,
    },
}

impl Expr {
    pub(crate) fn new(kind: Kind, ty: Ty, line: u32) -> Self {
        let deepest = |list: &[Self]| list.iter().map(|e| e.depth).max().unwrap_or(0);
        let depth = match &kind {
            Kind::Const(_) | Kind::Whole(_) | Kind::Slot(_) | Kind::Shared(_) | Kind::Field(_) => 0,
            Kind::Convert(_, x)
            | Kind::Fits { value: x, .. }
            | Kind::Number { value: x, .. }
            | Kind::ToInt(_, x)
            | Kind::Negate(x)
            | Kind::CheckedNegate(x)
            | Kind::Abs(x)
            | Kind::Not(x) => x.depth,
            Kind::Binary(_, a, b) | Kind::Checked(_, a, b) | Kind::Compare(_, a, b) => {
                a.depth.max(b.depth)
            }
            Kind::Choice(parts) => deepest(&parts[..]),
            Kind::And(list) | Kind::Or(list) | Kind::Join(list) | Kind::Call(_, list) => {
                deepest(list)
            }
            Kind::Engine { args, .. } => deepest(args),
        };
        Self {
            kind,
            ty,
            line,
            depth: depth + 1,
        }
    }

    /// This value made into another of the type `ty`.
    pub(crate) fn into(self, ty: Ty, kind: impl FnOnce(Box<Self>) -> Kind) -> Self {
        let line = self.line;
        Self::new(kind(Box::new(self)), ty, line)
    }

    /// Whether the text alone says it is a number.
    pub(crate) fn is_a_number(&self) -> bool {
        match &self.kind {
            Kind::Const(value) => !matches!(value, Value::F64(x) if x.is_nan()),
            Kind::Convert(_, of) => of.ty == Ty::Int,
            _ => self.ty != Ty::Float,
        }
    }
}

/// A line of a function.
#[derive(Clone, Debug)]
pub(crate) struct Stmt {
    pub(crate) kind: Do,
    pub(crate) line: u32,
}

/// What a line does.
#[derive(Clone, Debug)]
pub(crate) enum Do {
    Set(usize, Expr),
    SetShared(usize, Expr),
    SetField(usize, Expr),
    /// The conditions with their lines, then those of `else`.
    If(Vec<(Expr, Vec<Stmt>)>, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    /// The count in a slot, from the first value to the one before the second.
    For(usize, Expr, Expr, Vec<Stmt>),
    Return(Option<Expr>),
    Stop,
    Skip,
    Call(Expr),
}

/// A function or a system.
#[derive(Clone, Debug, Default)]
pub(crate) struct Function {
    pub(crate) name: String,
    pub(crate) params: usize,
    pub(crate) ret: Option<Ty>,
    /// Its values, the parameters first: the type and the name.
    pub(crate) slots: Vec<(Ty, String)>,
    pub(crate) body: Vec<Stmt>,
    pub(crate) line: u32,
}

/// A field of a component that the file reads or writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Field {
    /// `Component.path`.
    pub(crate) name: String,
    pub(crate) ir: Type,
}

/// A `shared var`, or a field of a component, and the value it starts with.
#[derive(Clone, Debug)]
pub(crate) struct Shared {
    pub(crate) name: String,
    pub(crate) keep: Keep,
    pub(crate) value: Value,
}

/// A checked file.
#[derive(Clone, Debug, Default)]
pub(crate) struct Checked {
    pub(crate) functions: Vec<Function>,
    pub(crate) shared: Vec<Shared>,
    pub(crate) fields: Vec<Field>,
    pub(crate) units: Vec<Unit>,
    pub(crate) components: Vec<OwnComponent>,
}
