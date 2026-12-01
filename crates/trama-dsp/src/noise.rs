// SPDX-License-Identifier: GPL-3.0-or-later

//! White noise: every frequency at once, as loud as each other.
//!
//! It comes from a xorshift generator, so the same seed gives the same
//! noise every time, which keeps renders comparable.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Noise {
    state: u32,
}

impl Noise {
    /// Noise that starts from `seed`. Two different seeds give two
    /// different noises.
    pub fn new(seed: u32) -> Noise {
        // Zero would stay zero forever.
        Noise { state: seed.max(1) }
    }

    /// The next sample, from -1.0 to 1.0.
    pub fn sample(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        // The top 24 bits, which an f32 holds exactly.
        (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_spreads_evenly_around_zero() {
        let mut noise = Noise::new(1);
        let samples: Vec<f32> = (0..100_000).map(|_| noise.sample()).collect();
        assert!(samples.iter().all(|s| (-1.0..=1.0).contains(s)));
        let mean = samples.iter().sum::<f32>() / samples.len() as f32;
        assert!(mean.abs() < 0.01, "{mean}");
        let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
        // A uniform spread from -1 to 1 has a power of 1/3.
        assert!((power - 1.0 / 3.0).abs() < 0.01, "{power}");
    }

    #[test]
    fn a_seed_gives_the_same_noise_every_time() {
        let mut a = Noise::new(7);
        let mut b = Noise::new(7);
        let mut c = Noise::new(8);
        let (a, b, c): (Vec<f32>, Vec<f32>, Vec<f32>) =
            (0..16).map(|_| (a.sample(), b.sample(), c.sample())).fold(
                (vec![], vec![], vec![]),
                |(mut a, mut b, mut c), (x, y, z)| {
                    a.push(x);
                    b.push(y);
                    c.push(z);
                    (a, b, c)
                },
            );
        assert_eq!(a, b);
        assert_ne!(a, c);
    }
}
