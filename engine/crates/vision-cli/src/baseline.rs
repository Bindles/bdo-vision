//! The verified-empty gate shared by `record` and `capture --record`.
//!
//! A corpus must not start mid-popup. Two consecutive clean frames with no
//! detected text are required; a skipped, paused or non-empty frame resets the
//! count, so "two" always means two frames in a row.

pub struct EmptyBaseline {
    ready: bool,
    scans: u32,
}

impl EmptyBaseline {
    pub fn new(required: bool) -> Self {
        Self {
            ready: !required,
            scans: 0,
        }
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// A frame that was not a usable capture breaks the consecutive run.
    pub fn reset(&mut self) {
        self.scans = 0;
    }

    /// Feed one clean frame. Returns true on the second consecutive empty one.
    pub fn observe(&mut self, empty: bool) -> bool {
        if self.ready {
            return false;
        }
        if empty {
            self.scans += 1;
            if self.scans >= 2 {
                self.ready = true;
                return true;
            }
        } else {
            self.scans = 0;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_consecutive_empty_frames_are_required() {
        let mut baseline = EmptyBaseline::new(true);
        assert!(!baseline.observe(false));
        assert!(!baseline.observe(true));
        assert!(!baseline.is_ready());
        assert!(!baseline.observe(false));
        assert!(!baseline.observe(true));
        assert!(baseline.observe(true));
        assert!(baseline.is_ready());
        assert!(!baseline.observe(true), "confirmation happens once");
    }

    #[test]
    fn skipped_frames_break_the_run() {
        let mut baseline = EmptyBaseline::new(true);
        assert!(!baseline.observe(true));
        baseline.reset();
        assert!(!baseline.observe(true));
        assert!(!baseline.is_ready());
    }

    #[test]
    fn an_opt_out_starts_ready() {
        let mut baseline = EmptyBaseline::new(false);
        assert!(baseline.is_ready());
        assert!(!baseline.observe(true));
    }
}
