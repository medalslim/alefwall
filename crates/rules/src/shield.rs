//! The privacy shield: parts of Windows that report to Microsoft or load things from there, and
//! that nothing else needs. Windows Update, the Store, Defender, names, addresses and the clock
//! are never among them.

use serde::{Deserialize, Serialize};

use crate::{Essential, File};

/// Which of its parts are on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default, deny_unknown_fields)]
pub struct Shield {
    /// Diagnostic data and error reports.
    pub reports: bool,
    /// What the Start menu's search shows from the web.
    pub search: bool,
    pub widgets: bool,
    pub feedback: bool,
}

/// A Windows service that shares its program with others. Windows gives each a number of its
/// own, made from its name and the same on every PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Service {
    pub name: &'static str,
    pub sid: &'static str,
}

/// Only one that shares its process with no other service, because Windows asks what the process
/// is, not which of its services connects. `dmwappushservice` isn't here for that reason: on PCs
/// with little memory it runs in one process with Windows Update.
const SERVICES: [Service; 1] = [
    Service { name: "DiagTrack", sid: "S-1-5-80-2620808479-2171380039-3191355562-2070425692-3097948119" },
];

/// What the person sees them as, and the places under Windows.
const REPORTS: [(&str, &str); 3] = [
    ("Windows diagnostics", r"system32\compattelrunner.exe"),
    ("Windows error reports", r"system32\wermgr.exe"),
    ("Windows error reports", r"syswow64\wermgr.exe"),
];
const SEARCH: [(&str, &str); 1] = [("Windows search", r"systemapps\microsoftwindows.client.cbs_cw5n1h2txyewy\searchhost.exe")];
/// Under Program Files\WindowsApps. The version in the folder's name stands for any.
const WIDGETS: [(&str, &str); 4] = [
    ("Widgets", r"microsoftwindows.client.webexperience_1.0.0.0_x64__cw5n1h2txyewy\widgetboard.exe"),
    ("Widgets", r"microsoftwindows.client.webexperience_1.0.0.0_x64__cw5n1h2txyewy\dashboard\widgets.exe"),
    ("Widgets", r"microsoft.widgetsplatformruntime_1.0.0.0_x64__8wekyb3d8bbwe\widgetservice\widgetservice.exe"),
    ("Widgets", r"microsoft.startexperiencesapp_1.0.0.0_x64__8wekyb3d8bbwe\microsoftstartfeedprovider\microsoftstartfeedprovider.exe"),
];
const FEEDBACK: [(&str, &str); 1] = [("Feedback Hub", r"microsoft.windowsfeedbackhub_1.0.0.0_x64__8wekyb3d8bbwe\pilotshubapp.exe")];

impl Shield {
    pub fn is_off(self) -> bool {
        self == Self::default()
    }

    /// The parts that are on in either.
    pub fn and(self, more: Self) -> Self {
        Self { reports: self.reports || more.reports, search: self.search || more.search, widgets: self.widgets || more.widgets, feedback: self.feedback || more.feedback }
    }

    pub fn without(self, less: Self) -> Self {
        Self { reports: self.reports && !less.reports, search: self.search && !less.search, widgets: self.widgets && !less.widgets, feedback: self.feedback && !less.feedback }
    }

    /// Each part that is on, by itself.
    pub fn parts(self) -> impl Iterator<Item = Self> {
        let none = Self::default();
        [Self { reports: true, ..none }, Self { search: true, ..none }, Self { widgets: true, ..none }, Self { feedback: true, ..none }].into_iter().filter(move |part| !self.both(*part).is_off())
    }

    /// The parts that are on in both.
    pub fn both(self, other: Self) -> Self {
        self.without(self.without(other))
    }

    pub fn services(self) -> &'static [Service] {
        if self.reports { &SERVICES } else { &[] }
    }

    /// Their programs, each with what to call it. They may not be there on this PC.
    pub fn programs(self, essential: &Essential) -> Vec<(&'static str, File)> {
        let of = |on: bool, all: &[(&'static str, &str)], folder: String| {
            all.iter().filter(|_| on).filter_map(|(name, rest)| Some((*name, File::new(&format!("{folder}{rest}"))?))).collect::<Vec<_>>()
        };
        let (windows, store) = (essential.windows(), format!("{}windowsapps\\", essential.programs()));
        let all = [of(self.reports, &REPORTS, windows.into()), of(self.search, &SEARCH, windows.into()), of(self.widgets, &WIDGETS, store.clone()), of(self.feedback, &FEEDBACK, store)];
        all.into_iter().flatten().filter(|(_, file)| !essential.has(file)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Shield = Shield { reports: true, search: true, widgets: true, feedback: true };

    #[test]
    fn nothing_that_windows_needs_is_in_it() {
        let essential = Essential::new(r"D:\Windows", r"D:\Program Files", r"D:\ProgramData");
        let all = ALL.programs(&essential);
        assert_eq!((all.len(), Shield::default().programs(&essential).len()), (9, 0));
        for (_, file) in &all {
            assert!(!essential.has(file), "{}", file.path());
            assert!(essential.files().all(|other| !other.same_app(file)));
        }
        // Not even by their names: the update, the Store, Defender, names, addresses and the clock.
        for name in ["dmwappushservice", "wuauserv", "usosvc", "bits", "dosvc", "installservice", "windefend", "wscsvc", "dnscache", "dhcp", "w32time", "cryptsvc"] {
            assert!(ALL.services().iter().all(|one| !one.name.eq_ignore_ascii_case(name)));
        }
        for name in ["moUsoCoreWorker.exe", "winstore.app.exe", "msmpeng.exe", "svchost.exe", "msedgewebview2.exe"] {
            assert!(all.iter().all(|(_, file)| !file.path().to_lowercase().ends_with(&name.to_lowercase())));
        }
    }

    #[test]
    fn parts_go_on_and_off_by_themselves() {
        let (reports, search) = (Shield { reports: true, ..Shield::default() }, Shield { search: true, ..Shield::default() });
        let two = reports.and(search);
        assert_eq!((two.without(search), two.both(search), reports.both(search).is_off()), (reports, search, true));
        assert_eq!((search.services().len(), reports.services().len()), (0, 1));
        assert_eq!(ALL.without(ALL), Shield::default());
        assert_eq!((ALL.parts().count(), two.parts().collect::<Vec<_>>()), (4, vec![reports, search]));
    }
}
