//! An engine that filters nothing. For tests of everything around the real one.

use std::{cell::Cell, net::IpAddr};

use alefwall_rules::File;

use crate::{FilterEngine, Plan, Problem, Tried};

#[derive(Default)]
pub struct Pretend {
    plan: Option<Plan>,
    /// The next call fails with this.
    pub fail: Option<Problem>,
    pub applied: usize,
    /// Windows' filtering service doesn't run.
    pub down: bool,
    /// It was restarted, and what we had there is gone.
    pub lost: bool,
    /// Can't be blocked.
    pub refuse: Vec<File>,
    pub tried: Vec<Tried>,
    /// Every blocked program tries again and again.
    pub restless: bool,
    /// How often it had to look through all filters.
    pub counted: Cell<usize>,
}

impl Pretend {
    /// What a restart of Windows' filtering service does to a session.
    pub fn restarted(&mut self, down: bool) {
        (self.plan, self.lost, self.down) = (None, true, down);
    }

    /// Whether this service would be stopped. The others in the same program never are.
    pub fn stops_service(&self, name: &str) -> bool {
        self.plan.as_ref().is_some_and(|plan| plan.services.iter().any(|(_, one)| one.name == name))
    }

    /// What would happen to a connection.
    pub fn passes(&self, file: &File, to: IpAddr) -> bool {
        let Some(plan) = &self.plan else { return true };
        let small = alefwall_rules::small(file.path());
        to.is_loopback() || !plan.block.contains_key(&small) && (!plan.others_blocked || plan.allow.contains_key(&small))
    }
}

impl FilterEngine for Pretend {
    fn apply(&mut self, plan: &Plan) -> Result<Vec<File>, Problem> {
        if self.down || self.lost {
            return Err(Problem::NotThere);
        }
        if let Some(problem) = self.fail.take() {
            return Err(problem);
        }
        let mut done = plan.clone();
        done.block_only(|file| !self.refuse.contains(file));
        self.plan = (!plan.is_nothing()).then_some(done);
        self.applied += 1;
        Ok(plan.blocked().filter(|file| self.refuse.contains(file)).cloned().collect())
    }

    fn clear(&mut self) -> Result<(), Problem> {
        if let Some(problem) = self.fail.take() {
            return Err(problem);
        }
        (self.plan, self.lost) = (None, false);
        if self.down { Err(Problem::NotThere) } else { Ok(()) }
    }

    fn tried(&mut self) -> Vec<Tried> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
        let all = self.plan.iter().filter(|_| self.restless).flat_map(Plan::blocked);
        let more: Vec<_> = all.map(|file| Tried { file: file.clone(), user: String::new(), times: 1, last: now }).collect();
        self.tried.drain(..).chain(more).collect()
    }

    fn holds(&self) -> bool {
        !self.down && !self.lost && self.plan.is_some()
    }

    fn answers(&self) -> Result<(), Problem> {
        if self.down || self.lost { Err(Problem::NotThere) } else { Ok(()) }
    }

    fn count(&self) -> Result<usize, Problem> {
        self.counted.set(self.counted.get() + 1);
        if self.down || self.lost {
            return Err(Problem::NotThere);
        }
        Ok(self.plan.as_ref().map_or(0, |plan| plan.allow.len() + plan.block.len() + plan.services.len() + usize::from(plan.others_blocked)))
    }
}
