//! The file behind a document. The rule throughout: never write over bytes
//! Nagi has not seen, and never leave a file half written.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Enough of a file's metadata to notice that it may have changed.
type Stamp = (i64, i64, u64, u64);

#[derive(Debug)]
pub enum SaveError {
    /// The file is not what was last read or written.
    Conflict {
        deleted: bool,
    },
    Io(io::Error),
}

impl From<io::Error> for SaveError {
    fn from(error: io::Error) -> Self {
        SaveError::Io(error)
    }
}

#[derive(Default)]
pub struct Document {
    path: Option<PathBuf>,
    /// The text the file held when last read or written, or `None` if what is
    /// on disk has not been seen.
    known: Option<String>,
    stamp: Option<Stamp>,
    autosave_off: bool,
}

/// The file a `file://` URL names, which is how Finder says what to open.
pub fn path_from_url(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    // Past the host, which is empty or "localhost".
    let path = &rest.as_bytes()[rest.find('/')?..];
    let mut bytes = Vec::with_capacity(path.len());
    let mut i = 0;
    while i < path.len() {
        let escaped = (path[i] == b'%')
            .then(|| path.get(i + 1..i + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escaped {
            Some(byte) => {
                bytes.push(byte);
                i += 3;
            }
            None => {
                bytes.push(path[i]);
                i += 1;
            }
        }
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

/// The text of a file, and whether saving it back would give the same bytes.
/// Line endings become `\n` and a byte order mark is dropped.
fn read(path: &Path) -> io::Result<(String, bool)> {
    let raw = fs::read_to_string(path)?;
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let unchanged = text == raw;
    Ok((text, unchanged))
}

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.mtime(), meta.mtime_nsec(), meta.len(), meta.ino()))
}

/// FNV-1a, which gives the same answer from one build to the next.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

impl Document {
    /// Opens a UTF-8 file. Anything else is refused, as saving would destroy
    /// whatever could not be read.
    pub fn open(path: &Path) -> io::Result<(Self, String)> {
        let before = stamp(path);
        let (text, unchanged) = read(path)?;
        let document = Self {
            path: Some(path.to_owned()),
            known: Some(text.clone()),
            stamp: before,
            // Left to an explicit save, which changes the bytes.
            autosave_off: !unchanged,
        };
        Ok((document, text))
    }

    /// A file that is to be created by the first save.
    pub fn new_file(path: &Path) -> Self {
        Self {
            path: Some(path.to_owned()),
            ..Self::default()
        }
    }

    /// The document of a recovered draft. `base` is the hash of the text the
    /// draft started from; if the file has moved on since, saving asks first.
    /// It is never auto-saved.
    pub fn recovered(path: Option<PathBuf>, base: Option<u64>) -> Self {
        let disk = path
            .as_deref()
            .and_then(|p| Some((read(p).ok()?.0, stamp(p))));
        let (known, stamp) = match disk {
            Some((text, stamp)) if Some(hash(&text)) == base => (Some(text), stamp),
            _ => (None, None),
        };
        Self {
            autosave_off: path.is_some(),
            path,
            known,
            stamp,
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn base(&self) -> Option<u64> {
        self.known.as_deref().map(hash)
    }

    pub fn can_autosave(&self) -> bool {
        self.path.is_some() && self.known.is_some() && !self.autosave_off
    }

    pub fn suspend_autosave(&mut self) {
        self.autosave_off = true;
    }

    /// Writes to the document's own file, if that is still as last seen.
    pub fn save(&mut self, text: &str) -> Result<(), SaveError> {
        let Some(path) = self.path.clone() else {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no file name").into());
        };
        match read(&path) {
            Ok((disk, _)) if self.known.as_deref() == Some(disk.as_str()) => {}
            Ok(_) => return Err(self.conflict(false)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if self.known.is_some() {
                    return Err(self.conflict(true));
                }
            }
            // Unreadable, or no longer UTF-8.
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                return Err(self.conflict(false));
            }
            Err(e) => return Err(e.into()),
        }
        self.write(&path, text)
    }

    /// Writes to a file the writer has just chosen, replacing what is there.
    pub fn save_as(&mut self, path: &Path, text: &str) -> Result<(), SaveError> {
        self.write(path, text)
    }

    fn write(&mut self, path: &Path, text: &str) -> Result<(), SaveError> {
        write_atomically(path, text.as_bytes(), true)?;
        self.path = Some(path.to_owned());
        self.known = Some(text.to_owned());
        self.stamp = stamp(path);
        self.autosave_off = false;
        Ok(())
    }

    fn conflict(&mut self, deleted: bool) -> SaveError {
        self.known = None;
        self.autosave_off = true;
        SaveError::Conflict { deleted }
    }

    /// Reports, once, that something else has changed or removed the file.
    /// The result says whether it was removed.
    pub fn poll(&mut self) -> Option<bool> {
        let path = self.path.clone()?;
        self.known.as_ref()?;
        let now = stamp(&path);
        if now == self.stamp {
            return None;
        }
        self.stamp = now;
        match read(&path) {
            Ok((disk, _)) if self.known.as_deref() == Some(disk.as_str()) => None,
            result => {
                let deleted = result.is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
                self.conflict(deleted);
                Some(deleted)
            }
        }
    }

    /// The writer has chosen their text over what is on disk now.
    pub fn keep_mine(&mut self) {
        let Some(path) = &self.path else { return };
        match read(path) {
            Ok((disk, unchanged)) => {
                self.known = Some(disk);
                self.stamp = stamp(path);
                self.autosave_off = !unchanged;
            }
            Err(_) => self.known = None,
        }
    }
}

/// Writes a temporary file beside `path` and renames it into place, carrying
/// over permissions, extended attributes and access lists. A `durable` write
/// also waits for the disk, so that it survives a power cut.
pub fn write_atomically(path: &Path, contents: &[u8], durable: bool) -> io::Result<()> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    // Through a symlink, replace what it points at rather than the link.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let original = fs::metadata(&target).ok();
    if original
        .as_ref()
        .is_some_and(|m| m.permissions().readonly())
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the file is read-only",
        ));
    }
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a file name"))?;
    let temporary = target.with_file_name(format!(
        ".{}.nagi-{}-{}",
        name.to_string_lossy().chars().take(64).collect::<String>(),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));

    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(contents)?;
        if let Some(original) = &original {
            copy_attributes(&target, &temporary)?;
            file.set_permissions(original.permissions())?;
        }
        if durable {
            file.sync_all()?;
        }
        fs::rename(&temporary, &target)?;
        if durable && let Some(parent) = target.parent() {
            // Makes the rename durable; not every file system allows it.
            let _ = File::open(parent).and_then(|dir| dir.sync_all());
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(target_os = "macos")]
fn copy_attributes(from: &Path, to: &Path) -> io::Result<()> {
    use std::ffi::CString;
    let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other);
    let (from, to) = (c(from)?, c(to)?);
    // SAFETY: both are NUL-terminated paths and no state is passed.
    let status = unsafe {
        libc::copyfile(
            from.as_ptr(),
            to.as_ptr(),
            std::ptr::null_mut(),
            libc::COPYFILE_XATTR | libc::COPYFILE_ACL,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A fresh directory, removed when dropped.
    pub(crate) struct Dir(pub PathBuf);

    impl Dir {
        pub fn new() -> Self {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "nagi-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        pub fn file(&self, name: &str, contents: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, contents).unwrap();
            path
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn on_disk(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn saves_over_what_it_opened_and_leaves_nothing_behind() {
        let dir = Dir::new();
        let path = dir.file("a.md", "one");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let (mut doc, text) = Document::open(&path).unwrap();
        assert_eq!(text, "one");
        assert!(doc.can_autosave());
        doc.save("two").unwrap();
        doc.save("three").unwrap();
        assert_eq!(on_disk(&path), "three");
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o640);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
        assert_eq!(doc.poll(), None, "our own save is not an outside change");
    }

    #[test]
    fn never_writes_over_an_outside_edit() {
        let dir = Dir::new();
        let path = dir.file("a.md", "one");
        let (mut doc, _) = Document::open(&path).unwrap();
        fs::write(&path, "theirs").unwrap();
        assert!(matches!(
            doc.save("mine"),
            Err(SaveError::Conflict { deleted: false })
        ));
        assert!(!doc.can_autosave());
        assert!(doc.save("mine").is_err(), "asking again changes nothing");
        assert_eq!(on_disk(&path), "theirs");

        doc.keep_mine();
        doc.save("mine").unwrap();
        assert_eq!(on_disk(&path), "mine");
    }

    #[test]
    fn notices_a_change_or_removal_once() {
        let dir = Dir::new();
        let path = dir.file("a.md", "one");
        let (mut doc, _) = Document::open(&path).unwrap();
        fs::write(&path, "longer").unwrap();
        assert_eq!(doc.poll(), Some(false));
        assert_eq!(doc.poll(), None);

        let (mut doc, _) = Document::open(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(doc.poll(), Some(true));
        assert!(!doc.can_autosave());
        doc.save("back").unwrap();
        assert_eq!(on_disk(&path), "back");

        let (mut doc, _) = Document::open(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(matches!(
            doc.save("x"),
            Err(SaveError::Conflict { deleted: true })
        ));
        assert!(!path.exists());
    }

    #[test]
    fn a_new_file_waits_for_an_explicit_save_and_does_not_clobber() {
        let dir = Dir::new();
        let path = dir.0.join("new.md");
        let mut doc = Document::new_file(&path);
        assert!(!doc.can_autosave());
        dir.file("new.md", "appeared meanwhile");
        assert!(doc.save("mine").is_err());
        assert_eq!(on_disk(&path), "appeared meanwhile");
    }

    #[test]
    fn other_line_endings_are_kept_until_an_explicit_save() {
        let dir = Dir::new();
        for raw in ["a\r\nb", "\u{feff}a\nb"] {
            let path = dir.file("a.md", raw);
            let (mut doc, text) = Document::open(&path).unwrap();
            assert_eq!(text, "a\nb");
            assert!(!doc.can_autosave());
            assert_eq!(on_disk(&path), raw);
            doc.save(&text).unwrap();
            assert_eq!(on_disk(&path), "a\nb");
            assert!(doc.can_autosave());
        }
    }

    #[test]
    fn reads_the_urls_finder_sends() {
        for (url, path) in [
            ("file:///a/note.md", "/a/note.md"),
            ("file://localhost/a/b%20c.md", "/a/b c.md"),
            ("file:///Gr%C3%BC%C3%9Fe%23.md", "/Grüße#.md"),
            ("file:///100%.md", "/100%.md"),
        ] {
            assert_eq!(path_from_url(url), Some(PathBuf::from(path)), "{url}");
        }
        assert_eq!(path_from_url("https://example.com/a.md"), None);
    }

    #[test]
    fn refuses_what_is_not_utf8() {
        let dir = Dir::new();
        let path = dir.0.join("latin1.md");
        fs::write(&path, b"gr\xfc\xdfe").unwrap();
        assert!(Document::open(&path).is_err());
    }

    #[test]
    fn respects_read_only_and_follows_symlinks() {
        let dir = Dir::new();
        let path = dir.file("a.md", "one");
        let link = dir.0.join("link.md");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        let (mut doc, _) = Document::open(&link).unwrap();
        doc.save("two").unwrap();
        assert_eq!(on_disk(&path), "two");
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());

        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        assert!(matches!(doc.save("three"), Err(SaveError::Io(_))));
        assert_eq!(on_disk(&path), "two");
    }

    #[test]
    fn a_recovered_draft_saves_only_over_the_text_it_started_from() {
        let dir = Dir::new();
        let path = dir.file("a.md", "one");
        let base = Document::open(&path).unwrap().0.base();

        let mut doc = Document::recovered(Some(path.clone()), base);
        assert!(!doc.can_autosave());
        doc.save("draft").unwrap();

        fs::write(&path, "moved on").unwrap();
        let mut doc = Document::recovered(Some(path.clone()), base);
        assert!(doc.save("draft").is_err());
        assert_eq!(on_disk(&path), "moved on");
    }
}
