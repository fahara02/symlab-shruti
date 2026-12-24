//! A journal of files on the server's own disk: one file per dictation, `<id>.journal`, in a
//! folder the host chooses. Each record is written as its length (4 bytes), its checksum (FNV-1a,
//! 8 bytes) and its bytes, then the file is synced (fsync) before `append` returns. On Unix the
//! file is readable by its owner only.
//!
//! A crash during a write leaves a last record cut short: it is dropped when the journal is read,
//! as the events in it were never shown to a client. A whole record whose checksum does not match
//! is damage, and the journal is refused.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use shruti_core::fnv1a;

use crate::id::DictationId;
use crate::journal::{Journal, JournalError};

/// The ending of a journal file's name.
const EXTENSION: &str = "journal";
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
        fs::create_dir_all(folder).map_err(io_error)?;
        Ok(FileJournal {
            folder: folder.to_path_buf(),
        })
    }

    /// The file of one dictation. Ids hold no path characters (`DictationId::parse`).
    fn path(&self, dictation: &DictationId) -> PathBuf {
        self.folder
            .join(format!("{}.{EXTENSION}", dictation.as_str()))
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
}
