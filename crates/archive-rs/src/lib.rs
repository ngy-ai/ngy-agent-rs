//! Chromium resource packs and Electron ASAR archives, read without extracting.
//!
//! Both containers sit next to an Electron shell's executable and look like
//! opaque binary files to a text editor. The window opens them as archives when
//! the bytes really are one of these layouts; the suffix alone is not evidence.
//!
//! - A Chromium `data_pack` (versions 4 and 5) starts with a version, an
//!   encoding byte, a resource count and an alias count, followed by a sorted
//!   `(u16 id, u32 offset)` index, a sentinel entry, an optional alias table and
//!   the resource bytes. Text resources are gzip streams inside that data area.
//! - An Electron ASAR archive starts with two nested Pickles: the first carries
//!   the size of the second, the second carries a JSON directory tree. File
//!   bytes follow the header uncompressed, addressed by `offset` relative to the
//!   end of the header.
//!
//! Parsing is deliberately strict. A file that merely carries the `.pak` or
//! `.asar` suffix is returned as [`None`] and stays a binary file in the editor.

mod asar;
mod pak;

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// A JSON header larger than this is not treated as an ASAR archive. The
/// largest real app.asar in this workspace carries a 6.4 MB header; 64 MB leaves
/// room without letting a corrupt length field allocate the machine away.
const MAX_ASAR_HEADER_BYTES: u64 = 64 * 1024 * 1024;

/// Never return more than this from one entry. The window only needs a preview;
/// a caller that wants the whole file can still call `read_entry` again with a
/// larger limit up to this cap.
pub const MAX_ENTRY_READ_BYTES: usize = 8 * 1024 * 1024;

/// The two containers this crate understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveFormat {
    /// Chromium's `resources.pak` / `data_pack` layout.
    Pak,
    /// Electron's `app.asar` layout.
    Asar,
}

/// What one row in the archive index is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveEntryKind {
    File,
    Directory,
    Link,
}

/// How an entry's bytes are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveStorage {
    /// A gzip stream (Chromium text resources).
    Gzip,
    /// A PNG image stored without gzip.
    Png,
    /// A JPEG image stored without gzip.
    Jpeg,
    /// Raw bytes, including uncompressed text and unknown binary payloads.
    Raw,
    /// The bytes live in `<archive>.unpacked/<path>`, outside the archive.
    External,
}

/// One resource (pak) or one node (asar) in the index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveEntry {
    /// ASAR path (`dir/file.js`), or the decimal resource id for a pak.
    pub path: String,
    /// Chromium resource id; `None` for ASAR entries.
    pub id: Option<u32>,
    pub kind: ArchiveEntryKind,
    /// Declared file size, or stored size for a pak resource.
    pub size: u64,
    /// Absolute offset of the payload in the archive. `None` for directories,
    /// links and ASAR files marked `unpacked`.
    pub offset: Option<u64>,
    pub storage: ArchiveStorage,
    pub unpacked: bool,
    /// ASAR symlink target, when the header says this node is a link.
    pub link: Option<String>,
    /// How many path segments precede the last one; used to indent the list.
    pub depth: usize,
}

/// Everything the viewer needs about one archive in one struct.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveListing {
    pub format: ArchiveFormat,
    /// `Some(4)` or `Some(5)` for a pak; `None` for ASAR.
    pub version: Option<u32>,
    /// Chromium resource encoding (0 binary, 1 UTF-8, 2 UTF-16).
    pub encoding: Option<u32>,
    /// Number of aliases in a pak; zero for ASAR.
    pub aliases: usize,
    /// Bytes before the first resource payload.
    pub data_offset: u64,
    pub file_size: u64,
    /// Sorted: pak by resource id, ASAR by path.
    pub entries: Vec<ArchiveEntry>,
    pub files: usize,
    pub dirs: usize,
    pub unpacked: usize,
    /// Gzip-compressed pak resources.
    pub compressed: usize,
}

impl ArchiveListing {
    /// Entry indices whose path, decimal id or hex id contains `query`,
    /// case-insensitively. An empty query keeps every entry.
    pub fn filter(&self, query: &str) -> Vec<usize> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return (0..self.entries.len()).collect();
        }
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry_matches(entry, &needle))
            .map(|(index, _)| index)
            .collect()
    }
}

fn entry_matches(entry: &ArchiveEntry, needle: &str) -> bool {
    if entry.path.to_lowercase().contains(needle) {
        return true;
    }
    if let Some(id) = entry.id {
        let decimal = id.to_string();
        let hex = format!("{id:x}");
        if decimal.contains(needle) || hex.contains(needle) {
            return true;
        }
    }
    entry
        .link
        .as_ref()
        .is_some_and(|link| link.to_lowercase().contains(needle))
}

/// Bytes read from one entry for a preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryBytes {
    pub bytes: Vec<u8>,
    /// The entry is larger than the requested limit (or the gzip stream did not
    /// end inside it).
    pub truncated: bool,
}

/// Why an entry could not be read.
#[derive(Debug)]
pub enum ArchiveError {
    Io(io::Error),
    /// The index entry does not name a readable file payload.
    NotAFile,
    /// The payload is outside the archive or does not decompress.
    BadPayload(String),
}

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArchiveError::Io(error) => write!(formatter, "{error}"),
            ArchiveError::NotAFile => write!(formatter, "entry has no file payload"),
            ArchiveError::BadPayload(detail) => write!(formatter, "{detail}"),
        }
    }
}

impl From<io::Error> for ArchiveError {
    fn from(error: io::Error) -> Self {
        ArchiveError::Io(error)
    }
}

/// Detect and parse an archive. `Ok(None)` means the bytes are not a pak or
/// ASAR archive; the caller should keep treating the file as binary.
pub fn open(path: &Path) -> io::Result<Option<ArchiveListing>> {
    let mut file = File::open(path)?;
    let file_size = file.metadata()?.len();
    open_reader(&mut file, file_size)
}

/// The reader form of [`open`], used by tests and by callers that already have
/// an open handle.
pub fn open_reader<R: Read + Seek>(
    reader: &mut R,
    file_size: u64,
) -> io::Result<Option<ArchiveListing>> {
    let head = read_head(reader, 16)?;
    if head.len() < 4 {
        return Ok(None);
    }
    let version = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    match version {
        // ASAR's first uint32 is the size of the first Pickle's payload and is
        // always 4. A version-4 pak also starts with 4, so try the stricter
        // ASAR shape first and fall back to pak version 4.
        4 => {
            if let Some(listing) = asar::parse(reader, &head, file_size)? {
                return Ok(Some(listing));
            }
            pak::parse(reader, &head, file_size, version)
        }
        5 => pak::parse(reader, &head, file_size, version),
        _ => Ok(None),
    }
}

/// Read a preview of one entry.
///
/// `limit` is in bytes of the returned payload (decompressed for gzip). It is
/// capped by [`MAX_ENTRY_READ_BYTES`] so a malformed index cannot make the
/// window allocate without bound.
pub fn read_entry(
    archive_path: &Path,
    listing: &ArchiveListing,
    index: usize,
    limit: usize,
) -> Result<EntryBytes, ArchiveError> {
    let limit = limit.min(MAX_ENTRY_READ_BYTES);
    let Some(entry) = listing.entries.get(index) else {
        return Err(ArchiveError::NotAFile);
    };
    if entry.kind != ArchiveEntryKind::File {
        return Err(ArchiveError::NotAFile);
    }
    let mut file = File::open(archive_path)?;
    match listing.format {
        ArchiveFormat::Pak => read_pak_entry(&mut file, entry, limit),
        ArchiveFormat::Asar => read_asar_entry(archive_path, listing, entry, limit),
    }
}

fn read_pak_entry(
    file: &mut File,
    entry: &ArchiveEntry,
    limit: usize,
) -> Result<EntryBytes, ArchiveError> {
    let offset = entry.offset.ok_or(ArchiveError::NotAFile)?;
    let file_size = file.metadata()?.len();
    if offset
        .checked_add(entry.size)
        .is_none_or(|end| end > file_size)
    {
        return Err(ArchiveError::BadPayload(
            "resource points past the end of the pak".to_string(),
        ));
    }
    file.seek(SeekFrom::Start(offset))?;
    if entry.storage == ArchiveStorage::Gzip {
        let mut decoder = flate2::read::GzDecoder::new(file.take(entry.size));
        let mut bytes = Vec::new();
        decoder
            .by_ref()
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| ArchiveError::BadPayload(format!("gzip: {error}")))?;
        let truncated = bytes.len() > limit;
        bytes.truncate(limit);
        return Ok(EntryBytes { bytes, truncated });
    }
    let take = entry.size.min(limit as u64) as usize;
    let mut bytes = vec![0u8; take];
    file.read_exact(&mut bytes)?;
    Ok(EntryBytes {
        bytes,
        truncated: entry.size > limit as u64,
    })
}

fn read_asar_entry(
    archive_path: &Path,
    listing: &ArchiveListing,
    entry: &ArchiveEntry,
    limit: usize,
) -> Result<EntryBytes, ArchiveError> {
    if entry.unpacked {
        let path = unpacked_path(archive_path, &entry.path);
        let mut file = File::open(&path)?;
        let size = file.metadata()?.len();
        let mut bytes = Vec::new();
        file.by_ref()
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)?;
        let truncated = bytes.len() > limit || size > limit as u64;
        bytes.truncate(limit);
        return Ok(EntryBytes { bytes, truncated });
    }
    let offset = entry.offset.ok_or(ArchiveError::NotAFile)?;
    let absolute = listing
        .data_offset
        .checked_add(offset)
        .ok_or_else(|| ArchiveError::BadPayload("offset overflow".to_string()))?;
    if absolute
        .checked_add(entry.size)
        .is_none_or(|end| end > listing.file_size)
    {
        return Err(ArchiveError::BadPayload(
            "file points past the end of the asar".to_string(),
        ));
    }
    let mut file = File::open(archive_path)?;
    file.seek(SeekFrom::Start(absolute))?;
    let take = entry.size.min(limit as u64) as usize;
    let mut bytes = vec![0u8; take];
    file.read_exact(&mut bytes)?;
    Ok(EntryBytes {
        bytes,
        truncated: entry.size > limit as u64,
    })
}

fn unpacked_path(archive_path: &Path, relative: &str) -> PathBuf {
    let mut root = archive_path.as_os_str().to_os_string();
    root.push(".unpacked");
    PathBuf::from(root).join(relative)
}

/// Read `len` bytes starting at `offset`, without depending on the reader's
/// current position.
pub(crate) fn read_at<R: Read + Seek>(
    reader: &mut R,
    offset: u64,
    len: usize,
) -> io::Result<Vec<u8>> {
    reader.seek(SeekFrom::Start(offset))?;
    let mut bytes = vec![0u8; len];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn read_head<R: Read>(reader: &mut R, wanted: usize) -> io::Result<Vec<u8>> {
    let mut head = vec![0u8; wanted];
    let mut filled = 0;
    while filled < wanted {
        match reader.read(&mut head[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    head.truncate(filled);
    Ok(head)
}

pub(crate) fn max_asar_header_bytes() -> u64 {
    MAX_ASAR_HEADER_BYTES
}
