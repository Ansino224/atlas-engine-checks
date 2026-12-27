//! Clips resampled to the output rate once, at load (design section 8): the mixer keeps one
//! for its own plays, and the game thread one for the voices it makes for the audio thread
//! (`engine.rs`), so the audio thread never resamples a clip.

use std::sync::{Arc, Weak};

use crate::sinc::{resample, Kernel};
use crate::stream::Source;
use crate::{Clip, Sound};

/// Clips resampled to an output rate once, band-limited (design section 8), kept per original.
pub(crate) struct AtRate {
    /// The kernel of the resampler at load.
    kernel: Kernel,
    /// The original (held weakly, so its address is not reused while the entry lives), whether
    /// its ends join, and the result.
    done: Vec<(Weak<Clip>, bool, Arc<Clip>)>,
    /// Clips resampled since it was made (tests read it).
    pub(crate) count: u64,
}

impl AtRate {
    pub(crate) fn new() -> Self {
        Self {
            kernel: Kernel::load(),
            done: Vec::new(),
            count: 0,
        }
    }

    /// Forgets every resampled clip (the output rate changed).
    pub(crate) fn clear(&mut self) {
        self.done.clear();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.done.len()
    }

    /// `clip` at `rate`: itself, the version resampled before, or a new one. A looping clip with
    /// loop points stays as it is: its voice resamples it, so the joint is the loop's.
    pub(crate) fn get(&mut self, clip: Arc<Clip>, rate: u32, looping: bool) -> Arc<Clip> {
        if clip.rate() == rate || (looping && clip.loop_points().is_some()) {
            return clip;
        }
        let same = |(original, joined, _): &&(Weak<Clip>, bool, Arc<Clip>)| {
            *joined == looping && std::ptr::eq(original.as_ptr(), Arc::as_ptr(&clip))
        };
        if let Some((_, _, done)) = self.done.iter().find(same) {
            return Arc::clone(done);
        }
        self.done
            .retain(|(original, _, _)| original.strong_count() > 0);
        let done = Arc::new(resample(&clip, rate, looping, &self.kernel));
        self.count += 1;
        self.done
            .push((Arc::downgrade(&clip), looping, Arc::clone(&done)));
        done
    }
}

/// Where a voice of `sound` reads: a clip at the output rate (resampled once by `at_rate`) or
/// a stream.
pub(crate) fn source_at(at_rate: &mut AtRate, sound: Sound, rate: u32, looping: bool) -> Source {
    match sound {
        Sound::Clip(clip) => Source::Clip {
            clip: at_rate.get(clip, rate, looping),
            pos: 0,
        },
        Sound::Stream(stream) => Source::Stream(Box::new(stream)),
        Sound::Coded(stream) => Source::Coded(Box::new(stream)),
    }
}
