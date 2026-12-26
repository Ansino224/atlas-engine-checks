//! The bodies as the passes read and write them, in the kinds of memory that are compared.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::lanes::{Num, Wide, V};

/// Eight numbers of a body: a velocity, a weight or a shift.
pub trait Record<S>: Sized {
    fn new(numbers: [S; 8]) -> Self;
    fn get(&self) -> [S; 8];
    fn set(&self, numbers: [S; 8]);
}

/// The memory of one thread.
pub struct Plain<S>(pub Cell<[S; 8]>);

impl<S: Copy> Record<S> for Plain<S> {
    fn new(numbers: [S; 8]) -> Self {
        Self(Cell::new(numbers))
    }
    #[inline(always)]
    fn get(&self) -> [S; 8] {
        self.0.get()
    }
    #[inline(always)]
    fn set(&self, numbers: [S; 8]) {
        self.0.set(numbers);
    }
}

/// Memory that threads may share without `unsafe`: a word for each number, as today.
pub struct Words<A>(pub [A; 8]);

macro_rules! words {
    ($real:ty, $cell:ty) => {
        impl Record<$real> for Words<$cell> {
            fn new(numbers: [$real; 8]) -> Self {
                Self(numbers.map(|x| <$cell>::new(x.to_bits())))
            }
            #[inline(always)]
            fn get(&self) -> [$real; 8] {
                std::array::from_fn(|i| <$real>::from_bits(self.0[i].load(Ordering::Relaxed)))
            }
            #[inline(always)]
            fn set(&self, numbers: [$real; 8]) {
                for (cell, x) in self.0.iter().zip(numbers) {
                    cell.store(x.to_bits(), Ordering::Relaxed);
                }
            }
        }
    };
}
words!(f32, AtomicU32);
words!(f64, AtomicU64);

/// The same with two `f32` in a word.
pub struct Pairs(pub [AtomicU64; 4]);

impl Pairs {
    #[inline(always)]
    pub fn word(numbers: &[f32; 8], i: usize) -> u64 {
        u64::from(numbers[2 * i].to_bits()) | (u64::from(numbers[2 * i + 1].to_bits()) << 32)
    }
}

impl Record<f32> for Pairs {
    fn new(numbers: [f32; 8]) -> Self {
        Self(std::array::from_fn(|i| {
            AtomicU64::new(Self::word(&numbers, i))
        }))
    }
    #[inline(always)]
    fn get(&self) -> [f32; 8] {
        let words: [u64; 4] = std::array::from_fn(|i| self.0[i].load(Ordering::Relaxed));
        std::array::from_fn(|i| f32::from_bits((words[i / 2] >> (32 * (i % 2))) as u32))
    }
    #[inline(always)]
    fn set(&self, numbers: [f32; 8]) {
        for (i, cell) in self.0.iter().enumerate() {
            cell.store(Self::word(&numbers, i), Ordering::Relaxed);
        }
    }
}

/// The bodies of a step. Number 0 is the ground, which nothing moves.
pub struct Movers<R> {
    pub velocity: Vec<R>,
    pub weight: Vec<R>,
    pub shift: Vec<R>,
}

/// One body of each of `L` contacts.
#[derive(Clone, Copy)]
pub struct Body<S, const L: usize> {
    pub linear: V<S, L>,
    pub angular: V<S, L>,
    pub light: Wide<S, L>,
    /// The inverse inertia: xx, xy, xz, yy, yz, zz.
    pub turns: [Wide<S, L>; 6],
}

#[inline(always)]
pub fn gather<S: Num, R: Record<S>, const L: usize>(
    records: &[R],
    bodies: &[u32; L],
) -> [Wide<S, L>; 8] {
    let numbers: [[S; 8]; L] = std::array::from_fn(|lane| records[bodies[lane] as usize].get());
    std::array::from_fn(|i| Wide(std::array::from_fn(|lane| numbers[lane][i])))
}

impl<S: Num, const L: usize> Body<S, L> {
    #[inline(always)]
    pub fn read<R: Record<S>>(movers: &Movers<R>, bodies: &[u32; L]) -> Self {
        let [x, y, z, u, v, w, ..] = gather(&movers.velocity, bodies);
        let [light, turns @ .., _] = gather(&movers.weight, bodies);
        Self {
            linear: V([x, y, z]),
            angular: V([u, v, w]),
            light,
            turns,
        }
    }

    #[inline(always)]
    pub fn write<R: Record<S>>(&self, movers: &Movers<R>, bodies: &[u32; L]) {
        let ([x, y, z], [u, v, w]) = (self.linear.0, self.angular.0);
        let none = S::default();
        for (lane, &body) in bodies.iter().enumerate() {
            if self.light.0[lane] > none {
                let numbers = [x, y, z, u, v, w].map(|wide| wide.0[lane]);
                let [x, y, z, u, v, w] = numbers;
                movers.velocity[body as usize].set([x, y, z, u, v, w, none, none]);
            }
        }
    }

    #[inline(always)]
    pub fn turned(&self, V([x, y, z]): V<S, L>) -> V<S, L> {
        let [xx, xy, xz, yy, yz, zz] = self.turns;
        V([
            xx * x + xy * y + xz * z,
            xy * x + yy * y + yz * z,
            xz * x + yz * y + zz * z,
        ])
    }

    #[inline(always)]
    pub fn spin(&mut self, impulse: V<S, L>) {
        self.angular = self.angular + self.turned(impulse);
    }

    #[inline(always)]
    pub fn push(&mut self, arm: V<S, L>, impulse: V<S, L>) {
        self.linear = self.linear + impulse.by(self.light);
        self.spin(arm.cross(impulse));
    }

    #[inline(always)]
    pub fn at(&self, arm: V<S, L>) -> V<S, L> {
        self.linear + self.angular.cross(arm)
    }
}

/// How far a body has gone in the step.
#[derive(Clone, Copy)]
pub struct Gone<S, const L: usize>(pub [Wide<S, L>; 8]);

impl<S: Num, const L: usize> Gone<S, L> {
    /// How far a point at `arm` has: without a sum that is as large as the arm, which would take
    /// the last digits.
    #[inline(always)]
    pub fn at(&self, arm: V<S, L>) -> V<S, L> {
        let [x, y, z, u, v, w, real, _] = self.0;
        let axis = V([u, v, w]);
        let half = axis.cross(arm);
        let twice = half + half;
        V([x, y, z]) + twice.by(real) + axis.cross(twice)
    }
}
