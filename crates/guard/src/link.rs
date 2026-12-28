//! The side of the window and the tray icon.

use std::time::Duration;

use alefwall_core::{GUARD_NAME, GUARD_PIPE};
use alefwall_rules::Rule;
pub use alefwall_service::link::Trouble;
use alefwall_service::{end::End, link, who::Team};

use crate::{
    GUARD_FILE,
    wire::{App, LONGEST, Order, Reply, Status, read, write},
};

/// Applying many rules takes a moment.
const PATIENCE: Duration = Duration::from_secs(8);

pub struct Link(End);

/// Our programs, at the guard's pipe.
pub fn team() -> Option<Team> {
    Team::here().map(|team| Team { pipe: GUARD_PIPE.into(), ..team })
}

impl Link {
    pub fn open(team: &Team) -> Result<Self, Trouble> {
        link::connect(team, GUARD_FILE, GUARD_NAME).map(Self)
    }

    pub fn ask(&mut self, order: &Order) -> Result<Reply, Trouble> {
        self.0.send(&write(order), PATIENCE).map_err(|_| Trouble::Away)?;
        let reply = self.0.receive(LONGEST, PATIENCE).map_err(|_| Trouble::Away)?;
        read(&reply).ok_or(Trouble::Nonsense)
    }

    pub fn status(&mut self) -> Result<Status, Trouble> {
        match self.ask(&Order::Status)? {
            Reply::Status(status) => Ok(status),
            _ => Err(Trouble::Nonsense),
        }
    }

    pub fn rules(&mut self) -> Result<Vec<Rule>, Trouble> {
        let mut all = Vec::new();
        loop {
            match self.ask(&Order::Rules { from: all.len() as u32 })? {
                Reply::Rules { rules, more } if !more || !rules.is_empty() => {
                    all.extend(rules);
                    if !more {
                        return Ok(all);
                    }
                }
                _ => return Err(Trouble::Nonsense),
            }
        }
    }

    /// The apps that should be blocked, and can't be.
    pub fn unheld(&mut self) -> Result<Vec<App>, Trouble> {
        let mut all = Vec::new();
        loop {
            match self.ask(&Order::Unheld { from: all.len() as u32 })? {
                Reply::Unheld { apps, more } if !more || !apps.is_empty() => {
                    all.extend(apps);
                    if !more {
                        return Ok(all);
                    }
                }
                _ => return Err(Trouble::Nonsense),
            }
        }
    }
}
