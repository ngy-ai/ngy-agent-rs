//! Parser and preview tests for `archive-rs`.
//!
//! The byte builders below write the documented layouts directly; the real
//! Chromium and Electron files are checked separately by
//! `installed_archives_match_the_generated_fixture` when they exist on this
//! machine.
//!
//! That fixture pins one installed Elo build: when the machine carries a
//! different build (its version or file size moved), the test still opens the
//! real archives and reads `package.json`, but only the pinned build is
//! compared field by field (ADR-268).

use std::io::Write;
use std::path::Path;

use archive_rs::{
    ArchiveEntryKind, ArchiveError, ArchiveFormat, ArchiveListing, ArchiveStorage, open, read_entry,
};
use flate2::Compression;
use flate2::write::GzEncoder;

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn build_pak(version: u32, resources: &[(u16, Vec<u8>)], aliases: &[(u16, u16)]) -> Vec<u8> {
    let mut resources = resources.to_vec();
    resources.sort_by_key(|(id, _)| *id);
    let count = resources.len();
    let header_len = if version == 4 { 9 } else { 12 };
    let data_offset = header_len + (count + 1) * 6 + aliases.len() * 4;
    let mut out = Vec::new();
    out.extend(version.to_le_bytes());
    if version == 4 {
        out.extend((count as u32).to_le_bytes());
        out.push(1);
    } else {
        out.push(1);
        out.extend([0, 0, 0]);
        out.extend((count as u16).to_le_bytes());
        out.extend((aliases.len() as u16).to_le_bytes());
    }
    let mut offset = data_offset as u32;
    for (id, data) in &resources {
        out.extend(id.to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += data.len() as u32;
    }
    out.extend(0u16.to_le_bytes());
    out.extend(offset.to_le_bytes());
    for (id, target) in aliases {
        out.extend(id.to_le_bytes());
        out.extend(target.to_le_bytes());
    }
    for (_, data) in &resources {
        out.extend(data);
    }
    assert_eq!(out.len(), offset as usize);
    out
}

fn build_asar(json: &str, data: &[u8]) -> Vec<u8> {
    let json = json.as_bytes();
    let padding = (4 - json.len() % 4) % 4;
    let header_payload = 4 + json.len() + padding;
    let header_pickle = 4 + header_payload;
    let mut out = Vec::new();
    out.extend(4u32.to_le_bytes());
    out.extend((header_pickle as u32).to_le_bytes());
    out.extend((header_payload as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(json);
    out.extend(std::iter::repeat_n(0u8, padding));
    out.extend(data);
    out
}

fn write_temp(name: &str, bytes: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    (dir, path)
}

fn pak_listing(bytes: &[u8]) -> ArchiveListing {
    let (_dir, path) = write_temp("test.pak", bytes);
    open(&path).unwrap().expect("pak should be recognized")
}

#[test]
fn pak_v5_reads_index_aliases_and_storage() {
    let png = {
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        bytes.extend([0u8; 8]);
        bytes
    };
    let bytes = build_pak(
        5,
        &[
            (10, gzip(b"hello")),
            (20, png.clone()),
            (30, b"plain".to_vec()),
        ],
        &[(99, 1)],
    );
    let listing = pak_listing(&bytes);
    assert_eq!(listing.format, ArchiveFormat::Pak);
    assert_eq!(listing.version, Some(5));
    assert_eq!(listing.encoding, Some(1));
    assert_eq!(listing.aliases, 1);
    assert_eq!(listing.files, 3);
    assert_eq!(listing.compressed, 1);
    let ids: Vec<u32> = listing
        .entries
        .iter()
        .filter_map(|entry| entry.id)
        .collect();
    assert_eq!(ids, [10, 20, 30]);
    assert_eq!(listing.entries[0].storage, ArchiveStorage::Gzip);
    assert_eq!(listing.entries[1].storage, ArchiveStorage::Png);
    assert_eq!(listing.entries[2].storage, ArchiveStorage::Raw);
    assert_eq!(listing.entries[2].size, 5);
    assert_eq!(
        listing.filter("20"),
        vec![1],
        "decimal resource ids are searchable"
    );
    assert_eq!(
        listing.filter("0x"),
        Vec::<usize>::new(),
        "a plain 0x prefix has no match"
    );
    assert_eq!(listing.filter("1e"), vec![2], "hex resource ids work");
}

#[test]
fn pak_v4_uses_a_nine_byte_header() {
    let bytes = build_pak(4, &[(1, b"one".to_vec()), (2, b"two".to_vec())], &[]);
    let listing = pak_listing(&bytes);
    assert_eq!(listing.version, Some(4));
    assert_eq!(listing.files, 2);
    assert_eq!(listing.data_offset, 9 + 3 * 6);
    assert_eq!(listing.entries[0].offset, Some(listing.data_offset));
    assert_eq!(listing.entries[1].size, 3);
}

#[test]
fn pak_rejects_incoherent_headers_instead_of_opening_them() {
    let good = build_pak(5, &[(1, b"hello".to_vec()), (2, b"world".to_vec())], &[]);
    let (_dir, path) = write_temp("bad.pak", &good);
    let mut bad = good.clone();
    // Sentinel offset no longer equals the file size.
    let sentinel = 12 + 2 * 6;
    bad[sentinel + 2..sentinel + 6].copy_from_slice(&0u32.to_le_bytes());
    std::fs::write(&path, &bad).unwrap();
    assert!(open(&path).unwrap().is_none());

    // Non-zero padding bytes are not the version-5 header.
    let mut bad = good.clone();
    bad[5] = 7;
    std::fs::write(&path, &bad).unwrap();
    assert!(open(&path).unwrap().is_none());

    // A descending resource id is not a Chromium index.
    let mut bad = good.clone();
    bad[12..14].copy_from_slice(&3u16.to_le_bytes());
    std::fs::write(&path, &bad).unwrap();
    assert!(open(&path).unwrap().is_none());

    // Truncated files never become archives.
    std::fs::write(&path, &good[..8]).unwrap();
    assert!(open(&path).unwrap().is_none());
}

#[test]
fn asar_lists_directories_files_links_and_unpacked_entries() {
    let json = r#"{
      "files": {
        "a.txt": {"size": 5, "offset": "0"},
        "dir": {"files": {"b.txt": {"size": 3, "offset": "5"}}},
        "empty": {"files": {}},
        "ext.bin": {"size": 9, "unpacked": true},
        "link": {"link": "a.txt"}
      }
    }"#;
    let bytes = build_asar(json, b"hello123");
    let (_dir, path) = write_temp("test.asar", &bytes);
    let listing = open(&path).unwrap().expect("asar should be recognized");
    assert_eq!(listing.format, ArchiveFormat::Asar);
    assert_eq!(listing.files, 3);
    assert_eq!(listing.dirs, 2);
    assert_eq!(listing.unpacked, 1);
    assert_eq!(listing.data_offset, bytes.len() as u64 - 8);
    let paths: Vec<&str> = listing
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(
        paths,
        ["a.txt", "dir", "dir/b.txt", "empty", "ext.bin", "link"]
    );
    assert_eq!(listing.entries[0].kind, ArchiveEntryKind::File);
    assert_eq!(listing.entries[1].kind, ArchiveEntryKind::Directory);
    assert_eq!(listing.entries[1].depth, 0);
    assert_eq!(listing.entries[2].depth, 1);
    assert_eq!(listing.entries[4].storage, ArchiveStorage::External);
    assert_eq!(listing.entries[5].kind, ArchiveEntryKind::Link);
    assert_eq!(listing.entries[5].link.as_deref(), Some("a.txt"));

    let read = read_entry(&path, &listing, 0, 64).unwrap();
    assert_eq!(read.bytes, b"hello");
    assert!(!read.truncated);
    assert!(matches!(
        read_entry(&path, &listing, 1, 64),
        Err(ArchiveError::NotAFile)
    ));
}

#[test]
fn asar_reads_unpacked_files_next_to_the_archive() {
    let json = r#"{"files":{"ext.bin":{"size":3,"unpacked":true}}}"#;
    let bytes = build_asar(json, b"");
    let (dir, path) = write_temp("app.asar", &bytes);
    let unpacked = dir.path().join("app.asar.unpacked");
    std::fs::create_dir_all(&unpacked).unwrap();
    std::fs::write(unpacked.join("ext.bin"), b"out").unwrap();
    let listing = open(&path).unwrap().unwrap();
    let read = read_entry(&path, &listing, 0, 64).unwrap();
    assert_eq!(read.bytes, b"out");
}

#[test]
fn asar_rejects_bad_lengths_escaping_paths_and_out_of_range_offsets() {
    let good = build_asar(r#"{"files":{"a.txt":{"size":1,"offset":"0"}}}"#, b"x");
    let (_dir, path) = write_temp("bad.asar", &good);

    let mut bad = good.clone();
    bad[4..8].copy_from_slice(&0u32.to_le_bytes());
    std::fs::write(&path, &bad).unwrap();
    assert!(open(&path).unwrap().is_none());

    let escaped = build_asar(
        r#"{"files":{"..":{"files":{"x":{"size":0,"offset":"0"}}}}}"#,
        b"",
    );
    std::fs::write(&path, &escaped).unwrap();
    assert!(open(&path).unwrap().is_none());

    let outside = build_asar(r#"{"files":{"a.txt":{"size":10,"offset":"0"}}}"#, b"x");
    std::fs::write(&path, &outside).unwrap();
    assert!(open(&path).unwrap().is_none());

    std::fs::write(&path, b"not an archive at all").unwrap();
    assert!(open(&path).unwrap().is_none());
}

#[test]
fn previews_stop_at_the_requested_limit() {
    let bytes = build_pak(5, &[(7, gzip(b"hello"))], &[]);
    let (_dir, path) = write_temp("preview.pak", &bytes);
    let listing = open(&path).unwrap().unwrap();
    let read = read_entry(&path, &listing, 0, 3).unwrap();
    assert_eq!(read.bytes, b"hel");
    assert!(read.truncated);
}

/// `package.json` inside the installed asar: the build's name and version.
fn package_identity(path: &Path, listing: &ArchiveListing) -> (String, String) {
    let index = listing
        .entries
        .iter()
        .position(|entry| entry.path == "package.json")
        .expect("app.asar carries package.json");
    let read = read_entry(path, listing, index, 256 * 1024).expect("package.json is readable");
    let package: serde_json::Value =
        serde_json::from_slice(&read.bytes).expect("package.json is JSON");
    (
        package["name"].as_str().unwrap_or_default().to_string(),
        package["version"].as_str().unwrap_or_default().to_string(),
    )
}

#[test]
fn installed_archives_match_the_generated_fixture() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/real_archives.json")).unwrap();
    let pak_path = Path::new(r"E:\dev\elo\resources.pak");
    if pak_path.exists() {
        let pak = fixture["pak"].as_object().unwrap();
        let listing = open(pak_path).unwrap().expect("resources.pak is a pak");
        if listing.file_size == pak["file_size"].as_u64().unwrap() {
            assert_eq!(
                listing.version.unwrap() as u64,
                pak["version"].as_u64().unwrap()
            );
            assert_eq!(listing.files as u64, pak["resources"].as_u64().unwrap());
            assert_eq!(listing.aliases as u64, pak["aliases"].as_u64().unwrap());
            assert_eq!(listing.compressed as u64, pak["gzip"].as_u64().unwrap());
            assert_eq!(
                listing.entries.first().unwrap().id.unwrap() as u64,
                pak["first_id"].as_u64().unwrap()
            );
            assert_eq!(
                listing.entries.last().unwrap().id.unwrap() as u64,
                pak["last_id"].as_u64().unwrap()
            );
        } else {
            // Another Electron build: the snapshot is stale, but the reader
            // must still recognise the real pack.
            assert!(listing.files > 0, "an installed pak lists resources");
        }
        let first = read_entry(pak_path, &listing, 0, 1024).unwrap();
        assert!(
            !first.bytes.is_empty(),
            "first gzip resource must decompress"
        );
    }
    let asar_path = Path::new(r"E:\dev\elo\resources\app.asar");
    if asar_path.exists() {
        let asar = fixture["asar"].as_object().unwrap();
        let listing = open(asar_path).unwrap().expect("app.asar is an asar");
        let (name, version) = package_identity(asar_path, &listing);
        let pinned = version == asar["app_version"].as_str().unwrap()
            && listing.file_size == asar["file_size"].as_u64().unwrap();
        if pinned {
            assert_eq!(listing.files as u64, asar["files"].as_u64().unwrap());
            assert_eq!(listing.dirs as u64, asar["dirs"].as_u64().unwrap());
            assert_eq!(listing.unpacked as u64, asar["unpacked"].as_u64().unwrap());
            assert_eq!(listing.data_offset, asar["data_offset"].as_u64().unwrap());
            assert_eq!(name, asar["app_name"].as_str().unwrap());
            assert_eq!(version, asar["app_version"].as_str().unwrap());
        } else {
            // A newer Elo build: counts belong to another snapshot, so only
            // the live contract is asserted.
            assert!(listing.files > 0, "an installed asar lists files");
            assert!(
                !name.is_empty() && !version.is_empty(),
                "package.json identity"
            );
        }
    }
}
