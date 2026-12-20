use crate::link_map::{by_crate, table, Row, NO_SYMBOL, OTHER, RUNTIME};

/// A linker map cut down to a few symbols of every kind a Rust program has: a cleanup
/// block, a generic function of the standard library, a folded function (two names at one
/// address), the C runtime, constants without a crate, unwind tables and symbols out of order.
const MAP: &str = " game

 Timestamp is 00000000 (Repro mode)

 Preferred load address is 0000000140000000

 Start         Length     Name                   Class
 0001:00000000 00000100H .text                   CODE
 0001:00000100 00000020H .text$mn                CODE
 0002:00000000 00000040H .rdata                  DATA
 0002:00000040 00000030H .xdata                  DATA
 0003:00000000 00000018H .pdata                  DATA
 0004:00000000 00001000H .bss                    DATA

  Address         Publics by Value              Rva+Base               Lib:Object

 0000:00000000       __AbsoluteZero             0000000000000000     <absolute>
 0001:00000000       _RNvMs_NtCs1gpFIJi0inl_4naga5frontNtB4_6Parser5parse 0000000140001000     game.o
 0001:00000040       _RNvNtNtCs1gpFIJi0inl_4naga4back4hlsl5write 0000000140001040     game.o
 0001:00000100       memcpy                     0000000140002000     libvcruntime:memcpy.obj
 0002:00000000       anon.abc.1                 0000000140003000     game.o
 0002:00000040       $cppxdata$_RNvNtCs1gpFIJi0inl_9atlas_ecs5world3run 0000000140003040     game.o

 entry point at         0001:00000100

 Static symbols

 0001:00000090       ?dtor$3@?0?_RNvNtCs1gpFIJi0inl_9atlas_ecs5world3run@4HA 0000000140001090     game.o
 0001:00000060       _RNvNtCs1gpFIJi0inl_9atlas_ecs5world3run 0000000140001060     game.o
 0001:00000060       _RNvNtCs1gpFIJi0inl_10atlas_core3err3run 0000000140001060     game.o
 0001:000000a0       _RINvNtCsdNeshbBNhfz_4core3ptr13drop_in_placeNtNtCs1gpFIJi0inl_9atlas_ecs5world5WorldEB4_ 00000001400010a0     game.o
 0001:000000c0       _RNvNtCsdNeshbBNhfz_4core9panicking5panic 00000001400010c0     game.o
";

fn row(name: &str, code: u64, data: u64) -> Row {
    Row {
        name: name.to_owned(),
        code,
        data,
    }
}

#[test]
fn map_file_sizes_are_summed_per_crate() {
    assert_eq!(
        by_crate(MAP),
        vec![
            // 0x60..0xc0 of the code and its unwind information.
            row("atlas_ecs", 0x60, 0x30),
            row("naga", 0x60, 0),
            row(OTHER, 0, 0x40),
            row("core", 0x40, 0),
            row(RUNTIME, 0x20, 0),
            // The table of functions has no symbol; `.bss` takes nothing in the file.
            row(NO_SYMBOL, 0, 0x18),
        ]
    );
}

#[test]
fn unknown_symbols_go_to_an_other_row() {
    let map = MAP.replace("_RNvMs_NtCs1gpFIJi0inl_4naga5frontNtB4_6Parser5parse", "?");
    let rows = by_crate(&map);
    assert!(rows.contains(&row(OTHER, 0x40, 0x40)), "{rows:?}");
    // A length longer than what follows it, and no name at all, are no crate and no panic.
    for name in ["_RNvCs1_99naga", "_RNvC", "_RNvCs", "_R", "$"] {
        let map = MAP.replace("_RNvMs_NtCs1gpFIJi0inl_4naga5frontNtB4_6Parser5parse", name);
        assert_eq!(by_crate(&map), rows, "{name}");
    }
    assert_eq!(by_crate(""), vec![]);
    assert_eq!(by_crate("0001: 0002"), vec![]);
}

#[test]
fn release_size_by_crate_prints_a_sorted_table() {
    let rows = [row("b", 3_000, 500), row("a", 1_000, 0), row("c", 10, 2)];
    assert_eq!(
        table(&rows, 2),
        vec![
            "| Crate | Code | Data | Total |",
            "|---|---|---|---|",
            "| `b` | 3000 | 500 | 3500 |",
            "| `a` | 1000 | 0 | 1000 |",
            "| 1 more | 10 | 2 | 12 |",
            "| all | 4010 | 502 | 4512 |",
        ]
    );
}

/// Every byte of the sections of the file is in one row, whatever the symbols are: cut at any
/// line, the map still sums to the sections it names.
#[test]
fn the_rows_sum_to_the_sections() {
    let lines: Vec<&str> = MAP.lines().collect();
    for skip in 14..lines.len() {
        let mut kept = lines.clone();
        kept.remove(skip);
        let total: u64 = by_crate(&kept.join("\n")).iter().map(Row::total).sum();
        assert_eq!(
            total,
            0x100 + 0x20 + 0x40 + 0x30 + 0x18,
            "without line {skip}"
        );
    }
}
