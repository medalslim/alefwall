//! The messages, as JSON. One order, one reply. Anything that is not exactly right is refused.

use alefwall_rules::{File, Mode, Refused, Rule, Shield};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// Room for a file with rules, whose quotes and backslashes take two bytes each.
pub const LONGEST: usize = 2 * alefwall_rules::MOST_BYTES + 4096;
/// The most apps that one question of Windows can unblock.
pub const MOST_UNBLOCKED: usize = 100;
/// The longest pause, in minutes.
pub const LONGEST_PAUSE: u32 = 24 * 60;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Order {
    Status,
    /// The rules from this one on, as many as fit.
    Rules { from: u32 },
    /// The apps that should be blocked, and can't be, from this one on.
    Unheld { from: u32 },
    /// The apps that tried to connect lately and were stopped.
    Stopped,
    ForgetStopped,
    /// All of them or none. To let an app through again is one of the big ones. `sure` is that
    /// the person was told what blocking a VPN's program does, and wants it.
    Block { apps: Vec<App>, #[serde(default)] sure: bool },
    /// Not a rule that blocks.
    Forget { file: File },
    /// Not to Off. That is one of the big ones.
    TurnOn { mode: Mode },
    /// Everything still works since blocking was turned on, so it stays on.
    Confirm,
    /// It doesn't, or the person doesn't want it after all. Only before it was confirmed, so
    /// Windows doesn't ask.
    TakeBack,
    Resume,
    /// Turns these parts of the privacy shield on, and blocking too if it was off.
    Shield(Shield),
    /// Something that Windows has to ask about. Nothing happens before it did.
    Propose(Big),
    /// What exactly was proposed, to show it once more after Windows has asked. Only for a
    /// program with administrator rights.
    Ask { number: u32 },
    /// Windows has asked. Counts only from a program with administrator rights.
    Approve { number: u32 },
    /// The rules to export, once that was approved.
    Fetch { number: u32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Big {
    TurnOff,
    /// The short one, once an hour.
    Pause,
    PauseFor { minutes: u32 },
    Import { text: String },
    Export,
    /// Lets these apps through again, all with one question.
    Unblock { apps: Vec<App> },
    /// Blocks some that need care. `sure` is as in the order.
    Block { apps: Vec<App>, sure: bool },
    /// Forget all rules. The privacy shield stays.
    Wipe,
    /// Turns these parts of the privacy shield off.
    Unshield(Shield),
    /// What an administrator does with one click. For other accounts Windows asks about it, and
    /// the guard makes these out of the plain orders.
    TurnOn,
    Resume,
    Shield(Shield),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub name: String,
    pub file: File,
}

/// An app that was stopped. Only kept in memory, and never where it wanted to go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stop {
    pub name: String,
    pub file: File,
    pub times: u32,
    /// Seconds since the last time.
    pub ago: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Off,
    On,
    /// Seconds until blocking is back.
    Paused(u64),
    /// It should block, and can't.
    Problem,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Notice {
    /// The rules could not be read, and the version before was used.
    OlderRules,
    LostRules,
    /// Some of them were damaged. The others are used.
    SomeRules,
    /// A later Alefwall wrote the rules.
    NewerRules,
    /// The emergency reset was used, so it turned itself off.
    WasReset,
    /// The emergency reset is missing, so it turned itself off.
    NoReset,
    /// Blocking was turned on, and nobody said that everything still works. So it is off again.
    Unconfirmed,
    /// Somebody turned blocking off again before it was confirmed.
    TakenBack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub state: State,
    pub mode: Mode,
    pub rules: u32,
    /// How many of them block an app.
    pub blocks: u32,
    /// How many of those can't be blocked.
    pub unheld: u32,
    /// Seconds until the short pause works again. 0 is now.
    pub pause_in: u64,
    /// Blocking was just turned on, and turns itself off in so many seconds if nobody confirms it.
    pub unconfirmed: Option<u64>,
    /// Whoever asks this may confirm it.
    pub may_confirm: bool,
    pub notice: Option<Notice>,
    /// What is chosen. It holds while blocking is on.
    pub shield: Shield,
    /// The parts of it that aren't on this PC or can't be blocked.
    pub shield_loose: Shield,
    /// This account is no administrator's, so Windows asks before every change.
    pub always_asks: bool,
}

impl Status {
    /// There were rules, and they can't be used.
    pub fn unread(&self) -> bool {
        matches!(self.notice, Some(Notice::LostRules | Notice::NewerRules))
    }
}

/// What an import would do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    pub new: u32,
    pub changed: u32,
    pub same: u32,
    pub skipped: u32,
    /// How many of the new and changed ones let an app through.
    pub allows: u32,
    /// How many of them block what looks like a VPN.
    pub vpns: u32,
    /// How many of them block a part of Windows or what protects the PC.
    pub careful: u32,
}

/// Something that was proposed, as the guard itself understands it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub what: Asks,
    /// How many apps are blocked now.
    pub blocked: u32,
    /// What can go online again after it.
    pub frees: Vec<File>,
    /// What needs care, and will be blocked.
    pub blocks: Vec<File>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Asks {
    TurnOff,
    Pause,
    PauseFor { minutes: u32 },
    Import(Summary),
    Export,
    Unblock,
    /// At least one of them needs care.
    Block,
    BlockApp,
    Wipe,
    Unshield(Shield),
    TurnOn,
    Resume,
    Shield(Shield),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Reply {
    Status(Status),
    Rules { rules: Vec<Rule>, more: bool },
    /// With the files of their rules.
    Unheld { apps: Vec<App>, more: bool },
    /// The latest first.
    Stopped(Vec<Stop>),
    Done,
    /// What to name when Windows is asked.
    Number { number: u32, import: Option<Summary> },
    Question(Question),
    Text(String),
    No(No),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum No {
    /// Windows has to ask first.
    NotAllowed,
    /// Windows, the VPN or Alefwall itself needs this app.
    Essential,
    /// It is a part of Defender or Windows Update.
    Protects,
    /// It looks like a VPN's program. Without it the PC may be offline, so the person has to
    /// be told that first.
    Vpn,
    /// It is part of Windows or protects the PC, so Windows has to ask before it is blocked.
    Care,
    TooMany,
    /// More new blocks in one minute than a person makes.
    TooFast,
    /// Seconds until the short pause works again.
    TooSoon(u64),
    /// The disk did not take it, so nothing has changed.
    NotSaved,
    /// The file with rules was not taken.
    Import(Refused),
    /// Too long ago, or never proposed.
    Unknown,
    /// Not something that can be done.
    Nonsense,
}

pub fn write<T: Serialize>(message: &T) -> Vec<u8> {
    serde_json::to_vec(message).expect("messages are plain data")
}

pub fn read<T: DeserializeOwned>(message: &[u8]) -> Option<T> {
    serde_json::from_slice(message).ok()
}

#[cfg(test)]
mod tests {
    use alefwall_rules::Action;

    use super::*;

    fn orders() -> Vec<Order> {
        let file = File::new("C:\\Größe\\\u{1F600} a.exe").unwrap();
        vec![
            Order::Status, Order::Unheld { from: 2 }, Order::Stopped, Order::ForgetStopped, Order::Rules { from: 3 }, Order::Block { apps: vec![App { name: "\"A\"".into(), file: file.clone() }], sure: true }, Order::Forget { file: file.clone() },
            Order::Propose(Big::Unblock { apps: vec![App { name: "A".into(), file: file.clone() }] }),
            Order::Propose(Big::Block { apps: vec![App { name: "A".into(), file }], sure: true }),
            Order::TurnOn { mode: Mode::AskFirst }, Order::Propose(Big::Pause), Order::Confirm, Order::TakeBack, Order::Resume, Order::Ask { number: 7 }, Order::Propose(Big::TurnOff), Order::Propose(Big::PauseFor { minutes: 60 }),
            Order::Propose(Big::Import { text: "{}".into() }), Order::Propose(Big::Export), Order::Propose(Big::Wipe), Order::Propose(Big::TurnOn), Order::Propose(Big::Resume), Order::Propose(Big::Shield(Shield { widgets: true, ..Shield::default() })), Order::Shield(Shield { widgets: true, ..Shield::default() }), Order::Propose(Big::Unshield(Shield { search: true, ..Shield::default() })), Order::Approve { number: 7 }, Order::Fetch { number: 7 },
        ]
    }

    #[test]
    fn messages_arrive_as_they_were_sent() {
        for order in orders() {
            assert_eq!(read(&write(&order)), Some(order));
        }
        let status = Status { state: State::Paused(12), mode: Mode::BlockChosen, rules: 2, blocks: 1, unheld: 1, pause_in: 3300, unconfirmed: Some(42), may_confirm: true, notice: Some(Notice::WasReset), shield: Shield { reports: true, ..Shield::default() }, shield_loose: Shield::default(), always_asks: true };
        let rule = Rule { name: "A".into(), file: File::new(r"C:\a.exe").unwrap(), publisher: Some("B".into()), action: Action::Allow };
        for reply in [
            Reply::Status(status), Reply::Rules { rules: vec![rule], more: true }, Reply::Unheld { apps: vec![App { name: "A".into(), file: File::new(r"C:\a.exe").unwrap() }], more: true }, Reply::Done, Reply::Number { number: 1, import: Some(Summary::default()) },
            Reply::Stopped(vec![Stop { name: "A".into(), file: File::new(r"C:\a.exe").unwrap(), times: 3, ago: 61 }]),
            Reply::Question(Question { what: Asks::Import(Summary::default()), blocked: 1, frees: vec![File::new(r"C:\a.exe").unwrap()], blocks: Vec::new() }),
            Reply::Text("x\n".into()), Reply::No(No::TooSoon(5)), Reply::No(No::Import(Refused::Newer)),
        ] {
            assert_eq!(read(&write(&reply)), Some(reply));
        }
    }

    #[test]
    fn anything_else_is_refused() {
        for bad in [
            "", "{}", "null", "\"stop\"", "\"status\" 1", r#"{"rules":{"from":-1}}"#, r#"{"rules":{"from":1,"to":2}}"#, r#"{"turn-on":{"mode":"everything"}}"#,
            r#"{"forget":{"file":"\\\\server\\a.exe"}}"#, r#"{"block":{"apps":[{"name":"a"}]}}"#, r#"{"propose":"install"}"#, r#"{"status":null,"pause":null}"#,
        ] {
            assert_eq!(read::<Order>(bad.as_bytes()), None, "{bad}");
        }
        let short = r#"{"block":{"apps":[{"name":"a","file":"C:\\a.exe"}]}}"#;
        assert!(matches!(read::<Order>(short.as_bytes()), Some(Order::Block { sure: false, .. })), "never sure unless it was said");
        for order in orders() {
            let whole = write(&order);
            assert!((0..whole.len()).all(|end| read::<Order>(&whole[..end]).is_none()));
        }
    }
}
