//! The byte form of a program: little-endian, length-prefixed, versioned. Reading never trusts a
//! count (nothing is reserved ahead from one; every read is checked against the end of the
//! input), and what it reads goes through the verifier.
//!
//! ```text
//! "ATVM" version:u16
//! globals:u32 { name ty:u8 }
//! imports:u32 { name params:u16 { ty:u8 } ret:u8 (0xFF for void) }
//! texts:u32 { len:u32 utf-8 bytes }  (from version 3)
//! init:u32 (u32::MAX for none)
//! functions:u32 { name params:u16 ret:u8 (0xFF for void) regs:u16 { ty:u8 } instrs:u32 { instr } }
//! name = len:u16 utf-8 bytes
//! ```

use atlas_core::Result;
use atlas_lang::ir::CheckedOp;
use atlas_lang::{BinOp, CmpOp, Text, TextOp, Type, UnOp};

use crate::errors::BAD_FORMAT;
use crate::program::{refuse, Code, GlobalSlot, ImportSlot, Instr, Program, Reg, NONE};

/// The first bytes of every program.
const MAGIC: &[u8; 4] = b"ATVM"; // fixed: the format's signature
/// The format version this build writes.
const VERSION: u16 = 4; // fixed: bumped on any change of the layout or the opcodes (4: checked)
/// The oldest version this build reads: it had no texts.
const OLDEST: u16 = 2; // fixed: version 1 had no imports
/// The first version with the checked operations, opcodes 15 and 16.
const CHECKED: u16 = 4; // fixed: older programs hold none
/// The code of "no type" (a `void` result) and "no initialiser".
const VOID: u8 = 0xFF; // fixed: outside the type codes

impl Program {
    /// The byte form.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer(Vec::new());
        w.0.extend_from_slice(MAGIC);
        w.u16(VERSION);
        w.u32(self.globals.len() as u32);
        for g in &self.globals {
            w.name(&g.name);
            w.u8(g.ty.code());
        }
        w.u32(self.imports.len() as u32);
        for i in &self.imports {
            w.name(&i.name);
            w.u16(i.params.len() as u16);
            for ty in &i.params {
                w.u8(ty.code());
            }
            w.u8(i.ret.map_or(VOID, Type::code));
        }
        w.u32(self.texts.len() as u32);
        for text in &self.texts {
            w.u32(text.len() as u32);
            w.0.extend_from_slice(text.as_bytes());
        }
        w.u32(self.init.unwrap_or(u32::MAX));
        w.u32(self.functions.len() as u32);
        for f in &self.functions {
            w.name(&f.name);
            w.u16(f.params);
            w.u8(f.ret.map_or(VOID, Type::code));
            w.u16(f.regs.len() as u16);
            for ty in &f.regs {
                w.u8(ty.code());
            }
            w.u32(f.instrs.len() as u32);
            for instr in &f.instrs {
                w.instr(instr);
            }
        }
        w.0
    }

    /// Reads and verifies a program.
    ///
    /// # Errors
    /// `ATL-SCR-0079` when the bytes are not a program of this version, and the verifier's
    /// codes (`ATL-SCR-0070` to `0076`) when they are one that is not well formed.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader {
            bytes,
            at: 0,
            version: VERSION,
        };
        if r.take(4)? != MAGIC {
            return Err(bad("not an Atlas script program (no ATVM signature)"));
        }
        r.version = r.u16()?;
        if !(OLDEST..=VERSION).contains(&r.version) {
            return Err(bad(&format!(
                "format version {}, this build reads {OLDEST} to {VERSION}",
                r.version
            )));
        }
        let mut globals = Vec::new();
        for _ in 0..r.u32()? {
            let name = r.name()?;
            let ty = r.ty()?;
            globals.push(GlobalSlot { name, ty });
        }
        let mut imports = Vec::new();
        for _ in 0..r.u32()? {
            let name = r.name()?;
            let mut params = Vec::new();
            for _ in 0..r.u16()? {
                params.push(r.ty()?);
            }
            let ret = r.ret()?;
            imports.push(ImportSlot { name, params, ret });
        }
        let mut texts = Vec::new();
        if r.version > OLDEST {
            for _ in 0..r.u32()? {
                texts.push(r.text()?);
            }
        }
        let init = Some(r.u32()?).filter(|&i| i != u32::MAX);
        let mut functions = Vec::new();
        for _ in 0..r.u32()? {
            functions.push(r.code()?);
        }
        if r.at != bytes.len() {
            return Err(bad("bytes after the last function"));
        }
        Program::verified(globals, imports, texts, functions, init)
    }
}

fn bad(detail: &str) -> atlas_core::AtlasError {
    refuse(&BAD_FORMAT, &[("detail", detail.to_owned())])
}

struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }

    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    /// A name longer than the length field holds is cut (only a 64 KiB identifier would be).
    fn name(&mut self, name: &str) {
        let bytes = name.as_bytes();
        let bytes = bytes.get(..usize::from(u16::MAX)).unwrap_or(bytes);
        self.u16(bytes.len() as u16);
        self.0.extend_from_slice(bytes);
    }

    fn reg(&mut self, r: Option<Reg>) {
        self.u16(r.unwrap_or(NONE));
    }

    /// The opcode, operation and types of an instruction, then its registers.
    fn typed(&mut self, codes: &[u8], regs: &[Reg]) {
        self.0.extend_from_slice(codes);
        for r in regs {
            self.u16(*r);
        }
    }

    fn instr(&mut self, instr: &Instr) {
        match instr {
            Instr::Const { dst, bits } => {
                self.u8(0);
                self.u16(*dst);
                self.0.extend_from_slice(&bits.to_le_bytes());
            }
            Instr::Mov { dst, src } => {
                self.u8(1);
                self.u16(*dst);
                self.u16(*src);
            }
            Instr::Unary { op, ty, dst, src } => {
                self.typed(&[2, op.code(), ty.code()], &[*dst, *src]);
            }
            Instr::Binary { op, ty, dst, a, b } => {
                self.typed(&[3, op.code(), ty.code()], &[*dst, *a, *b]);
            }
            Instr::Compare { op, ty, dst, a, b } => {
                self.typed(&[4, op.code(), ty.code()], &[*dst, *a, *b]);
            }
            Instr::Convert { from, to, dst, src } => {
                self.typed(&[5, from.code(), to.code()], &[*dst, *src]);
            }
            Instr::Checked {
                op,
                ty,
                dst,
                a,
                b,
                line,
            } => {
                self.typed(&[15, op.code(), ty.code()], &[*dst, *a, *b]);
                self.u32(*line);
            }
            Instr::CheckedNeg { ty, dst, src, line } => {
                self.typed(&[16, ty.code()], &[*dst, *src]);
                self.u32(*line);
            }
            Instr::Load { dst, global } => {
                self.u8(6);
                self.u16(*dst);
                self.u32(*global);
            }
            Instr::Store { global, src } => {
                self.u8(7);
                self.u32(*global);
                self.u16(*src);
            }
            Instr::Jump { to } => {
                self.u8(8);
                self.u32(*to);
            }
            Instr::JumpIf { cond, to } => {
                self.u8(9);
                self.u16(*cond);
                self.u32(*to);
            }
            Instr::Call { func, args, dst } => {
                self.u8(10);
                self.u32(*func);
                self.reg(*dst);
                self.u16(args.len() as u16);
                for a in args {
                    self.u16(*a);
                }
            }
            Instr::Ret { src } => {
                self.u8(11);
                self.reg(*src);
            }
            Instr::Str { dst, text } => {
                self.u8(13);
                self.u16(*dst);
                self.u32(*text);
            }
            Instr::Text { op, args, dst } => {
                self.u8(14);
                self.u8(op.code());
                self.u16(*dst);
                self.u16(args.len() as u16);
                for a in args {
                    self.u16(*a);
                }
            }
            Instr::Host { import, args, dst } => {
                self.u8(12);
                self.u32(*import);
                self.reg(*dst);
                self.u16(args.len() as u16);
                for a in args {
                    self.u16(*a);
                }
            }
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    version: u16,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len());
        let slice = end.and_then(|e| self.bytes.get(self.at..e));
        let Some(slice) = slice else {
            return Err(bad(&format!(
                "the bytes end inside a field at byte {}",
                self.at
            )));
        };
        self.at += n;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    fn name(&mut self) -> Result<String> {
        let len = usize::from(self.u16()?);
        self.utf8(len)
    }

    /// `len` bytes as text; nothing is taken ahead of the end of the input.
    fn utf8(&mut self, len: usize) -> Result<String> {
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| bad("a name or text that is not UTF-8"))
    }

    fn text(&mut self) -> Result<Text> {
        let len = self.u32()? as usize;
        Ok(Text::from(self.utf8(len)?))
    }

    fn ty(&mut self) -> Result<Type> {
        let code = self.u8()?;
        self.type_of(code)
            .ok_or_else(|| bad(&format!("unknown type code {code}")))
    }

    fn type_of(&self, code: u8) -> Option<Type> {
        Type::from_code(code).filter(|&ty| ty != Type::Str || self.version > OLDEST)
    }

    fn reg(&mut self) -> Result<Option<Reg>> {
        Ok(Some(self.u16()?).filter(|&r| r != NONE))
    }

    fn ret(&mut self) -> Result<Option<Type>> {
        match self.u8()? {
            VOID => Ok(None),
            code => match self.type_of(code) {
                None => Err(bad("unknown result type")),
                known => Ok(known),
            },
        }
    }

    fn args(&mut self) -> Result<Vec<Reg>> {
        let mut args = Vec::new();
        for _ in 0..self.u16()? {
            args.push(self.u16()?);
        }
        Ok(args)
    }

    fn code(&mut self) -> Result<Code> {
        let name = self.name()?;
        let params = self.u16()?;
        let ret = self.ret()?;
        let mut regs = Vec::new();
        for _ in 0..self.u16()? {
            regs.push(self.ty()?);
        }
        let mut instrs = Vec::new();
        for _ in 0..self.u32()? {
            instrs.push(self.instr()?);
        }
        Ok(Code {
            name,
            params,
            ret,
            regs,
            instrs,
            costs: Vec::new(),
            lines: Vec::new(),
        })
    }

    /// What follows the opcode of a checked operation, or of the checked negation.
    fn checked(&mut self, negation: bool) -> Result<Instr> {
        if negation {
            return Ok(Instr::CheckedNeg {
                ty: self.ty()?,
                dst: self.u16()?,
                src: self.u16()?,
                line: self.u32()?,
            });
        }
        let op = CheckedOp::from_code(self.u8()?);
        Ok(Instr::Checked {
            op: op.ok_or_else(|| bad("unknown checked operation"))?,
            ty: self.ty()?,
            dst: self.u16()?,
            a: self.u16()?,
            b: self.u16()?,
            line: self.u32()?,
        })
    }

    fn instr(&mut self) -> Result<Instr> {
        let opcode = self.u8()?;
        Ok(match opcode {
            0 => Instr::Const {
                dst: self.u16()?,
                bits: self.u64()?,
            },
            1 => Instr::Mov {
                dst: self.u16()?,
                src: self.u16()?,
            },
            2 => {
                let op = self.u8()?;
                let op = UnOp::from_code(op).ok_or_else(|| bad("unknown unary operation"))?;
                Instr::Unary {
                    op,
                    ty: self.ty()?,
                    dst: self.u16()?,
                    src: self.u16()?,
                }
            }
            3 => {
                let op = self.u8()?;
                let op = BinOp::from_code(op).ok_or_else(|| bad("unknown binary operation"))?;
                Instr::Binary {
                    op,
                    ty: self.ty()?,
                    dst: self.u16()?,
                    a: self.u16()?,
                    b: self.u16()?,
                }
            }
            4 => {
                let op = self.u8()?;
                let op = CmpOp::from_code(op).ok_or_else(|| bad("unknown comparison"))?;
                Instr::Compare {
                    op,
                    ty: self.ty()?,
                    dst: self.u16()?,
                    a: self.u16()?,
                    b: self.u16()?,
                }
            }
            5 => Instr::Convert {
                from: self.ty()?,
                to: self.ty()?,
                dst: self.u16()?,
                src: self.u16()?,
            },
            6 => Instr::Load {
                dst: self.u16()?,
                global: self.u32()?,
            },
            7 => Instr::Store {
                global: self.u32()?,
                src: self.u16()?,
            },
            8 => Instr::Jump { to: self.u32()? },
            9 => Instr::JumpIf {
                cond: self.u16()?,
                to: self.u32()?,
            },
            10 => {
                let func = self.u32()?;
                let dst = self.reg()?;
                let args = self.args()?;
                Instr::Call { func, args, dst }
            }
            11 => Instr::Ret { src: self.reg()? },
            12 => {
                let import = self.u32()?;
                let dst = self.reg()?;
                let args = self.args()?;
                Instr::Host { import, args, dst }
            }
            13 => Instr::Str {
                dst: self.u16()?,
                text: self.u32()?,
            },
            14 => {
                let op = self.u8()?;
                let op = TextOp::from_code(op).ok_or_else(|| bad("unknown text operation"))?;
                let dst = self.u16()?;
                let args = self.args()?;
                Instr::Text { op, args, dst }
            }
            15 | 16 if self.version >= CHECKED => self.checked(opcode == 16)?,
            other => return Err(bad(&format!("unknown opcode {other}"))),
        })
    }
}
