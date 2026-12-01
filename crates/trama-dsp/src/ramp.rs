// SPDX-License-Identifier: GPL-3.0-or-later

//! A value that glides to a new one in a straight line over a fixed number
//! of samples, so a change does not click.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    current: f32,
    target: f32,
    step: f32,
    frames_left: u32,
}

impl Ramp {
    /// A ramp resting at `value`.
    pub fn at(value: f32) -> Ramp {
        Ramp {
            current: value,
            target: value,
            step: 0.0,
            frames_left: 0,
        }
    }

    /// Glides from where it is to `target` over the next `frames` samples;
    /// over none, it jumps there.
    pub fn glide_to(&mut self, target: f32, frames: u32) {
        self.target = target;
        if target == self.current || frames == 0 {
            self.current = target;
            self.frames_left = 0;
        } else {
            self.frames_left = frames;
            self.step = (target - self.current) / frames as f32;
        }
    }

    /// Where it is now.
    pub fn value(&self) -> f32 {
        self.current
    }

    /// Where it is going, or rests.
    pub fn target(&self) -> f32 {
        self.target
    }

    /// Whether it rests at 0.
    pub fn is_silent(&self) -> bool {
        self.frames_left == 0 && self.current == 0.0
    }

    /// Moves one sample on, and returns where it is then.
    pub fn advance(&mut self) -> f32 {
        if self.frames_left > 0 {
            self.frames_left -= 1;
            self.current = if self.frames_left == 0 {
                self.target
            } else {
                self.current + self.step
            };
        }
        self.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_glides_in_a_straight_line_and_lands_exactly() {
        let mut ramp = Ramp::at(0.0);
        ramp.glide_to(1.0, 4);
        let values: Vec<f32> = (0..6).map(|_| ramp.advance()).collect();
        assert_eq!(values, [0.25, 0.5, 0.75, 1.0, 1.0, 1.0]);
        assert_eq!(ramp.target(), 1.0);
    }

    #[test]
    fn over_no_frames_it_jumps() {
        let mut ramp = Ramp::at(0.5);
        ramp.glide_to(0.0, 0);
        assert_eq!(ramp.value(), 0.0);
        assert!(ramp.is_silent());
    }
}
