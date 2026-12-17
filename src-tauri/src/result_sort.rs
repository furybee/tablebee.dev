use std::cmp::Ordering;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};

use crate::results::{read_exact_at, ResultFiles};

const CHUNK_ROWS: usize = 4096;
const SCAN_ROWS: u64 = 128;
const NULL_LENGTH: u32 = u32::MAX;

pub struct SortedRows(File);

struct Entry {
    row: u64,
    text: Option<String>,
    number: Option<Decimal>,
}

struct Decimal {
    sign: i8,
    power: i64,
    digits: Vec<u8>,
}

impl Decimal {
    fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (sign, text) = if let Some(text) = text.strip_prefix('-') {
            (-1, text)
        } else {
            (1, text.strip_prefix('+').unwrap_or(text))
        };
        let (mantissa, exponent) = match text.split_once(['e', 'E']) {
            Some((head, tail)) => (head, tail.parse::<i64>().ok()?),
            None => (text, 0),
        };
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        if mantissa.is_empty()
            || !whole
                .bytes()
                .chain(fraction.bytes())
                .all(|c| c.is_ascii_digit())
        {
            return None;
        }
        let digits: Vec<_> = whole.bytes().chain(fraction.bytes()).collect();
        if digits.is_empty() {
            return None;
        }
        let Some(first) = digits.iter().position(|byte| *byte != b'0') else {
            return Some(Self {
                sign: 0,
                power: 0,
                digits: Vec::new(),
            });
        };
        let last = digits
            .iter()
            .rposition(|byte| *byte != b'0')
            .unwrap_or(first);
        let power = exponent
            .checked_add(whole.len() as i64)?
            .checked_sub(first as i64)?;
        Some(Self {
            sign,
            power,
            digits: digits[first..=last].to_vec(),
        })
    }

    fn cmp(&self, other: &Self) -> Ordering {
        self.sign.cmp(&other.sign).then_with(|| {
            let magnitude = self
                .power
                .cmp(&other.power)
                .then_with(|| self.digits.cmp(&other.digits));
            if self.sign < 0 {
                magnitude.reverse()
            } else {
                magnitude
            }
        })
    }
}

impl Entry {
    fn new(row: u64, text: Option<String>, numeric: bool) -> Self {
        let number = if numeric {
            text.as_deref().and_then(Decimal::parse)
        } else {
            None
        };
        Self { row, text, number }
    }

    fn cmp(&self, other: &Self, descending: bool) -> Ordering {
        let order = match (&self.number, &other.number) {
            (Some(left), Some(right)) => left.cmp(right),
            (Some(_), None) => {
                if other.text.is_some() {
                    Ordering::Less
                } else {
                    Ordering::Greater
                }
            }
            (None, Some(_)) => {
                if self.text.is_some() {
                    Ordering::Greater
                } else {
                    Ordering::Less
                }
            }
            (None, None) => self.text.cmp(&other.text),
        };
        let order = if descending { order.reverse() } else { order };
        order.then_with(|| self.row.cmp(&other.row))
    }

    fn write(&self, output: &mut impl Write) -> io::Result<()> {
        output.write_all(&self.row.to_le_bytes())?;
        let length = self
            .text
            .as_ref()
            .map_or(NULL_LENGTH, |text| text.len() as u32);
        output.write_all(&length.to_le_bytes())?;
        if let Some(text) = &self.text {
            output.write_all(text.as_bytes())?;
        }
        Ok(())
    }

    fn read(input: &mut impl Read, numeric: bool) -> io::Result<Option<Self>> {
        let mut row = [0; 8];
        if input.read(&mut row[..1])? == 0 {
            return Ok(None);
        }
        input.read_exact(&mut row[1..])?;
        let mut length = [0; 4];
        input.read_exact(&mut length)?;
        let length = u32::from_le_bytes(length);
        let text = if length == NULL_LENGTH {
            None
        } else {
            let mut bytes = vec![0; length as usize];
            input.read_exact(&mut bytes)?;
            Some(String::from_utf8(bytes).map_err(|_| io::ErrorKind::InvalidData)?)
        };
        Ok(Some(Self::new(u64::from_le_bytes(row), text, numeric)))
    }
}

fn merge(left: File, right: File, descending: bool, numeric: bool) -> io::Result<File> {
    let mut left = BufReader::new(left);
    let mut right = BufReader::new(right);
    let mut output = BufWriter::new(tempfile::tempfile()?);
    let mut a = Entry::read(&mut left, numeric)?;
    let mut b = Entry::read(&mut right, numeric)?;
    while let (Some(first), Some(second)) = (&a, &b) {
        if first.cmp(second, descending).is_le() {
            first.write(&mut output)?;
            a = Entry::read(&mut left, numeric)?;
        } else {
            second.write(&mut output)?;
            b = Entry::read(&mut right, numeric)?;
        }
    }
    for (mut entry, input) in [(a, &mut left), (b, &mut right)] {
        while let Some(row) = entry {
            row.write(&mut output)?;
            entry = Entry::read(input, numeric)?;
        }
    }
    let mut file = output.into_inner().map_err(|error| error.into_error())?;
    file.rewind()?;
    Ok(file)
}

fn add_chunk(
    chunk: &mut Vec<Entry>,
    runs: &mut Vec<Option<File>>,
    descending: bool,
    numeric: bool,
) -> io::Result<()> {
    chunk.sort_unstable_by(|a, b| a.cmp(b, descending));
    let mut writer = BufWriter::new(tempfile::tempfile()?);
    for entry in chunk.drain(..) {
        entry.write(&mut writer)?;
    }
    let mut file = writer.into_inner().map_err(|error| error.into_error())?;
    file.rewind()?;
    // Merge equally sized runs as they arrive, so the file count is logarithmic
    // and only the active chunk and two entries need to be held in memory.
    for slot in runs.iter_mut() {
        if let Some(previous) = slot.take() {
            file = merge(previous, file, descending, numeric)?;
        } else {
            *slot = Some(file);
            return Ok(());
        }
    }
    runs.push(Some(file));
    Ok(())
}

pub fn sort(
    files: &ResultFiles,
    first: u64,
    count: u64,
    column: usize,
    descending: bool,
    numeric: bool,
) -> io::Result<SortedRows> {
    let mut chunk = Vec::with_capacity(CHUNK_ROWS);
    let mut runs = Vec::new();
    let mut offset = 0;
    while offset < count {
        let batch = SCAN_ROWS.min(count - offset);
        let data = files.page(first + offset, batch)?;
        let rows: Vec<Vec<Option<String>>> = serde_json::from_slice(&data)?;
        for (index, mut row) in rows.into_iter().enumerate() {
            let value = row.get_mut(column).and_then(Option::take);
            chunk.push(Entry::new(first + offset + index as u64, value, numeric));
            if chunk.len() == CHUNK_ROWS {
                add_chunk(&mut chunk, &mut runs, descending, numeric)?;
            }
        }
        offset += batch;
    }
    if !chunk.is_empty() {
        add_chunk(&mut chunk, &mut runs, descending, numeric)?;
    }
    let mut final_run = None;
    for run in runs.into_iter().flatten() {
        final_run = Some(match final_run {
            Some(previous) => merge(previous, run, descending, numeric)?,
            None => run,
        });
    }
    let mut output = BufWriter::new(tempfile::tempfile()?);
    if let Some(run) = final_run {
        let mut input = BufReader::new(run);
        while let Some(entry) = Entry::read(&mut input, numeric)? {
            output.write_all(&entry.row.to_le_bytes())?;
        }
    }
    Ok(SortedRows(
        output.into_inner().map_err(|error| error.into_error())?,
    ))
}

impl SortedRows {
    pub fn page(&self, files: &ResultFiles, start: u64, count: u64) -> io::Result<Vec<u8>> {
        let mut buffer = vec![0; count as usize * 8];
        read_exact_at(&self.0, &mut buffer, start * 8)?;
        let mut json = vec![b'['];
        for raw in buffer.chunks_exact(8) {
            let mut bytes = [0; 8];
            bytes.copy_from_slice(raw);
            let row = files.page(u64::from_le_bytes(bytes), 1)?;
            if json.len() > 1 {
                json.push(b',');
            }
            json.extend_from_slice(&row[1..row.len() - 1]);
        }
        json.push(b']');
        Ok(json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_spilled_rows_without_rounding_or_reordering_ties() {
        let (files, mut writer) = ResultFiles::new().unwrap();
        for row in 0..10_000 {
            let key = if row % 2 == 0 {
                "9007199254740993"
            } else {
                "9007199254740992"
            };
            writer.append(&[key.to_owned(), row.to_string()]).unwrap();
        }
        writer.flush().unwrap();
        let sorted = sort(&files, 0, 10_000, 0, false, true).unwrap();
        let page: Vec<[String; 2]> =
            serde_json::from_slice(&sorted.page(&files, 4999, 2).unwrap()).unwrap();
        assert_eq!(page[0], ["9007199254740992", "9999"]);
        assert_eq!(page[1], ["9007199254740993", "0"]);
    }
}
