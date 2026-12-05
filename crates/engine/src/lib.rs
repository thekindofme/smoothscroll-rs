#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

pub mod hotkeys;

const REFERENCE_RATE: f64 = 60.0;
const MIN_INTERVAL: f64 = 1.0 / 480.0;
const MAX_INTERVAL: f64 = 0.1;
const FILTER_WEIGHT: f64 = 0.23;
const DEAD_ZONE: f64 = 1.0;
const MAX_TAIL_SECONDS: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub smooth: bool,
    pub reverse: bool,
    pub step: f64,
    pub speed: f64,
    pub duration: f64,
}

impl Settings {
    pub const STEP_RANGE: (f64, f64) = (0.01, 100.0);
    pub const SPEED_RANGE: (f64, f64) = (1.0, 10.0);
    pub const DURATION_RANGE: (f64, f64) = (1.0, 5.0);

    pub const DEFAULT: Settings = Settings {
        smooth: true,
        reverse: false,
        step: 33.6,
        speed: 2.70,
        duration: 4.35,
    };

    pub fn sanitized(self) -> Settings {
        fn sanitize(value: f64, range: (f64, f64), default: f64) -> f64 {
            if value.is_nan() {
                default
            } else {
                value.clamp(range.0, range.1)
            }
        }

        Settings {
            step: sanitize(self.step, Self::STEP_RANGE, Self::DEFAULT.step),
            speed: sanitize(self.speed, Self::SPEED_RANGE, Self::DEFAULT.speed),
            duration: sanitize(self.duration, Self::DURATION_RANGE, Self::DEFAULT.duration),
            ..self
        }
    }

    pub fn on_wheel(&self, input: WheelInput, mods: Modifiers) -> WheelAction {
        let speed = self.speed * if mods.dash { 5.0 } else { 1.0 };
        let speed = if self.reverse { -speed } else { speed };
        let y = normalize_step(input.y, self.step) * speed;
        let x = normalize_step(input.x, self.step) * speed;
        if !(y.is_finite() && x.is_finite()) || input == WheelInput::default() {
            return WheelAction::PassThrough { reverse: false };
        }
        let bypass = WheelAction::PassThrough {
            reverse: self.reverse,
        };
        if !self.smooth || mods.block {
            return bypass;
        }
        // Quartz can deliver a fractional wheel delta, but our frames use whole points.
        if (y != 0.0 && y.abs() < 0.5) || (x != 0.0 && x.abs() < 0.5) {
            return bypass;
        }
        WheelAction::Smooth(WheelInput { y, x })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub dash: bool,
    pub toggle: bool,
    pub block: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WheelInput {
    pub y: f64,
    pub x: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WheelAction {
    PassThrough { reverse: bool },
    Smooth(WheelInput),
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Frame {
    pub y: f64,
    pub x: f64,
    pub finished: bool,
}

impl Frame {
    pub fn has_motion(&self) -> bool {
        self.y != 0.0 || self.x != 0.0
    }
}

fn duration_transition(duration: f64) -> f64 {
    ((1.0 - (duration / 5.2).sqrt()) * 1000.0).round() / 1000.0
}

#[derive(Debug, Default)]
struct Axis {
    current: f64,
    buffer: f64,
    next: f64,
    previous_movement: f64,
}

impl Axis {
    fn accumulate(&mut self, distance: f64) {
        if distance * self.buffer > 0.0 {
            self.buffer += distance;
        } else {
            // Reset the target, keeping the movement already sent to the filter.
            self.previous_movement += self.current;
            self.buffer = distance;
            self.current = 0.0;
        }
    }

    fn residual(&self) -> f64 {
        self.buffer - self.current
    }

    fn target(&self) -> f64 {
        self.previous_movement + self.buffer
    }

    fn advance(&mut self, transition: f64, weight: f64) -> f64 {
        let step = self.residual() * transition;
        self.current += step;
        let out = self.next * weight / FILTER_WEIGHT;
        self.next = self.next * (1.0 - weight) + FILTER_WEIGHT * step;
        out
    }
}

fn normalize_step(value: f64, step: f64) -> f64 {
    if value != 0.0 && value.abs() < step {
        step.copysign(value)
    } else {
        value
    }
}

fn frame_fraction(baseline: f64, scale: f64) -> f64 {
    if scale == 1.0 {
        baseline
    } else {
        -((-baseline).ln_1p() * scale).exp_m1()
    }
}

#[derive(Debug, Default)]
struct PointAccumulator {
    remainder: f64,
    posted: f64,
}

impl PointAccumulator {
    fn quantize(&mut self, value: f64) -> f64 {
        let sum = value + self.remainder;
        let points = sum.trunc();
        self.remainder = sum - points;
        self.posted += points;
        points
    }
}

#[derive(Debug, Default)]
pub struct Engine {
    y: Axis,
    x: Axis,
    vertical_y: f64,
    redirected_y: f64,
    output_y: PointAccumulator,
    output_x: PointAccumulator,
    transition: f64,
    seconds_since_input: f64,
    active: bool,
}

impl Engine {
    pub fn scroll(&mut self, distance: WheelInput, duration: f64) {
        self.y.accumulate(distance.y);
        self.x.accumulate(distance.x);
        self.transition = duration_transition(duration);
        self.seconds_since_input = 0.0;
        self.active = true;
    }

    pub fn on_frame(&mut self, interval_s: f64, mods: Modifiers) -> Frame {
        if !self.active {
            return Frame::default();
        }
        let interval = interval_s.clamp(MIN_INTERVAL, MAX_INTERVAL);
        self.seconds_since_input += interval;
        let scale = interval * REFERENCE_RATE;
        let transition = frame_fraction(self.transition, scale);
        let weight = frame_fraction(FILTER_WEIGHT, scale);
        let y = self.y.advance(transition, weight);
        let x = self.x.advance(transition, weight);
        let redirect = mods.toggle && self.x.buffer.abs() < 0.5 && x.abs() < 0.5 * scale;
        let (y, x) = if redirect {
            self.redirected_y += y;
            (0.0, x + y)
        } else {
            self.vertical_y += y;
            (y, x)
        };
        let frame = Frame {
            y: self.output_y.quantize(y),
            x: self.output_x.quantize(x),
            finished: false,
        };
        let (remaining_y, remaining_x) = self.remaining(redirect);
        if self.seconds_since_input >= MAX_TAIL_SECONDS
            || (remaining_y.abs().max(remaining_x.abs()) <= 1.0
                && frame.y.abs().max(frame.x.abs()) <= 1.0
                && self.y.next.abs().max(self.x.next.abs()) <= DEAD_ZONE
                && self.y.residual().abs().max(self.x.residual().abs()) <= DEAD_ZONE)
        {
            return self.settle(frame, remaining_y, remaining_x);
        }
        frame
    }

    pub fn stop(&mut self) {
        *self = Self::default();
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    fn remaining(&self, redirect: bool) -> (f64, f64) {
        let y = self.y.target();
        let vertical = if redirect {
            self.vertical_y
        } else {
            y - self.redirected_y
        }
        .round();
        // Toggle splits one wheel axis across two outputs. Round its distance
        // once so switching axes midway cannot gain or lose a point.
        let horizontal = self.x.target().round() + (y.round() - vertical);
        (
            vertical - self.output_y.posted,
            horizontal - self.output_x.posted,
        )
    }

    fn settle(&mut self, frame: Frame, remaining_y: f64, remaining_x: f64) -> Frame {
        self.stop();
        Frame {
            y: frame.y + remaining_y,
            x: frame.x + remaining_x,
            finished: true,
        }
    }
}
