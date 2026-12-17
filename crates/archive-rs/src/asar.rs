//! Electron ASAR reader.
//!
//! Layout (all integers little-endian):
//!
//! ```text
//! u32 4                       size of the first Pickle's payload
//! u32 header_pickle_size      payload size of the second Pickle
//! u32 header_payload_size     = 4 + json_len + padding
//! u32 json_len
//! bytes[json_len]             JSON directory tree
//! bytes[padding]              zero to a 4-byte boundary
//! file bytes...               addressed by `offset` relative to this point
//! ```

use std::collections::HashSet;
use std::io::{self, Read, Seek};

use serde_json::{Map, Value};

use crate::{
    ArchiveEntry, ArchiveEntryKind, ArchiveFormat, ArchiveListing, ArchiveStorage,
    max_asar_header_bytes, read_at,
};

const MAX_ENTRIES: usize = 1_000_000;
const MAX_DEPTH: usize = 256;

pub(crate) fn parse<R: Read + Seek>(
    reader: &mut R,
    head: &[u8],
    file_size: u64,
) -> io::Result<Option<ArchiveListing>> {
    if head.len() < 16 {
        return Ok(None);
    }
    let size_pickle = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let header_pickle = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    let header_payload = u32::from_le_bytes([head[8], head[9], head[10], head[11]]);
    let json_len = u32::from_le_bytes([head[12], head[13], head[14], head[15]]);
    if size_pickle != 4 {
        return Ok(None);
    }
    let Some(second_payload) = header_pickle.checked_sub(4) else {
        return Ok(None);
    };
    if second_payload != header_payload {
        return Ok(None);
    }
    let Some(json_payload) = header_payload.checked_sub(4) else {
        return Ok(None);
    };
    if json_payload < json_len || json_payload - json_len > 3 {
        return Ok(None);
    }
    if u64::from(json_len) > max_asar_header_bytes() {
        return Ok(None);
    }
    let data_offset = 8u64
        .checked_add(u64::from(header_pickle))
        .filter(|offset| *offset <= file_size)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "asar header past EOF"))?;
    if data_offset != 16 + u64::from(json_len) + u64::from(json_payload - json_len) {
        return Ok(None);
    }

    let json = read_at(reader, 16, json_len as usize)?;
    let Ok(root) = serde_json::from_slice::<Value>(&json) else {
        return Ok(None);
    };
    let Some(files) = root.get("files").and_then(Value::as_object) else {
        return Ok(None);
    };

    let mut walk = Walk {
        file_size,
        data_offset,
        entries: Vec::new(),
        paths: HashSet::new(),
        files: 0,
        dirs: 0,
        unpacked: 0,
    };
    if walk.directory(files, "", 0).is_err() {
        return Ok(None);
    }
    let mut entries = walk.entries;
    entries.sort_by(|left, right| left.path.cmp(&right.path));
    for entry in &mut entries {
        entry.depth = entry.path.split('/').count().saturating_sub(1);
    }

    Ok(Some(ArchiveListing {
        format: ArchiveFormat::Asar,
        version: None,
        encoding: None,
        aliases: 0,
        data_offset,
        file_size,
        files: walk.files,
        dirs: walk.dirs,
        unpacked: walk.unpacked,
        compressed: 0,
        entries,
    }))
}

struct Walk {
    file_size: u64,
    data_offset: u64,
    entries: Vec<ArchiveEntry>,
    paths: HashSet<String>,
    files: usize,
    dirs: usize,
    unpacked: usize,
}

impl Walk {
    fn directory(
        &mut self,
        map: &Map<String, Value>,
        prefix: &str,
        depth: usize,
    ) -> Result<(), ()> {
        if depth > MAX_DEPTH {
            return Err(());
        }
        for (name, value) in map {
            if self.entries.len() >= MAX_ENTRIES {
                return Err(());
            }
            if !valid_name(name) {
                return Err(());
            }
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            if !self.paths.insert(path.clone()) {
                return Err(());
            }
            let Some(object) = value.as_object() else {
                return Err(());
            };
            if let Some(children) = object.get("files").and_then(Value::as_object) {
                self.dirs += 1;
                self.entries.push(ArchiveEntry {
                    path: path.clone(),
                    id: None,
                    kind: ArchiveEntryKind::Directory,
                    size: 0,
                    offset: None,
                    storage: ArchiveStorage::Raw,
                    unpacked: false,
                    link: None,
                    depth,
                });
                self.directory(children, &path, depth + 1)?;
                continue;
            }
            if let Some(link) = object.get("link").and_then(Value::as_str) {
                if link.is_empty() {
                    return Err(());
                }
                self.entries.push(ArchiveEntry {
                    path,
                    id: None,
                    kind: ArchiveEntryKind::Link,
                    size: 0,
                    offset: None,
                    storage: ArchiveStorage::Raw,
                    unpacked: false,
                    link: Some(link.to_string()),
                    depth,
                });
                continue;
            }
            let size = read_u64(object.get("size")).ok_or(())?;
            let unpacked = object
                .get("unpacked")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let offset = if unpacked {
                None
            } else {
                Some(read_u64(object.get("offset")).ok_or(())?)
            };
            if let Some(offset) = offset {
                let Some(end) = offset.checked_add(size) else {
                    return Err(());
                };
                let Some(end) = self.data_offset.checked_add(end) else {
                    return Err(());
                };
                if end > self.file_size {
                    return Err(());
                }
            }
            if unpacked {
                self.unpacked += 1;
            }
            self.files += 1;
            self.entries.push(ArchiveEntry {
                path,
                id: None,
                kind: ArchiveEntryKind::File,
                size,
                offset,
                storage: if unpacked {
                    ArchiveStorage::External
                } else {
                    ArchiveStorage::Raw
                },
                unpacked,
                link: None,
                depth,
            });
        }
        Ok(())
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains(':')
        && !name.contains('\0')
}

fn read_u64(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => text.parse().ok(),
        _ => None,
    }
}
