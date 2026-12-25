use bevy_ecs::prelude::Resource;
use fixed::types::I48F16;
use rand_pcg::Pcg64Mcg;
use serde::{Deserialize, Serialize};

/// Fixed-point scalar used throughout the deterministic simulation.
/// 48 integer bits and 16 fractional bits avoid floating-point drift across CPUs.
pub type SimFixed = I48F16;

/// Single deterministic RNG resource for all simulation randomness.
#[derive(Debug, Clone, Resource, Serialize, Deserialize)]
pub struct SimRng {
    inner: Pcg64Mcg,
}

impl SimRng {
    pub fn from_seed(seed: u64) -> Self {
        Self {
            inner: Pcg64Mcg::new(u128::from(seed)),
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        use rand::Rng;
        self.inner.next_u64()
    }

    /// Returns a deterministic integer in `0..upper` (or `0` when `upper == 0`).
    pub fn next_bounded_u32(&mut self, upper: u32) -> u32 {
        if upper == 0 {
            return 0;
        }
        (self.next_u64() % u64::from(upper)) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_is_reproducible_from_seed() {
        let mut a = SimRng::from_seed(42);
        let mut b = SimRng::from_seed(42);
        for _ in 0..32 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn fixed_arithmetic_is_exact() {
        let half = SimFixed::from_num(1) / 2;
        let sum = half + half;
        assert_eq!(sum, SimFixed::from_num(1));
    }
}
