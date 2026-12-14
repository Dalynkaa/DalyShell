//! Frame-rate-independent spring physics and easing curves with zero-idle settling.

use daly_config::{AnimationConfig, SpringPreset};
use serde::{Deserialize, Serialize};
use std::time::Instant;

/// Damped harmonic oscillator parameters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpringParams {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
}

impl SpringParams {
    /// Crisp, responsive motion for workspace pills, toggles, and focus highlights (~110ms).
    pub const fn snappy() -> Self {
        Self {
            stiffness: 520.0,
            damping: 36.0,
            mass: 1.0,
        }
    }

    /// Critically-damped macOS sheet/popover spring (~165ms, zero awkward bounce).
    pub const fn macos_sheet() -> Self {
        Self {
            stiffness: 360.0,
            damping: 34.0,
            mass: 1.0,
        }
    }

    /// Fast, crisp exit spring for dismissing overlays and toasts (~90ms).
    pub const fn dismiss() -> Self {
        Self {
            stiffness: 620.0,
            damping: 42.0,
            mass: 1.0,
        }
    }

    /// Balanced smooth spring for Launcher, Control Center, and Notifications (~170ms).
    pub const fn smooth() -> Self {
        Self {
            stiffness: 340.0,
            damping: 30.0,
            mass: 1.0,
        }
    }

    /// Gentle transition for Overview and major panel switches (~240ms).
    pub const fn gentle() -> Self {
        Self {
            stiffness: 220.0,
            damping: 26.0,
            mass: 1.0,
        }
    }

    pub fn from_preset(preset: SpringPreset) -> Self {
        match preset {
            SpringPreset::Snappy => Self::snappy(),
            SpringPreset::Smooth => Self::smooth(),
            SpringPreset::Gentle => Self::gentle(),
        }
    }
}

/// Lightweight per-view frame delta clock that avoids giant jumps after idle periods.
#[derive(Debug, Clone, Copy)]
pub struct FrameClock {
    last: Instant,
}

impl Default for FrameClock {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameClock {
    pub fn new() -> Self {
        Self {
            last: Instant::now(),
        }
    }

    /// Reset clock before starting a fresh burst of animation after being idle.
    pub fn reset(&mut self) {
        self.last = Instant::now();
    }

    /// Elapsed seconds since previous tick, clamped to 50ms for stability.
    pub fn tick(&mut self) -> f32 {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last)
            .as_secs_f32()
            .min(0.05);
        self.last = now;
        dt
    }
}

/// Interruptible 1D spring state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringState {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub params: SpringParams,
}

impl SpringState {
    pub const fn new(initial: f32, params: SpringParams) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            params,
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// Immediately snap to target with zero velocity (used in Minimal/reduced-motion mode).
    pub fn snap_to_target(&mut self) {
        self.value = self.target;
        self.velocity = 0.0;
    }

    /// True once position & velocity are within rest epsilon so frame scheduling can stop.
    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < 0.001 && self.velocity.abs() < 0.001
    }

    /// Advance spring physics by `dt_secs`, clamping/sub-stepping large frame gaps cleanly.
    /// Returns `true` if still animating, `false` once settled.
    pub fn step(&mut self, dt_secs: f32, config: &AnimationConfig) -> bool {
        if !config.enabled || config.speed_multiplier <= 0.0 {
            self.snap_to_target();
            return false;
        }
        let clamped_dt = (dt_secs * config.speed_multiplier.clamp(0.1, 4.0)).clamp(0.0, 0.05);
        if clamped_dt == 0.0 {
            return !self.is_settled();
        }

        const SUBSTEP_MAX: f32 = 1.0 / 240.0;
        let steps = (clamped_dt / SUBSTEP_MAX).ceil().max(1.0) as u32;
        let sub_dt = clamped_dt / steps as f32;

        for _ in 0..steps {
            let displacement = self.value - self.target;
            let force = -self.params.stiffness * displacement - self.params.damping * self.velocity;
            let accel = force / self.params.mass.max(0.01);
            self.velocity += accel * sub_dt;
            self.value += self.velocity * sub_dt;
        }

        if self.is_settled() {
            self.snap_to_target();
            false
        } else {
            true
        }
    }
}

/// Standard Swiss easing curves for linear progress interpolations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Easing {
    Linear,
    EaseOutCubic,
    EaseOutExpo,
}

impl Easing {
    pub fn sample(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::EaseOutCubic => 1.0 - (1.0 - t).powi(3),
            Self::EaseOutExpo => {
                if t >= 1.0 {
                    1.0
                } else {
                    1.0 - 2.0_f32.powf(-10.0 * t)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_and_settles() {
        let cfg = AnimationConfig::default();
        let mut spring = SpringState::new(0.0, SpringParams::snappy());
        spring.set_target(1.0);

        let mut active = true;
        for _ in 0..120 {
            active = spring.step(1.0 / 60.0, &cfg);
            if !active {
                break;
            }
        }
        assert!(!active);
        assert!(spring.is_settled());
        assert!((spring.value - 1.0).abs() < 0.001);
    }

    #[test]
    fn disabled_animation_snaps_immediately() {
        let cfg = AnimationConfig {
            enabled: false,
            ..Default::default()
        };
        let mut spring = SpringState::new(0.0, SpringParams::smooth());
        spring.set_target(42.0);
        let active = spring.step(0.016, &cfg);
        assert!(!active);
        assert_eq!(spring.value, 42.0);
    }
}
