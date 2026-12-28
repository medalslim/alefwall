//! What a filter engine has to do, whichever it is. Alefwall's other parts know only this, so
//! another engine can take the place of the first one without changing them.

pub mod pretend;

use std::{collections::BTreeMap, fmt};

use alefwall_rules::{Essential, File, Mode, Program, Rules, Service, Verdict, small as small_letters};

/// Everything the engine should do, complete. It never gets single changes, so what it does
/// can't drift away from the rules.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// What happens to programs that are in neither list.
    pub others_blocked: bool,
    /// By path in small letters, so that no file is in it twice.
    allow: BTreeMap<String, File>,
    block: BTreeMap<String, File>,
    /// Services to block, each in the program that it shares with others.
    services: Vec<(File, Service)>,
    /// Never to be blocked, also not under another name.
    never: Vec<File>,
}

impl Plan {
    /// `seen` are programs that were online or installed lately, with their publishers. New
    /// versions of an app are found among them.
    pub fn new(rules: &Rules, seen: &[Program], essential: &Essential) -> Self {
        let mut plan = Self { others_blocked: rules.mode == Mode::AskFirst, ..Self::default() };
        if rules.mode == Mode::Off {
            return plan;
        }
        let small = |file: &File| small_letters(file.path());
        for file in rules.iter().filter(|rule| rule.action == alefwall_rules::Action::Block).map(|rule| &rule.file) {
            plan.block.insert(small(file), file.clone());
        }
        for program in seen {
            match rules.decide(*program, essential) {
                Verdict::Block => _ = plan.block.insert(small(program.file), program.file.clone()),
                Verdict::Allow if plan.others_blocked => _ = plan.allow.insert(small(program.file), program.file.clone()),
                // The others are blocked anyway in that mode, until there is an answer.
                Verdict::Allow | Verdict::Ask => {}
            }
        }
        plan.never = essential.files().collect();
        for file in essential.files() {
            plan.block.remove(&small(&file));
            if plan.others_blocked {
                plan.allow.insert(small(&file), file);
            }
        }
        plan
    }

    pub fn allowed(&self) -> impl Iterator<Item = &File> {
        self.allow.values()
    }

    pub fn blocked(&self) -> impl Iterator<Item = &File> {
        self.block.values()
    }

    pub fn services(&self) -> &[(File, Service)] {
        &self.services
    }

    /// For the privacy shield. It counts more than a rule that lets the program through.
    pub fn block_program(&mut self, file: File) {
        self.allow.remove(&small_letters(file.path()));
        self.block.insert(small_letters(file.path()), file);
    }

    pub fn block_service(&mut self, shared: File, service: Service) {
        self.services.push((shared, service));
    }

    pub fn never(&self) -> &[File] {
        &self.never
    }

    /// Leaves out the blocks that `keep` says no to.
    pub fn block_only(&mut self, keep: impl Fn(&File) -> bool) {
        self.block.retain(|_, file| keep(file));
    }

    /// Blocks this file too if another version of the same app is blocked.
    pub fn block_with_its_app(&mut self, file: File) {
        if self.block.values().any(|other| other.same_app(&file)) {
            self.block.entry(small_letters(file.path())).or_insert(file);
        }
    }

    /// Each block goes to the file that `to` names, or away.
    pub fn block_instead(&mut self, to: impl Fn(&File) -> Option<File>) {
        self.block = std::mem::take(&mut self.block).values().filter_map(to).map(|file| (small_letters(file.path()), file)).collect();
    }

    /// Nothing to do, so nothing of ours has to be in Windows either.
    pub fn is_nothing(&self) -> bool {
        !self.others_blocked && self.block.is_empty() && self.services.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Windows' own number for it.
    Windows(u32),
    NotAllowed,
    /// Windows' filtering service does not run.
    NotThere,
}

impl fmt::Display for Problem {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Windows(code) => write!(to, "Windows said no (0x{code:08X})"),
            Self::NotAllowed => to.write_str("Alefwall isn't allowed to filter"),
            Self::NotThere => to.write_str("Windows' filtering service isn't running"),
        }
    }
}

/// A blocked program tried to connect. Not where to, because nobody needs to know that here.
#[derive(Clone, Debug, PartialEq)]
pub struct Tried {
    pub file: File,
    /// Whose program it was, as Windows' number for that account. Empty if Windows didn't say.
    pub user: String,
    pub times: u32,
    /// The last time, in seconds since 1970.
    pub last: u64,
}

/// Three things every engine has to keep to:
/// - All or nothing. If `apply` fails, what was there before still holds.
/// - Loopback, and what the PC needs to get its address, always pass.
/// - Nothing stays behind when it is dropped or its process ends.
///
/// It may only block. It never forces something through that another firewall or a VPN blocks.
pub trait FilterEngine {
    /// Gives back the programs that it could not block. One of those never stops the others.
    fn apply(&mut self, plan: &Plan) -> Result<Vec<File>, Problem>;

    /// Takes away everything of ours.
    fn clear(&mut self) -> Result<(), Problem>;

    /// How many of our filters the engine itself says are there. Asked, not remembered. An
    /// error means that it lost them itself, such as after it was restarted.
    fn count(&self) -> Result<usize, Problem>;

    /// Whether there is an engine to give something to. Costs next to nothing, unlike `count`,
    /// which looks through the filters of the whole PC.
    fn answers(&self) -> Result<(), Problem>;

    /// Whether what was given still seems to be there. Quick, so that it can be asked all the
    /// time. After a no, `count` says what happened.
    fn holds(&self) -> bool {
        true
    }

    /// What was stopped since the last time this was asked. Only for people to look at, so an
    /// engine that can't tell says nothing.
    fn tried(&mut self) -> Vec<Tried> {
        Vec::new()
    }
}
