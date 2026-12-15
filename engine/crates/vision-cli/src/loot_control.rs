//! Start/stop/pause scheduling for the desktop loot producer.
//!
//! The lock, capture session and recognizer are owned by the process. These
//! flags only decide whether a scan may run. Stopping does not release the
//! profile lock: the app still owns the profile until it exits, so a second
//! process cannot take the window while the shell is open.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use vision_ui::{LootCommand, LootState};

#[derive(Debug)]
pub struct LootControl {
    active: AtomicBool,
    paused: AtomicBool,
    shutdown: AtomicBool,
    failed: AtomicBool,
}

impl LootControl {
    pub fn new(started: bool) -> Arc<Self> {
        Arc::new(Self {
            active: AtomicBool::new(started),
            paused: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
            failed: AtomicBool::new(false),
        })
    }

    pub fn state(&self) -> LootState {
        if self.failed.load(Ordering::Relaxed) {
            LootState::Failed
        } else if !self.active.load(Ordering::Relaxed) {
            LootState::Stopped
        } else if self.paused.load(Ordering::Relaxed) {
            LootState::Paused
        } else {
            LootState::Running
        }
    }

    pub fn command(&self, command: LootCommand) {
        match command {
            LootCommand::Start => {
                // A producer that already failed has no live thread to resume.
                // Keep the failed state visible until the app is restarted.
                if !self.failed.load(Ordering::SeqCst) {
                    self.active.store(true, Ordering::SeqCst);
                    self.paused.store(false, Ordering::SeqCst);
                }
            }
            LootCommand::Pause => {
                if self.active.load(Ordering::SeqCst) {
                    let paused = self.paused.load(Ordering::SeqCst);
                    self.paused.store(!paused, Ordering::SeqCst);
                }
            }
            LootCommand::Stop => {
                self.active.store(false, Ordering::SeqCst);
                self.paused.store(false, Ordering::SeqCst);
            }
        }
    }

    pub fn should_scan(&self) -> bool {
        self.active.load(Ordering::SeqCst)
            && !self.paused.load(Ordering::SeqCst)
            && !self.shutdown.load(Ordering::SeqCst)
    }

    pub fn is_shutdown(&self) -> bool {
        self.shutdown.load(Ordering::SeqCst)
    }

    pub fn fail(&self) {
        self.failed.store(true, Ordering::SeqCst);
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.active.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_pause_resume_stop_and_shutdown_are_bounded() {
        let control = LootControl::new(true);
        assert_eq!(control.state(), LootState::Running);
        assert!(control.should_scan());

        control.command(LootCommand::Pause);
        assert_eq!(control.state(), LootState::Paused);
        assert!(!control.should_scan());

        control.command(LootCommand::Pause);
        assert_eq!(control.state(), LootState::Running);
        assert!(control.should_scan());

        control.command(LootCommand::Stop);
        assert_eq!(control.state(), LootState::Stopped);
        assert!(!control.should_scan());

        control.command(LootCommand::Start);
        assert_eq!(control.state(), LootState::Running);
        control.fail();
        assert_eq!(control.state(), LootState::Failed);

        control.command(LootCommand::Start);
        assert_eq!(
            control.state(),
            LootState::Failed,
            "a dead producer stays failed"
        );
        control.shutdown();
        assert!(!control.should_scan());
        assert!(control.is_shutdown());
    }

    #[test]
    fn pausing_a_stopped_producer_does_not_start_it() {
        let control = LootControl::new(false);
        control.command(LootCommand::Pause);
        assert_eq!(control.state(), LootState::Stopped);
        assert!(!control.should_scan());
    }
}
