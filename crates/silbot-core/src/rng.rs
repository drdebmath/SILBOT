//! Deterministic Mulberry32 PRNG, bit-identical to the JS reference runner.

/// Mulberry32 generator matching `headless.mjs`:
/// ```js
/// let a = (seed >>> 0) || 1;
/// a |= 0;
/// a = (a + 0x6d2b79f5) | 0;
/// let t = Math.imul(a ^ (a >>> 15), 1 | a);
/// t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
/// return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
/// ```
#[derive(Clone, Debug)]
pub struct Rng {
    state: u32,
}

impl Rng {
    #[must_use]
    pub const fn new(seed: u32) -> Self {
        Self {
            state: if seed == 0 { 1 } else { seed },
        }
    }

    /// Returns a deterministic uniform float in `[0.0, 1.0)`.
    #[inline]
    pub fn next_f64(&mut self) -> f64 {
        self.state = self.state.wrapping_add(0x6d2b_79f5);
        let a = self.state;
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        let out = t ^ (t >> 14);
        f64::from(out) / 4_294_967_296.0
    }

    /// Selects a channel color index in `0..len` using the exact JS `Math.floor(Math.random() * len)` order.
    #[inline]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn next_index(&mut self, len: usize) -> usize {
        let idx = (self.next_f64() * (len as f64)) as usize;
        if idx < len {
            idx
        } else {
            len - 1
        }
    }

    /// Returns `+1` if `next_f64() > 0.5`, else `-1`.
    #[inline]
    pub fn next_sign(&mut self) -> i32 {
        if self.next_f64() > 0.5 {
            1
        } else {
            -1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_zero_normalizes_to_one() {
        let mut r0 = Rng::new(0);
        let mut r1 = Rng::new(1);
        for _ in 0..16 {
            assert_eq!(r0.next_f64().to_bits(), r1.next_f64().to_bits());
        }
    }
}
