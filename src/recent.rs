//! Recently viewed files, to pick one from a list and open it again.
//!
//! A file is recorded only once it has been shown for a while (`recent_seconds` in the config file), so files merely
//! passed on the way through a folder do not fill the list. The time starts again whenever another file is shown.
//!
//! Location: `recent.txt` next to `positions.tsv` (`crate::private::state_path`); the `WVIEWER_RECENT` environment
//! variable can name it directly. One absolute path per line, most recently viewed last, at most `MAX_ENTRIES`.
//! The file is read again before every change and whenever the list is opened, so what other wviewer instances wrote
//! is kept, and deleting the file clears the history even while wviewer runs.
//!
//! It tells which documents were read, so it is readable by the owner only. As with the bookmarks, it is not used if
//! other users can modify it (they could make an entry open something else). With `recent_seconds = 0` it is neither
//! read nor written.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Number of files remembered.
pub const MAX_ENTRIES: usize = 100;

/// The file being shown, and since when.
struct Watched {
    path: PathBuf,
    since: Instant,
    recorded: bool,
}

/// History of viewed files.
pub struct Recent {
    /// Where to save (None: kept only while running)
    file: Option<PathBuf>,
    /// Most recently viewed last
    entries: Vec<PathBuf>,
    /// How long a file must be shown to be recorded (None: nothing is recorded)
    after: Option<Duration>,
    watched: Option<Watched>,
}

impl Recent {
    /// With the time and location in use. Nothing is saved in tests.
    pub fn load_default() -> Recent {
        let after = match crate::config::get().recent_seconds {
            0 => None,
            s => Some(Duration::from_secs(s.into())),
        };
        Recent::at(if cfg!(test) { None } else { file_path() }, after)
    }

    pub fn at(file: Option<PathBuf>, after: Option<Duration>) -> Recent {
        Recent {
            file,
            entries: Vec::new(),
            after,
            watched: None,
        }
    }

    /// Whether files are recorded at all.
    pub fn enabled(&self) -> bool {
        self.after.is_some()
    }

    /// Start timing `path`, now shown (None: no file is shown). Goes on timing if it is the file already shown.
    pub fn watch(&mut self, path: Option<&Path>) {
        if self.watched.as_ref().map(|w| w.path.as_path()) == path {
            return;
        }
        self.watched = path.map(|p| Watched {
            path: p.to_path_buf(),
            since: Instant::now(),
            recorded: false,
        });
    }

    /// How long until the file shown is due to be recorded. None if nothing is waiting.
    pub fn wait(&self) -> Option<Duration> {
        let w = self.watched.as_ref().filter(|w| !w.recorded)?;
        Some(self.after?.saturating_sub(w.since.elapsed()))
    }

    /// Record the file shown if it has been shown long enough.
    pub fn note(&mut self) {
        if self.wait() != Some(Duration::ZERO) {
            return;
        }
        let Some(w) = self.watched.as_mut() else {
            return;
        };
        w.recorded = true;
        let path = std::path::absolute(&w.path).unwrap_or_else(|_| w.path.clone());
        if !storable(&path) {
            return;
        }
        // While the file cannot be used it is left alone; opening the list tells why
        let _ = self.change(|entries| {
            entries.retain(|p| *p != path);
            entries.push(path);
        });
    }

    /// Remove `path` from the history (the file itself is not touched).
    pub fn remove(&mut self, path: &Path) -> io::Result<()> {
        self.change(|entries| entries.retain(|p| p != path))
    }

    /// The list to choose from, most recently viewed first. `current` is the file shown now.
    /// The second value tells why the saved history cannot be used, if so.
    pub fn list(&mut self, current: Option<&Path>) -> (RecentList, Option<String>) {
        let problem = if self.enabled() {
            self.reload().err().map(|e| e.to_string())
        } else {
            None
        };
        let items: Vec<RecentFile> = self
            .entries
            .iter()
            .rev()
            .map(|p| RecentFile {
                path: p.clone(),
                missing: !p.is_file(),
            })
            .collect();
        // Start on the file viewed before this one, so opening the list and Enter goes back and forth
        let first_is_current = items.first().map(|f| f.path.as_path()) == current;
        let list = RecentList {
            selected: usize::from(first_is_current && items.len() > 1),
            items,
            filter: String::new(),
        };
        (list, problem)
    }

    fn change(&mut self, f: impl FnOnce(&mut Vec<PathBuf>)) -> io::Result<()> {
        self.reload()?;
        f(&mut self.entries);
        if self.entries.len() > MAX_ENTRIES {
            self.entries.drain(..self.entries.len() - MAX_ENTRIES);
        }
        let Some(file) = &self.file else {
            return Ok(());
        };
        let mut text = String::new();
        for p in self.entries.iter().filter_map(|p| p.to_str()) {
            text.push_str(p);
            text.push('\n');
        }
        crate::private::write(file, &text)
    }

    fn reload(&mut self) -> io::Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let result = match crate::private::read(file) {
            Ok(text) => match crate::private::untrusted(file) {
                Some(why) => Err(io::Error::other(tr!(
                    "Not using the recent files: {why}",
                    "最近見たファイルの記録を使いません: {why}"
                ))),
                None => Ok(parse(&text)),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(io::Error::other(tr!(
                "Cannot read the recent files: {e}",
                "最近見たファイルの記録を読めません: {e}"
            ))),
        };
        match result {
            Ok(entries) => {
                self.entries = entries;
                Ok(())
            }
            Err(e) => {
                self.entries.clear();
                Err(e)
            }
        }
    }
}

/// One file in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentFile {
    pub path: PathBuf,
    /// Not there when the list was opened (deleted, drive not connected)
    pub missing: bool,
}

impl RecentFile {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    pub fn folder(&self) -> String {
        self.path
            .parent()
            .unwrap_or(Path::new(""))
            .display()
            .to_string()
    }
}

/// An open list. It keeps its contents while open, so a file recorded meanwhile does not move the rows under the cursor.
#[derive(Debug, Clone, Default)]
pub struct RecentList {
    pub items: Vec<RecentFile>,
    /// Filter text
    pub filter: String,
    /// Selected position within the filtered list
    pub selected: usize,
}

impl RecentList {
    /// Files whose path contains the filter text, ignoring case.
    pub fn matches(&self) -> Vec<&RecentFile> {
        let filter = self.filter.to_lowercase();
        self.items
            .iter()
            .filter(|f| {
                filter.is_empty() || f.path.to_string_lossy().to_lowercase().contains(&filter)
            })
            .collect()
    }

    pub fn chosen(&self) -> Option<PathBuf> {
        let matches = self.matches();
        let i = self.selected.min(matches.len().checked_sub(1)?);
        Some(matches[i].path.clone())
    }

    /// Move the selection by `delta` rows, stopping at the ends.
    pub fn step(&mut self, delta: isize) {
        let last = self.matches().len().saturating_sub(1);
        self.selected = self
            .selected
            .min(last)
            .saturating_add_signed(delta)
            .min(last);
    }
}

/// Whether the path can be one line of the file and be found again.
fn storable(path: &Path) -> bool {
    path.is_absolute() && path.to_str().is_some_and(|s| !s.contains(char::is_control))
}

/// Lines that are not a usable path are skipped. Of too many lines, the last ones count.
fn parse(text: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for line in text.lines().rev() {
        let path = PathBuf::from(line);
        if storable(&path) && !out.contains(&path) {
            out.push(path);
            if out.len() == MAX_ENTRIES {
                break;
            }
        }
    }
    out.reverse();
    out
}

/// Default save location.
pub fn file_path() -> Option<PathBuf> {
    crate::private::state_path("WVIEWER_RECENT", "recent.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Option<Duration> = Some(Duration::ZERO);

    fn view(r: &mut Recent, path: &Path) {
        r.watch(Some(path));
        r.note();
    }

    fn paths(r: &mut Recent) -> Vec<PathBuf> {
        let (list, problem) = r.list(None);
        assert_eq!(problem, None);
        list.items.into_iter().map(|f| f.path).collect()
    }

    #[test]
    fn only_files_shown_long_enough_are_recorded() {
        let dir = std::env::temp_dir();
        let (a, b) = (dir.join("a"), dir.join("b"));
        let mut r = Recent::at(None, Some(Duration::from_secs(3600)));
        view(&mut r, &a);
        assert!(r.wait().is_some_and(|w| w > Duration::from_secs(3000)));
        assert!(paths(&mut r).is_empty());

        r.after = NOW;
        r.note();
        assert_eq!(r.wait(), None, "one record per viewing");
        view(&mut r, &b);
        assert_eq!(paths(&mut r), [b.clone(), a.clone()]);
        // Viewed again: moves to the front, not listed twice
        view(&mut r, &a);
        assert_eq!(paths(&mut r), [a.clone(), b.clone()]);
        // The list starts on the file viewed before the one shown
        assert_eq!(r.list(Some(&a)).0.chosen(), Some(b.clone()));
        assert_eq!(r.list(Some(&b)).0.chosen(), Some(a));

        let mut off = Recent::at(None, None);
        view(&mut off, &b);
        assert_eq!(off.wait(), None);
        assert!(paths(&mut off).is_empty());
    }

    #[test]
    fn saved_history_is_merged_capped_and_cleared_by_deleting_the_file() {
        let dir = crate::tempdir::create("wviewer-test").unwrap();
        let file = dir.join("recent.txt");
        let mut one = Recent::at(Some(file.clone()), NOW);
        let mut two = Recent::at(Some(file.clone()), NOW);
        view(&mut one, &dir.join("a"));
        view(&mut two, &dir.join("b"));
        assert_eq!(paths(&mut one), [dir.join("b"), dir.join("a")]);
        one.remove(&dir.join("b")).unwrap();
        assert_eq!(paths(&mut two), [dir.join("a")]);

        for i in 0..MAX_ENTRIES + 5 {
            view(&mut one, &dir.join(format!("f{i}")));
        }
        let all = paths(&mut two);
        assert_eq!(all.len(), MAX_ENTRIES);
        assert_eq!(all[0], dir.join(format!("f{}", MAX_ENTRIES + 4)));

        std::fs::remove_file(&file).unwrap();
        view(&mut one, &dir.join("new"));
        assert_eq!(paths(&mut two), [dir.join("new")]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bad_lines_are_skipped() {
        let a = std::env::temp_dir().join("a b");
        let text = format!("relative\n\n{0}\n{0}\u{1b}[31m\n{0}\n", a.display());
        assert_eq!(parse(&text), [a]);
    }

    #[cfg(unix)]
    #[test]
    fn history_others_can_change_is_neither_used_nor_overwritten() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::tempdir::create("wviewer-test").unwrap();
        let file = dir.join("recent.txt");
        std::fs::write(&file, "/etc/hostname\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o666)).unwrap();
        let mut r = Recent::at(Some(file.clone()), NOW);
        view(&mut r, &dir.join("a"));
        let (list, problem) = r.list(None);
        assert!(list.items.is_empty() && problem.is_some());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "/etc/hostname\n");

        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(paths(&mut r), [PathBuf::from("/etc/hostname")]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn list_filters_and_stops_at_the_ends() {
        let file = |p: &str| RecentFile {
            path: p.into(),
            missing: false,
        };
        let mut l = RecentList {
            items: vec![file("/d/Report.pdf"), file("/d/x.txt"), file("/reports/y")],
            ..Default::default()
        };
        l.step(9);
        assert_eq!(l.selected, 2);
        l.filter = "report".into();
        assert_eq!(l.matches().len(), 2);
        assert_eq!(l.chosen(), Some("/reports/y".into()));
        l.step(-9);
        assert_eq!(l.chosen(), Some("/d/Report.pdf".into()));
        l.filter = "zzz".into();
        assert_eq!(l.chosen(), None);
    }
}
