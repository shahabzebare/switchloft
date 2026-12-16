//! The session state machine (spec M2-01, R1 to R3 and R9): what start, stop,
//! restart, logout, a new config and a [`Scenario`] do to a session, and the
//! `session.status` envelope that each change sends.
//!
//! A session passes through STARTING at once. What follows comes from a
//! script, the list of steps of a scenario: a session that is logged in goes
//! WORKING, and one that isn't asks for a QR code until the codes run out,
//! unless a scenario says otherwise. Steps wait for the mock clock or for the
//! user, so nothing changes by itself.
//!
//! Every method takes [`Live`], which holds the clock: the changes of one
//! call reach sockets together and in order.

use std::collections::VecDeque;

use serde_json::{Value, json};
use waha_types::SessionStatus;

use crate::scenarios::{self, Change, Failure, LOGGED_IN, Scenario, Step, UserAction};
use crate::state::{Live, Session};

/// The event every status change sends.
pub(crate) const STATUS_EVENT: &str = "session.status";

/// How many status changes an envelope lists (research receiving §4.1).
const HISTORY: usize = 3;

/// Where a session is in its life.
#[derive(Debug)]
pub(crate) struct Lifecycle {
    status: SessionStatus,
    /// `payload.data` of the last change.
    data: Value,
    /// The last [`HISTORY`] changes with their times in ms, oldest first.
    history: VecDeque<(SessionStatus, i64)>,
    /// The number of the current QR code; only SCAN_QR_CODE has one.
    qr: u8,
    /// What is still to come.
    script: Option<Script>,
}

#[derive(Debug)]
struct Script {
    steps: VecDeque<Step>,
    /// When the last step was taken, in ms: the next one counts from here.
    since_ms: i64,
}

impl Lifecycle {
    /// A session that has been in `status` since `since_ms`.
    pub(crate) fn new(status: SessionStatus, since_ms: i64) -> Self {
        Self {
            data: Value::Null,
            history: VecDeque::from([(status.clone(), since_ms)]),
            status,
            qr: 0,
            script: None,
        }
    }
}

impl Session {
    pub(crate) fn status(&self) -> &SessionStatus {
        &self.life.status
    }

    pub(crate) fn is(&self, status: &SessionStatus) -> bool {
        self.life.status == *status
    }

    /// `me` while the session is WORKING, else null: what envelopes and
    /// `GET …/me` show. `SessionInfo` shows the account of a stopped session
    /// too (research sessions §10, item 9).
    pub(crate) fn connected_me(&self) -> Value {
        self.me
            .clone()
            .filter(|_| self.is(&SessionStatus::Working))
            .unwrap_or_default()
    }

    /// The text of the current QR code, while there is one to scan.
    pub(crate) fn qr_code(&self) -> Option<String> {
        self.is(&SessionStatus::ScanQrCode)
            .then(|| format!("qr-{}", self.life.qr))
    }

    /// What the session is waiting for in `status`: the passkey challenge or
    /// the confirmation code. `None` in any other status.
    pub(crate) fn pending(&self, status: &SessionStatus) -> Option<Value> {
        self.is(status).then(|| self.life.data.clone())
    }

    /// Starts a STOPPED session; any other already runs, and is left alone.
    pub(crate) fn start(&mut self, live: &mut Live<'_>) {
        if self.is(&SessionStatus::Stopped) {
            let queued = live.take_scenario(&self.name);
            self.connect(queued, live);
        }
    }

    /// Stops the session, keeping its login and config.
    pub(crate) fn stop(&mut self, live: &mut Live<'_>) {
        self.life.script = None;
        if !self.is(&SessionStatus::Stopped) {
            self.set(SessionStatus::Stopped, Value::Null, live);
        }
    }

    /// Stops the session if it runs, then starts it.
    pub(crate) fn restart(&mut self, live: &mut Live<'_>) {
        self.stop(live);
        self.start(live);
    }

    /// Removes the login and keeps the config. A running session starts again
    /// from scratch.
    ///
    /// The seeded chats stay, although a real logout removes them: they stand
    /// for what WhatsApp syncs again after pairing.
    pub(crate) fn log_out(&mut self, live: &mut Live<'_>) {
        let running = !self.is(&SessionStatus::Stopped);
        self.stop(live);
        self.me = None;
        if running {
            self.start(live);
        }
    }

    /// Replaces the whole config. A session that isn't STOPPED restarts into
    /// the status it had (R2), and its script goes on as if nothing happened.
    pub(crate) fn replace_config(&mut self, config: Value, live: &mut Live<'_>) {
        self.config = config;
        if self.is(&SessionStatus::Stopped) {
            return;
        }
        let (status, data) = (self.life.status.clone(), self.life.data.clone());
        self.set(SessionStatus::Stopped, Value::Null, live);
        self.set(SessionStatus::Starting, Value::Null, live);
        self.set(status, data, live);
    }

    /// Plays `scenario` from the start, instead of whatever was going on.
    pub(crate) fn play(&mut self, scenario: Scenario, live: &mut Live<'_>) {
        if scenario == Scenario::Restricted && self.is(&SessionStatus::Working) {
            // The account gets restricted; its connection stays up.
            self.run(scenario.steps(), live);
        } else {
            self.connect(Some(scenario), live);
        }
    }

    /// Goes STARTING, then follows `scenario`, or without one does what a
    /// real session does.
    fn connect(&mut self, scenario: Option<Scenario>, live: &mut Live<'_>) {
        if scenario.is_some_and(Scenario::pairs) {
            self.me = None;
        }
        let steps = match scenario {
            Some(scenario) => scenario.steps(),
            None if self.me.is_some() => LOGGED_IN.to_vec(),
            None => Scenario::QrExpire.steps(),
        };
        self.life.script = None;
        self.set(SessionStatus::Starting, Value::Null, live);
        self.run(steps, live);
    }

    fn run(&mut self, steps: Vec<Step>, live: &mut Live<'_>) {
        self.life.script = Some(Script {
            steps: steps.into(),
            since_ms: live.now_ms(),
        });
        self.take_due_steps(live);
    }

    /// When the clock takes the next step, in ms. `None` while the script
    /// waits for the user, or is over.
    pub(crate) fn next_step_at(&self) -> Option<i64> {
        let script = self.life.script.as_ref()?;
        match script.steps.front()? {
            Step::After(seconds, _) => {
                Some(script.since_ms.saturating_add(i64::from(*seconds) * 1000))
            }
            Step::Wait(_) => None,
        }
    }

    /// Takes every step whose time has come.
    pub(crate) fn take_due_steps(&mut self, live: &mut Live<'_>) {
        while let Some(at) = self.next_step_at().filter(|at| *at <= live.now_ms()) {
            let Some(Step::After(_, change)) = self.take_step(at) else {
                return;
            };
            self.apply(change, live);
        }
    }

    /// The user did `action`. If the script waited for it, it goes on.
    pub(crate) fn user_did(&mut self, action: UserAction, live: &mut Live<'_>) {
        let waiting = self.life.script.as_ref().and_then(|s| s.steps.front());
        if waiting == Some(&Step::Wait(action)) {
            self.take_step(live.now_ms());
            self.take_due_steps(live);
        }
    }

    fn take_step(&mut self, at_ms: i64) -> Option<Step> {
        let script = self.life.script.as_mut()?;
        script.since_ms = at_ms;
        script.steps.pop_front()
    }

    fn apply(&mut self, change: Change, live: &mut Live<'_>) {
        match change {
            Change::Qr(number) => {
                self.life.qr = number;
                self.set(SessionStatus::ScanQrCode, Value::Null, live);
            }
            Change::PasskeyRequired => {
                let challenge = scenarios::passkey_challenge();
                self.set(SessionStatus::PasskeyRequired, challenge, live);
            }
            Change::PasskeyConfirmationRequired => {
                let code = scenarios::passkey_confirmation();
                self.set(SessionStatus::PasskeyConfirmationRequired, code, live);
            }
            Change::Working => {
                self.account();
                self.set(SessionStatus::Working, Value::Null, live);
            }
            Change::Failed(failure) => {
                if failure == Failure::LoggedOut {
                    self.me = None;
                }
                self.set(SessionStatus::Failed, failure.data(live.engine()), live);
            }
            Change::Timelock { active } => {
                self.restrict("reachoutTimelock", scenarios::timelock(active), live);
            }
            Change::Capping(capping) => {
                self.restrict("messageCapping", scenarios::capping(capping), live);
            }
        }
    }

    /// WORKING again, with `restriction` in `data` and in `me`.
    fn restrict(&mut self, field: &str, restriction: Value, live: &mut Live<'_>) {
        self.account()[field] = restriction.clone();
        self.set(SessionStatus::Working, json!({ field: restriction }), live);
    }

    /// The account, logging in if there is none.
    fn account(&mut self) -> &mut Value {
        self.me.get_or_insert_with(crate::seed::account)
    }

    /// Changes the status and sends its envelope (R8).
    fn set(&mut self, status: SessionStatus, data: Value, live: &mut Live<'_>) {
        if self.life.history.len() == HISTORY {
            self.life.history.pop_front();
        }
        self.life.history.push_back((status.clone(), live.now_ms()));
        self.life.status = status;
        self.life.data = data;
        let statuses: Vec<Value> = self
            .life
            .history
            .iter()
            .map(|(status, at)| json!({ "status": status.as_str(), "timestamp": at }))
            .collect();
        let payload = json!({
            "name": self.name,
            "status": self.life.status.as_str(),
            "statuses": statuses,
            "data": self.life.data,
        });
        live.send(self, STATUS_EVENT, payload);
    }
}
