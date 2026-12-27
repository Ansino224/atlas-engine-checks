//! Fuzz-lite: random L1 programs and damaged bytecode never panic.

use std::collections::BTreeSet;

use atlas_lang::{Type, Value};
use atlas_vm::{Limits, Machine, Program};

/// An xorshift64* generator: the same seed gives the same programs on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len() as u64) as usize]
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Ty {
    Int,
    Double,
    Bool,
    Text,
    Pair,
}

impl Ty {
    fn name(self) -> &'static str {
        match self {
            Ty::Int => "int",
            Ty::Double => "double",
            Ty::Bool => "bool",
            Ty::Text => "string",
            Ty::Pair => "Vec2",
        }
    }
}

/// A random program generator that writes mostly well-typed L1 code.
struct Gen {
    rng: Rng,
    vars: Vec<(String, Ty)>,
    /// The functions declared so far: name, parameter types, result type.
    functions: Vec<(String, Vec<Ty>, Ty)>,
    out: String,
}

impl Gen {
    fn ty(&mut self) -> Ty {
        [Ty::Int, Ty::Double, Ty::Bool, Ty::Text, Ty::Pair][self.rng.below(5) as usize]
    }

    /// The type of a result, which is one number, a flag or a text.
    fn result(&mut self) -> Ty {
        Some(self.ty())
            .filter(|ty| *ty != Ty::Pair)
            .unwrap_or(Ty::Double)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one table of every form of each type"
    )]
    fn expr(&mut self, ty: Ty, depth: u32) -> String {
        let leaf = depth == 0 || self.rng.below(3) == 0;
        let vars: Vec<String> = self
            .vars
            .iter()
            .filter(|(_, t)| *t == ty)
            .map(|(n, _)| n.clone())
            .collect();
        if leaf {
            if !vars.is_empty() && self.rng.below(2) == 0 {
                return vars[self.rng.below(vars.len() as u64) as usize].clone();
            }
            return match ty {
                Ty::Int => self.rng.below(40).to_string(),
                Ty::Double => format!("{}.5", self.rng.below(9)),
                Ty::Bool => self.rng.pick(&["true", "false"]).to_owned(),
                Ty::Text => self
                    .rng
                    .pick(&["\"\"", "\"ab\"", "'\u{e9}x'", "\"\"\"b\n\"\"\""])
                    .to_owned(),
                Ty::Pair => format!("Vec2({}, {}.5)", self.rng.below(9), self.rng.below(9)),
            };
        }
        let d = depth - 1;
        match (ty, self.rng.below(6)) {
            (Ty::Int, 0) if self.rng.below(2) == 0 => {
                let text = self.expr(Ty::Text, d);
                if self.rng.below(2) == 0 {
                    return format!("int({text}.length())");
                }
                let (what, from) = (self.expr(Ty::Text, d), self.expr(Ty::Int, d));
                format!("{text}.findFirst({what}, uint({from}))")
            }
            (Ty::Int, 0) => format!("int({})", self.expr(Ty::Double, d)),
            (Ty::Double, 0) if self.rng.below(2) == 0 => {
                let part = self.rng.pick(&["x", "y"]);
                format!("{}.{part}", self.expr(Ty::Pair, d))
            }
            (Ty::Double, 0) => format!("double({})", self.expr(Ty::Int, d)),
            (Ty::Bool, 0) => {
                let op = self.rng.pick(&["<", "<=", "==", "!=", ">", ">="]);
                let t = if matches!(op, "==" | "!=") {
                    self.ty()
                } else {
                    [Ty::Int, Ty::Double, Ty::Text][self.rng.below(3) as usize]
                };
                format!("({} {op} {})", self.expr(t, d), self.expr(t, d))
            }
            (Ty::Pair, 0) => {
                let by = [Ty::Int, Ty::Double][self.rng.below(2) as usize];
                let op = self.rng.pick(&["*", "/"]);
                format!("({} {op} {})", self.expr(ty, d), self.expr(by, d))
            }
            (Ty::Text, 0) => {
                let (int, double) = (self.expr(Ty::Int, d), self.expr(Ty::Double, d));
                if self.rng.below(2) == 0 {
                    return format!("formatInt({int}, '', uint({int}))");
                }
                format!("formatFloat({double}, 'e0', 9, uint({int}))")
            }
            (_, 1) => {
                let c = self.expr(Ty::Bool, d);
                format!("({c} ? {} : {})", self.expr(ty, d), self.expr(ty, d))
            }
            (_, 2) => {
                let callable: Vec<usize> = (0..self.functions.len())
                    .filter(|&i| self.functions[i].2 == ty)
                    .collect();
                if callable.is_empty() {
                    return self.expr(ty, 0);
                }
                let (name, params, _) = self.functions
                    [callable[self.rng.below(callable.len() as u64) as usize]]
                    .clone();
                let args: Vec<String> = params.iter().map(|&p| self.expr(p, d)).collect();
                format!("{name}({})", args.join(", "))
            }
            (Ty::Int, 3) => format!("(~{})", self.expr(Ty::Int, d)),
            (Ty::Double | Ty::Pair, 3) => format!("(-{})", self.expr(ty, d)),
            (Ty::Bool, 3) => format!("(!{})", self.expr(Ty::Bool, d)),
            (Ty::Int, _) => {
                let op = self.rng.pick(&[
                    "+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", ">>>", "**",
                ]);
                format!("({} {op} {})", self.expr(ty, d), self.expr(ty, d))
            }
            (Ty::Double, _) => {
                let op = self.rng.pick(&["+", "-", "*", "/", "%"]);
                format!("({} {op} {})", self.expr(ty, d), self.expr(ty, d))
            }
            (Ty::Pair, 4) => {
                format!(
                    "Vec2({}, {})",
                    self.expr(Ty::Double, d),
                    self.expr(Ty::Int, d)
                )
            }
            (Ty::Pair, _) => {
                let op = self.rng.pick(&["+", "-"]);
                format!("({} {op} {})", self.expr(ty, d), self.expr(ty, d))
            }
            (Ty::Text, 3) => {
                let (text, from) = (self.expr(Ty::Text, d), self.expr(Ty::Int, d));
                format!("{text}.substr(uint({from}), {})", self.expr(Ty::Int, d))
            }
            (Ty::Text, _) => format!("({} + {})", self.expr(ty, d), self.expr(ty, d)),
            (Ty::Bool, _) => {
                let op = self.rng.pick(&["&&", "||", "^^", "==", "!="]);
                format!("({} {op} {})", self.expr(ty, d), self.expr(ty, d))
            }
        }
    }

    fn line(&mut self, indent: usize, text: &str) {
        self.out.push_str(&"    ".repeat(indent));
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn statements(&mut self, indent: usize, count: u64, in_loop: bool, ret: Ty) {
        let scope = self.vars.len();
        for _ in 0..count {
            match self.rng.below(9) {
                0 | 1 => {
                    let ty = self.ty();
                    let name = format!("v{}", self.vars.len());
                    let init = self.expr(ty, 3);
                    self.line(indent, &format!("{} {name} = {init};", ty.name()));
                    self.vars.push((name, ty));
                }
                2 if !self.vars.is_empty() => {
                    let (name, ty) =
                        self.vars[self.rng.below(self.vars.len() as u64) as usize].clone();
                    let op = match ty {
                        Ty::Bool => "=",
                        Ty::Text => self.rng.pick(&["=", "+="]),
                        Ty::Pair => self.rng.pick(&["=", "+=", "-="]),
                        _ => self.rng.pick(&["=", "+=", "-=", "*="]),
                    };
                    let value = self.expr(ty, 3);
                    self.line(indent, &format!("{name} {op} {value};"));
                }
                3 if indent < 4 => {
                    let c = self.expr(Ty::Bool, 2);
                    self.line(indent, &format!("if ({c}) {{"));
                    let n = self.rng.below(3) + 1;
                    self.statements(indent + 1, n, in_loop, ret);
                    self.line(indent, "} else {");
                    self.statements(indent + 1, 1, in_loop, ret);
                    self.line(indent, "}");
                }
                4 if indent < 4 => {
                    let bound = self.rng.below(6);
                    let i = format!("i{}", self.vars.len());
                    self.line(
                        indent,
                        &format!("for (int {i} = 0; {i} < {bound}; {i}++) {{"),
                    );
                    let outer = self.vars.len();
                    self.vars.push((i, Ty::Int));
                    let n = self.rng.below(3) + 1;
                    self.statements(indent + 1, n, true, ret);
                    self.vars.truncate(outer);
                    self.line(indent, "}");
                }
                5 if indent < 4 => {
                    let c = self.expr(Ty::Bool, 2);
                    self.line(indent, &format!("while ({c}) {{"));
                    self.statements(indent + 1, 2, true, ret);
                    self.line(indent, "}");
                }
                6 if in_loop => {
                    let word = self.rng.pick(&["break;", "continue;"]);
                    self.line(indent, word);
                }
                7 => {
                    let value = self.expr(ret, 3);
                    self.line(indent, &format!("return {value};"));
                }
                _ => {
                    let value = self.expr(Ty::Int, 2);
                    self.line(indent, &format!("{value};"));
                }
            }
        }
        self.vars.truncate(scope);
    }

    fn program(seed: u64) -> String {
        let mut g = Gen {
            rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            vars: Vec::new(),
            functions: Vec::new(),
            out: String::new(),
        };
        for f in 0..=g.rng.below(4) {
            let ret = g.result();
            let params: Vec<Ty> = (0..g.rng.below(3)).map(|_| g.ty()).collect();
            let name = format!("f{f}");
            let list: Vec<String> = params
                .iter()
                .enumerate()
                .map(|(i, t)| format!("{} p{i}", t.name()))
                .collect();
            let header = format!("{} {name}({}) {{", ret.name(), list.join(", "));
            g.line(0, &header);
            g.vars = params
                .iter()
                .enumerate()
                .map(|(i, &t)| (format!("p{i}"), t))
                .collect();
            g.functions.push((name, params, ret));
            let n = g.rng.below(6) + 1;
            g.statements(1, n, false, ret);
            let value = g.expr(ret, 2);
            g.line(1, &format!("return {value};"));
            g.out.push_str("}\n\n");
        }
        g.out
    }
}

const SMALL: Limits = Limits {
    steps: 5_000,
    memory: 1 << 14,
    depth: 32,
    heap: 1 << 12,
    text: 1 << 9,
};

/// The refusals of the VM a run may meet: the budgets, a division, and the texts.
const REFUSALS: [&str; 7] = [
    "ATL-SCR-0001",
    "ATL-SCR-0002",
    "ATL-SCR-0003",
    "ATL-SCR-0007",
    "ATL-SCR-0008",
    "ATL-SCR-0013",
    "ATL-SCR-0014",
];

/// Calls every function with zero arguments; only the VM's own refusals may come back, and each
/// is added to `met`.
fn run_all(program: &Program, met: &mut BTreeSet<String>) {
    let Ok(mut machine) = Machine::new(program, SMALL) else {
        return;
    };
    let names: Vec<String> = program.function_names().map(str::to_owned).collect();
    for name in names {
        let Some((params, _)) = program.signature(&name) else {
            continue;
        };
        let args: Vec<Value> = params.iter().map(|&t| Value::zero(t)).collect();
        if let Err(error) = machine.call(&name, &args, SMALL) {
            let code = error.code().to_string();
            assert!(REFUSALS.contains(&code.as_str()), "{name}: {error}");
            met.insert(code);
        }
    }
}

#[test]
fn random_programs_and_damaged_bytecode_never_panic() {
    let mut clean = 0;
    let mut programs = Vec::new();
    let mut met = BTreeSet::new();
    for seed in 0..400 {
        let mut text = Gen::program(seed);
        // One program in four is damaged as text, so the analyser meets broken input too.
        if seed % 4 == 3 {
            let bytes = atlas_core::fuzz::mutate(text.as_bytes(), seed);
            text = String::from_utf8_lossy(&bytes).into_owned();
        }
        let compiled = atlas_script_as::compile("random.as", &text);
        if !compiled.diagnostics.is_empty() {
            continue;
        }
        clean += 1;
        let program = compiled
            .into_program()
            .unwrap_or_else(|e| panic!("the verifier refused generated code: {e}\n{text}"));
        // The damage may leave nothing of a text.
        let empty = program.function_names().count() == 0;
        assert!(!empty || seed % 4 == 3, "{text}");
        run_all(&program, &mut met);
        if programs.len() < 8 {
            programs.push(program);
        }
    }
    assert!(
        clean > 200,
        "most generated programs are well typed: {clean}"
    );
    let mut readable = 0;
    for program in &programs {
        let bytes = program.to_bytes();
        for damaged in atlas_core::fuzz::mutations(&bytes, 300) {
            match Program::from_bytes(&damaged) {
                Ok(p) => {
                    readable += 1;
                    run_all(&p, &mut met);
                }
                Err(error) => {
                    let code = error.code().to_string();
                    assert!(code.starts_with("ATL-SCR-007"), "{error}");
                }
            }
        }
    }
    assert!(
        readable > 0,
        "some damage leaves a valid program, which then runs"
    );
    for code in ["ATL-SCR-0007", "ATL-SCR-0008", "ATL-SCR-0014"] {
        assert!(met.contains(code), "the limits of texts are met: {met:?}");
    }
    // The types the generator uses are the ones the VM reports.
    assert_eq!(Value::zero(Type::I32), Value::I32(0));
}
