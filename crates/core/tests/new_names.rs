//! Rows get other names once, after an update from 0.9.3 or earlier. Nothing may be lost, also
//! not if the power goes in between.

use std::{collections::BTreeMap, fs, path::{Path, PathBuf}, time::Instant};

use alefwall_core::{
    diary::{Day, Diary, MOST_BYTES, forget_backup},
    programs::{earlier, key},
};

const DAY: u64 = 1440;
const NOW: u64 = 155_000 * DAY + 700;

/// Every third one has a version in its folder, and every third is a Store app of its own name.
fn path(app: u64) -> String {
    match app % 3 {
        0 => format!("C:\\Users\\X\\AppData\\Local\\App {app}\\app-1.{app}.7\\App.exe"),
        1 => format!("C:\\Program Files\\WindowsApps\\Maker.App{app}_1.{app}.0.0_x64__abcdefgh\\in{app}\\App.exe"),
        _ => format!("C:\\Program Files\\App {app}\\App.exe"),
    }
}

/// A year as 0.9.3 wrote it.
fn write_year(file: &Path, apps: u64) -> Diary {
    let mut diary = Diary::default();
    diary.set_keep(366);
    for back in (0..366).rev() {
        let minute = NOW - back * DAY;
        diary.open(minute, true);
        for app in (0..apps).filter(|app| (app + back) % 5 != 0) {
            let (path, key) = (path(app), earlier(&path(app)));
            diary.mark(&key, &path, &format!("App {app}"), minute);
            diary.connect(&key, minute, 3, 3 + app as usize);
            diary.count(&key, minute, app * 1_000 + back, app * 90_000 + 1);
            diary.reach(&key, "Some company", minute);
        }
        if back % 7 == 0 {
            diary.trim(minute, MOST_BYTES);
        }
    }
    diary.trim(NOW, MOST_BYTES);
    diary.accept(&earlier(&path(0)), 77);
    diary.save_old(file).unwrap();
    diary.save(file).unwrap();
    // The last minutes are only in the small file.
    for app in 0..apps {
        diary.mark(&earlier(&path(app)), &path(app), &format!("App {app}"), NOW + 1);
        diary.count(&earlier(&path(app)), NOW + 1, 5, 6);
    }
    diary.save_recent(file, NOW).unwrap();
    diary
}

type All = BTreeMap<String, (Vec<Day>, u32, u64)>;

fn all(diary: &Diary) -> All {
    diary.apps().map(|(key, page)| (key.into(), (diary.sums(key, NOW + 1, 366, 1), diary.minutes(key, 0, u32::MAX), page.accepted))).collect()
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("alefwall-names-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(folder).unwrap().map(|file| file.unwrap()).map(|file| (file.file_name().into_string().unwrap(), fs::read(file.path()).unwrap())).collect()
}

fn put(folder: &Path, files: &BTreeMap<String, Vec<u8>>) {
    fs::remove_dir_all(folder).unwrap();
    fs::create_dir_all(folder).unwrap();
    files.iter().for_each(|(name, bytes)| fs::write(folder.join(name), bytes).unwrap());
}

#[test]
fn a_year_survives_the_power_going_at_any_step() {
    let folder = folder("year");
    let file = folder.join("history.txt");
    let old = write_year(&file, 200);
    let wanted: All = all(&old).into_iter().map(|(row, what)| {
        let app = (0..200).find(|&app| earlier(&path(app)) == row).unwrap();
        (key(&path(app)), what)
    }).collect();
    assert_eq!(wanted.len(), 200);
    let before = files(&folder);

    let start = Instant::now();
    let (new, damaged) = Diary::load(&file);
    println!("a year of 200 apps got its new names in {:?}", start.elapsed());
    assert!(!damaged && all(&new) == wanted);
    assert!(new.apps().all(|(row, page)| row == key(&page.path)));
    let after = files(&folder);
    assert!(!after.contains_key("history.recent"), "it is in the history now");
    assert_eq!(after["history.before-days"], before["history.days"]);
    let text = String::from_utf8(after["history.before"].clone()).unwrap();
    assert!(!text.contains("Some company") && Diary::parse(&text).unwrap().apps().count() == 200);

    // What is on the disk after each step, and after half of it.
    let mut steps = vec![before.clone()];
    for (name, half) in [("history.before-days", "history.before-new"), ("history.before-recent", "history.before-new"), ("history.before", "history.before-new"), ("history.days", "history.days-new"), ("history.txt", "history.new")] {
        let last = steps.last().unwrap().clone();
        let new = &after[name];
        steps.push(last.clone().into_iter().chain([(half.to_string(), new[..new.len() / 2].to_vec())]).collect());
        steps.push(last.into_iter().chain([(name.to_string(), new.clone())]).collect());
    }
    for (at, step) in steps.iter().enumerate() {
        put(&folder, step);
        assert_eq!(all(&Diary::load_only(&file)), wanted, "only looking, after step {at}");
        assert_eq!(files(&folder), *step, "looking changes nothing");
        let (again, damaged) = Diary::load(&file);
        assert!(!damaged && all(&again) == wanted, "after step {at}");
        assert_eq!(files(&folder)["history.before-days"], before["history.days"], "the copy is of the old one, after step {at}");
        assert_eq!(all(&Diary::load(&file).0), wanted, "and once more, after step {at}");
    }
    forget_backup(&file, false);
    assert!(folder.join("history.before").exists(), "a new copy stays");
    forget_backup(&file, true);
    assert!(files(&folder).keys().all(|name| !name.contains("before")));
    Diary::load(&file).0.delete(&file).unwrap();
    assert!(files(&folder).is_empty());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn without_a_copy_nothing_is_moved() {
    let folder = folder("full");
    let file = folder.join("history.txt");
    let old = write_year(&file, 6);
    // A folder in the way stops the copy, like a full disk does.
    fs::create_dir(folder.join("history.before-new")).unwrap();
    let text = fs::read(&file).unwrap();
    let (diary, damaged) = Diary::load(&file);
    assert!(!damaged && all(&diary) == all(&old) && fs::read(&file).unwrap() == text);
    // What comes in now has the new names, and the next start puts both together.
    let mut diary = diary;
    diary.mark(&key(&path(0)), &path(0), "App 0", NOW + 2);
    diary.count(&key(&path(0)), NOW + 2, 1_000, 2_000);
    diary.save_old(&file).unwrap();
    diary.save(&file).unwrap();
    fs::remove_dir(folder.join("history.before-new")).unwrap();
    let new = Diary::load(&file).0;
    let (then, now) = (old.today(&earlier(&path(0)), NOW), new.today(&key(&path(0)), NOW));
    assert_eq!((now.sent, now.received), (then.sent + 1_000, then.received + 2_000));
    assert_eq!(new.apps().count(), 6);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_shared_row_goes_to_the_program_seen_last() {
    let store = |name: &str| format!("C:\\Program Files\\WindowsApps\\{name}_1.0.0.0_x64__abc\\app\\App.exe");
    let (one, two) = (store("One"), store("Two"));
    assert_eq!(earlier(&one), earlier(&two));
    let mut diary = Diary::default();
    for path in [&one, &two] {
        diary.mark(&earlier(path), path, "App", NOW);
        diary.count(&earlier(path), NOW, 10, 0);
    }
    let diary = diary.renamed();
    assert_eq!(diary.apps().map(|(key, _)| key.to_string()).collect::<Vec<_>>(), [key(&two)]);
    assert_eq!(diary.today(&key(&two), NOW).sent, 20);
    // It says so, also after saving, for as long as that day is among the ones shown.
    let mut diary = Diary::parse(&diary.text()).unwrap();
    assert!(diary.mixed(&key(&two), NOW, 1) && diary.mixed(&key(&two), NOW + 6 * DAY, 7));
    assert!(!diary.mixed(&key(&two), NOW + DAY, 1) && !diary.mixed(&key(&two), NOW + 7 * DAY, 7));
    diary.mark(&key(&one), &one, "App", NOW + 5);
    assert!(!diary.mixed(&key(&one), NOW + 5, 1), "it has had a row of its own from the start");
}

#[test]
fn a_row_named_by_the_wrong_letter_moves_too() {
    let path = "C:\\Talk\\Tal\u{212a}.exe";
    let mut diary = Diary::default();
    diary.mark(&earlier(path), path, "App", NOW);
    diary.count(&earlier(path), NOW, 10, 0);
    let diary = diary.renamed();
    assert_eq!((diary.apps().count(), diary.today(&key(path), NOW).sent), (1, 10));
    assert!(!diary.mixed(&key(path), NOW, 1));
}

/// Files as the real 0.9.3 wrote them, not as this code thinks it did.
#[test]
fn the_names_that_0_9_3_really_wrote_are_known() {
    let folder = folder("real");
    let file = folder.join("history.txt");
    let (plain, store, talk) = (r"C:\Program Files\Mail\Mail.exe", r"C:\Program Files\WindowsApps\Maker.Notes_1.2.0.0_x64__abc\app\Notes.exe", r"C:\Users\X\AppData\Local\Talk\app-1.0.7\Talk.exe");
    let old = [r"c:\\\program files\mail\mail.exe", r"c:\\\program files\windowsapps\*\app\notes.exe", r"c:\\\users\x\appdata\local\talk\*\talk.exe"];
    let (day, hour) = (NOW / DAY, NOW / 60);
    let mut text = format!("alefwall history 3\nbegan {:x}\nkeep 0\nopen {day:x} 10 {NOW:x}\n", NOW - 60);
    for (key, path) in old.iter().zip([plain, store, talk]) {
        assert_eq!(earlier(path), *key);
        text += &format!("app\t{key}\t{path}\tApp\t{:x}\t{NOW:x}\t4d\nday {day:x} 64 c8 3\n{hour:x} 3\nto\t{day:x}\t{day:x}\tSome company\n", NOW - 60);
    }
    fs::write(&file, &text).unwrap();
    let new = Diary::load(&file).0;
    assert_eq!(new.apps().count(), 3);
    for path in [plain, store, talk] {
        let page = new.page(&key(path)).expect("under its new name");
        assert_eq!((page.first, page.accepted), (NOW - 60, 77));
        assert_eq!(new.today(&key(path), NOW), Day { links: 3, sent: 100, received: 200 });
    }
    assert!(!new.mixed(&key(plain), NOW, 1) && new.mixed(&key(store), NOW, 1));

    // 0.9.4 didn't know them, and gave the same apps second rows. Both become one.
    let mut twice = Diary::parse(&text).unwrap();
    for path in [plain, store, talk] {
        twice.mark(&key(path), path, "App", NOW + 30);
        twice.count(&key(path), NOW + 30, 7, 8);
    }
    assert_eq!(twice.apps().count(), 6);
    fs::write(&file, twice.text()).unwrap();
    for one in [Diary::load_only(&file), Diary::load(&file).0, Diary::load(&file).0] {
        assert_eq!(one.apps().count(), 3);
        for path in [plain, store, talk] {
            let (page, today) = (one.page(&key(path)).unwrap(), one.today(&key(path), NOW + 30));
            assert_eq!((page.first, page.accepted), (NOW - 60, 77));
            assert_eq!((today.sent, today.received), (107, 208));
        }
        assert!(one.mixed(&key(store), NOW + 30, 1));
    }
    fs::remove_dir_all(folder).unwrap();
}
