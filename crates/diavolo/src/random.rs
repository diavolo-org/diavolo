//! Where a dialogue's random numbers come from: a sequence that a seed decides, so that the same
//! seed plays the same dialogue again.

use std::cell::Cell;
use std::rc::Rc;

/// The random numbers of one dialogue, which its `Math.random()` gives. A clone goes on with the
/// same sequence: every file of the dialogue takes its numbers from one.
///
/// It is SplitMix64: small, and good enough for dice and picks. It is no source of secrets.
#[derive(Debug, Clone)]
pub(crate) struct Random {
    seed: u64,
    state: Rc<Cell<u64>>,
}

impl Random {
    pub(crate) fn new(seed: u64) -> Self {
        Self {
            seed,
            state: Rc::new(Cell::new(seed)),
        }
    }

    /// The sequence that started from `seed`, where its [`Random::state`] was `state`.
    pub(crate) fn resumed(seed: u64, state: u64) -> Self {
        let random = Self::new(seed);
        random.state.set(state);
        random
    }

    /// How far the sequence is.
    pub(crate) fn state(&self) -> u64 {
        self.state.get()
    }

    /// The seed the sequence started from.
    pub(crate) fn seed(&self) -> u64 {
        self.seed
    }

    fn next_u64(&self) -> u64 {
        let state = self.state.get().wrapping_add(0x9E37_79B9_7F4A_7C15);
        self.state.set(state);
        let mixed = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// The next number, from 0 up to but not including 1.
    pub(crate) fn next_f64(&self) -> f64 {
        // The 53 bits an `f64` holds exactly.
        (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers of the reference implementation: a change would play a kept seed differently.
    #[test]
    fn it_is_splitmix64() {
        let random = Random::new(1_234_567);
        let numbers: Vec<u64> = (0..3).map(|_| random.next_u64()).collect();
        assert_eq!(
            numbers,
            [
                6_457_827_717_110_365_317,
                3_203_168_211_198_807_973,
                9_817_491_932_198_370_423,
            ]
        );
        assert_eq!(random.seed(), 1_234_567);
    }

    #[test]
    fn numbers_are_from_0_to_1_and_spread() {
        let random = Random::new(0);
        let numbers: Vec<f64> = (0..10_000).map(|_| random.next_f64()).collect();
        assert!(numbers.iter().all(|n| (0.0..1.0).contains(n)));
        let mean = numbers.iter().sum::<f64>() / 10_000.0;
        assert!((0.48..0.52).contains(&mean), "{mean}");
    }

    #[test]
    fn a_clone_goes_on_with_the_sequence() {
        let random = Random::new(7);
        let clone = random.clone();
        let numbers = [random.next_f64(), clone.next_f64()];
        let again = Random::new(7);
        assert_eq!(numbers, [again.next_f64(), again.next_f64()]);
    }
}
