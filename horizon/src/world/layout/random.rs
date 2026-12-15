//! The Java randoms the structure code draws from, bit for bit, so a piece built from a saved seed comes out
//! the same as it did in the Java mod (and the same in every chunk it overlaps).

/// Minecraft's `Random.create(seed)` (`CheckedRandom`), which draws exactly like `java.util.Random`.
#[derive(Clone, Debug)]
pub struct JavaRandom {
    seed: i64,
}

const MULTIPLIER: i64 = 0x5DEE_CE66D;
const MASK: i64 = (1 << 48) - 1;

impl JavaRandom {
    pub fn new(seed: i64) -> Self {
        Self {
            seed: (seed ^ MULTIPLIER) & MASK,
        }
    }

    pub fn set_seed(&mut self, seed: i64) {
        self.seed = (seed ^ MULTIPLIER) & MASK;
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = (self.seed.wrapping_mul(MULTIPLIER).wrapping_add(0xB)) & MASK;
        (self.seed >> (48 - bits)) as i32
    }

    pub fn next_int(&mut self) -> i32 {
        self.next(32)
    }

    /// `nextInt(bound)`; `bound` must be positive.
    pub fn next_int_bound(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
        if bound & (bound - 1) == 0 {
            return ((i64::from(bound) * i64::from(self.next(31))) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let value = bits % bound;
            if bits.wrapping_sub(value).wrapping_add(bound - 1) >= 0 {
                return value;
            }
        }
    }

    /// `nextBetween(min, max)`: inclusive at both ends.
    pub fn next_between(&mut self, min: i32, max: i32) -> i32 {
        self.next_int_bound(max - min + 1) + min
    }

    pub fn next_long(&mut self) -> i64 {
        (i64::from(self.next(32)) << 32).wrapping_add(i64::from(self.next(32)))
    }

    pub fn next_boolean(&mut self) -> bool {
        self.next(1) != 0
    }

    pub fn next_float(&mut self) -> f32 {
        self.next(24) as f32 * 5.960_464_5e-8
    }

    pub fn next_double(&mut self) -> f64 {
        let high = i64::from(self.next(26)) << 27;
        (high + i64::from(self.next(27))) as f64 * 1.110_223_024_625_156_5e-16
    }

    /// `Collections.shuffle(list, random)`.
    pub fn shuffle<T>(&mut self, list: &mut [T]) {
        for i in (2..=list.len()).rev() {
            let j = self.next_int_bound(i as i32) as usize;
            list.swap(i - 1, j);
        }
    }

    /// One of `options`, drawn with `nextInt(len)`.
    pub fn pick<T: Copy>(&mut self, options: &[T]) -> T {
        options[self.next_int_bound(options.len() as i32) as usize]
    }

    /// `nextFloat() < p`.
    pub fn chance(&mut self, p: f32) -> bool {
        self.next_float() < p
    }
}

/// Java `Math.round(double)` (half rounds up, towards positive infinity), as an int. Rust's `f64::round` rounds
/// half away from zero, which differs on negative halves.
pub fn java_round(x: f64) -> i32 {
    (x + 0.5).floor() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_java_util_random() {
        // new java.util.Random(42): nextInt() = -1170105035, nextInt(10) = 0 (second draw), ...
        let mut r = JavaRandom::new(42);
        assert_eq!(r.next_int(), -1_170_105_035);
        let mut r = JavaRandom::new(42);
        assert_eq!(r.next_int_bound(10), 0);
        assert_eq!(r.next_int_bound(10), 3);
        let mut r = JavaRandom::new(0);
        assert_eq!(r.next_long(), -4_962_768_465_676_381_896);
        let mut r = JavaRandom::new(0);
        assert!((r.next_float() - 0.730_967_76).abs() < 1e-6);
    }

    #[test]
    fn shuffle_keeps_elements() {
        let mut v = [1, 2, 3, 4, 5];
        JavaRandom::new(7).shuffle(&mut v);
        let mut sorted = v;
        sorted.sort();
        assert_eq!(sorted, [1, 2, 3, 4, 5]);
    }
}
