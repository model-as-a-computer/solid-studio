//! The virtual printer extracts complete ZIP entries. First stream the very
//! same members and enforce real decompression limits before allocating them.
use flate2::{read::DeflateDecoder, CrcReader};
use makepad_zip_file::{zip_read_central_directory, LocalFileHeader};
use std::collections::HashSet;
use std::io::{self, Cursor, Read};

const MIB: u64 = 1024 * 1024;
pub const MAX_PLATE_BYTES: u64 = 256 * MIB;
const MAX_UNPACKED: u64 = 512 * MIB;
const GCODE: &str = "Metadata/plate_1.gcode";

fn measure(data: impl Read, size: u64, crc: u32) -> Result<(), String> {
    let mut stream = CrcReader::new(data.take(size + 1));
    let n = io::copy(&mut stream, &mut io::sink()).map_err(|e| e.to_string())?;
    if n != size || stream.crc().sum() != crc {
        return Err("Plate member length or checksum mismatch".into());
    }
    Ok(())
}

/// This reader is only for Studio's single-plate Fab jobs. CAD imports have
/// their own schema, instance limits and support for other ZIP writers.
pub(crate) fn preflight(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() as u64 > MAX_PLATE_BYTES {
        return Err("Compressed job exceeds 256 MiB".into());
    }
    let mut cursor = Cursor::new(bytes);
    let zip = zip_read_central_directory(&mut cursor).map_err(|_| "Invalid plate directory")?;
    if zip.file_headers.len() > 256 {
        return Err("Too many plate entries".into());
    }
    let mut left = MAX_UNPACKED;
    let mut names = HashSet::new();
    for member in zip.file_headers {
        let size = u64::from(member.uncompressed_size);
        let name = &member.file_name;
        if size > left
            || (name != GCODE && size > 8 * MIB)
            || !names.insert(name.to_ascii_lowercase())
        {
            return Err("Oversize or duplicate member in print package".into());
        }
        cursor.set_position(u64::from(member.relative_offset_of_local_header));
        let header =
            LocalFileHeader::from_stream(&mut cursor).map_err(|_| "Invalid plate header")?;
        if header.file_name != *name
            || header.compression_method != member.compression_method
            || header.crc32 != member.crc32
            || header.compressed_size != member.compressed_size
            || header.uncompressed_size != member.uncompressed_size
            || (member.general_purpose_bit_flag | header.general_purpose_bit_flag) & !0x800 != 0
        {
            return Err("Plate member headers disagree or require unsupported features".into());
        }
        let start = cursor.position() as usize;
        let end = start
            .checked_add(member.compressed_size as usize)
            .filter(|n| *n <= zip.eocd.central_directory_offset as usize)
            .ok_or("Invalid member extent")?;
        let body = bytes.get(start..end).ok_or("Truncated print job")?;
        match member.compression_method {
            0 => measure(body, size, member.crc32)?,
            8 => measure(DeflateDecoder::new(body), size, member.crc32)?,
            _ => return Err("Unrecognized plate compression method".into()),
        }
        left -= size;
    }
    if !names.contains(&GCODE.to_ascii_lowercase()) {
        return Err("Missing plate program".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_zip_file::{ZipMethod, ZipWriter};

    #[test]
    fn plate_counts_expanded_bytes_and_rejects_disagreeing_or_forged_headers() {
        let mut writer = ZipWriter::new();
        writer
            .add(GCODE, &vec![b' '; 200_000], ZipMethod::Deflate)
            .unwrap();
        let mut bytes = writer.finish().unwrap();
        preflight(&bytes).unwrap();
        let dir = zip_read_central_directory(&mut Cursor::new(&bytes)).unwrap();
        let start = dir.eocd.central_directory_offset as usize;
        bytes[start + 24..start + 28].copy_from_slice(&2u32.to_le_bytes());
        assert!(preflight(&bytes).unwrap_err().contains("headers"));
        bytes[22..26].copy_from_slice(&2u32.to_le_bytes());
        assert!(preflight(&bytes).unwrap_err().contains("length"));
    }
}
