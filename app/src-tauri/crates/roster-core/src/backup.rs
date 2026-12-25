//! A small, dependency-free ZIP writer and reader for the Start fresh backup.
//!
//! The backup is uncompressed (method 0), which is enough for one SQLite
//! snapshot and the hand machine folders. Every entry is checked by CRC and
//! size when the archive is read back, and the archive is only accepted after
//! that check passes.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const LOCAL_SIG: u32 = 0x0403_4b50;
const CENTRAL_SIG: u32 = 0x0201_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;

#[derive(Debug, Clone, PartialEq)]
pub struct ZipEntry {
    pub name: String,
    pub data: Vec<u8>,
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in bytes {
        crc ^= *byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn read_u16(data: &[u8], at: usize) -> Result<u16, String> {
    let slice = data.get(at..at + 2).ok_or_else(|| "The backup zip is cut short.".to_string())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(data: &[u8], at: usize) -> Result<u32, String> {
    let slice = data.get(at..at + 4).ok_or_else(|| "The backup zip is cut short.".to_string())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn dos_datetime() -> (u16, u16) {
    // A fixed, valid DOS date (2026-01-01 00:00) keeps archives deterministic.
    let _ = SystemTime::now().duration_since(UNIX_EPOCH);
    let time = 0u16;
    let date = ((2026 - 1980) << 9) | (1 << 5) | 1;
    (time, date)
}

struct ZipBuilder {
    data: Vec<u8>,
    central: Vec<u8>,
    count: u16,
}

impl ZipBuilder {
    fn new() -> Self {
        ZipBuilder {
            data: Vec::new(),
            central: Vec::new(),
            count: 0,
        }
    }

    fn add(&mut self, name: &str, bytes: &[u8], is_dir: bool) -> Result<(), String> {
        let name_bytes = name.as_bytes();
        if name_bytes.is_empty() || name_bytes.len() > u16::MAX as usize {
            return Err(format!("The backup entry name is not valid: {name}"));
        }
        if bytes.len() > u32::MAX as usize || self.data.len() > u32::MAX as usize {
            return Err("The backup is too large for a single zip archive.".to_string());
        }
        let next_count = self.count.checked_add(1).ok_or_else(|| "The backup has too many entries.".to_string())?;
        let crc = crc32(bytes);
        let size = bytes.len() as u32;
        let offset = self.data.len() as u32;
        let (time, date) = dos_datetime();
        let flags = 0x0800u16; // UTF-8 names
        let method = 0u16; // stored

        put_u32(&mut self.data, LOCAL_SIG);
        put_u16(&mut self.data, 20);
        put_u16(&mut self.data, flags);
        put_u16(&mut self.data, method);
        put_u16(&mut self.data, time);
        put_u16(&mut self.data, date);
        put_u32(&mut self.data, crc);
        put_u32(&mut self.data, size);
        put_u32(&mut self.data, size);
        put_u16(&mut self.data, name_bytes.len() as u16);
        put_u16(&mut self.data, 0);
        self.data.extend_from_slice(name_bytes);
        self.data.extend_from_slice(bytes);

        put_u32(&mut self.central, CENTRAL_SIG);
        put_u16(&mut self.central, 20);
        put_u16(&mut self.central, 20);
        put_u16(&mut self.central, flags);
        put_u16(&mut self.central, method);
        put_u16(&mut self.central, time);
        put_u16(&mut self.central, date);
        put_u32(&mut self.central, crc);
        put_u32(&mut self.central, size);
        put_u32(&mut self.central, size);
        put_u16(&mut self.central, name_bytes.len() as u16);
        put_u16(&mut self.central, 0);
        put_u16(&mut self.central, 0);
        put_u16(&mut self.central, 0);
        put_u16(&mut self.central, 0);
        put_u32(&mut self.central, if is_dir { 0x10 } else { 0 });
        put_u32(&mut self.central, offset);
        self.central.extend_from_slice(name_bytes);
        self.count = next_count;
        Ok(())
    }

    fn finish(mut self) -> Result<Vec<u8>, String> {
        if self.data.len() > u32::MAX as usize || self.central.len() > u32::MAX as usize {
            return Err("The backup is too large for a single zip archive.".to_string());
        }
        let cd_offset = self.data.len() as u32;
        let cd_size = self.central.len() as u32;
        self.data.extend_from_slice(&self.central);
        put_u32(&mut self.data, EOCD_SIG);
        put_u16(&mut self.data, 0);
        put_u16(&mut self.data, 0);
        put_u16(&mut self.data, self.count);
        put_u16(&mut self.data, self.count);
        put_u32(&mut self.data, cd_size);
        put_u32(&mut self.data, cd_offset);
        put_u16(&mut self.data, 0);
        Ok(self.data)
    }
}

fn collect_dir(base: &Path, dir: &Path, prefix: &str, out: &mut Vec<(String, Vec<u8>, bool)>) -> Result<(), String> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("Could not read {} for the backup: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Could not read {} for the backup: {e}", dir.display()))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("Could not read {} for the backup: {e}", path.display()))?;
        if kind.is_symlink() {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().to_string();
        let name = format!("{prefix}/{file_name}");
        if kind.is_dir() {
            out.push((format!("{name}/"), Vec::new(), true));
            collect_dir(base, &path, &name, out)?;
        } else if kind.is_file() {
            let bytes = fs::read(&path)
                .map_err(|e| format!("Could not read {} for the backup: {e}", path.display()))?;
            let _ = base;
            out.push((name, bytes, false));
        }
    }
    Ok(())
}

/// Read a zip archive made by this module. Any missing bytes, unsupported
/// method, size mismatch or CRC mismatch is an error.
pub fn read_zip(path: &Path) -> Result<Vec<ZipEntry>, String> {
    let data = fs::read(path).map_err(|e| format!("Could not read the backup zip: {e}"))?;
    let min_eocd = 22usize;
    if data.len() < min_eocd {
        return Err("The backup zip is too small to be valid.".to_string());
    }
    let search_start = data.len().saturating_sub(65557);
    let mut eocd = None;
    for at in (search_start..=data.len() - min_eocd).rev() {
        if read_u32(&data, at).ok() == Some(EOCD_SIG) {
            let comment_len = read_u16(&data, at + 20).ok().map(|n| n as usize).unwrap_or(0);
            if at + min_eocd + comment_len == data.len() {
                eocd = Some(at);
                break;
            }
        }
    }
    let eocd = eocd.ok_or_else(|| "The backup zip has no end record.".to_string())?;
    let disk = read_u16(&data, eocd + 4)?;
    let cd_disk = read_u16(&data, eocd + 6)?;
    let disk_entries = read_u16(&data, eocd + 8)?;
    let total_entries = read_u16(&data, eocd + 10)?;
    let cd_size = read_u32(&data, eocd + 12)? as usize;
    let cd_offset = read_u32(&data, eocd + 16)? as usize;
    if disk != 0 || cd_disk != 0 || disk_entries != total_entries {
        return Err("The backup zip uses multiple disks, which is not supported.".to_string());
    }
    if cd_offset.checked_add(cd_size).map(|end| end > eocd).unwrap_or(true) {
        return Err("The backup zip central folder points outside the file.".to_string());
    }
    let mut entries = Vec::with_capacity(total_entries as usize);
    let mut at = cd_offset;
    for _ in 0..total_entries {
        if at + 46 > data.len() || read_u32(&data, at)? != CENTRAL_SIG {
            return Err("The backup zip central folder is damaged.".to_string());
        }
        let method = read_u16(&data, at + 10)?;
        let crc = read_u32(&data, at + 16)?;
        let comp_size = read_u32(&data, at + 20)? as usize;
        let uncomp_size = read_u32(&data, at + 24)? as usize;
        let name_len = read_u16(&data, at + 28)? as usize;
        let extra_len = read_u16(&data, at + 30)? as usize;
        let comment_len = read_u16(&data, at + 32)? as usize;
        let local_offset = read_u32(&data, at + 42)? as usize;
        if method != 0 {
            return Err("The backup zip uses compression that this reader cannot check.".to_string());
        }
        let name_bytes = data
            .get(at + 46..at + 46 + name_len)
            .ok_or_else(|| "The backup zip entry name is cut short.".to_string())?;
        let name = String::from_utf8(name_bytes.to_vec())
            .map_err(|_| "The backup zip entry name is not valid UTF-8.".to_string())?;
        if local_offset + 30 > data.len() || read_u32(&data, local_offset)? != LOCAL_SIG {
            return Err(format!("The backup zip entry {name} has no local header."));
        }
        let local_method = read_u16(&data, local_offset + 8)?;
        let local_name_len = read_u16(&data, local_offset + 26)? as usize;
        let local_extra_len = read_u16(&data, local_offset + 28)? as usize;
        if local_method != 0 {
            return Err(format!("The backup zip entry {name} uses an unsupported method."));
        }
        let data_start = local_offset + 30 + local_name_len + local_extra_len;
        let end = data_start
            .checked_add(comp_size)
            .ok_or_else(|| format!("The backup zip entry {name} has an invalid size."))?;
        let bytes = data
            .get(data_start..end)
            .ok_or_else(|| format!("The backup zip entry {name} is cut short."))?;
        if comp_size != uncomp_size {
            return Err(format!("The backup zip entry {name} has a size mismatch."));
        }
        if crc32(bytes) != crc {
            return Err(format!("The backup zip entry {name} failed its checksum."));
        }
        entries.push(ZipEntry {
            name,
            data: bytes.to_vec(),
        });
        at = at + 46 + name_len + extra_len + comment_len;
    }
    if at != cd_offset + cd_size {
        return Err("The backup zip central folder size does not match.".to_string());
    }
    Ok(entries)
}

/// Write the database snapshot and every folder under `hands` into one zip,
/// read it back, check every entry and only then put the final file in place.
pub fn create_backup_zip(db_snapshot: &Path, machines_dir: &Path, zip_path: &Path) -> Result<(), String> {
    let db_bytes = fs::read(db_snapshot)
        .map_err(|e| format!("Could not read the database backup for the zip: {e}"))?;
    if !db_bytes.starts_with(b"SQLite format 3\0") {
        return Err("The database backup is not a SQLite file.".to_string());
    }
    let mut files: Vec<(String, Vec<u8>, bool)> = Vec::new();
    files.push(("roster.db".to_string(), db_bytes, false));
    if machines_dir.is_dir() {
        files.push(("hands/".to_string(), Vec::new(), true));
        collect_dir(machines_dir, machines_dir, "hands", &mut files)?;
    }
    let mut builder = ZipBuilder::new();
    let mut expected: Vec<(String, u32)> = Vec::new();
    for (name, bytes, is_dir) in &files {
        builder.add(name, bytes, *is_dir)?;
        expected.push((name.clone(), crc32(bytes)));
    }
    let archive = builder.finish()?;
    let tmp_path = zip_path.with_file_name(format!(
        "{}.part",
        zip_path.file_name().and_then(|n| n.to_str()).unwrap_or("roster-backup.zip")
    ));
    if let Err(error) = fs::write(&tmp_path, &archive) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Could not write the backup zip: {error}"));
    }
    let verified = (|| -> Result<(), String> {
        let entries = read_zip(&tmp_path)?;
        if entries.len() != expected.len() {
            return Err("The backup zip entry count does not match what was written.".to_string());
        }
        for (entry, (name, crc)) in entries.iter().zip(expected.iter()) {
            if &entry.name != name || crc32(&entry.data) != *crc {
                return Err(format!("The backup zip check failed for {name}."));
            }
        }
        let db_entry = entries
            .iter()
            .find(|entry| entry.name == "roster.db")
            .ok_or_else(|| "The backup zip has no database entry.".to_string())?;
        if !db_entry.data.starts_with(b"SQLite format 3\0") {
            return Err("The backup zip database entry is not a SQLite file.".to_string());
        }
        Ok(())
    })();
    if let Err(error) = verified {
        let _ = fs::remove_file(&tmp_path);
        return Err(error);
    }
    if zip_path.exists() {
        if let Err(error) = fs::remove_file(zip_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Could not replace the old backup zip: {error}"));
        }
    }
    if let Err(error) = fs::rename(&tmp_path, zip_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Could not put the backup zip in place: {error}"));
    }
    Ok(())
}

/// Restore one file from a backup zip to a destination path.
pub fn restore_zip_entry(zip_path: &Path, entry_name: &str, destination: &Path) -> Result<usize, String> {
    if entry_name.starts_with('/') || entry_name.starts_with('\\') || entry_name.split('/').any(|part| part == "..") {
        return Err("That path cannot be restored from the backup.".to_string());
    }
    let entries = read_zip(zip_path)?;
    let entry = entries
        .into_iter()
        .find(|entry| entry.name == entry_name)
        .ok_or_else(|| format!("The backup zip does not contain {entry_name}."))?;
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create the restore folder: {e}"))?;
    }
    fs::write(destination, &entry.data)
        .map_err(|e| format!("Could not restore {entry_name}: {e}"))?;
    Ok(entry.data.len())
}

/// List the entry names in a backup zip.
pub fn zip_names(path: &Path) -> Result<Vec<String>, String> {
    Ok(read_zip(path)?.into_iter().map(|entry| entry.name).collect())
}

/// A helper for tests and callers that want a clean destination under a folder.
pub fn restored_path(root: &Path, entry_name: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    for part in entry_name.split('/').filter(|part| !part.is_empty()) {
        path = path.join(part);
    }
    path
}
