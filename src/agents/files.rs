//! Files between agents and mail. The bridge, which the agent's app starts,
//! opens and writes them with that app's own access to the disk; the app
//! never opens a path an agent names.

use super::protocol::{OfferedFile, Target};
use rmail_core::{MAX_DRAFT_ATTACHMENT_BYTES, MAX_DRAFT_ATTACHMENTS};
use std::{
    ffi::CString,
    fs::File,
    io,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{ffi::OsStrExt, fs::MetadataExt},
    },
    path::{Path, PathBuf},
};

/// The longest file name, in bytes, that every file system here takes, with
/// room for a number.
const MAX_NAME_BYTES: usize = 200;

/// Whether `c` can change how the text around it looks without showing: a
/// control, a mark that turns the writing direction, or one with no width.
fn is_deceptive(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'..='\u{1160}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202F}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFFB}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

/// `text` for the user to judge by: what would hide or reorder it is spelled
/// out instead.
pub(crate) fn plainly(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    for c in text.chars() {
        if is_deceptive(c) {
            plain.extend(c.escape_unicode());
        } else {
            plain.push(c);
        }
    }
    plain
}

/// The name a sender gave an attachment, made fit to save under: one name
/// with no folder in it, nothing hidden, and not a dot file.
pub(crate) fn clean_name(name: &str) -> String {
    let name: String = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !is_deceptive(*c))
        .map(|c| if c == ':' { '-' } else { c })
        .collect();
    let name = name
        .trim_start_matches(|c: char| c == '.' || c.is_whitespace())
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if name.is_empty() {
        return "attachment".to_owned();
    }
    let (stem, extension) = split_name(name);
    let room = MAX_NAME_BYTES.saturating_sub(extension.len());
    format!("{}{extension}", cut(stem, room))
}

/// The start of `text` that fits in `bytes`, whole characters only.
fn cut(text: &str, bytes: usize) -> &str {
    let mut end = text.len().min(bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// A name's stem, and its extension with the dot when it has a short one.
fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 && name.len() - dot <= 16 => name.split_at(dot),
        _ => (name, ""),
    }
}

/// A folder an agent named to save into, held open so the file goes to the
/// folder the user was shown, whatever its path leads to by then.
pub(crate) struct Folder {
    folder: File,
    path: PathBuf,
}

impl Folder {
    /// Opens the folder at `path`, following symbolic links to the real one.
    pub(crate) fn open(path: &str) -> Result<Self, String> {
        let given = Path::new(path);
        if !given.is_absolute() {
            return Err("folder must be an absolute path.".into());
        }
        let cant = |error: io::Error| format!("{path} can't be used: {error}.");
        let path = std::fs::canonicalize(given).map_err(cant)?;
        let folder = File::open(&path).map_err(cant)?;
        if !folder.metadata().map_err(cant)?.is_dir() {
            return Err(format!("{} isn't a folder.", given.display()));
        }
        if path.to_str().is_none() {
            return Err("The folder's path can't be shown to the user.".into());
        }
        Ok(Self { folder, path })
    }

    /// Where a file by `name` would go, under a number if that name is taken.
    pub(crate) fn target(&self, name: &str) -> Result<Target, String> {
        let name = clean_name(name);
        let (stem, extension) = split_name(&name);
        let free = std::iter::once(name.clone())
            .chain((1..1000).map(|number| format!("{stem} ({number}){extension}")))
            .find(|name| std::fs::symlink_metadata(self.path.join(name)).is_err())
            .ok_or("The folder has too many files by that name.")?;
        Ok(Target {
            folder: self.path.to_string_lossy().into_owned(),
            name: free,
        })
    }

    /// Creates `name` in the folder, which must still be where it was, and
    /// must not have such a file yet.
    pub(crate) fn create(&self, name: &str) -> Result<NewFile<'_>, String> {
        let held = self.folder.metadata().map_err(|error| error.to_string())?;
        let there = std::fs::symlink_metadata(&self.path);
        if !there.is_ok_and(|there| (there.dev(), there.ino()) == (held.dev(), held.ino())) {
            return Err(
                "The folder changed while the user was asked, so nothing was saved.".into(),
            );
        }
        let c_name = CString::new(name).map_err(|_| "That file name can't be used.".to_owned())?;
        // SAFETY: the folder stays open for the call and the name is a C
        // string. O_EXCL makes it a file of our own, never a link's target.
        let file = unsafe {
            libc::openat(
                self.folder.as_raw_fd(),
                c_name.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC,
                0o600 as libc::c_uint,
            )
        };
        if file < 0 {
            return Err(format!(
                "{name} couldn't be saved: {}.",
                io::Error::last_os_error()
            ));
        }
        Ok(NewFile {
            // SAFETY: openat gave this descriptor to nobody else.
            file: Some(unsafe { File::from_raw_fd(file) }),
            folder: self,
            name: c_name,
        })
    }
}

/// A file being saved, removed again unless [`Self::keep`] is called.
pub(crate) struct NewFile<'a> {
    file: Option<File>,
    folder: &'a Folder,
    name: CString,
}

impl NewFile<'_> {
    pub(crate) fn writer(&self) -> io::Result<tokio::fs::File> {
        self.file
            .as_ref()
            .ok_or(io::ErrorKind::NotFound)?
            .try_clone()
            .map(tokio::fs::File::from_std)
    }

    pub(crate) fn keep(mut self) -> io::Result<()> {
        if let Some(file) = &self.file {
            file.sync_all()?;
        }
        self.file = None;
        Ok(())
    }
}

impl Drop for NewFile<'_> {
    fn drop(&mut self) {
        if self.file.take().is_some() {
            // SAFETY: as in `Folder::create`; the name is one it created.
            unsafe {
                libc::unlinkat(self.folder.folder.as_raw_fd(), self.name.as_ptr(), 0);
            }
        }
    }
}

/// A name an agent's file goes out under, with nothing hidden in it.
pub(crate) fn outgoing_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !is_deceptive(*c)).collect();
    if name.trim().is_empty() {
        "attachment".to_owned()
    } else {
        name
    }
}

/// Opens the files at `paths` for a draft and describes them.
pub(crate) fn offer(paths: &[String]) -> Result<Vec<(OfferedFile, File)>, String> {
    let mut offered = Vec::new();
    for path in paths {
        let given = Path::new(path);
        if !given.is_absolute() {
            return Err(format!("{path} must be an absolute path."));
        }
        let cant = |error: io::Error| format!("{path} can't be read: {error}.");
        // Looked at before it's opened: opening a pipe would wait for ever.
        if !std::fs::metadata(given).map_err(cant)?.is_file() {
            return Err(format!("{path} isn't a file."));
        }
        let file = File::open(given).map_err(cant)?;
        let metadata = file.metadata().map_err(cant)?;
        if !metadata.is_file() {
            return Err(format!("{path} isn't a file."));
        }
        let name = given.file_name().map(|name| name.as_bytes().to_vec());
        let name = String::from_utf8_lossy(&name.unwrap_or_default()).into_owned();
        offered.push((
            OfferedFile {
                name,
                size: metadata.len(),
            },
            file,
        ));
    }
    let files = offered.iter().map(|(file, _)| file).collect::<Vec<_>>();
    within_limits(0, 0, &files)?;
    Ok(offered)
}

/// Refuses files a draft can't take on top of the `count` it has, which
/// weigh `bytes`.
pub(crate) fn within_limits(
    count: usize,
    bytes: u64,
    files: &[&OfferedFile],
) -> Result<(), String> {
    if count + files.len() > MAX_DRAFT_ATTACHMENTS {
        return Err(format!(
            "A draft can have {MAX_DRAFT_ATTACHMENTS} files at most."
        ));
    }
    let total = files
        .iter()
        .try_fold(bytes, |total, file| total.checked_add(file.size));
    if total.is_none_or(|total| total > MAX_DRAFT_ATTACHMENT_BYTES as u64) {
        return Err(format!(
            "A draft's files can take {} MB together at most.",
            MAX_DRAFT_ATTACHMENT_BYTES / (1024 * 1024)
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_sender_cannot_choose_where_or_how_a_file_shows() {
        for (given, clean) in [
            ("report.pdf", "report.pdf"),
            ("../../.zshrc", "zshrc"),
            ("/etc/passwd", "passwd"),
            ("C:\\Windows\\run.bat", "run.bat"),
            (".hidden", "hidden"),
            ("...", "attachment"),
            ("", "attachment"),
            ("folder/", "attachment"),
            ("photo\u{202E}gpj.exe", "photogpj.exe"),
            ("a\nb\u{200B}.txt", "ab.txt"),
            (" spaced .txt. ", "spaced .txt"),
            ("Отчёт за май.pdf", "Отчёт за май.pdf"),
        ] {
            assert_eq!(clean_name(given), clean, "{given:?}");
        }
        let long = clean_name(&format!("{}.pdf", "ж".repeat(300)));
        assert!(long.len() <= MAX_NAME_BYTES && long.ends_with("ж.pdf"));
        assert_eq!(plainly("/Users/me/\u{202E}txt"), "/Users/me/\\u{202e}txt");
    }

    #[test]
    fn a_file_goes_to_the_real_folder_and_never_over_another() {
        let temp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(temp.path()).unwrap();
        let real = root.join("real");
        std::fs::create_dir(&real).unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        // The user sees where a link leads.
        let folder = Folder::open(link.to_str().unwrap()).unwrap();
        let target = folder.target("a.txt").unwrap();
        assert_eq!(target.folder, real.to_str().unwrap());
        assert_eq!(target.name, "a.txt");

        let new = folder.create("a.txt").unwrap();
        new.file.as_ref().unwrap().write_all(b"one").unwrap();
        new.keep().unwrap();
        let saved = std::fs::metadata(real.join("a.txt")).unwrap();
        assert_eq!(saved.mode() & 0o777, 0o600, "nobody runs it");
        // Taken now, so the next gets a number, and nothing is replaced. A
        // dangling link counts as taken too.
        assert_eq!(folder.target("a.txt").unwrap().name, "a (1).txt");
        std::os::unix::fs::symlink(root.join("elsewhere"), real.join("a (1).txt")).unwrap();
        assert_eq!(folder.target("a.txt").unwrap().name, "a (2).txt");
        assert!(folder.create("a.txt").is_err());
        assert!(folder.create("a (1).txt").is_err());
        assert!(!root.join("elsewhere").exists());
        assert_eq!(std::fs::read(real.join("a.txt")).unwrap(), b"one");

        // Given up, it leaves nothing.
        drop(folder.create("b.txt").unwrap());
        assert!(!real.join("b.txt").exists());

        // The link leads elsewhere by now: still the folder shown.
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&root, &link).unwrap();
        folder.create("c.txt").unwrap().keep().unwrap();
        assert!(real.join("c.txt").exists());
        // Another folder took its place: nothing is saved in either.
        std::fs::rename(&real, root.join("moved")).unwrap();
        std::fs::create_dir(&real).unwrap();
        assert!(folder.create("d.txt").is_err());
        assert!(!real.join("d.txt").exists() && !root.join("moved/d.txt").exists());

        assert!(Folder::open("relative").is_err());
        assert!(Folder::open(root.join("missing").to_str().unwrap()).is_err());
        assert!(Folder::open(root.join("moved/a.txt").to_str().unwrap()).is_err());
    }

    #[test]
    fn only_real_files_within_the_composers_limits_are_offered() {
        let temp = tempfile::tempdir().unwrap();
        let path = |name: &str| temp.path().join(name).to_str().unwrap().to_owned();
        std::fs::write(path("a.txt"), "abc").unwrap();
        let offered = offer(&[path("a.txt")]).unwrap();
        assert_eq!(offered[0].0.name, "a.txt");
        assert_eq!(offered[0].0.size, 3);
        assert!(offer(&[path("missing")]).is_err());
        assert!(offer(&[temp.path().to_str().unwrap().to_owned()]).is_err());
        assert!(offer(&["a.txt".into()]).is_err());
        assert!(offer(&vec![path("a.txt"); MAX_DRAFT_ATTACHMENTS + 1]).is_err());

        let file = |size| OfferedFile {
            name: "a".into(),
            size,
        };
        let most = MAX_DRAFT_ATTACHMENT_BYTES as u64;
        assert!(within_limits(0, 0, &[&file(most)]).is_ok());
        assert!(within_limits(0, 1, &[&file(most)]).is_err());
        assert!(within_limits(0, 1, &[&file(u64::MAX)]).is_err());
        assert!(within_limits(MAX_DRAFT_ATTACHMENTS, 0, &[&file(1)]).is_err());
    }
}
