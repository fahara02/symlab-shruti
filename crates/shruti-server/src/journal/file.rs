//! A journal of files on the server's own disk: one file per dictation, `<id>.journal`, in a
//! folder the host chooses. Each record is written as its length (4 bytes), its checksum (FNV-1a,
//! 8 bytes) and its bytes, then the file is synced (fsync) before `append` returns. On Unix the
//! file is readable by its owner only.
//!
//! A crash during a write leaves a last record cut short: it is dropped when the journal is read,
//! as the events in it were never shown to a client, and [`Journal::trim`] cuts it off the file
//! when a new hub starts, so the next record follows a whole one. A whole record whose checksum
//! does not match is damage, and the journal is refused. On Unix the folder is its owner's only
//! (mode 0700).
//!
//! The hub's hold for a replaced speaker is kept beside a journal, never in it:
//! `<id>.journal.hold`, written whole to `<id>.journal.hold.tmp`, synced and renamed over the one
//! before, so it is the old hold or the new one, never a mix. A hub that does not know holds lists
//! and reads the journals as it always did, and leaves the file alone.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use shruti_core::fnv1a;

use crate::id::DictationId;
use crate::journal::{Journal, JournalError};

/// The ending of a journal file's name.
const EXTENSION: &str = "journal";
/// What a hold's file adds to its journal's name.
const HOLD_ENDING: &str = "hold";
/// Bytes of a record's length.
const LENGTH_BYTES: usize = 4;
/// Bytes of a record's checksum.
const CHECKSUM_BYTES: usize = 8;
/// Bytes before a record: its length and its checksum.
const HEAD_BYTES: usize = 12;

/// Journals as files in one folder.
#[derive(Debug)]
pub struct FileJournal {
    folder: PathBuf,
}

impl FileJournal {
    /// Journals in this folder, which is created if needed.
    ///
    /// # Errors
    ///
    /// When the folder cannot be created.
    pub fn open(folder: &Path) -> Result<FileJournal, JournalError> {
        create_private_folder(folder).map_err(io_error)?;
        Ok(FileJournal {
            folder: folder.to_path_buf(),
        })
    }

    /// The file of one dictation. Ids hold no path characters (`DictationId::parse`).
    fn path(&self, dictation: &DictationId) -> PathBuf {
        self.folder
            .join(format!("{}.{EXTENSION}", dictation.as_str()))
    }

    /// The file of a dictation's hold, beside its journal.
    fn hold_path(&self, dictation: &DictationId, ending: &str) -> PathBuf {
        self.folder.join(format!(
            "{}.{EXTENSION}.{HOLD_ENDING}{ending}",
            dictation.as_str()
        ))
    }
}

impl Journal for FileJournal {
    fn append(&mut self, dictation: &DictationId, record: &[u8]) -> Result<(), JournalError> {
        let length = u32::try_from(record.len()).map_err(|_long| JournalError::Damaged)?;
        let path = self.path(dictation);
        let new = !path.exists();
        let mut file = open_for_append(&path).map_err(io_error)?;
        let mut frame = Vec::with_capacity(record.len().saturating_add(HEAD_BYTES));
        frame.extend_from_slice(&length.to_le_bytes());
        frame.extend_from_slice(&fnv1a(record).to_le_bytes());
        frame.extend_from_slice(record);
        file.write_all(&frame).map_err(io_error)?;
        file.sync_data().map_err(io_error)?;
        if new {
            sync_folder(&self.folder).map_err(io_error)?;
        }
        Ok(())
    }

    fn records(&mut self, dictation: &DictationId) -> Result<Vec<Vec<u8>>, JournalError> {
        match fs::read(self.path(dictation)) {
            Ok(bytes) => frames(&bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(io_error(error)),
        }
    }

    fn delete(&mut self, dictation: &DictationId) -> Result<(), JournalError> {
        self.keep_hold(dictation, None)?;
        match fs::remove_file(self.path(dictation)) {
            Ok(()) => sync_folder(&self.folder).map_err(io_error),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error(error)),
        }
    }

    fn dictations(&mut self) -> Result<Vec<DictationId>, JournalError> {
        let mut found = Vec::new();
        for entry in fs::read_dir(&self.folder).map_err(io_error)? {
            let path = entry.map_err(io_error)?.path();
            if path.extension().and_then(|ending| ending.to_str()) != Some(EXTENSION) {
                continue;
            }
            let id = path.file_stem().and_then(|stem| stem.to_str());
            if let Some(id) = id.and_then(DictationId::parse) {
                found.push(id);
            }
        }
        found.sort();
        Ok(found)
    }

    fn keep_hold(
        &mut self,
        dictation: &DictationId,
        hold: Option<&[u8]>,
    ) -> Result<(), JournalError> {
        let path = self.hold_path(dictation, "");
        let Some(bytes) = hold else {
            return match fs::remove_file(&path) {
                Ok(()) => sync_folder(&self.folder).map_err(io_error),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(io_error(error)),
            };
        };
        let temporary = self.hold_path(dictation, ".tmp");
        let mut file = open_new(&temporary).map_err(io_error)?;
        file.write_all(bytes).map_err(io_error)?;
        file.sync_data().map_err(io_error)?;
        fs::rename(&temporary, &path).map_err(io_error)?;
        sync_folder(&self.folder).map_err(io_error)
    }

    fn hold(&mut self, dictation: &DictationId) -> Result<Option<Vec<u8>>, JournalError> {
        match fs::read(self.hold_path(dictation, "")) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(io_error(error)),
        }
    }

    fn trim(&mut self, dictation: &DictationId) -> Result<(), JournalError> {
        let path = self.path(dictation);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(io_error(error)),
        };
        let whole = whole_length(&bytes)?;
        if whole == bytes.len() {
            return Ok(());
        }
        let length = u64::try_from(whole).map_err(|_long| JournalError::Damaged)?;
        let file = OpenOptions::new()
            .write(true)
            .open(&path)
            .map_err(io_error)?;
        file.set_len(length).map_err(io_error)?;
        file.sync_all().map_err(io_error)
    }
}

/// Creates the journal's folder, private to its owner on Unix; an existing folder is made
/// private too where its owner may.
fn create_private_folder(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    let _recursive = builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let _private = builder.mode(0o700);
        builder.create(folder)?;
        // Best effort: a folder made by someone else (a mounted volume) keeps its mode.
        let _owner_only = fs::set_permissions(folder, fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    {
        builder.create(folder)?;
    }
    Ok(())
}

/// Opens a journal file to add to it; a new one is private to its owner on Unix.
fn open_for_append(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    let _options = options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let _private = options.mode(0o600);
    }
    options.open(path)
}

/// Opens a hold's file to write it whole, emptied first; private to its owner on Unix.
fn open_new(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    let _options = options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let _private = options.mode(0o600);
    }
    options.open(path)
}

/// Makes a new or removed file name durable: on Unix the folder itself is synced. Other systems
/// have no such call for a folder.
fn sync_folder(folder: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::open(folder)?.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _folder = folder;
    }
    Ok(())
}

/// Splits a file into its records. A last record cut short is dropped; a whole record with a
/// wrong checksum is damage.
fn frames(bytes: &[u8]) -> Result<Vec<Vec<u8>>, JournalError> {
    let mut records = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let Some((record, after)) = next_frame(rest)? else {
            break;
        };
        records.push(record.to_vec());
        rest = after;
    }
    Ok(records)
}

/// Bytes from the start up to the end of the last whole record.
fn whole_length(bytes: &[u8]) -> Result<usize, JournalError> {
    let mut rest = bytes;
    while let Some((_record, after)) = next_frame(rest)? {
        rest = after;
    }
    Ok(bytes.len().saturating_sub(rest.len()))
}

/// A record and the bytes after it.
type Split<'bytes> = (&'bytes [u8], &'bytes [u8]);

/// The next record and the bytes after it; `None` when the bytes end inside it.
fn next_frame(bytes: &[u8]) -> Result<Option<Split<'_>>, JournalError> {
    let Some((length, rest)) = bytes.split_first_chunk::<LENGTH_BYTES>() else {
        return Ok(None);
    };
    let Some((checksum, rest)) = rest.split_first_chunk::<CHECKSUM_BYTES>() else {
        return Ok(None);
    };
    let length =
        usize::try_from(u32::from_le_bytes(*length)).map_err(|_long| JournalError::Damaged)?;
    let (Some(record), Some(after)) = (rest.get(..length), rest.get(length..)) else {
        return Ok(None);
    };
    if fnv1a(record) != u64::from_le_bytes(*checksum) {
        return Err(JournalError::Damaged);
    }
    Ok(Some((record, after)))
}

/// An input or output error, by its kind only: its text may hold a path.
fn io_error(error: io::Error) -> JournalError {
    JournalError::Io(error.kind())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(record: &[u8]) -> Vec<u8> {
        let mut bytes = u32::try_from(record.len()).unwrap().to_le_bytes().to_vec();
        bytes.extend_from_slice(&fnv1a(record).to_le_bytes());
        bytes.extend_from_slice(record);
        bytes
    }

    // covers: REQ-SERVER-015
    #[test]
    fn a_record_cut_short_is_dropped_and_a_wrong_checksum_is_damage() {
        let mut bytes = frame(b"first");
        bytes.extend(frame(b"second"));
        assert_eq!(
            frames(&bytes).unwrap(),
            vec![b"first".to_vec(), b"second".to_vec()]
        );
        let cut = &bytes[..bytes.len() - 2];
        assert_eq!(frames(cut).unwrap(), vec![b"first".to_vec()]);
        let mut damaged = bytes.clone();
        let last = damaged.len() - 1;
        damaged[last] ^= 1;
        assert_eq!(frames(&damaged), Err(JournalError::Damaged));
    }

    /// A folder of its own under the temporary folder.
    fn folder(name: &str) -> PathBuf {
        let unique = format!("shruti-journal-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(unique);
        let _fresh = fs::remove_dir_all(&folder);
        folder
    }

    // covers: REQ-SERVER-022
    #[test]
    fn trim_cuts_off_a_torn_record_so_the_next_append_reads_back() {
        let folder = folder("trim");
        let mut journal = FileJournal::open(&folder).unwrap();
        let id = DictationId::parse("d-1").unwrap();
        journal.append(&id, b"first").unwrap();
        let torn = &frame(b"second")[..9];
        open_for_append(&journal.path(&id))
            .unwrap()
            .write_all(torn)
            .unwrap();
        journal.trim(&id).unwrap();
        journal.append(&id, b"third").unwrap();
        assert_eq!(
            journal.records(&id).unwrap(),
            vec![b"first".to_vec(), b"third".to_vec()]
        );
        journal.trim(&id).unwrap();
        assert_eq!(journal.records(&id).unwrap().len(), 2);
        journal
            .trim(&DictationId::parse("d-none").unwrap())
            .unwrap();
        let _cleaned = fs::remove_dir_all(&folder);
    }

    // covers: REQ-SERVER-027
    #[cfg(unix)]
    #[test]
    fn the_folder_is_its_owners_only() {
        use std::os::unix::fs::PermissionsExt;
        let folder = folder("mode");
        let _journal = FileJournal::open(&folder).unwrap();
        let mode = fs::metadata(&folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        let _cleaned = fs::remove_dir_all(&folder);
    }

    // covers: REQ-SERVER-037
    #[test]
    fn a_hold_is_kept_beside_the_journal_never_in_it() {
        let folder = folder("hold");
        let mut journal = FileJournal::open(&folder).unwrap();
        let id = DictationId::parse("d-hold").unwrap();
        journal.append(&id, b"events").unwrap();
        journal.keep_hold(&id, Some(b"first")).unwrap();
        journal.keep_hold(&id, Some(b"second")).unwrap();
        assert_eq!(journal.hold(&id).unwrap(), Some(b"second".to_vec()));
        assert_eq!(journal.records(&id).unwrap(), vec![b"events".to_vec()]);
        assert_eq!(journal.dictations().unwrap(), vec![id.clone()]);
        let names: Vec<String> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !names.iter().any(|name| name.ends_with(".tmp")),
            "{names:?}"
        );
        journal.keep_hold(&id, None).unwrap();
        assert_eq!(journal.hold(&id).unwrap(), None);
        journal.keep_hold(&id, Some(b"third")).unwrap();
        journal.delete(&id).unwrap();
        assert_eq!(journal.hold(&id).unwrap(), None, "deleted with its journal");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        let _cleaned = fs::remove_dir_all(&folder);
    }
}
