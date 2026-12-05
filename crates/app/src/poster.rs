#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGEvent, CGEventField as Field};

pub const SYNTHETIC_MARKER: i64 = 0x534D_5354_5253; // "SMSTRS"

#[derive(Clone)]
pub struct Template {
    pub pid: i32,
    event: CFRetained<CGEvent>,
}

// SAFETY: The tap owns the Quartz copy before publishing it. Only the clock
// worker reads the published event to make a frame copy. Retaining and
// releasing the underlying CF object across threads is thread-safe.
unsafe impl Send for Template {}

impl Template {
    pub fn capture(event: &CGEvent, pid: i32) -> Option<Self> {
        let event = CGEvent::new_copy(Some(event))?;
        Some(Self { pid, event })
    }

    pub fn post(&self, y: f64, x: f64) {
        if let Some(frame) = self.frame(y, x) {
            CGEvent::post_to_pid(self.pid, Some(&frame));
        }
    }

    fn frame(&self, y: f64, x: f64) -> Option<CFRetained<CGEvent>> {
        let copy = CGEvent::new_copy(Some(&self.event))?;
        let event = Some(&*copy);
        // AppKit uses the template's vertical line convention even for horizontal-only
        // frames. Writing a line delta also recomputes its point and fixed-point fields.
        let line_x = (x as i64).signum();
        let line_y = if y == 0.0
            && CGEvent::integer_value_field(event, Field::ScrollWheelEventDeltaAxis1) != 0
        {
            line_x
        } else {
            (y as i64).signum()
        };
        CGEvent::set_integer_value_field(event, Field::ScrollWheelEventDeltaAxis1, line_y);
        CGEvent::set_integer_value_field(event, Field::ScrollWheelEventDeltaAxis2, line_x);
        CGEvent::set_double_value_field(event, Field::ScrollWheelEventPointDeltaAxis1, y);
        CGEvent::set_double_value_field(event, Field::ScrollWheelEventPointDeltaAxis2, x);
        CGEvent::set_double_value_field(event, Field::ScrollWheelEventFixedPtDeltaAxis1, y);
        CGEvent::set_double_value_field(event, Field::ScrollWheelEventFixedPtDeltaAxis2, x);
        CGEvent::set_integer_value_field(event, Field::ScrollWheelEventIsContinuous, 1);
        CGEvent::set_integer_value_field(event, Field::ScrollWheelEventScrollPhase, 0);
        CGEvent::set_integer_value_field(event, Field::ScrollWheelEventMomentumPhase, 0);
        CGEvent::set_integer_value_field(event, Field::EventSourceUserData, SYNTHETIC_MARKER);
        Some(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_graphics::CGScrollEventUnit;

    #[test]
    fn copied_frames_preserve_line_and_point_deltas() -> Result<(), &'static str> {
        for (original_y, y, x, line_y, line_x) in [
            (1, -8.0, 0.0, -1, 0),
            (1, 0.0, -6.0, -1, -1),
            (0, 0.0, 6.0, 0, 1),
            (1, -3.0, 6.0, -1, 1),
        ] {
            let wheel = CGEvent::new_scroll_wheel_event2(
                None,
                CGScrollEventUnit::Line,
                2,
                original_y,
                1,
                0,
            )
            .ok_or("could not create wheel event")?;
            let template = Template::capture(&wheel, 1).ok_or("could not capture template")?;
            let frame = template.frame(y, x).ok_or("could not copy template")?;
            let int = |field| CGEvent::integer_value_field(Some(&frame), field);
            let float = |field| CGEvent::double_value_field(Some(&frame), field);
            assert_eq!(int(Field::ScrollWheelEventDeltaAxis1), line_y);
            assert_eq!(int(Field::ScrollWheelEventDeltaAxis2), line_x);
            assert_eq!(int(Field::ScrollWheelEventPointDeltaAxis1), y as i64);
            assert_eq!(int(Field::ScrollWheelEventPointDeltaAxis2), x as i64);
            assert_eq!(float(Field::ScrollWheelEventFixedPtDeltaAxis1), y);
            assert_eq!(float(Field::ScrollWheelEventFixedPtDeltaAxis2), x);
        }
        Ok(())
    }
}
