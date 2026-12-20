//! The interpreter: a `match` in a loop over a verified program (script-vm-and-runtime sections
//! 3, 8 and 11). Each call gets a step budget, a memory budget and a call-depth limit; running out
//! of any is a coded refusal at a defined point, never a hang. There is no I/O and no clock: the
//! same program, arguments and limits give the same result and the same step count on every run.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{AtlasError, Result};
use atlas_lang::Value;

use crate::arith;
use crate::errors::{ARITHMETIC, NOT_LINKED, NO_ENTRY, STACK_LIMIT, STEP_BUDGET};
use crate::program::{refuse, Code, Entry, Instr, Program, Reg};

/// The bytes a call frame costs besides its registers (the return record).
pub const FRAME_BYTES: u64 = 32; // fixed: the size of the frame record the memory budget counts
/// The bytes of one register slot.
pub const SLOT_BYTES: u64 = 8; // fixed: a slot is 64 bits (decision D1)

/// The budgets of one call into script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Steps (cost units, charged per basic block at its entry; the module page has the table).
    pub steps: u64,
    /// Bytes of stack: every live frame costs [`FRAME_BYTES`] plus [`SLOT_BYTES`] per register.
    pub memory: u64,
    /// Frames live at once (the entry function is the first).
    pub depth: u32,
}

impl Default for Limits {
    /// One million steps, 1 MiB of stack, 512 frames (the initial gameplay target of
    /// script-vm-and-runtime section 11; per-system settings come with the host slice).
    fn default() -> Self {
        Self {
            steps: 1_000_000,
            memory: 1 << 20,
            depth: 512,
        }
    }
}

/// What a finished call gives back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outcome {
    /// The returned value, `None` for a `void` function.
    pub value: Option<Value>,
    /// Steps charged, the same on every run.
    pub steps: u64,
}

/// A program with its module variables, ready to be called. The slots, frames and host-call
/// arguments of a call stay in the machine for the next call, so calling again allocates nothing.
#[derive(Clone, Debug)]
pub struct Machine<'p> {
    program: &'p Program,
    globals: Vec<u64>,
    buffers: Buffers,
}

/// The working memory of a call, kept between calls (emptied at the start of each).
#[derive(Clone, Debug, Default)]
struct Buffers {
    stack: Vec<u64>,
    frames: Vec<Frame>,
    args: Vec<Value>,
}

/// How much the kept buffers hold (their capacities), for tests.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BufferSizes {
    pub(crate) stack: usize,
    pub(crate) frames: usize,
    pub(crate) args: usize,
}

/// The module variables of a machine, taken out to keep them between calls when the machine
/// cannot live that long (a script system keeps them from tick to tick).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Globals(Vec<u64>);

impl Globals {
    /// The module variables of `program`, the one these were taken from, by name and in its
    /// order.
    pub fn values<'a>(&'a self, program: &'a Program) -> impl Iterator<Item = (&'a str, Value)> {
        let slots = program.globals.iter().zip(&self.0);
        slots.map(|(slot, bits)| (slot.name.as_str(), Value::from_bits(slot.ty, *bits)))
    }
}

/// What [`Machine::keep_globals`] did with each module variable, by name, in the order of the
/// programs (the rows of the state migration table, script-debugger-and-hot-reload 6.3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobalCarry {
    /// Same name and type in both programs: the old value is kept.
    pub kept: Vec<String>,
    /// Same name, another type: the new program's initial value.
    pub reset: Vec<String>,
    /// Only in the new program: its initial value.
    pub added: Vec<String>,
    /// Only in the old program: dropped.
    pub dropped: Vec<String>,
}

/// The engine side of a program's host calls (script-vm-and-runtime section 12.1): the field of
/// a component, an input action, the length of the tick. The host links the imports of a program
/// ([`Program::imports`]) before it runs it.
pub trait Host {
    /// Runs the import at `index` of [`Program::imports`] with `args` (one per parameter, of the
    /// declared types) and gives its result (of the declared type; `None` for `void`).
    ///
    /// # Errors
    /// A coded refusal; the call into script stops with it.
    fn call(&mut self, index: usize, args: &[Value]) -> Result<Option<Value>>;
}

/// The host of a call made without one: every import is refused.
struct Unlinked<'p>(&'p Program);

impl Host for Unlinked<'_> {
    fn call(&mut self, index: usize, _args: &[Value]) -> Result<Option<Value>> {
        let name = self
            .0
            .imports
            .get(index)
            .map_or_else(String::new, |i| i.name.clone());
        Err(refuse(&NOT_LINKED, &[("name", name)]))
    }
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    func: usize,
    pc: usize,
    base: usize,
    dst: Option<Reg>,
}

/// The state of one call: the slots, the frames and what has been charged.
struct Run<'p, 'b> {
    program: &'p Program,
    limits: Limits,
    stack: &'b mut Vec<u64>,
    frames: &'b mut Vec<Frame>,
    args: &'b mut Vec<Value>,
    steps: u64,
    memory: u64,
}

/// The bytes a frame of `code` holds against the memory budget.
fn frame_bytes(code: &Code) -> u64 {
    FRAME_BYTES + SLOT_BYTES * code.regs.len() as u64
}

fn internal(what: &str) -> AtlasError {
    AtlasError::Internal(format!("verified bytecode broke an invariant: {what}"))
}

impl<'p> Machine<'p> {
    /// Sets the module variables to zero and runs the module's initialiser within `limits`.
    ///
    /// # Errors
    /// The refusals of [`Machine::call`] raised by the initialiser.
    pub fn new(program: &'p Program, limits: Limits) -> Result<Self> {
        let mut machine = Self {
            program,
            globals: vec![0; program.globals.len()],
            buffers: Buffers::default(),
        };
        if let Some(init) = program.init {
            machine.run(init as usize, &[], limits, &mut Unlinked(program))?;
        }
        Ok(machine)
    }

    /// A machine of `program` with the module variables a machine of the same program left
    /// ([`Machine::into_globals`]); the initialiser does not run again.
    ///
    /// # Errors
    /// `InvalidArgument` when `globals` does not have one value per module variable of `program`.
    pub fn with_globals(program: &'p Program, globals: Globals) -> Result<Self> {
        if globals.0.len() != program.globals.len() {
            return Err(AtlasError::InvalidArgument(format!(
                "{} module variables given, the program has {}",
                globals.0.len(),
                program.globals.len()
            )));
        }
        Ok(Self {
            program,
            globals: globals.0,
            buffers: Buffers::default(),
        })
    }

    /// The capacities of the kept buffers.
    #[cfg(test)]
    pub(crate) fn buffers(&self) -> BufferSizes {
        BufferSizes {
            stack: self.buffers.stack.capacity(),
            frames: self.buffers.frames.capacity(),
            args: self.buffers.args.capacity(),
        }
    }

    /// The module variables, to give to [`Machine::with_globals`] later.
    #[must_use]
    pub fn into_globals(self) -> Globals {
        Globals(self.globals)
    }

    /// Live reload (slice S4b): gives each module variable of this machine's program that the
    /// `old` program also has, under the same name and with the same type, the value `globals`
    /// (taken from a machine of `old`) holds; the others keep the value this machine's
    /// initialiser gave them. Says what happened to each name.
    ///
    /// # Errors
    /// `InvalidArgument` when `globals` does not have one value per module variable of `old`;
    /// nothing changes.
    pub fn keep_globals(&mut self, old: &Program, globals: &Globals) -> Result<GlobalCarry> {
        if globals.0.len() != old.globals.len() {
            return Err(AtlasError::InvalidArgument(format!(
                "{} module variables given, the program has {}",
                globals.0.len(),
                old.globals.len()
            )));
        }
        let mut carry = GlobalCarry::default();
        for (slot, value) in self.program.globals.iter().zip(&mut self.globals) {
            let before = old
                .globals
                .iter()
                .zip(&globals.0)
                .find(|(g, _)| g.name == slot.name);
            match before {
                Some((g, bits)) if g.ty == slot.ty => {
                    *value = *bits;
                    carry.kept.push(slot.name.clone());
                }
                Some(_) => carry.reset.push(slot.name.clone()),
                None => carry.added.push(slot.name.clone()),
            }
        }
        carry.dropped = old
            .globals
            .iter()
            .filter(|g| !self.program.globals.iter().any(|s| s.name == g.name))
            .map(|g| g.name.clone())
            .collect();
        Ok(carry)
    }

    /// A load (SV-2): gives each module variable the value `saved` has under its name, when it
    /// has the same type; the others keep the value this machine's initialiser gave them. The
    /// variables in `constants` are code: they are not touched, and a saved value under such a
    /// name is dropped. Says what happened to each name, as [`Machine::keep_globals`].
    pub fn restore_globals(
        &mut self,
        saved: &BTreeMap<String, Value>,
        constants: &BTreeSet<String>,
    ) -> GlobalCarry {
        let mut carry = GlobalCarry::default();
        let mut names = BTreeSet::new();
        for (slot, bits) in self.program.globals.iter().zip(&mut self.globals) {
            if constants.contains(&slot.name) {
                continue;
            }
            names.insert(&slot.name);
            match saved.get(&slot.name) {
                Some(value) if value.ty() == slot.ty => {
                    *bits = value.to_bits();
                    carry.kept.push(slot.name.clone());
                }
                Some(_) => carry.reset.push(slot.name.clone()),
                None => carry.added.push(slot.name.clone()),
            }
        }
        let gone = saved.keys().filter(|name| !names.contains(name));
        carry.dropped = gone.cloned().collect();
        carry
    }

    /// The current value of the module variable `name`.
    #[must_use]
    pub fn global(&self, name: &str) -> Option<Value> {
        let index = self.program.globals.iter().position(|g| g.name == name)?;
        let slot = self.program.globals.get(index)?;
        Some(Value::from_bits(slot.ty, *self.globals.get(index)?))
    }

    /// Calls the function `name` with `args`.
    ///
    /// # Errors
    /// `ATL-SCR-0021` when no function has that name and those parameter types;
    /// `ATL-SCR-0001` when the step budget runs out, `ATL-SCR-0003` when the memory or depth
    /// limit is reached, `ATL-SCR-0002` on an integer division by zero, `MIN / -1` or a negative
    /// integer exponent. The module variables keep what the call wrote before the refusal.
    pub fn call(&mut self, name: &str, args: &[Value], limits: Limits) -> Result<Outcome> {
        let program = self.program;
        self.call_with(name, args, limits, &mut Unlinked(program))
    }

    /// [`Machine::call`] with the program's host calls going to `host`.
    ///
    /// # Errors
    /// The refusals of [`Machine::call`]; `ATL-SCR-0077` when a host call reaches an import
    /// `host` does not provide, and the refusals `host` returns.
    pub fn call_with(
        &mut self,
        name: &str,
        args: &[Value],
        limits: Limits,
        host: &mut dyn Host,
    ) -> Result<Outcome> {
        match self.program.entry_for(name, args) {
            Some(entry) => self.call_entry_with(entry, args, limits, host),
            None => Err(no_entry(name, args)),
        }
    }

    /// [`Machine::call`] of a function found once with [`Program::entry`].
    ///
    /// # Errors
    /// The refusals of [`Machine::call`]; `ATL-SCR-0021` when `args` do not fit the entry's
    /// parameters or the entry is not one of this machine's program.
    pub fn call_entry(&mut self, entry: Entry, args: &[Value], limits: Limits) -> Result<Outcome> {
        let program = self.program;
        self.call_entry_with(entry, args, limits, &mut Unlinked(program))
    }

    /// [`Machine::call_entry`] with the program's host calls going to `host`.
    ///
    /// # Errors
    /// The refusals of [`Machine::call_with`].
    pub fn call_entry_with(
        &mut self,
        entry: Entry,
        args: &[Value],
        limits: Limits,
        host: &mut dyn Host,
    ) -> Result<Outcome> {
        let index = entry.0 as usize;
        let Some(code) = self.program.functions.get(index) else {
            return Err(no_entry("", args));
        };
        let params = code.param_types();
        if params.len() != args.len() || params.iter().zip(args).any(|(t, a)| *t != a.ty()) {
            return Err(no_entry(&code.name, args));
        }
        let (value, steps) = self.run(index, args, limits, host)?;
        Ok(Outcome {
            value: code
                .ret
                .zip(value)
                .map(|(ty, bits)| Value::from_bits(ty, bits)),
            steps,
        })
    }

    fn run(
        &mut self,
        entry: usize,
        args: &[Value],
        limits: Limits,
        host: &mut dyn Host,
    ) -> Result<(Option<u64>, u64)> {
        let buffers = &mut self.buffers;
        buffers.stack.clear();
        buffers.frames.clear();
        let mut run = Run {
            program: self.program,
            limits,
            stack: &mut buffers.stack,
            frames: &mut buffers.frames,
            args: &mut buffers.args,
            steps: 0,
            memory: 0,
        };
        let base = run.enter(entry, None)?;
        for (i, arg) in args.iter().enumerate() {
            run.set_slot(base + i, arg.to_bits())?;
        }
        run.execute(&mut self.globals, host)
    }
}

/// The refusal of a call that names no function taking `args`.
fn no_entry(name: &str, args: &[Value]) -> AtlasError {
    let params: Vec<&str> = args.iter().map(|a| a.ty().name()).collect();
    refuse(
        &NO_ENTRY,
        &[("name", name.to_owned()), ("params", params.join(", "))],
    )
}

impl Run<'_, '_> {
    fn code(&self, func: usize) -> Result<&Code> {
        self.program
            .functions
            .get(func)
            .ok_or_else(|| internal("function index"))
    }

    fn name(&self) -> String {
        self.frames
            .last()
            .and_then(|f| self.program.functions.get(f.func))
            .map_or_else(String::new, |c| c.name.clone())
    }

    fn limit(&self, limit: &str, value: u64, function: &str) -> AtlasError {
        refuse(
            &STACK_LIMIT,
            &[
                ("limit", limit.to_owned()),
                ("value", value.to_string()),
                ("function", function.to_owned()),
            ],
        )
        .with_steps(self.steps)
    }

    /// Enters `func` with zeroed registers; returns the base of its window. The caller copies
    /// the arguments into the first registers.
    fn enter(&mut self, func: usize, dst: Option<Reg>) -> Result<usize> {
        let code = self.code(func)?;
        let bytes = frame_bytes(code);
        if self.frames.len() >= self.limits.depth as usize {
            return Err(self.limit("call depth", u64::from(self.limits.depth), &code.name));
        }
        if self.memory + bytes > self.limits.memory {
            return Err(self.limit("memory", self.limits.memory, &code.name));
        }
        let base = self.stack.len();
        let regs = code.regs.len();
        self.memory += bytes;
        self.stack.resize(base + regs, 0);
        self.frames.push(Frame {
            func,
            pc: 0,
            base,
            dst,
        });
        Ok(base)
    }

    /// A call: enters `func` with the registers `args` of the window at `caller` copied into
    /// its first registers.
    fn call(&mut self, func: usize, caller: usize, args: &[Reg], dst: Option<Reg>) -> Result<()> {
        // An argument past the callee's window is refused by `set_slot`: the window is the top
        // of the stack.
        let base = self.enter(func, dst)?;
        for (i, a) in args.iter().enumerate() {
            let v = self.get(caller, *a)?;
            self.set_slot(base + i, v)?;
        }
        Ok(())
    }

    fn get(&self, base: usize, r: Reg) -> Result<u64> {
        self.stack
            .get(base + usize::from(r))
            .copied()
            .ok_or_else(|| internal("register"))
    }

    fn set(&mut self, base: usize, r: Reg, bits: u64) -> Result<()> {
        self.set_slot(base + usize::from(r), bits)
    }

    fn set_slot(&mut self, at: usize, bits: u64) -> Result<()> {
        let slot = self.stack.get_mut(at).ok_or_else(|| internal("register"))?;
        *slot = bits;
        Ok(())
    }

    fn charge(&mut self, cost: u32) -> Result<()> {
        let after = self.steps + u64::from(cost);
        if after > self.limits.steps {
            return Err(refuse(
                &STEP_BUDGET,
                &[
                    ("limit", self.limits.steps.to_string()),
                    ("function", self.name()),
                ],
            )
            .with_steps(self.steps));
        }
        self.steps = after;
        Ok(())
    }

    /// Runs until the entry frame returns. The function, window and program counter of the
    /// current frame live in locals; the frame record is written only when a call leaves it.
    fn execute(&mut self, globals: &mut [u64], host: &mut dyn Host) -> Result<(Option<u64>, u64)> {
        let program = self.program;
        'frames: loop {
            let frame = *self.frames.last().ok_or_else(|| internal("no frame"))?;
            let code = program
                .functions
                .get(frame.func)
                .ok_or_else(|| internal("function index"))?;
            let base = frame.base;
            let mut pc = frame.pc;
            loop {
                let instr = code.instrs.get(pc).ok_or_else(|| internal("pc"))?;
                let cost = code.costs.get(pc).copied().unwrap_or(0);
                // Inside a block the cost is 0, which never refuses.
                self.charge(cost)?;
                let mut next = pc + 1;
                match instr {
                    Instr::Const { dst, bits } => self.set(base, *dst, *bits)?,
                    Instr::Mov { dst, src } => self.set(base, *dst, self.get(base, *src)?)?,
                    Instr::Unary { op, ty, dst, src } => {
                        let v = arith::unary(*op, *ty, self.get(base, *src)?);
                        self.set(base, *dst, v)?;
                    }
                    Instr::Binary { op, ty, dst, a, b } => {
                        let v = arith::binary(*op, *ty, self.get(base, *a)?, self.get(base, *b)?)
                            .map_err(|trap| {
                            refuse(
                                &ARITHMETIC,
                                &[
                                    ("function", code.name.clone()),
                                    ("what", trap.text().to_owned()),
                                ],
                            )
                            .with_steps(self.steps)
                        })?;
                        self.set(base, *dst, v)?;
                    }
                    Instr::Compare { op, ty, dst, a, b } => {
                        let v = arith::compare(*op, *ty, self.get(base, *a)?, self.get(base, *b)?);
                        self.set(base, *dst, u64::from(v))?;
                    }
                    Instr::Convert { from, to, dst, src } => {
                        let v = arith::convert(*from, *to, self.get(base, *src)?);
                        self.set(base, *dst, v)?;
                    }
                    Instr::Load { dst, global } => {
                        let v = *globals
                            .get(*global as usize)
                            .ok_or_else(|| internal("global"))?;
                        self.set(base, *dst, v)?;
                    }
                    Instr::Store { global, src } => {
                        let v = self.get(base, *src)?;
                        let slot = globals
                            .get_mut(*global as usize)
                            .ok_or_else(|| internal("global"))?;
                        *slot = v;
                    }
                    Instr::Jump { to } => next = *to as usize,
                    Instr::JumpIf { cond, to } => {
                        if self.get(base, *cond)? != 0 {
                            next = *to as usize;
                        }
                    }
                    Instr::Call { func, args, dst } => {
                        self.set_pc(next)?;
                        self.call(*func as usize, base, args, *dst)?;
                        continue 'frames;
                    }
                    Instr::Host { import, args, dst } => {
                        self.host(base, *import, args, *dst, host)?;
                    }
                    Instr::Ret { src } => {
                        let value = src.map(|s| self.get(base, s)).transpose()?;
                        self.frames.pop();
                        self.stack.truncate(base);
                        self.memory = self.memory.saturating_sub(frame_bytes(code));
                        let Some(caller) = self.frames.last().copied() else {
                            return Ok((value, self.steps));
                        };
                        if let (Some(dst), Some(v)) = (frame.dst, value) {
                            self.set(caller.base, dst, v)?;
                        }
                        continue 'frames;
                    }
                }
                pc = next;
            }
        }
    }

    /// A host call: the arguments as values of the import's types, the result checked against
    /// its declared type.
    fn host(
        &mut self,
        base: usize,
        import: u32,
        args: &[Reg],
        dst: Option<Reg>,
        host: &mut dyn Host,
    ) -> Result<()> {
        let program = self.program;
        let slot = program
            .imports
            .get(import as usize)
            .ok_or_else(|| internal("import"))?;
        self.args.clear();
        for (a, ty) in args.iter().zip(&slot.params) {
            let bits = self.get(base, *a)?;
            self.args.push(Value::from_bits(*ty, bits));
        }
        let result = host
            .call(import as usize, self.args)
            .map_err(|e| e.with_steps(self.steps))?;
        match (dst, slot.ret, result) {
            (Some(dst), Some(ty), Some(value)) if value.ty() == ty => {
                self.set(base, dst, value.to_bits())
            }
            (None, None, None) => Ok(()),
            (_, _, result) => Err(AtlasError::Internal(format!(
                "the host gave {result:?} for {}, declared {:?}",
                slot.name, slot.ret
            ))),
        }
    }

    fn set_pc(&mut self, pc: usize) -> Result<()> {
        let frame = self.frames.last_mut().ok_or_else(|| internal("no frame"))?;
        frame.pc = pc;
        Ok(())
    }
}

/// Adds the steps charged before a refusal to its diagnostic (`steps` in the context).
trait WithSteps {
    fn with_steps(self, steps: u64) -> Self;
}

impl WithSteps for AtlasError {
    fn with_steps(self, steps: u64) -> Self {
        match self {
            AtlasError::Coded(d) => {
                AtlasError::coded((*d).with_context("steps", steps.to_string()))
            }
            other => other,
        }
    }
}

/// The steps charged before a refusal, read back from its diagnostic.
#[must_use]
pub fn refusal_steps(error: &AtlasError) -> Option<u64> {
    match error {
        AtlasError::Coded(d) => d
            .context
            .iter()
            .find(|(k, _)| k == "steps")
            .and_then(|(_, v)| v.parse().ok()),
        _ => None,
    }
}
