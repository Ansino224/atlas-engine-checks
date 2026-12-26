//! The interpreter: a `match` in a loop over a verified program (script-vm-and-runtime sections
//! 3, 8 and 11). Each call gets a step budget, a memory budget and a call-depth limit; running out
//! of any is a coded refusal at a defined point, never a hang. There is no I/O and no clock: the
//! same program, arguments and limits give the same result and the same step count on every run.

use atlas_core::{AtlasError, Result};
use atlas_lang::ir::CheckedOp;
use atlas_lang::{Text, TextOp, Type, Value};

use crate::arith;
use crate::errors::{ARITHMETIC, NOT_LINKED, NO_ENTRY, STACK_LIMIT, STEP_BUDGET};
use crate::heap::{of_program, Heap};
use crate::program::{refuse, Code, Entry, ImportSlot, Instr, Program, Reg};
use crate::text;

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
    /// Bytes of text: what the module variables hold and what the call makes, which is freed
    /// when the next call starts. Every text costs its bytes and 48 more.
    pub heap: u64,
    /// Bytes of one text; never more than an `i32` counts, so any place in it is a number.
    pub text: u64,
}

impl Limits {
    /// The most bytes one text may have.
    pub(crate) fn text_limit(&self) -> u64 {
        self.text.min(i32::MAX as u64)
    }
}

impl Default for Limits {
    /// One million steps, 1 MiB of stack, 512 frames, 16 MiB of texts, 1 MiB each (the initial
    /// gameplay target of script-vm-and-runtime section 11; per-system settings come with the
    /// host slice).
    fn default() -> Self {
        Self {
            steps: 1_000_000,
            memory: 1 << 20,
            depth: 512,
            heap: 16 << 20,
            text: 1 << 20,
        }
    }
}

/// What a finished call gives back.
#[derive(Clone, Debug, PartialEq)]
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
    pub(crate) program: &'p Program,
    pub(crate) globals: Vec<u64>,
    /// The texts the module variables and the last call hold.
    pub(crate) heap: Heap,
    buffers: Buffers,
}

/// The working memory of a call, kept between calls (emptied at the start of each).
#[derive(Clone, Debug, Default)]
struct Buffers {
    stack: Vec<u64>,
    frames: Vec<Frame>,
    args: Vec<Value>,
    /// The module variables as the call found them, copied when it first writes one.
    before: Vec<u64>,
}

/// How much the kept buffers hold (their capacities), for tests.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BufferSizes {
    pub(crate) stack: usize,
    pub(crate) frames: usize,
    pub(crate) args: usize,
    pub(crate) texts: usize,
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
    before: &'b mut Vec<u64>,
    heap: &'b mut Heap,
    steps: u64,
    memory: u64,
}

/// The bytes a frame of `code` holds against the memory budget.
fn frame_bytes(code: &Code) -> u64 {
    FRAME_BYTES + SLOT_BYTES * code.regs.len() as u64
}

/// Apart from the interpreter's loop, which stays small without it.
#[cold]
pub(crate) fn internal(what: &str) -> AtlasError {
    AtlasError::Internal(format!("verified bytecode broke an invariant: {what}"))
}

/// The register `r` of a window (the slots from a frame's base to the top of the stack).
#[inline]
fn get(window: &[u64], r: Reg) -> Result<u64> {
    let slot = window.get(usize::from(r)).copied();
    slot.ok_or_else(|| internal("register"))
}

/// Puts `bits` in the register `r` of a window.
#[inline]
fn set(window: &mut [u64], r: Reg, bits: u64) -> Result<()> {
    let slot = window.get_mut(usize::from(r));
    *slot.ok_or_else(|| internal("register"))? = bits;
    Ok(())
}

impl<'p> Machine<'p> {
    /// Sets the module variables to zero and runs the module's initialiser within `limits`.
    ///
    /// # Errors
    /// The refusals of [`Machine::call`] raised by the initialiser.
    pub fn new(program: &'p Program, limits: Limits) -> Result<Self> {
        let mut machine = Self::holding(program, vec![0; program.globals.len()]);
        if let Some(init) = program.init {
            machine.run(init as usize, &[], limits, &mut Unlinked(program))?;
        }
        Ok(machine)
    }

    /// A machine whose module variables hold these bits.
    pub(crate) fn holding(program: &'p Program, globals: Vec<u64>) -> Self {
        Self {
            program,
            globals,
            heap: Heap::default(),
            buffers: Buffers::default(),
        }
    }

    /// The texts it holds and what they cost against the limit.
    #[cfg(test)]
    pub(crate) fn held(&self) -> (usize, u64) {
        self.heap.held()
    }

    /// The capacities of the kept buffers.
    #[cfg(test)]
    pub(crate) fn buffers(&self) -> BufferSizes {
        BufferSizes {
            stack: self.buffers.stack.capacity(),
            frames: self.buffers.frames.capacity(),
            args: self.buffers.args.capacity(),
            texts: self.heap.capacity(),
        }
    }

    /// Calls the function `name` with `args`.
    ///
    /// # Errors
    /// `ATL-SCR-0021` when no function has that name and those parameter types;
    /// `ATL-SCR-0001` when the step budget runs out, `ATL-SCR-0003` when the memory or depth
    /// limit is reached, `ATL-SCR-0002` on an integer division by zero, `MIN / -1`, a negative
    /// integer exponent or a checked operation whose result does not fit, `ATL-SCR-0007`
    /// and `0008` when its texts reach a limit, `ATL-SCR-0013` and `0014` on a part of a text
    /// that is not one. A refused call leaves every module variable as it found it.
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
        host: &mut (impl Host + ?Sized),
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
        host: &mut (impl Host + ?Sized),
    ) -> Result<Outcome> {
        let index = entry.0 as usize;
        let program = self.program;
        let Some(code) = program.functions.get(index) else {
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
                .and_then(|(ty, bits)| self.value(ty, bits)),
            steps,
        })
    }

    /// [`Machine::call_entry_with`] of an entry without parameters whose result nobody reads,
    /// as a tick is: no value goes in or out. Gives the steps it took.
    ///
    /// # Errors
    /// The refusals of [`Machine::call_entry_with`].
    pub fn run_entry_with(
        &mut self,
        entry: Entry,
        limits: Limits,
        host: &mut (impl Host + ?Sized),
    ) -> Result<u64> {
        let index = entry.0 as usize;
        match self.program.functions.get(index) {
            Some(code) if code.params == 0 => {
                self.run(index, &[], limits, host).map(|(_, steps)| steps)
            }
            _ => Err(no_entry("", &[])),
        }
    }

    /// The value a slot of type `ty` of this machine stands for.
    pub(crate) fn value(&self, ty: Type, bits: u64) -> Option<Value> {
        value(&self.heap, self.program, ty, bits)
    }

    fn run(
        &mut self,
        entry: usize,
        args: &[Value],
        limits: Limits,
        host: &mut (impl Host + ?Sized),
    ) -> Result<(Option<u64>, u64)> {
        let (program, globals) = (self.program, &mut self.globals);
        // No register is live here, so the module variables are the only roots.
        if !self.heap.is_empty() {
            let roots = program.text_globals.iter();
            self.heap
                .collect(roots.filter_map(|&i| globals.get(i).copied()));
        }
        let buffers = &mut self.buffers;
        buffers.stack.clear();
        buffers.frames.clear();
        buffers.before.clear();
        let mut run = Run {
            program,
            limits,
            stack: &mut buffers.stack,
            frames: &mut buffers.frames,
            args: &mut buffers.args,
            before: &mut buffers.before,
            heap: &mut self.heap,
            steps: 0,
            memory: 0,
        };
        let result = match run.start(entry, args) {
            Ok(()) => run.execute(globals, host),
            Err(error) => Err(error),
        };
        let result = result.map_err(|error| run.located(error, entry));
        if result.is_err() && !buffers.before.is_empty() {
            globals.copy_from_slice(&buffers.before);
        }
        result
    }
}

/// The value a slot of type `ty` stands for in a machine of `program` with `heap`, as the host and
/// the caller get it: they may keep its bits, so a `NaN` is the one of every machine.
#[inline]
fn value(heap: &Heap, program: &Program, ty: Type, bits: u64) -> Option<Value> {
    if ty == Type::Str {
        return heap.get(&program.texts, bits).cloned().map(Value::Str);
    }
    Some(arith::settled(Value::from_bits(ty, bits)))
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
    /// Enters the function `entry` with `args`.
    fn start(&mut self, entry: usize, args: &[Value]) -> Result<()> {
        let base = self.enter(entry, None)?;
        for (i, arg) in args.iter().enumerate() {
            let bits = match arg {
                Value::Str(text) => self.text_argument(text)?,
                other => other.to_bits(),
            };
            self.set_slot(base + i, bits)?;
        }
        Ok(())
    }

    /// `error` with the line of the instruction that failed: the one before the program counter
    /// that the last frame left, or the first of `entry` when nothing has run.
    #[cold]
    fn located(&self, error: AtlasError, entry: usize) -> AtlasError {
        let at = self.frames.last().map(|f| (f.func, f.pc.saturating_sub(1)));
        let (func, pc) = at.unwrap_or((entry, 0));
        match self.program.functions.get(func) {
            Some(code) => code.located(error, pc),
            None => error,
        }
    }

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
            let v = get(self.stack.get(caller..).unwrap_or(&[]), *a)?;
            self.set_slot(base + i, v)?;
        }
        Ok(())
    }

    fn set_slot(&mut self, at: usize, bits: u64) -> Result<()> {
        let slot = self.stack.get_mut(at).ok_or_else(|| internal("register"))?;
        *slot = bits;
        Ok(())
    }

    /// The refusal of a block that does not fit in the step budget.
    #[cold]
    fn out_of_steps(&self) -> AtlasError {
        refuse(
            &STEP_BUDGET,
            &[
                ("limit", self.limits.steps.to_string()),
                ("function", self.name()),
            ],
        )
        .with_steps(self.steps)
    }

    /// Runs until the entry frame returns. The function, window and program counter of the
    /// current frame live in locals; the frame record is written only when a call leaves it.
    #[expect(
        clippy::too_many_lines,
        reason = "the interpreter: one arm for each instruction"
    )]
    fn execute(
        &mut self,
        globals: &mut [u64],
        host: &mut (impl Host + ?Sized),
    ) -> Result<(Option<u64>, u64)> {
        let program = self.program;
        'frames: loop {
            let frame = *self.frames.last().ok_or_else(|| internal("no frame"))?;
            let code = program
                .functions
                .get(frame.func)
                .ok_or_else(|| internal("function index"))?;
            let base = frame.base;
            let window = self
                .stack
                .get_mut(base..)
                .ok_or_else(|| internal("window"))?;
            let mut pc = frame.pc;
            loop {
                let instr = code.instrs.get(pc).ok_or_else(|| internal("pc"))?;
                let cost = code.costs.get(pc).copied().unwrap_or(0);
                // Inside a block the cost is 0, which never refuses.
                if cost != 0 {
                    let after = self.steps + u64::from(cost);
                    if after > self.limits.steps {
                        self.set_pc(pc + 1)?;
                        return Err(self.out_of_steps());
                    }
                    self.steps = after;
                }
                let mut next = pc + 1;
                match instr {
                    Instr::Const { dst, bits } => set(window, *dst, *bits)?,
                    Instr::Mov { dst, src } => set(window, *dst, get(window, *src)?)?,
                    Instr::Unary { op, ty, dst, src } => {
                        let v = arith::unary(*op, *ty, get(window, *src)?);
                        set(window, *dst, v)?;
                    }
                    Instr::Binary { op, ty, dst, a, b } => {
                        let v = arith::binary(*op, *ty, get(window, *a)?, get(window, *b)?)
                            .map_err(|trap| trapped(self.frames, code, trap, next, self.steps))?;
                        set(window, *dst, v)?;
                    }
                    Instr::Checked {
                        op, ty, dst, a, b, ..
                    } => {
                        let v = arith::checked(*op, *ty, get(window, *a)?, get(window, *b)?)
                            .map_err(|trap| trapped(self.frames, code, trap, next, self.steps))?;
                        set(window, *dst, v)?;
                    }
                    Instr::CheckedNeg { ty, dst, src, .. } => {
                        let v = arith::checked(CheckedOp::Sub, *ty, 0, get(window, *src)?)
                            .map_err(|trap| trapped(self.frames, code, trap, next, self.steps))?;
                        set(window, *dst, v)?;
                    }
                    Instr::Compare { op, ty, dst, a, b } => {
                        let v = arith::compare(*op, *ty, get(window, *a)?, get(window, *b)?);
                        set(window, *dst, u64::from(v))?;
                    }
                    Instr::Convert { from, to, dst, src } => {
                        let v = arith::convert(*from, *to, get(window, *src)?);
                        set(window, *dst, v)?;
                    }
                    Instr::Load { dst, global } => {
                        let v = *globals
                            .get(*global as usize)
                            .ok_or_else(|| internal("global"))?;
                        set(window, *dst, v)?;
                    }
                    Instr::Store { global, src } => {
                        let v = get(window, *src)?;
                        if self.before.is_empty() {
                            self.before.extend_from_slice(globals);
                        }
                        let slot = globals
                            .get_mut(*global as usize)
                            .ok_or_else(|| internal("global"))?;
                        *slot = v;
                    }
                    Instr::Jump { to } => next = *to as usize,
                    Instr::JumpIf { cond, to } => {
                        if get(window, *cond)? != 0 {
                            next = *to as usize;
                        }
                    }
                    Instr::Call { func, args, dst } => {
                        self.set_pc(next)?;
                        self.call(*func as usize, base, args, *dst)?;
                        continue 'frames;
                    }
                    Instr::Host { import, args, dst } => {
                        let slot = program.imports.get(*import as usize);
                        let slot = slot.ok_or_else(|| internal("import"))?;
                        let given =
                            arguments(window, args, &slot.params, self.args, |ty, bits| {
                                value(self.heap, program, ty, bits)
                            })?;
                        let result = host.call(*import as usize, given);
                        match answer(slot, *dst, &result) {
                            Some(Some((dst, bits))) => set(window, dst, bits)?,
                            Some(None) => {}
                            None => {
                                self.set_pc(next)?;
                                self.text_answer(slot, *dst, result, base)?;
                                continue 'frames;
                            }
                        }
                    }
                    Instr::Str { dst, text } => set(window, *dst, of_program(*text))?,
                    Instr::Text { op, args, dst } => {
                        self.set_pc(next)?;
                        self.text(*op, args, base, *dst)?;
                        continue 'frames;
                    }
                    Instr::Ret { src } => {
                        let value = src.map(|s| get(window, s)).transpose()?;
                        self.frames.pop();
                        self.stack.truncate(base);
                        self.memory = self.memory.saturating_sub(frame_bytes(code));
                        let Some(caller) = self.frames.last().copied() else {
                            return Ok((value, self.steps));
                        };
                        if let (Some(dst), Some(v)) = (frame.dst, value) {
                            self.set_slot(caller.base + usize::from(dst), v)?;
                        }
                        continue 'frames;
                    }
                }
                pc = next;
            }
        }
    }

    /// An operation on texts in the window at `base`, apart from the loop, which stays small
    /// without it.
    fn text(&mut self, op: TextOp, args: &[Reg], base: usize, dst: Reg) -> Result<()> {
        let window = self.stack.get(base..).unwrap_or(&[]);
        let made = text::run(
            op,
            args,
            window,
            self.heap,
            &self.program.texts,
            &self.limits,
        );
        let (bits, steps) = made.map_err(|trap| self.refused_text(trap, op.name()))?;
        if self.steps + steps > self.limits.steps {
            return Err(self.out_of_steps());
        }
        self.steps += steps;
        self.set_slot(base + usize::from(dst), bits)
    }

    /// What a host call leaves that is no number: a text for the register `dst` of the window
    /// at `base`, or a refusal.
    #[cold]
    fn text_answer(
        &mut self,
        slot: &ImportSlot,
        dst: Option<Reg>,
        result: Result<Option<Value>>,
        base: usize,
    ) -> Result<()> {
        match (result, slot.ret, dst) {
            (Ok(Some(Value::Str(text))), Some(Type::Str), Some(dst)) => {
                let added = self.heap.add(text, &self.limits);
                let bits = added.map_err(|trap| self.refused_text(trap, &slot.name))?;
                self.set_slot(base + usize::from(dst), bits)
            }
            (result, ..) => Err(refused(slot, result, self.steps)),
        }
    }

    /// The handle of a text given to the entry function.
    #[cold]
    fn text_argument(&mut self, text: &Text) -> Result<u64> {
        let added = self.heap.add(text.clone(), &self.limits);
        added.map_err(|trap| self.refused_text(trap, "an argument"))
    }

    #[cold]
    fn refused_text(&self, trap: text::TextTrap, call: &str) -> AtlasError {
        trap.refusal(call, &self.name(), &self.limits)
            .with_steps(self.steps)
    }

    fn set_pc(&mut self, pc: usize) -> Result<()> {
        let frame = self.frames.last_mut().ok_or_else(|| internal("no frame"))?;
        frame.pc = pc;
        Ok(())
    }
}

/// The registers `args` as values of the types `params`, each read by `value`, in `buffer`.
#[inline]
fn arguments<'a>(
    window: &[u64],
    args: &[Reg],
    params: &[Type],
    buffer: &'a mut Vec<Value>,
    value: impl Fn(Type, u64) -> Option<Value>,
) -> Result<&'a [Value]> {
    buffer.clear();
    for (a, ty) in args.iter().zip(params) {
        let value = value(*ty, get(window, *a)?);
        buffer.push(value.ok_or_else(|| internal("a text"))?);
    }
    Ok(buffer)
}

/// The refusal of an operation that has no result in `code`; leaves the program counter `next` in
/// the last frame, as a call does.
#[cold]
fn trapped(
    frames: &mut [Frame],
    code: &Code,
    trap: arith::Trap,
    next: usize,
    steps: u64,
) -> AtlasError {
    if let Some(frame) = frames.last_mut() {
        frame.pc = next;
    }
    refuse(
        &ARITHMETIC,
        &[
            ("function", code.name.clone()),
            ("what", trap.text().to_owned()),
        ],
    )
    .with_steps(steps)
}

/// What a host call leaves: the register and the bits to put there, or nothing for a `void` import;
/// `None` when the host refused, gave something else than the import declares, or gave a text.
///
/// It reads the result through a reference: moving it would load as one what the host has just
/// stored in parts, and wait for the store.
#[inline]
#[expect(clippy::option_option, reason = "nothing to store is not a refusal")]
fn answer(
    slot: &ImportSlot,
    dst: Option<Reg>,
    result: &Result<Option<Value>>,
) -> Option<Option<(Reg, u64)>> {
    match (result, slot.ret, dst) {
        (Ok(Some(Value::Str(_))), ..) => None,
        (Ok(Some(value)), Some(ty), Some(dst)) if value.ty() == ty => {
            Some(Some((dst, value.to_bits())))
        }
        (Ok(None), None, None) => Some(None),
        _ => None,
    }
}

/// The refusal of a host call: the host's own, with the steps charged before it, or that of a
/// result that is not what the import declares.
#[cold]
fn refused(slot: &ImportSlot, result: Result<Option<Value>>, steps: u64) -> AtlasError {
    match result {
        Err(error) => error.with_steps(steps),
        Ok(result) => AtlasError::Internal(format!(
            "the host gave {result:?} for {}, declared {:?}",
            slot.name, slot.ret
        )),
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
