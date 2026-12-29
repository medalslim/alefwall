//! What Windows asked about when somebody chose "Stop other devices connecting" or "Allow again"
//! for an app. It says once more exactly which rules of Windows Firewall change, and then does
//! that. It runs only for this, and has nothing to do with the service.

use std::{process::ExitCode, thread, time::Duration};

use alefwall_core::inbound;
use alefwall_guard::{ask::DECLINED, essential, inward::{self, Done, Notes, Raw, Wall, ended}};
use alefwall_rules::File;

use crate::question;

/// Rules on one page of the question.
const ON_A_PAGE: usize = 6;
/// Windows usually answers at once. After so many seconds it isn't waited for.
const PATIENCE: Duration = Duration::from_secs(60);

/// One line for each program that Alefwall stopped, for the removal to ask about.
pub fn list(notes: Option<Notes>) -> ExitCode {
    let Some(off) = notes.and_then(|notes| notes.read()) else { return ExitCode::from(ended::FAILED) };
    off.programs().iter().for_each(|file| println!("{}", file.path()));
    // The installer sees only this number.
    if off.is_empty() { ExitCode::from(ended::NOTHING) } else { ExitCode::SUCCESS }
}

#[cfg(not(feature = "trial"))]
pub fn change(what: &str, path: Option<&str>) -> ExitCode {
    use alefwall_guard::wall::Windows;
    use alefwall_service::{fence, home};
    if !question::is_administrator() {
        return ExitCode::from(ended::FAILED);
    }
    let Some(root) = home::root().filter(|root| fence::is_ours(root)) else {
        // Without our folder there is nothing of ours to turn on again.
        return ExitCode::from(if what == inward::ALLOW_ALL { ended::NOTHING } else { ended::FAILED });
    };
    if what == inward::STOP && fence::make_open(&root.join(inward::FOLDER)).is_err() {
        return ExitCode::from(ended::FAILED);
    }
    ExitCode::from(run(&mut Windows::default(), &Notes::new(&root), what, path))
}

/// For tests: made-up rules in a file, and no question.
#[cfg(feature = "trial")]
pub fn practise(what: &str, path: Option<&str>, folder: &str) -> ExitCode {
    let folder = std::path::Path::new(folder);
    let _ = std::fs::create_dir_all(folder.join(inward::FOLDER));
    ExitCode::from(run(&mut InAFile(folder.join("firewall.txt")), &Notes::practice(folder), what, path))
}

fn run(wall: &mut impl Wall, notes: &Notes, what: &str, path: Option<&str>) -> u8 {
    let file = path.and_then(File::new);
    if file.is_none() && what != inward::ALLOW_ALL {
        return ended::NEVER;
    }
    let done = if let (inward::STOP, Some(file)) = (what, &file) {
        if inward::never(file, essential().as_ref()).is_some() {
            return ended::NEVER;
        }
        let Some(rules) = wall.rules() else { return ended::FAILED };
        let mine = inward::of_program(&rules, file);
        if mine.is_empty() {
            return ended::NOTHING;
        }
        if !wanted(stopping(file, &mine)) {
            return DECLINED;
        }
        end_in_time();
        inward::stop(wall, notes, file, &mine)
    } else {
        let Some(off) = notes.read() else { return ended::FAILED };
        let files = off.programs().into_iter().filter(|one| file.as_ref().is_none_or(|file| file == one)).collect::<Vec<_>>();
        if files.is_empty() {
            return ended::NOTHING;
        }
        if !wanted(question::listed("Let other devices connect to this again?\n\nIt turns on the rules of Windows Firewall that Alefwall turned off, and no others.", &files)) {
            return DECLINED;
        }
        end_in_time();
        inward::allow(wall, notes, file.as_ref())
    };
    done.map_or(ended::FAILED, Done::code)
}

fn wanted(pages: Vec<String>) -> bool {
    // The emergency reset and the removal have asked already.
    cfg!(feature = "trial") || question::started_by_an_administrator() || question::yes(pages)
}

/// Everything is written down before it is changed, so it can end at any moment.
fn end_in_time() {
    thread::spawn(|| {
        thread::sleep(PATIENCE);
        std::process::exit(i32::from(ended::FAILED));
    });
}

fn stopping(file: &File, rules: &[Raw]) -> Vec<String> {
    let all = rules.len().div_ceil(ON_A_PAGE);
    let short = |text: &str| if text.chars().count() > 80 { text.chars().take(80).collect::<String>() + "…" } else { text.into() };
    rules.chunks(ON_A_PAGE).enumerate().map(|(at, rules)| {
        let of = if all > 1 { format!(" ({} of {all})", at + 1) } else { String::new() };
        let lines: Vec<_> = rules.iter().map(|rule| {
            let name = if rule.name().is_empty() { "A rule without a name" } else { rule.name() };
            question::plain(&format!("{}\n{}", short(name), short(&inbound::about(&rule.text))))
        }).collect();
        format!(
            "Stop other devices connecting to this app?{of}\n\n{}\n\nThis turns off its own rules in Windows Firewall:\n\n{}\n\nThe app, or others from the same maker, may stop working. \"Allow again\" in Alefwall turns the rules on again.",
            question::plain(file.path()), lines.join("\n\n")
        )
    }).collect()
}

#[cfg(feature = "trial")]
struct InAFile(std::path::PathBuf);

#[cfg(feature = "trial")]
impl Wall for InAFile {
    fn rules(&self) -> Option<Vec<Raw>> {
        std::fs::read_to_string(&self.0).ok()?.lines().map(|line| line.split_once('\t').map(|(id, text)| Raw { id: id.into(), text: text.into() })).collect()
    }

    fn switch(&mut self, id: &str, on: bool) -> bool {
        let Some(mut all) = self.rules() else { return false };
        let Some(one) = all.iter_mut().find(|one| one.id == id) else { return false };
        one.text = if on { inbound::turned_on(&one.text) } else { one.text.replace("Active=TRUE", "Active=FALSE") };
        std::fs::write(&self.0, all.iter().map(|raw| format!("{}\t{}\n", raw.id, raw.text)).collect::<String>()).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_names_every_rule() {
        let file = File::new(r"C:\Apps\Talk\talk.exe").unwrap();
        let rules: Vec<_> = (0..14).map(|n| Raw { id: format!("r{n}"), text: format!("v2.33|Active=TRUE|Dir=In|Action=Allow|Protocol=17|LPort={}|App=x|Name=Rule {n}|", 100 + n) }).collect();
        let pages = stopping(&file, &rules);
        assert_eq!(pages.len(), 3);
        assert!(pages.iter().all(|page| page.contains(file.path()) && page.contains("Allow again")));
        for n in 0..14 {
            assert_eq!(pages.iter().filter(|page| page.contains(&format!("Rule {n}\nUDP, port {}, all networks", 100 + n))).count(), 1);
        }
    }
}
