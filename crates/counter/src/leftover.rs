//! Windows keeps a counting session until somebody ends it. When a helper is ended by force,
//! its session stays, and the next helper has to end it first.

/// The helper's session. Only a session with exactly this name, or the next, is ever ended.
pub const NAME: &str = "Alefwall data counter";

/// The service's session.
pub const WATCHER: &str = "Alefwall watcher";

/// Windows' answer when a session with this name is there already.
pub const THERE_ALREADY: u32 = 183;

/// Begins a session, and gives Windows' last answer. If ours is there already, it is ended
/// first. Windows may need a moment for that, so it is tried a few times.
pub fn begin_anew(mut begin: impl FnMut() -> u32, mut stop: impl FnMut(), mut wait: impl FnMut()) -> u32 {
    let mut answer = begin();
    for _ in 0..5 {
        if answer != THERE_ALREADY {
            break;
        }
        stop();
        wait();
        answer = begin();
    }
    answer
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// Stands in for Windows: the names of its sessions, and how many looks an ended one
    /// stays for.
    struct Windows {
        sessions: Vec<(&'static str, u32)>,
        stops: u32,
    }

    fn try_with(sessions: &[(&'static str, u32)]) -> (u32, Vec<&'static str>, u32) {
        let windows = RefCell::new(Windows { sessions: sessions.to_vec(), stops: 0 });
        let begin = || {
            let sessions = &mut windows.borrow_mut().sessions;
            if sessions.iter().any(|s| s.0 == NAME) {
                return THERE_ALREADY;
            }
            sessions.push((NAME, 0));
            0
        };
        let stop = || {
            let mut windows = windows.borrow_mut();
            windows.stops += 1;
            windows.sessions.retain_mut(|s| {
                let stays = s.0 != NAME || s.1 > 0;
                s.1 = s.1.saturating_sub(1);
                stays
            });
        };
        let answer = begin_anew(begin, stop, || ());
        let windows = windows.into_inner();
        (answer, windows.sessions.iter().map(|s| s.0).collect(), windows.stops)
    }

    #[test]
    fn only_our_own_leftover_is_ended() {
        let others = [("Eventlog-Security", 0), ("Alefwall data counter 2", 0), ("Alefwall", 0)];
        let names = |sessions: &[(&'static str, u32)]| sessions.iter().map(|s| s.0).chain([NAME]).collect::<Vec<_>>();
        // Nothing left over: nothing is ended.
        assert_eq!(try_with(&others), (0, names(&others), 0));
        let with_ours = |looks| [&others[..], &[(NAME, looks)]].concat();
        assert_eq!(try_with(&with_ours(0)), (0, names(&others), 1));
        // Windows takes a moment to end it.
        assert_eq!(try_with(&with_ours(2)), (0, names(&others), 3));
    }

    #[test]
    fn it_gives_up_when_windows_never_ends_it() {
        let (answer, _, stops) = try_with(&[(NAME, 100)]);
        assert_eq!((answer, stops), (THERE_ALREADY, 5));
    }

    #[test]
    fn another_answer_ends_nothing() {
        let answer = begin_anew(|| 5, || panic!("must not end anything"), || ());
        assert_eq!(answer, 5);
    }

    /// The real code can't run without administrator rights, so its text is checked: one
    /// place that ends a session, always by the name it was given, and that is one of ours.
    #[test]
    fn the_real_code_ends_a_session_only_by_our_name() {
        let code = include_str!("session.rs");
        assert_eq!(code.matches("EVENT_TRACE_CONTROL_STOP)").count(), 1);
        assert_eq!(code.matches("ControlTraceW(").count(), 2, "the other one only asks");
        assert!(code.contains("&raw mut now.of, EVENT_TRACE_CONTROL_QUERY)"));
        assert!(code.contains("ControlTraceW(CONTROLTRACE_HANDLE::default(), name, "));
        assert!(include_str!("events.rs").contains("session::Events::start(NAME, "));
        assert!(!code.contains("QueryAllTraces") && !code.contains("StopTrace"));
    }
}
