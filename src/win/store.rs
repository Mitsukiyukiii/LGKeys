//! Keeps the settings in one JSON file, in the usual per-user folder or the one
//! chosen during setup. Nothing about the TV or its pairing is in it.
use super::*;
use crate::shortcuts::{self, Settings};
use std::{fs, io::ErrorKind};

const OWN: PCWSTR = w!("Software\\LGKeys");
// Written by setup when the person picks another folder.
const FOLDER: PCWSTR = w!("SettingsFolder");
const FILE: &str = "LGKeys settings.json";
const LARGEST_FILE: u64 = 64 * 1024;

#[derive(Debug, PartialEq)]
enum Problem {
    Missing,
    Unreadable,
    Damaged,
}

#[derive(Debug, PartialEq)]
pub(super) enum Change {
    Saved,
    // The real settings came back, so they win over the change.
    Recovered,
}

pub(super) struct Store {
    folder: PathBuf,
    chosen: bool,
    current: Cell<Settings>,
    // False while the file on disk may hold settings we have not seen.
    loaded: Cell<bool>,
}

unsafe fn chosen_folder() -> Option<PathBuf> {
    let mut text = vec![0u16; 1024];
    let mut bytes = (text.len() * 2) as u32;
    let code = RegGetValueW(
        HKEY_CURRENT_USER,
        OWN,
        FOLDER,
        RRF_RT_REG_SZ,
        null_mut(),
        text.as_mut_ptr().cast(),
        &mut bytes,
    );
    let length = text.iter().position(|&c| c == 0)?;
    (code == ERROR_SUCCESS)
        .then(|| PathBuf::from(String::from_utf16_lossy(&text[..length])))
        .filter(|path| path.is_absolute())
}

pub(super) fn read_file(path: &Path, base: &Settings) -> Result<Settings, String> {
    let unreadable = |_| "Couldn’t read that file.".to_string();
    if fs::metadata(path).map_err(unreadable)?.len() > LARGEST_FILE {
        return Err("This isn’t an LGKeys settings file.".into());
    }
    let bytes = fs::read(path).map_err(unreadable)?;
    shortcuts::from_json(&String::from_utf8_lossy(&bytes), base)
}

impl Store {
    pub(super) unsafe fn open() -> (Self, Option<String>) {
        let chosen = chosen_folder();
        let usual = || {
            PathBuf::from(env::var_os("APPDATA").unwrap_or_else(|| env::temp_dir().into()))
                .join("LGKeys")
        };
        let is_chosen = chosen.is_some();
        Self::at(
            chosen.unwrap_or_else(usual),
            is_chosen,
            settings::from_registry(),
        )
    }

    // `first` is used until there is a file.
    fn at(folder: PathBuf, chosen: bool, first: Settings) -> (Self, Option<String>) {
        let store = Self {
            folder,
            chosen,
            current: Cell::new(first),
            loaded: Cell::new(true),
        };
        let problem = match store.read() {
            Ok(Some(found)) => {
                store.current.set(found);
                None
            }
            Ok(None) => store.write(&first).err(),
            Err(problem) => {
                store.loaded.set(false);
                Some(store.explain(&problem))
            }
        };
        (store, problem)
    }

    pub(super) fn get(&self) -> Settings {
        self.current.get()
    }

    fn file(&self) -> PathBuf {
        self.folder.join(FILE)
    }

    fn explain(&self, problem: &Problem) -> String {
        let folder = self.folder.display();
        match problem {
            Problem::Missing => format!("Can’t find {folder}. Changes won’t be saved."),
            Problem::Unreadable => {
                format!("Can’t open the settings in {folder}. Changes won’t be saved.")
            }
            Problem::Damaged => {
                format!("The settings in {folder} are damaged. Using the defaults.")
            }
        }
    }

    fn read(&self) -> Result<Option<Settings>, Problem> {
        if self.chosen && !self.folder.is_dir() {
            return Err(Problem::Missing);
        }
        match fs::metadata(self.file()) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(Problem::Unreadable),
            Ok(info) if info.len() > LARGEST_FILE => return Err(Problem::Damaged),
            Ok(_) => {}
        }
        let bytes = fs::read(self.file()).map_err(|_| Problem::Unreadable)?;
        shortcuts::from_json(&String::from_utf8_lossy(&bytes), &Settings::default())
            .map(Some)
            .map_err(|_| Problem::Damaged)
    }

    fn write(&self, settings: &Settings) -> Result<(), String> {
        if self.chosen && !self.folder.is_dir() {
            return Err(self.explain(&Problem::Missing));
        }
        // Replace the file in one step, so a crash can't leave half of it.
        let fresh = self.folder.join("LGKeys settings.tmp");
        let result = if self.chosen {
            Ok(())
        } else {
            fs::create_dir_all(&self.folder)
        }
        .and_then(|()| fs::write(&fresh, shortcuts::to_json(settings)))
        .and_then(|()| fs::rename(&fresh, self.file()));
        result.map_err(|_| {
            let _ = fs::remove_file(&fresh);
            format!("Couldn’t save to {}.", self.folder.display())
        })
    }

    /// Look again for settings that could not be read earlier.
    pub(super) fn recover(&self) -> bool {
        if self.loaded.get() {
            return false;
        }
        let Ok(Some(found)) = self.read() else {
            return false;
        };
        self.current.set(found);
        self.loaded.set(true);
        true
    }

    pub(super) fn change(&self, settings: Settings) -> Result<Change, String> {
        if self.recover() {
            return Ok(Change::Recovered);
        }
        self.current.set(settings);
        if !self.loaded.get() {
            match self.read() {
                Err(Problem::Damaged) => {
                    let copy = self.folder.join("LGKeys settings (damaged).json");
                    fs::rename(self.file(), copy)
                        .map_err(|_| self.explain(&Problem::Unreadable))?;
                }
                Err(problem) => return Err(self.explain(&problem)),
                Ok(_) => {}
            }
            self.loaded.set(true);
        }
        self.write(&settings).map(|()| Change::Saved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let path = env::temp_dir().join(format!("LGKeys-store-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn open(&self) -> (Store, Option<String>) {
            Store::at(self.0.clone(), true, Settings::default())
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn snapping() -> Settings {
        Settings {
            snap: true,
            increment: 7,
            ..Default::default()
        }
    }

    #[test]
    fn settings_survive_a_restart() {
        let folder = Folder::new("restart");
        let (store, problem) = folder.open();
        assert_eq!(problem, None);
        assert_eq!(store.change(snapping()), Ok(Change::Saved));
        let (again, problem) = folder.open();
        assert_eq!((again.get(), problem), (snapping(), None));
    }

    #[test]
    fn a_missing_folder_is_reported_and_its_settings_win_when_it_returns() {
        let folder = Folder::new("missing");
        folder.open().0.change(snapping()).unwrap();
        let away = folder.0.with_extension("away");
        let _ = fs::remove_dir_all(&away);
        fs::rename(&folder.0, &away).unwrap();

        let (store, problem) = folder.open();
        assert!(problem.unwrap().contains("Can’t find"));
        // Edits and Undo stay usable in memory even while saving fails.
        let edited = Settings::default().with_modifiers(shortcuts::CTRL).unwrap();
        assert!(store.change(edited).is_err());
        assert_eq!(store.get(), edited);
        assert!(store.change(Settings::default()).is_err());
        assert_eq!(store.get(), Settings::default());
        assert!(!folder.0.exists());

        fs::rename(&away, &folder.0).unwrap();
        assert_eq!(store.change(Settings::default()), Ok(Change::Recovered));
        assert_eq!(store.get(), snapping());
    }

    #[test]
    fn a_damaged_file_is_kept_as_a_copy() {
        let folder = Folder::new("damaged");
        fs::write(folder.0.join(FILE), "{ half").unwrap();
        let (store, problem) = folder.open();
        assert!(problem.unwrap().contains("damaged"));
        assert_eq!(fs::read(folder.0.join(FILE)).unwrap(), b"{ half");
        assert_eq!(store.change(snapping()), Ok(Change::Saved));
        let copy = folder.0.join("LGKeys settings (damaged).json");
        assert_eq!(fs::read(copy).unwrap(), b"{ half");
        assert_eq!(folder.open().0.get(), snapping());
    }
}
