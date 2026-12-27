//! What a number of a component costs on its way into a dense column and back (target T-280): a
//! batch of 256 rows of a component as large as a transform, whose rows stay in the cache, by
//! range and by list, beside one call for each row. `ns a row` is the time of an item.
//! Run with `cargo bench -p atlas-reflect --bench columns`.
#![expect(clippy::unwrap_used, reason = "a benchmark may unwrap its own setup")]

use atlas_math::{Quat, Vec3};
use atlas_reflect::{
    reflect, ColumnMut, ColumnRef, ComponentRows, Describe, Leaf, RowSet, TypeRegistry,
};
use divan::counter::ItemsCount;
use divan::{black_box, Bencher};

/// Rows of a batch.
const ROWS: usize = 256; // fixed: the batch of the C interface

fn main() {
    divan::main();
}

/// The numbers of the engine's transform.
#[derive(Clone, Debug, Default, PartialEq)]
struct Spot {
    translation: Vec3,
    rotation: Quat,
    scale: Vec3,
}
reflect!(Spot {
    translation: Vec3,
    rotation: Quat,
    scale: Vec3
});

#[derive(Clone, Debug, Default, PartialEq)]
struct Mover {
    speed: f64,
    tag: u32,
}
reflect!(Mover {
    speed: f64,
    tag: u32
});

fn leaf_of<T: Describe + Default>(steps: &[&str]) -> Leaf {
    let mut types = TypeRegistry::new();
    types.register_component::<T>().unwrap();
    types
        .get(T::type_info().name)
        .and_then(|r| r.leaf(steps))
        .unwrap()
}

fn spots() -> Vec<Spot> {
    let spot = |i: usize| Spot {
        translation: Vec3::new(i as _, 1.0, 2.0),
        ..Spot::default()
    };
    (0..ROWS).map(spot).collect()
}

/// Every row, so far apart that no two neighbours of the list are neighbours in the column.
fn scattered() -> Vec<usize> {
    (0..ROWS).map(|i| i * 101 % ROWS).collect()
}

const PATHS: [&str; 3] = ["translation.x", "rotation.w", "scale.z"]; // fixed: near, middle, far

#[divan::bench(args = PATHS)]
fn fill_range(bencher: Bencher<'_, '_>, path: &str) {
    let steps: Vec<&str> = path.split('.').collect();
    let (rows, leaf) = (spots(), leaf_of::<Spot>(&steps));
    let mut out = vec![0.0_f64; ROWS];
    let rows: &dyn ComponentRows = &rows;
    bencher.counter(ItemsCount::new(ROWS)).bench_local(|| {
        let set = RowSet::Range(0..ROWS);
        black_box(rows).fill_leaf(&leaf, &set, ColumnMut::F64(black_box(&mut out)))
    });
}

#[divan::bench]
fn fill_range_of_one_field(bencher: Bencher<'_, '_>) {
    let rows = vec![Mover { speed: 2.0, tag: 1 }; ROWS];
    let leaf = leaf_of::<Mover>(&["speed"]);
    let mut out = vec![0.0_f64; ROWS];
    let rows: &dyn ComponentRows = &rows;
    bencher.counter(ItemsCount::new(ROWS)).bench_local(|| {
        let set = RowSet::Range(0..ROWS);
        black_box(rows).fill_leaf(&leaf, &set, ColumnMut::F64(black_box(&mut out)))
    });
}

#[divan::bench]
fn fill_list(bencher: Bencher<'_, '_>) {
    let (rows, leaf, list) = (spots(), leaf_of::<Spot>(&["translation", "x"]), scattered());
    let mut out = vec![0.0_f64; ROWS];
    let rows: &dyn ComponentRows = &rows;
    bencher.counter(ItemsCount::new(ROWS)).bench_local(|| {
        let set = RowSet::List(&list);
        black_box(rows).fill_leaf(&leaf, &set, ColumnMut::F64(black_box(&mut out)))
    });
}

/// The same numbers, asked for one row at a time.
#[divan::bench]
fn fill_row_by_row(bencher: Bencher<'_, '_>) {
    let (rows, leaf) = (spots(), leaf_of::<Spot>(&["translation", "x"]));
    let mut out = vec![0.0_f64; ROWS];
    let rows: &dyn ComponentRows = &rows;
    bencher.counter(ItemsCount::new(ROWS)).bench_local(|| {
        let rows = black_box(rows);
        for (row, slot) in black_box(&mut out).iter_mut().enumerate() {
            *slot = f64::from_bits(rows.bits(row, leaf.path()).unwrap_or(0));
        }
    });
}

/// Every row gets another number, as a script that moves everything does.
#[divan::bench(args = PATHS)]
fn store_range(bencher: Bencher<'_, '_>, path: &str) {
    let steps: Vec<&str> = path.split('.').collect();
    store(bencher, &leaf_of::<Spot>(&steps), &RowSet::Range(0..ROWS));
}

#[divan::bench]
fn store_list(bencher: Bencher<'_, '_>) {
    let list = scattered();
    let leaf = leaf_of::<Spot>(&["translation", "x"]);
    store(bencher, &leaf, &RowSet::List(&list));
}

fn store(bencher: Bencher<'_, '_>, leaf: &Leaf, set: &RowSet<'_>) {
    let mut rows = spots();
    let values = [vec![3.0_f64; ROWS], vec![4.0_f64; ROWS]];
    let mut turn = 0;
    bencher.counter(ItemsCount::new(ROWS)).bench_local(|| {
        turn ^= 1;
        let rows: &mut dyn ComponentRows = black_box(&mut rows);
        rows.store_leaf(leaf, set, ColumnRef::F64(&values[turn]), &[])
    });
}

/// No row gets another number: only the comparison.
#[divan::bench]
fn store_equal(bencher: Bencher<'_, '_>) {
    let mut rows = spots();
    let leaf = leaf_of::<Spot>(&["scale", "z"]);
    let values = vec![0.0_f64; ROWS];
    bencher.counter(ItemsCount::new(ROWS)).bench_local(|| {
        let rows: &mut dyn ComponentRows = black_box(&mut rows);
        let set = RowSet::Range(0..ROWS);
        rows.store_leaf(&leaf, &set, ColumnRef::F64(&values), &[])
    });
}

/// What the memory allows: the same numbers taken by a loop written for this one field. The way
/// through the registry is to be read beside it, as both feel what else the machine does.
#[divan::bench]
fn floor_of_fill(bencher: Bencher<'_, '_>) {
    let rows = spots();
    let mut out = vec![atlas_math::Real::default(); ROWS];
    bencher.counter(ItemsCount::new(ROWS)).bench_local(|| {
        for (slot, row) in black_box(&mut out).iter_mut().zip(black_box(&rows)) {
            *slot = row.translation.x;
        }
    });
}

/// The same for a store that compares first.
#[divan::bench]
fn floor_of_store(bencher: Bencher<'_, '_>) {
    let mut rows = spots();
    let values = [vec![3.0_f64; ROWS], vec![4.0_f64; ROWS]];
    let mut turn = 0;
    bencher.counter(ItemsCount::new(ROWS)).bench_local(|| {
        turn ^= 1;
        let mut changed = false;
        for (row, value) in black_box(&mut rows).iter_mut().zip(&values[turn]) {
            let value = *value as _;
            if row.translation.x.to_bits() != atlas_math::Real::to_bits(value) {
                row.translation.x = value;
                changed = true;
            }
        }
        changed
    });
}
