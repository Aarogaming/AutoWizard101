//! KingsIsle WAD (.wad) archive reader ported from libkiwad, wizwad, and ProjectMaelstrom's WadArchiveReader.cs.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "fallback.archive.wad-read",
        inputs: &["wad-file"],
        outputs: &["entry-listing", "entry-bytes"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use flate2::read::ZlibDecoder;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

const KIWAD_MAGIC: &[u8; 5] = b"KIWAD";
/// Fixed bytes of one directory entry: five `u32` fields and the compression flag.
const ENTRY_HEADER_BYTES: u64 = 21;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WadEntryInfo {
    pub path: String,
    pub offset: u32,
    pub size: u32,
    pub compressed_size: u32,
    pub is_compressed: bool,
    pub checksum: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum WadError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid magic: expected 'KIWAD', found {0:?}")]
    InvalidMagic(Vec<u8>),
    #[error("Entry not found: {0}")]
    EntryNotFound(String),
    #[error("declared length {0} exceeds the archive")]
    Oversized(u64),
}

pub struct WadArchiveReader {
    file: File,
    pub version: u32,
    pub entry_count: u32,
    pub entries: HashMap<String, WadEntryInfo>,
}

impl WadArchiveReader {
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, WadError> {
        let mut file = File::open(path)?;
        let mut magic = [0u8; 5];
        file.read_exact(&mut magic)?;

        if &magic != KIWAD_MAGIC {
            return Err(WadError::InvalidMagic(magic.to_vec()));
        }

        let mut buf4 = [0u8; 4];
        file.read_exact(&mut buf4)?;
        let version = u32::from_le_bytes(buf4);

        file.read_exact(&mut buf4)?;
        let entry_count = u32::from_le_bytes(buf4);
        // Counts and lengths come from the file, so none may promise more than it holds.
        let archive_len = file.metadata()?.len();
        if u64::from(entry_count) * ENTRY_HEADER_BYTES > archive_len {
            return Err(WadError::Oversized(u64::from(entry_count)));
        }

        if version >= 2 {
            let mut buf1 = [0u8; 1];
            file.read_exact(&mut buf1)?;
        }

        let mut entries = HashMap::with_capacity(entry_count as usize);

        for _ in 0..entry_count {
            file.read_exact(&mut buf4)?;
            let offset = u32::from_le_bytes(buf4);

            file.read_exact(&mut buf4)?;
            let size = u32::from_le_bytes(buf4);

            file.read_exact(&mut buf4)?;
            let compressed_size = u32::from_le_bytes(buf4);

            let mut bool_buf = [0u8; 1];
            file.read_exact(&mut bool_buf)?;
            let is_compressed = bool_buf[0] != 0;

            file.read_exact(&mut buf4)?;
            let checksum = u32::from_le_bytes(buf4);

            file.read_exact(&mut buf4)?;
            let path_len = u32::from_le_bytes(buf4) as usize;

            if path_len as u64 > archive_len {
                return Err(WadError::Oversized(path_len as u64));
            }
            let mut path_bytes = vec![0u8; path_len];
            file.read_exact(&mut path_bytes)?;

            let entry_path = String::from_utf8_lossy(&path_bytes)
                .trim_end_matches('\0')
                .to_string();

            let entry = WadEntryInfo {
                path: entry_path.clone(),
                offset,
                size,
                compressed_size,
                is_compressed,
                checksum,
            };

            entries.insert(entry_path.to_ascii_lowercase(), entry);
        }

        Ok(Self {
            file,
            version,
            entry_count,
            entries,
        })
    }

    /// Extract entry data by name (case-insensitive)
    pub fn extract(&mut self, entry_name: &str) -> Result<Vec<u8>, WadError> {
        let entry = self
            .entries
            .get(&entry_name.to_ascii_lowercase())
            .cloned()
            .ok_or_else(|| WadError::EntryNotFound(entry_name.to_string()))?;

        self.extract_entry(&entry)
    }

    /// Reads and decompresses (if required) an entry's raw data bytes.
    pub fn extract_entry(&mut self, entry: &WadEntryInfo) -> Result<Vec<u8>, WadError> {
        self.file.seek(SeekFrom::Start(entry.offset as u64))?;

        let read_size = if entry.is_compressed {
            entry.compressed_size as usize
        } else {
            entry.size as usize
        };

        let archive_len = self.file.metadata()?.len();
        if read_size as u64 > archive_len {
            return Err(WadError::Oversized(read_size as u64));
        }
        let mut data = vec![0u8; read_size];
        self.file.read_exact(&mut data)?;

        if !entry.is_compressed {
            return Ok(data);
        }

        let mut decoder = ZlibDecoder::new(Cursor::new(data));
        let mut decompressed = Vec::with_capacity(entry.size as usize);
        decoder.read_to_end(&mut decompressed)?;

        Ok(decompressed)
    }
}

/// Lists an archive's entries whose path contains `filter`, as one JSON document. Opens the
/// archive read-only and extracts nothing.
pub fn listing_json<P: AsRef<Path>>(path: P, filter: &str) -> Result<String, WadError> {
    let reader = WadArchiveReader::open(path)?;
    let filter = filter.to_ascii_lowercase();
    let mut entries: Vec<&WadEntryInfo> = reader
        .entries
        .iter()
        .filter(|(key, _)| key.contains(&filter))
        .map(|(_, entry)| entry)
        .collect();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let listed: Vec<serde_json::Value> = entries
        .iter()
        .map(|e| serde_json::json!({ "path": e.path, "size": e.size, "compressed": e.is_compressed }))
        .collect();
    Ok(serde_json::json!({
        "version": reader.version,
        "declared": reader.entry_count,
        "entries": listed,
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn archive(entry_count: u32, path_len: u32) -> tempfile_path::Scratch {
        let mut bytes = b"KIWAD".to_vec();
        bytes.extend(1u32.to_le_bytes());
        bytes.extend(entry_count.to_le_bytes());
        // One stored entry "a" holding "hi" right after its directory record.
        let data_at = 13 + 21 + 1;
        for field in [data_at, 2, 0] {
            bytes.extend(u32::to_le_bytes(field));
        }
        bytes.push(0);
        bytes.extend(0u32.to_le_bytes());
        bytes.extend(path_len.to_le_bytes());
        bytes.extend(b"ahi");
        tempfile_path::Scratch::with(&bytes)
    }

    mod tempfile_path {
        use super::Write;
        use std::path::PathBuf;
        use std::sync::atomic::{AtomicU32, Ordering};

        pub struct Scratch(pub PathBuf);

        impl Scratch {
            pub fn with(bytes: &[u8]) -> Self {
                static NEXT: AtomicU32 = AtomicU32::new(0);
                let name = format!(
                    "maelstrom-wad-{}-{}.wad",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                );
                let path = std::env::temp_dir().join(name);
                let mut file = std::fs::File::create(&path).expect("create");
                file.write_all(bytes).expect("write");
                Self(path)
            }
        }

        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
    }

    #[test]
    fn reads_a_stored_entry_and_refuses_lengths_beyond_the_file() {
        let good = archive(1, 1);
        let mut reader = WadArchiveReader::open(&good.0).expect("open");
        assert_eq!(reader.extract("A").expect("extract"), b"hi");
        assert!(listing_json(&good.0, "A")
            .expect("list")
            .contains(r#""path":"a""#));
        assert!(listing_json(&good.0, "zz")
            .expect("list")
            .contains(r#""entries":[]"#));
        for bad in [archive(u32::MAX, 1), archive(1, u32::MAX)] {
            assert!(matches!(
                WadArchiveReader::open(&bad.0),
                Err(WadError::Oversized(_))
            ));
        }
    }
}
