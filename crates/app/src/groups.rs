//! Remembers which groups are folded, and which apps the person hid or moved to another
//! group, in a small file of its own.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::Path,
};

use alefwall_core::groups::Group;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub folded: BTreeSet<Group>,
    pub moved: BTreeMap<String, Group>,
    pub hidden: BTreeSet<String>,
    /// What a web search tells Google was shown once, and the person went on.
    pub searched: bool,
}

const FILE: &str = "groups.txt";
/// Nobody hides and moves more apps than this by hand.
const MOST: usize = 2_000;

impl Kept {
    /// Lines that make no sense are left out. Losing one only puts a row back.
    pub fn load(folder: &Path) -> Self {
        let mut kept = Self::default();
        let bytes = fs::read(folder.join(FILE)).unwrap_or_default();
        for line in String::from_utf8_lossy(&bytes).lines().take(MOST) {
            match line.split('\t').collect::<Vec<_>>()[..] {
                ["folded", id] => kept.folded.extend(Group::from_id(id)),
                ["moved", id, key] => kept.moved.extend(Group::from_id(id).map(|group| (key.to_string(), group))),
                ["searched"] => kept.searched = true,
                ["hidden", key] if !key.is_empty() => _ = kept.hidden.insert(key.into()),
                _ => {}
            }
        }
        kept
    }

    /// Writes a new file completely before it replaces the old one.
    pub fn save(&self, folder: &Path) -> std::io::Result<()> {
        let mut text = String::new();
        self.folded.iter().for_each(|group| text += &format!("folded\t{}\n", group.id()));
        self.moved.iter().for_each(|(key, group)| text += &format!("moved\t{}\t{key}\n", group.id()));
        self.hidden.iter().for_each(|key| text += &format!("hidden\t{key}\n"));
        if self.searched {
            text += "searched\n";
        }
        fs::create_dir_all(folder)?;
        let new = folder.join("groups.new");
        let mut file = fs::File::create(&new)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(new, folder.join(FILE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_back_and_survives_damage() {
        let folder = std::env::temp_dir().join(format!("alefwall-groups-{}", std::process::id()));
        assert_eq!(Kept::load(&folder), Kept::default());
        let kept = Kept {
            folded: [Group::Windows, Group::Games].into(),
            moved: [("c:\\a b\\ü.exe".to_string(), Group::Chat)].into(),
            hidden: ["c:\\ü\\*\\b.exe".to_string(), "windows services".to_string()].into(),
            searched: true,
        };
        kept.save(&folder).unwrap();
        assert_eq!(Kept::load(&folder), kept);
        fs::write(folder.join(FILE), b"folded\tnothing\nmoved\tchat\n\xff\xfe\nfolded\tgames\nmoved\tx\ty\tz\nhidden\t\nhidden\ta\tb\n").unwrap();
        assert_eq!(Kept::load(&folder), Kept { folded: [Group::Games].into(), ..Kept::default() });
        fs::remove_dir_all(folder).unwrap();
    }
}
