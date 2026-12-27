//! What one play of a sound asset draws (AU-P5a): its clips, gain, pitch and delay, from the
//! run's seed, the asset's name and how often it was played. Nothing else goes in, so a replay,
//! another thread count, another output device and a run that loaded a save choose the same.

use atlas_math::{fnv1a64, CounterRng};

use crate::{PickMode, SoundAsset, MAX_PITCH};

/// Draws of one play are numbered from its number shifted by this.
const DRAW_BITS: u32 = 8; // fixed: 256 draws a play: 4 and one per clip of a new shuffle order
/// The draw that chooses the clip.
const PICK: u64 = 0; // fixed: the number of a draw is part of the sequence a seed gives
/// The draw of the volume.
const VOLUME: u64 = 1; // fixed: as PICK
/// The draw of the pitch.
const PITCH: u64 = 2; // fixed: as PICK
/// The draw of the delay.
const DELAY: u64 = 3; // fixed: as PICK
/// The first draw of a new shuffle order.
const ORDER: u64 = 4; // fixed: as PICK

/// What a run remembers of an asset between its plays; a save keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PickState {
    /// Plays so far.
    pub plays: u64,
    /// The clip of the last play.
    pub last: Option<u32>,
    /// Mode `shuffle`: the clips still to play, the next one last.
    pub order: Vec<u32>,
}

/// A clip that a play starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    /// Its place in the asset's list.
    pub clip: u32,
    /// Gain: the clip's times the play's.
    pub gain: f32,
    /// Speed: the clip's times the play's, at most `MAX_PITCH`.
    pub pitch: f32,
    /// How long after the play it starts, in milliseconds: the clip's and the play's.
    pub delay_ms: f32,
}

/// The draws of one play.
struct Draws {
    rng: CounterRng,
    stream: u64,
    first: u64,
}

impl Draws {
    fn unit(&self, draw: u64) -> f32 {
        self.rng.f32(self.stream, self.first + draw)
    }

    /// A number below `n`.
    fn below(&self, draw: u64, n: usize) -> usize {
        let bits = u64::from(self.rng.u32(self.stream, self.first + draw));
        ((bits * n as u64) >> 32) as usize
    }
}

/// The next clip of a shuffle of `n` clips, drawing a new order when the last one is used up
/// (or names clips the asset does not have: an asset that changed since the save).
fn shuffled(n: usize, state: &mut PickState, draws: &Draws) -> u32 {
    if state.order.iter().any(|&c| c as usize >= n) {
        state.order.clear();
    }
    if state.order.is_empty() {
        state.order = (0..n as u32).collect();
        for i in (1..n).rev() {
            state.order.swap(i, draws.below(ORDER + i as u64, i + 1));
        }
        // The last clip of the order before is not the first of this one.
        if n > 1 && state.order.last().copied() == state.last {
            state.order.swap(0, n - 1);
        }
    }
    state.order.pop().unwrap_or(0)
}

/// A clip by weight, without `state.last` when the asset avoids it and another has a weight.
fn weighted(asset: &SoundAsset, state: &PickState, draws: &Draws) -> u32 {
    let total_without = |skip: Option<u32>| -> f64 {
        asset
            .clips
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i as u32) != skip)
            .map(|(_, c)| f64::from(c.weight))
            .sum()
    };
    let mut skip = state.last.filter(|_| asset.avoid_repeat);
    let mut total = total_without(skip);
    if total <= 0.0 {
        skip = None;
        total = total_without(None);
    }
    let mut left = f64::from(draws.unit(PICK)) * total;
    let mut chosen = 0;
    for (i, clip) in asset.clips.iter().enumerate() {
        if clip.weight <= 0.0 || Some(i as u32) == skip {
            continue;
        }
        chosen = i as u32;
        if left < f64::from(clip.weight) {
            break;
        }
        left -= f64::from(clip.weight);
    }
    chosen
}

/// What the next play of `asset`, named `path`, starts in a run of `seed`: its layers (one but
/// for mode `layer`), and `state` moved past it.
#[must_use]
pub fn choose(asset: &SoundAsset, path: &str, seed: u64, state: &mut PickState) -> Vec<Layer> {
    let n = asset.clips.len();
    let draws = Draws {
        rng: CounterRng::new(seed),
        stream: fnv1a64(path.as_bytes()),
        first: state.plays << DRAW_BITS,
    };
    let chosen = match asset.mode {
        PickMode::Random => weighted(asset, state, &draws),
        PickMode::Shuffle => shuffled(n, state, &draws),
        PickMode::Sequence => state
            .last
            .map_or(0, |last| last.wrapping_add(1) % (n.max(1) as u32)),
        PickMode::Layer => 0,
    };
    state.plays += 1;
    state.last = Some(chosen);
    let volume = asset.volume.at(draws.unit(VOLUME));
    let pitch = asset.pitch.at(draws.unit(PITCH));
    let delay = asset.delay_ms.at(draws.unit(DELAY));
    asset
        .clips
        .iter()
        .zip(0_u32..)
        .filter(|(_, i)| asset.mode == PickMode::Layer || *i == chosen)
        .map(|(clip, i)| Layer {
            clip: i,
            gain: clip.gain * volume,
            pitch: (clip.pitch * pitch).min(MAX_PITCH),
            delay_ms: clip.delay_ms + delay,
        })
        .collect()
}
