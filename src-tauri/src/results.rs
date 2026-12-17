use std::fs::File;
use std::io::{self, BufWriter, Write};

pub use crate::result_sort::SortedRows;

pub const PAGE_ROWS: u64 = 100;
pub const DISK_LIMIT: u64 = 512 * 1024 * 1024;
pub const MAX_CELL_BYTES: usize = 1024;
pub const MAX_ROW_TEXT_BYTES: usize = 8 * 1024;
pub const MAX_COLUMNS: usize = 512;
pub const MAX_RESULT_SETS: usize = 32;

pub struct ResultFiles {
    data: File,
    offsets: File,
    #[cfg(windows)]
    _paths: [tempfile::TempPath; 2],
}

pub struct ResultWriter {
    data: BufWriter<File>,
    offsets: BufWriter<File>,
    bytes_written: u64,
    rows_written: u64,
    encoded: Vec<u8>,
    limit: u64,
}

impl ResultFiles {
    #[cfg(test)]
    pub fn new() -> io::Result<(Self, ResultWriter)> {
        Self::with_budget(DISK_LIMIT)
    }

    pub fn with_budget(limit: u64) -> io::Result<(Self, ResultWriter)> {
        #[cfg(unix)]
        let (files, write_data, write_offsets) = {
            let data = tempfile::tempfile()?;
            let offsets = tempfile::tempfile()?;
            let writers = (data.try_clone()?, offsets.try_clone()?);
            (Self { data, offsets }, writers.0, writers.1)
        };
        #[cfg(windows)]
        let (files, write_data, write_offsets) = {
            // Windows positional reads update the file cursor. Independently
            // opened handles keep readers from changing the writer's offset.
            let data = tempfile::NamedTempFile::new()?;
            let offsets = tempfile::NamedTempFile::new()?;
            let data_reader = data.reopen()?;
            let offsets_reader = offsets.reopen()?;
            let (write_data, data_path) = data.into_parts();
            let (write_offsets, offsets_path) = offsets.into_parts();
            (
                Self {
                    data: data_reader,
                    offsets: offsets_reader,
                    _paths: [data_path, offsets_path],
                },
                write_data,
                write_offsets,
            )
        };
        let mut writer = ResultWriter {
            data: BufWriter::with_capacity(128 * 1024, write_data),
            offsets: BufWriter::with_capacity(16 * 1024, write_offsets),
            bytes_written: 0,
            rows_written: 0,
            encoded: Vec::new(),
            limit,
        };
        writer.offsets.write_all(&0_u64.to_le_bytes())?;
        Ok((files, writer))
    }

    pub fn disk_usage(&self) -> u64 {
        self.data.metadata().map_or(0, |metadata| metadata.len())
            + self.offsets.metadata().map_or(0, |metadata| metadata.len())
    }

    pub fn page(&self, first: u64, count: u64) -> io::Result<Vec<u8>> {
        if count == 0 {
            return Ok(b"[]".to_vec());
        }

        let start = self.offset(first)?;
        let end = self.offset(first + count)?;
        let length =
            usize::try_from(end.saturating_sub(start)).map_err(|_| io::ErrorKind::InvalidData)?;
        // A JSON string escapes physical newlines. The only raw newlines
        // in the file are the row delimiters.
        let mut json = vec![b'['; length + 1];
        read_exact_at(&self.data, &mut json[1..], start)?;
        let (last, rows) = json[1..]
            .split_last_mut()
            .ok_or(io::ErrorKind::InvalidData)?;
        *last = b']';
        for byte in rows {
            if *byte == b'\n' {
                *byte = b',';
            }
        }
        Ok(json)
    }

    pub fn sort(
        &self,
        first: u64,
        count: u64,
        column: usize,
        descending: bool,
        numeric: bool,
    ) -> io::Result<SortedRows> {
        crate::result_sort::sort(self, first, count, column, descending, numeric)
    }

    pub fn sorted_page(&self, sorted: &SortedRows, start: u64, count: u64) -> io::Result<Vec<u8>> {
        sorted.page(self, start, count)
    }

    fn offset(&self, row: u64) -> io::Result<u64> {
        let mut buffer = [0; 8];
        read_exact_at(&self.offsets, &mut buffer, row * 8)?;
        Ok(u64::from_le_bytes(buffer))
    }
}

impl ResultWriter {
    pub fn rows_written(&self) -> u64 {
        self.rows_written
    }

    /// Returns false when the disk budget cannot fit another complete row.
    pub fn append<T: serde::Serialize>(&mut self, row: &T) -> io::Result<bool> {
        self.encoded.clear();
        serde_json::to_writer(&mut self.encoded, row)?;
        self.encoded.push(b'\n');

        let end = self.bytes_written + self.encoded.len() as u64;
        if end + (self.rows_written + 2) * 8 > self.limit {
            return Ok(false);
        }

        self.data.write_all(&self.encoded)?;
        self.offsets.write_all(&end.to_le_bytes())?;
        self.bytes_written = end;
        self.rows_written += 1;
        Ok(true)
    }

    /// Publish metadata only after both files are visible to readers.
    pub fn flush(&mut self) -> io::Result<()> {
        self.data.flush()?;
        self.offsets.flush()
    }
}

#[cfg(unix)]
pub(crate) fn read_exact_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.read_exact_at(buffer, offset)
}

#[cfg(windows)]
pub(crate) fn read_exact_at(file: &File, mut buffer: &mut [u8], mut offset: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buffer.is_empty() {
        match file.seek_read(buffer, offset) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => {
                offset += count as u64;
                buffer = &mut buffer[count..];
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_arbitrary_pages_without_loading_previous_rows() {
        let (files, mut writer) = ResultFiles::new().unwrap();
        for index in 0..10_003 {
            assert!(writer
                .append(&[Some(format!("line\n{index}")), None])
                .unwrap());
        }
        writer.flush().unwrap();

        let page: Vec<Vec<Option<String>>> =
            serde_json::from_slice(&files.page(10_000, 3).unwrap()).unwrap();
        assert_eq!(page.len(), 3);
        assert_eq!(page[2], [Some("line\n10002".into()), None]);
        assert_eq!(files.page(0, 0).unwrap(), b"[]");
    }
}
