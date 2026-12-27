//! The suite every script language passes (SHC-1), through the C interface: its scripts are
//! functions of a module made here, so it needs no compiler and no library file.

use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, PoisonError};

use atlas_script::conformance::{run_cases, Conformance, Gap, Refusal, Source, CASES, SOURCES};
use atlas_script_native::LeafType::{F64, I32};

use crate::support::{component, description, give, load, parallel, real, script, whole, HERE};

const DRIFT: [crate::support::Leaf; 2] = [("x", F64, false), ("y", F64, false)];
const PLACE: [crate::support::Leaf; 3] = [("x", F64, true), ("y", F64, true), ("count", I32, true)];

script!(drift, |row| {
    row.set(2, row.get::<f64>(2) + row.get::<f64>(0) * row.dt());
    row.set(3, row.get::<f64>(3) + row.get::<f64>(1) * row.dt());
    row.set(4, row.get::<i32>(4) + 1);
    Ok(())
});

script!(wave, |row| {
    let x = row.get::<f64>(2) + row.get::<f64>(0) * row.dt();
    let sine = row.call("math.sin", "f64>f64", &[real(x)]);
    let sine = f64::from_bits(sine.map_err(|_| (String::new(), 0))?.bits);
    row.set(2, x);
    row.set(3, sine * row.get::<f64>(1));
    row.set(4, row.get::<i32>(4) + 1);
    Ok(())
});

// A library cannot be stopped, so this one does not loop: the case is a gap.
script!(endless, |row| {
    row.set(4, row.get::<i32>(4) + 1);
    Ok(())
});

script!(divides, |row| {
    row.set(0, 7.0_f64);
    let by = row.get::<i32>(2);
    if by == 0 {
        return Err(("10 is divided by zero".to_owned(), 7));
    }
    row.set(2, 10 / by);
    Ok(())
});

/// What a module keeps for itself; the library that is opened again begins again.
static CALLS: AtomicI32 = AtomicI32::new(0);
static SEEN: Mutex<String> = Mutex::new(String::new());

script!(counter, |row| {
    row.set(2, CALLS.fetch_add(1, Ordering::Relaxed) + 1);
    Ok(())
});
script!(counter_next, |row| {
    row.set(2, (CALLS.fetch_add(1, Ordering::Relaxed) + 1) * 100);
    Ok(())
});

script!(words, |row| {
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    let count = whole(i64::from(row.get::<i32>(2)));
    let answer = row.call("text.of_int", "i64>text", &[count]);
    let answer = answer.map_err(|_| (String::new(), 0))?;
    // The text is of the engine and good until the next call.
    let text = std::ptr::with_exposed_provenance(answer.bits as usize);
    #[expect(unsafe_code, reason = "a text of the engine is a pointer")]
    // SAFETY: a text of `length` bytes that stays until the next call.
    let digits = unsafe { std::slice::from_raw_parts(text, answer.length as usize) };
    seen.push_str(std::str::from_utf8(digits).unwrap());
    seen.push(';');
    let mut count = seen.len() as i32 * 100 + seen.find(';').unwrap() as i32 * 10;
    if &seen[2..3] == "0" && seen.as_str() > "z" {
        count += 1;
    }
    row.set(2, count);
    Ok(())
});

/// Opens the library of each script of the suite, as if from its file.
fn open_all() {
    let place = || component("Place", true, &PLACE);
    let both = || vec![component("Drift", false, &DRIFT), place()];
    let scripts = [
        ("drift", script("drift.native", both(), drift)),
        ("wave", parallel(script("wave.native", both(), wave))),
        ("endless", script("endless.native", both(), endless)),
        (
            "divides",
            script("runtime_error.native", vec![place()], divides),
        ),
        ("counter", script("counter.native", vec![place()], counter)),
        (
            "counter_next",
            script("counter.native", vec![place()], counter_next),
        ),
        ("words", script("words.native", vec![place()], words)),
    ];
    for (library, script) in scripts {
        give(library, load(description(vec![script]), 0).unwrap());
    }
}

macro_rules! sheet {
    ($stem:literal, $library:literal, $script:literal) => {
        Source {
            name: concat!($stem, ".native"),
            text: concat!(
                "//! atlas module_sheet 1\n{\n  library: \"",
                $library,
                "\",\n  abi: 1,\n",
                $script,
                "}\n"
            ),
        }
    };
}

macro_rules! place {
    () => {
        "{ name: \"Place\", write: true, leaves: [
        { path: \"x\", of: \"f64\", write: true },
        { path: \"y\", of: \"f64\", write: true },
        { path: \"count\", of: \"i32\", write: true },
      ] },\n"
    };
}

macro_rules! both {
    ($drift:literal) => {
        concat!(
            "{ name: \"Drift\", write: false, leaves: [
        { path: \"x\", of: \"f64\", write: ",
            $drift,
            " },
        { path: \"y\", of: \"f64\", write: false },
      ] },\n      ",
            place!()
        )
    };
}

/// The descriptions, as the build writes them.
fn sources() -> Vec<Source> {
    macro_rules! of {
        ($stem:literal, $library:literal, $file:literal, $parallel:literal, $components:expr) => {
            Source {
                name: concat!($stem, ".native"),
                text: concat!(
                    "//! atlas module_sheet 1\n{\n  library: \"",
                    $library,
                    "\",\n  abi: 1,\n  scripts: [\n    { file: \"",
                    $file,
                    "\", parallel: ",
                    $parallel,
                    ", tick: true, tick_paused: false, components: [\n      // fails here\n      ",
                    $components,
                    "    ] },\n  ],\n}\n"
                ),
            }
        };
    }
    let mut sources = SOURCES.to_vec();
    sources.extend([
        of!("drift", "drift", "drift.native", "false", both!("false")),
        of!("wave", "wave", "wave.native", "true", both!("false")),
        of!(
            "endless",
            "endless",
            "endless.native",
            "false",
            both!("false")
        ),
        of!(
            "read_only",
            "drift",
            "read_only.native",
            "false",
            both!("true")
        ),
        of!(
            "runtime_error",
            "divides",
            "runtime_error.native",
            "false",
            place!()
        ),
        of!("counter", "counter", "counter.native", "false", place!()),
        of!(
            "counter_next",
            "counter_next",
            "counter.native",
            "false",
            place!()
        ),
        of!("words", "words", "words.native", "false", place!()),
        sheet!(
            "counter_broken",
            "counter",
            "  scripts = [], // fails here\n"
        ),
    ]);
    sources
}

fn code(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::Syntax => "ATL-FORMAT-0001",
        Refusal::ReadOnly => "ATL-CAPI-0005",
        Refusal::Division => "ATL-CAPI-0010",
        Refusal::Budget => "none",
    }
}

const GAPS: [Gap; 2] = [
    Gap {
        language: "native",
        case: "the_step_budget_stops_a_loop",
        limitation: "L-script-native-01",
        because: "expected one failure, of Entity { index: 0, generation: 0 }: []",
    },
    Gap {
        language: "native",
        case: "reload_keeps_a_field",
        limitation: "L-script-native-02",
        because: "after the reload the count is 100, not 400",
    },
];

#[test]
fn the_host_suite_passes_through_the_c_interface() {
    // A library that is opened begins with its first values; a case opens a script by loading it.
    fn fresh(
        file: &str,
        text: &str,
        bindings: &atlas_script::Bindings,
        budgets: &atlas_script::Budgets,
    ) -> atlas_core::Result<Box<dyn atlas_script::ScriptHost>> {
        let host = (HERE.load)(file, text, bindings, budgets)?;
        CALLS.store(0, Ordering::Relaxed);
        "\u{e9}".clone_into(&mut SEEN.lock().unwrap_or_else(PoisonError::into_inner));
        Ok(host)
    }
    static FRESH: atlas_script::Language = atlas_script::Language {
        load: fresh,
        ..HERE
    };
    open_all();
    let host = Conformance {
        language: &FRESH,
        code,
    };
    let report = run_cases(&host, &sources(), &GAPS);
    assert_eq!(report.failures, Vec::<String>::new());
    assert_eq!(report.gaps.len(), GAPS.len());
    assert_eq!(report.passed.len(), CASES.len() - GAPS.len());
}
