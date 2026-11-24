//! Pure start/stop policy for the optional elevated helper.
//!
//! Kept free of Win32 so the gating rules (startup, explicit Start, UAC denial,
//! Game Mode, stop, config disable) are unit-testable without triggering UAC.

use oxide_core::PawnioState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Launch,
    Stop,
}

fn stop_action(was_active: bool) -> Vec<Action> {
    if was_active {
        vec![Action::Stop]
    } else {
        Vec::new()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// One-time state at monitor startup. Never launches the helper.
    Initial {
        enabled: bool,
        installed: bool,
    },
    /// `providers.pawnio` or installation state changed. A false→true transition is
    /// an explicit user action after startup and may launch.
    ConfigChanged {
        enabled: bool,
        installed: bool,
    },
    /// Settings' "Enable CPU temperature (admin)" / retry button.
    StartRequested,
    /// Settings' Stop button.
    StopRequested,
    GameMode(bool),
    /// The manager's backoff after a transient read failure elapsed; resumes the
    /// helper only when the read failure was the reason it stopped.
    RetryDue,
    LaunchDenied,
    LaunchFailed(String),
    Connected,
    ReadFailed(String),
    Disconnected,
    Shutdown,
}

/// Why the helper was stopped without the user asking for it.
///
/// Only these causes may be resumed automatically; an explicit user Stop is
/// sticky and never re-arms the helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AutoStop {
    GameMode,
    ReadFailure,
}

pub struct Controller {
    enabled: bool,
    installed: bool,
    state: PawnioState,
    detail: String,
    last_error: Option<String>,
    denied: bool,
    game_mode: bool,
    /// Set when the helper was stopped by [`AutoStop`], cleared by any explicit
    /// user event or by a successful automatic resume.
    auto_stop: Option<AutoStop>,
}

impl Default for Controller {
    fn default() -> Self {
        Self {
            enabled: false,
            installed: false,
            state: PawnioState::Disabled,
            detail: "optional elevated PawnIO helper is disabled".into(),
            last_error: None,
            denied: false,
            game_mode: false,
            auto_stop: None,
        }
    }
}

impl Controller {
    pub fn state(&self) -> PawnioState {
        self.state
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn installed(&self) -> bool {
        self.installed
    }

    pub fn is_active(&self) -> bool {
        matches!(self.state, PawnioState::Starting | PawnioState::Running)
    }

    /// The helper stopped because of a transient read failure and a restart is
    /// pending; the manager schedules [`Event::RetryDue`] after its backoff.
    pub fn retry_pending(&self) -> bool {
        self.auto_stop == Some(AutoStop::ReadFailure)
    }

    pub fn on(&mut self, event: Event) -> Vec<Action> {
        match event {
            Event::Initial { enabled, installed } => {
                self.enabled = enabled;
                self.installed = installed;
                self.denied = false;
                self.auto_stop = None;
                self.state = self.resting_state();
                self.detail = self.resting_detail();
                self.last_error = None;
                Vec::new()
            }
            Event::ConfigChanged { enabled, installed } => {
                let was_enabled = self.enabled;
                let was_installed = self.installed;
                let was_active = self.is_active();
                self.enabled = enabled;
                self.installed = installed;

                if !enabled {
                    self.denied = false;
                    self.auto_stop = None;
                    self.state = PawnioState::Disabled;
                    self.detail = "optional elevated PawnIO helper is disabled".into();
                    self.last_error = None;
                    return stop_action(was_active);
                }

                if !installed {
                    self.denied = false;
                    self.auto_stop = None;
                    self.state = PawnioState::NotInstalled;
                    self.detail =
                        "PawnIO is not installed; install it manually from pawnio.eu".into();
                    self.last_error = None;
                    return stop_action(was_active);
                }

                // Enabling the provider is an explicit user action; enabling it again
                // after disabling clears a previous UAC denial. Merely detecting a
                // newly installed driver does not trigger a prompt.
                if !was_enabled {
                    self.denied = false;
                    self.auto_stop = None;
                    if self.game_mode {
                        self.state = PawnioState::Stopped;
                        self.detail = "paused while Game Mode is active".into();
                        return Vec::new();
                    }
                    return self.begin_start();
                }

                if !was_installed
                    || matches!(
                        self.state,
                        PawnioState::Disabled | PawnioState::NotInstalled | PawnioState::Error
                    )
                {
                    self.state = self.resting_state();
                    self.detail = self.resting_detail();
                    self.last_error = None;
                    self.auto_stop = None;
                }
                Vec::new()
            }
            Event::StartRequested => {
                self.denied = false;
                self.last_error = None;
                self.auto_stop = None;
                if !self.enabled {
                    self.state = PawnioState::Stopped;
                    self.detail = "enable providers.pawnio before starting the helper".into();
                    return Vec::new();
                }
                if !self.installed {
                    self.state = PawnioState::NotInstalled;
                    self.detail =
                        "PawnIO is not installed; install it manually from pawnio.eu".into();
                    return Vec::new();
                }
                if self.game_mode {
                    self.state = PawnioState::Stopped;
                    self.detail = "cannot start while Game Mode is active".into();
                    return Vec::new();
                }
                if self.is_active() {
                    return Vec::new();
                }
                self.begin_start()
            }
            Event::StopRequested => {
                let was_active = self.is_active();
                self.state = PawnioState::Stopped;
                self.detail = "stopped by user".into();
                self.last_error = None;
                self.denied = false;
                // An explicit stop stays sticky: no automatic resume.
                self.auto_stop = None;
                stop_action(was_active)
            }
            Event::GameMode(active) => {
                self.game_mode = active;
                if active {
                    if self.is_active() {
                        self.state = PawnioState::Stopped;
                        self.detail =
                            "stopped by Game Mode; it restarts when Game Mode ends".into();
                        self.last_error = None;
                        self.auto_stop = Some(AutoStop::GameMode);
                        return vec![Action::Stop];
                    }
                    return Vec::new();
                }
                if self.auto_stop != Some(AutoStop::GameMode) {
                    return Vec::new();
                }
                self.auto_stop = None;
                self.resume("Game Mode ended; restarting the helper")
            }
            Event::RetryDue => {
                if self.auto_stop != Some(AutoStop::ReadFailure) {
                    return Vec::new();
                }
                self.auto_stop = None;
                self.last_error = None;
                self.resume("temperature read recovered; restarting the helper")
            }
            Event::LaunchDenied => {
                self.denied = true;
                self.auto_stop = None;
                self.state = PawnioState::Denied;
                self.detail = "UAC was declined; press Enable CPU temperature to retry".into();
                self.last_error = None;
                Vec::new()
            }
            Event::LaunchFailed(message) => {
                self.auto_stop = None;
                self.state = PawnioState::Error;
                self.detail = "the helper failed to start".into();
                self.last_error = Some(message);
                vec![Action::Stop]
            }
            Event::Connected => {
                self.auto_stop = None;
                self.state = PawnioState::Running;
                self.detail = "reading CPU Tctl/Tdie over the per-user helper pipe".into();
                self.last_error = None;
                Vec::new()
            }
            Event::ReadFailed(message) => {
                // Transient: the pipe still exists but returns no temperature.
                // Remember why we stopped so `RetryDue` can resume without a
                // new user action.
                self.auto_stop = Some(AutoStop::ReadFailure);
                self.state = PawnioState::Error;
                self.detail = "the helper stopped returning a temperature; restart pending".into();
                self.last_error = Some(message);
                vec![Action::Stop]
            }
            Event::Disconnected => {
                if self.is_active() {
                    self.auto_stop = None;
                    self.state = PawnioState::Error;
                    self.detail = "the helper disconnected".into();
                    self.last_error = Some("helper pipe closed unexpectedly".into());
                    vec![Action::Stop]
                } else {
                    Vec::new()
                }
            }
            Event::Shutdown => {
                let was_active = self.is_active();
                self.auto_stop = None;
                self.state = PawnioState::Stopped;
                self.detail = "shutting down".into();
                stop_action(was_active)
            }
        }
    }

    /// Restart the helper for an automatic cause, honouring every gate an
    /// explicit Start honours (enabled, installed, Game Mode).
    fn resume(&mut self, detail: &str) -> Vec<Action> {
        if !self.enabled || !self.installed || self.game_mode || self.is_active() {
            self.state = self.resting_state();
            self.detail = self.resting_detail();
            return Vec::new();
        }
        let actions = self.begin_start();
        self.detail = detail.into();
        actions
    }

    fn begin_start(&mut self) -> Vec<Action> {
        if self.denied {
            // StartRequested clears this before calling; ConfigChanged clears it too.
            self.denied = false;
        }
        self.state = PawnioState::Starting;
        self.detail = "waiting for UAC consent and the helper pipe".into();
        self.last_error = None;
        vec![Action::Launch]
    }

    fn resting_state(&self) -> PawnioState {
        if !self.enabled {
            PawnioState::Disabled
        } else if !self.installed {
            PawnioState::NotInstalled
        } else {
            PawnioState::Stopped
        }
    }

    fn resting_detail(&self) -> String {
        if !self.enabled {
            "optional elevated PawnIO helper is disabled".into()
        } else if !self.installed {
            "PawnIO is not installed; install it manually from pawnio.eu".into()
        } else {
            "installed; press Enable CPU temperature to start the elevated helper".into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn initial(enabled: bool, installed: bool) -> Controller {
        let mut c = Controller::default();
        c.on(Event::Initial { enabled, installed });
        c
    }

    #[test]
    fn never_launches_at_startup_even_when_enabled() {
        let mut c = initial(true, true);
        assert_eq!(c.state(), PawnioState::Stopped);
        assert!(
            c.on(Event::ConfigChanged {
                enabled: true,
                installed: true
            })
            .is_empty()
        );
        assert_eq!(c.state(), PawnioState::Stopped);
    }

    #[test]
    fn enabling_after_startup_starts_once() {
        let mut c = initial(false, true);
        assert_eq!(c.state(), PawnioState::Disabled);
        assert_eq!(
            c.on(Event::ConfigChanged {
                enabled: true,
                installed: true
            }),
            vec![Action::Launch]
        );
        assert_eq!(c.state(), PawnioState::Starting);
        // Repeated ticks/duplicate config events must not launch twice.
        assert!(
            c.on(Event::ConfigChanged {
                enabled: true,
                installed: true
            })
            .is_empty()
        );
        assert_eq!(c.on(Event::Connected), Vec::<Action>::new());
        assert_eq!(c.state(), PawnioState::Running);
    }

    #[test]
    fn uac_denial_is_not_retried_silently_but_start_retries() {
        let mut c = initial(false, true);
        c.on(Event::ConfigChanged {
            enabled: true,
            installed: true,
        });
        assert_eq!(c.on(Event::LaunchDenied), Vec::<Action>::new());
        assert_eq!(c.state(), PawnioState::Denied);
        assert!(
            c.on(Event::ConfigChanged {
                enabled: true,
                installed: true
            })
            .is_empty()
        );
        assert_eq!(c.state(), PawnioState::Denied);

        assert_eq!(c.on(Event::StartRequested), vec![Action::Launch]);
        assert_eq!(c.state(), PawnioState::Starting);
    }

    #[test]
    fn an_explicit_user_stop_stays_sticky() {
        let mut c = initial(true, true);
        c.on(Event::StartRequested);
        c.on(Event::Connected);
        assert_eq!(c.on(Event::StopRequested), vec![Action::Stop]);
        assert_eq!(c.state(), PawnioState::Stopped);
        assert!(!c.retry_pending());

        // A later config event, Game Mode round-trip or retry must not restart it.
        assert!(
            c.on(Event::ConfigChanged {
                enabled: true,
                installed: true
            })
            .is_empty()
        );
        assert!(c.on(Event::RetryDue).is_empty());
        c.on(Event::GameMode(true));
        assert!(c.on(Event::GameMode(false)).is_empty());
        assert_eq!(c.state(), PawnioState::Stopped);
        assert!(!c.retry_pending());
    }

    #[test]
    fn game_mode_stops_then_restarts_the_helper_when_it_ends() {
        let mut c = initial(true, true);
        c.on(Event::StartRequested);
        c.on(Event::Connected);

        assert_eq!(c.on(Event::GameMode(true)), vec![Action::Stop]);
        assert_eq!(c.state(), PawnioState::Stopped);
        assert!(c.detail().contains("Game Mode"));

        // Ending Game Mode re-issues the launch without a new user action.
        assert_eq!(c.on(Event::GameMode(false)), vec![Action::Launch]);
        assert_eq!(c.state(), PawnioState::Starting);
        assert!(!c.retry_pending());

        // A second Game Mode round-trip behaves the same way.
        c.on(Event::Connected);
        assert_eq!(c.on(Event::GameMode(true)), vec![Action::Stop]);
        assert_eq!(c.on(Event::GameMode(false)), vec![Action::Launch]);
    }

    #[test]
    fn game_mode_does_not_restart_a_stopped_user_or_a_disabled_helper() {
        // User stop first, Game Mode later: the stop wins.
        let mut c = initial(true, true);
        c.on(Event::StartRequested);
        c.on(Event::Connected);
        c.on(Event::StopRequested);
        c.on(Event::GameMode(true));
        assert!(c.on(Event::GameMode(false)).is_empty());

        // Disabled while playing: resuming is not allowed without consent.
        let mut c = initial(true, true);
        c.on(Event::StartRequested);
        c.on(Event::Connected);
        assert_eq!(c.on(Event::GameMode(true)), vec![Action::Stop]);
        c.on(Event::ConfigChanged {
            enabled: false,
            installed: true,
        });
        assert!(c.on(Event::GameMode(false)).is_empty());
        assert_eq!(c.state(), PawnioState::Disabled);
    }

    #[test]
    fn a_transient_read_failure_is_retried_after_the_backoff() {
        let mut c = initial(true, true);
        c.on(Event::StartRequested);
        c.on(Event::Connected);
        assert_eq!(
            c.on(Event::ReadFailed("timeout".into())),
            vec![Action::Stop]
        );
        assert_eq!(c.state(), PawnioState::Error);
        assert_eq!(c.last_error(), Some("timeout"));
        assert!(c.retry_pending());

        // The manager schedules the retry; the controller re-issues the launch.
        assert_eq!(c.on(Event::RetryDue), vec![Action::Launch]);
        assert_eq!(c.state(), PawnioState::Starting);
        assert!(!c.retry_pending());

        // A repeated RetryDue without a new failure does nothing.
        assert!(c.on(Event::RetryDue).is_empty());
    }

    #[test]
    fn a_read_failure_is_not_retried_while_game_mode_runs() {
        let mut c = initial(true, true);
        c.on(Event::StartRequested);
        c.on(Event::Connected);
        c.on(Event::GameMode(true));
        c.on(Event::ReadFailed("timeout".into()));
        assert!(c.retry_pending());

        // Ending Game Mode only resumes Game-Mode causes, not read failures.
        assert!(c.on(Event::GameMode(false)).is_empty());
        assert_eq!(c.state(), PawnioState::Error);

        // The pending read-failure retry still fires and is gated correctly.
        assert_eq!(c.on(Event::RetryDue), vec![Action::Launch]);
    }

    #[test]
    fn disabling_the_provider_stops_and_missing_pawnio_never_launches() {
        let mut c = initial(true, true);
        c.on(Event::StartRequested);
        c.on(Event::Connected);
        assert_eq!(
            c.on(Event::ConfigChanged {
                enabled: false,
                installed: true
            }),
            vec![Action::Stop]
        );
        assert_eq!(c.state(), PawnioState::Disabled);

        let mut c = initial(true, false);
        assert_eq!(c.state(), PawnioState::NotInstalled);
        assert_eq!(c.on(Event::StartRequested), Vec::<Action>::new());
        assert_eq!(c.state(), PawnioState::NotInstalled);
    }

    #[test]
    fn read_failure_reports_error_and_stops() {
        let mut c = initial(true, true);
        c.on(Event::StartRequested);
        c.on(Event::Connected);
        assert_eq!(
            c.on(Event::ReadFailed("timeout".into())),
            vec![Action::Stop]
        );
        assert_eq!(c.state(), PawnioState::Error);
        assert_eq!(c.last_error(), Some("timeout"));
    }
}
