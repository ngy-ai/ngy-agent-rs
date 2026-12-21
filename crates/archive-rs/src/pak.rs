//! Chromium `data_pack` reader, versions 4 and 5.
//!
//! The layout is defined by `tools/grit/grit/format/data_pack.py` in Chromium:
//!
//! ```text
//! version 4: u32 version, u32 resource_count, u8 encoding, index...
//! version 5: u32 version, u8 encoding, [3 padding], u16 resource_count,
//!            u16 alias_count, index..., aliases..., data...
//! ```
//!
//! The index contains `resource_count + 1` entries of `u16 id, u32 offset`; the
//! last one is a sentinel whose offset is the end of the resource area. Aliases
//! are `u16 id, u16 index` pairs that point at an existing index entry.

use std::io::{self, Read, Seek};

use crate::{
    ArchiveEntry, ArchiveEntryKind, ArchiveFormat, ArchiveListing, ArchiveStorage, read_at,
};

const MAX_RESOURCES: usize = 65_536;
const MAX_ALIASES: usize = 65_536;

pub(crate) fn parse<R: Read + Seek>(
    reader: &mut R,
    head: &[u8],
    file_size: u64,
    version: u32,
) -> io::Result<Option<ArchiveListing>> {
    let (encoding, resource_count, alias_count, header_len) = match version {
        4 => {
            if head.len() < 9 {
                return Ok(None);
            }
            let count = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
            (head[8] as u32, count, 0usize, 9u64)
        }
        5 => {
            if head.len() < 12 || head[5..8] != [0, 0, 0] {
                return Ok(None);
            }
            let count = u16::from_le_bytes([head[8], head[9]]) as usize;
            let aliases = u16::from_le_bytes([head[10], head[11]]) as usize;
            (head[4] as u32, count, aliases, 12u64)
        }
        _ => return Ok(None),
    };
    if encoding > 2 || resource_count > MAX_RESOURCES || alias_count > MAX_ALIASES {
        return Ok(None);
    }

    let index_len = (resource_count + 1)
        .checked_mul(6)
        .and_then(|value| value.checked_add(alias_count.checked_mul(4)?))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "pak index overflow"))?;
    let data_offset = header_len
        .checked_add(index_len as u64)
        .filter(|offset| *offset <= file_size)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "pak index past EOF"))?;

    let index = read_at(reader, header_len, (resource_count + 1) * 6)?;
    let mut records = Vec::with_capacity(resource_count + 1);
    for chunk in index.as_chunks::<6>().0 {
        records.push((
            u16::from_le_bytes([chunk[0], chunk[1]]) as u32,
            u32::from_le_bytes([chunk[2], chunk[3], chunk[4], chunk[5]]) as u64,
        ));
    }
    if records.len() != resource_count + 1 {
        return Ok(None);
    }

    // The index is written sorted by id; the sentinel closes the last resource.
    for pair in records[..resource_count].windows(2) {
        if pair[0].0 >= pair[1].0 {
            return Ok(None);
        }
    }
    if records.first().is_none_or(|(id, _)| *id == 0) {
        return Ok(None);
    }
    if records
        .last()
        .is_none_or(|(id, offset)| *id != 0 || *offset != file_size)
    {
        return Ok(None);
    }
    if records[0].1 != data_offset {
        return Ok(None);
    }
    for pair in records.windows(2) {
        if pair[0].1 > pair[1].1 || pair[1].1 > file_size {
            return Ok(None);
        }
    }

    if alias_count > 0 {
        let alias_offset = header_len + (resource_count as u64 + 1) * 6;
        let alias_bytes = read_at(reader, alias_offset, alias_count * 4)?;
        for chunk in alias_bytes.as_chunks::<4>().0 {
            let _alias_id = u16::from_le_bytes([chunk[0], chunk[1]]);
            let target = u16::from_le_bytes([chunk[2], chunk[3]]) as usize;
            if target >= resource_count {
                return Ok(None);
            }
        }
    }

    let mut entries = Vec::with_capacity(resource_count);
    let mut compressed = 0usize;
    for index in 0..resource_count {
        let (id, offset) = records[index];
        let end = records[index + 1].1;
        let size = end.saturating_sub(offset);
        let storage = detect_storage(reader, offset, size)?;
        if storage == ArchiveStorage::Gzip {
            compressed += 1;
        }
        entries.push(ArchiveEntry {
            path: id.to_string(),
            id: Some(id),
            kind: ArchiveEntryKind::File,
            size,
            offset: Some(offset),
            storage,
            unpacked: false,
            link: None,
            depth: 0,
        });
    }

    Ok(Some(ArchiveListing {
        format: ArchiveFormat::Pak,
        version: Some(version),
        encoding: Some(encoding),
        aliases: alias_count,
        data_offset,
        file_size,
        files: entries.len(),
        dirs: 0,
        unpacked: 0,
        compressed,
        entries,
    }))
}

/// Peek at a resource's first bytes. The pak format does not record whether a
/// resource is compressed, so the only honest answer is what the payload starts
/// with.
fn detect_storage<R: Read + Seek>(
    reader: &mut R,
    offset: u64,
    size: u64,
) -> io::Result<ArchiveStorage> {
    if size < 2 {
        return Ok(ArchiveStorage::Raw);
    }
    let len = size.min(12) as usize;
    let head = read_at(reader, offset, len)?;
    if head.starts_with(&[0x1f, 0x8b]) {
        Ok(ArchiveStorage::Gzip)
    } else if head.starts_with(&[0x89, b'P', b'N', b'G']) {
        Ok(ArchiveStorage::Png)
    } else if head.starts_with(&[0xff, 0xd8, 0xff]) {
        Ok(ArchiveStorage::Jpeg)
    } else {
        Ok(ArchiveStorage::Raw)
    }
}
