//! Tells a refusal that passes from one that is meant. Windows and macOS have the same answer for both.

use std::io::{Error, Result};
use std::time::{Duration, Instant};

/// How long a file or a folder may disappear before somebody looks for the reason.
const DISAPPEARING: Duration = Duration::from_secs(1);

/// What the error alone says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Refusal {
    /// Another process has the file open.
    InUse,
    /// It is not allowed, or the file or its folder is being removed.
    Unclear,
    Meant,
}

impl Refusal {
    pub(super) fn of(error: &Error) -> Refusal {
        let system = std::env::consts::OS;
        #[cfg(test)]
        let system = tests::SYSTEM.get().unwrap_or(system);
        Refusal::read(error.raw_os_error(), system)
    }

    fn read(code: Option<i32>, system: &str) -> Refusal {
        const ACCESS_DENIED: i32 = 5;
        const USED_BY_ANOTHER_PROCESS: i32 = 32;
        const INVALID_ARGUMENT: i32 = 22;
        match (system, code) {
            ("windows", Some(USED_BY_ANOTHER_PROCESS)) => Refusal::InUse,
            ("windows", Some(ACCESS_DENIED)) | ("macos", Some(INVALID_ARGUMENT)) => Refusal::Unclear,
            _ => Refusal::Meant,
        }
    }
}

/// True if a second look has another answer, because the file or the folder is removed now.
pub(super) fn has_passed<T>(error: &Error, look_again: impl FnOnce() -> Result<T>) -> bool {
    let is_unclear = |error: &Error| Refusal::of(error) == Refusal::Unclear;
    is_unclear(error) && !look_again().is_err_and(|again| is_unclear(&again))
}

/// What was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Step {
    Create,
    Open,
}

/// What to do after a refusal.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Advice {
    TryAgain,
    LookForReason,
    Believe,
}

/// Remembers how long the same step was refused without a break.
pub(super) struct Patience {
    longest: Duration,
    refused: Option<(Step, Instant)>,
}

impl Patience {
    /// `wait` is the time for everything together.
    pub(super) fn new(wait: Duration) -> Patience {
        Patience {
            longest: DISAPPEARING.min(wait),
            refused: None,
        }
    }

    /// For every answer that is no refusal.
    pub(super) fn renew(&mut self) {
        self.refused = None;
    }

    pub(super) fn after(&mut self, step: Step, refusal: Refusal, now: Instant) -> Advice {
        let before = self.refused.take().filter(|(refused, _)| *refused == step);
        match refusal {
            Refusal::Meant => Advice::Believe,
            Refusal::InUse => Advice::TryAgain,
            Refusal::Unclear => {
                let (_, since) = before.unwrap_or((step, now));
                if now.duration_since(since) >= self.longest {
                    return Advice::LookForReason;
                }
                self.refused = Some((step, since));
                Advice::TryAgain
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io::ErrorKind;

    thread_local! {
        /// Lets a test give the answers of another system.
        pub(in crate::files) static SYSTEM: Cell<Option<&'static str>> = const { Cell::new(None) };
    }

    const BUSY: i32 = 32;
    const DENIED: i32 = 5;

    /// The advice after each refusal of Windows. The times are milliseconds.
    fn advice(refusals: &[(u64, Step, i32)]) -> Vec<Advice> {
        let start = Instant::now();
        let mut patience = Patience::new(Duration::from_secs(30));
        let refusals = refusals.iter().map(|(time, step, code)| {
            let now = start + Duration::from_millis(*time);
            patience.after(*step, Refusal::read(Some(*code), "windows"), now)
        });
        refusals.collect()
    }

    #[test]
    fn every_system_has_its_own_answers() {
        for (system, code, expected) in [
            ("windows", BUSY, Refusal::InUse),
            ("windows", DENIED, Refusal::Unclear),
            ("windows", 22, Refusal::Meant),
            ("macos", 22, Refusal::Unclear),
            ("macos", 13, Refusal::Meant),
            ("linux", 13, Refusal::Meant),
            ("linux", 22, Refusal::Meant),
            ("linux", DENIED, Refusal::Meant),
        ] {
            assert_eq!(Refusal::read(Some(code), system), expected, "{code} on {system}");
        }
        assert_eq!(Refusal::read(None, "windows"), Refusal::Meant);
    }

    #[test]
    fn a_second_look_tells_if_a_refusal_has_passed() {
        SYSTEM.set(Some("windows"));
        let error = |code| Error::from_raw_os_error(code);
        assert!(has_passed(&error(DENIED), || Ok(())));
        assert!(has_passed(&error(DENIED), || Err::<(), _>(ErrorKind::NotFound.into())));
        assert!(!has_passed(&error(DENIED), || Err::<(), _>(error(DENIED))));
        assert!(!has_passed(&error(BUSY), || Ok(())));
        SYSTEM.set(Some("linux"));
        assert!(!has_passed(&error(DENIED), || Ok(())));
    }

    #[test]
    fn the_time_in_which_others_work_is_no_refusal() {
        use Advice::TryAgain;
        let found = advice(&[
            (0, Step::Open, BUSY),
            (900, Step::Open, BUSY),
            (1800, Step::Create, DENIED),
            (1820, Step::Open, BUSY),
            (2700, Step::Open, DENIED),
            (2900, Step::Open, BUSY),
            (3600, Step::Open, DENIED),
        ]);
        assert_eq!(found, [TryAgain; 7]);
    }

    #[test]
    fn a_long_refusal_needs_a_reason_and_later_another_one() {
        use Advice::{LookForReason, TryAgain};
        let found = advice(&[
            (0, Step::Create, DENIED),
            (999, Step::Create, DENIED),
            (1000, Step::Create, DENIED),
            (1020, Step::Create, DENIED),
            (2019, Step::Create, DENIED),
            (2020, Step::Create, DENIED),
        ]);
        assert_eq!(
            found,
            [TryAgain, TryAgain, LookForReason, TryAgain, TryAgain, LookForReason]
        );
    }

    #[test]
    fn two_steps_have_two_reasons() {
        use Advice::{LookForReason, TryAgain};
        let found = advice(&[
            (0, Step::Create, DENIED),
            (990, Step::Create, DENIED),
            (1010, Step::Open, DENIED),
            (2000, Step::Open, DENIED),
            (2010, Step::Open, DENIED),
        ]);
        assert_eq!(found, [TryAgain, TryAgain, TryAgain, TryAgain, LookForReason]);
    }

    #[test]
    fn whoever_waits_only_shortly_looks_for_the_reason_at_once() {
        let mut patience = Patience::new(Duration::ZERO);
        let found = patience.after(Step::Create, Refusal::Unclear, Instant::now());
        assert_eq!(found, Advice::LookForReason);
    }
}
