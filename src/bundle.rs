//! Read-only, bounded-memory UnityFS random access for the installed game.
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::Path;

const MAX_INFO: usize = 8 * 1024 * 1024;
const MAX_BLOCK: usize = 16 * 1024 * 1024;
const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;
const MAX_CACHE_BLOCKS: usize = 32;

fn invalid(message: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, message) }
fn add(a: u64, b: u64) -> io::Result<u64> { a.checked_add(b).ok_or_else(|| invalid("UnityFS offset overflow")) }
fn align16(n: u64) -> io::Result<u64> { Ok(add(n, 15)? & !15) }
fn be16(r: &mut impl Read) -> io::Result<u16> { let mut b = [0; 2]; r.read_exact(&mut b)?; Ok(u16::from_be_bytes(b)) }
fn be32(r: &mut impl Read) -> io::Result<u32> { let mut b = [0; 4]; r.read_exact(&mut b)?; Ok(u32::from_be_bytes(b)) }
fn be64(r: &mut impl Read) -> io::Result<u64> { let mut b = [0; 8]; r.read_exact(&mut b)?; Ok(u64::from_be_bytes(b)) }
fn cstring(r: &mut impl Read) -> io::Result<String> {
    let mut bytes = Vec::new();
    for _ in 0..1024 {
        let mut byte = [0];
        r.read_exact(&mut byte)?;
        if byte[0] == 0 { return String::from_utf8(bytes).map_err(|_| invalid("Invalid UnityFS UTF-8 string")); }
        bytes.push(byte[0]);
    }
    Err(invalid("UnityFS string too long"))
}
fn decode(data: Vec<u8>, size: usize, flags: u32) -> io::Result<Vec<u8>> {
    match flags & 63 {
        0 if data.len() == size => Ok(data),
        0 => Err(invalid("Incorrect raw UnityFS block size")),
        2 | 3 => {
            let mut out = vec![0; size];
            let written = lz4_flex::block::decompress_into(&data, &mut out)
                .map_err(|e| invalid(&format!("UnityFS LZ4: {e}")))?;
            if written != size { return Err(invalid("Incorrect decompressed UnityFS block size")); }
            Ok(out)
        }
        _ => Err(invalid("Unsupported UnityFS compression (baseline supports raw and LZ4)")),
    }
}
fn encoded_limit(size: usize) -> usize { size + size / 255 + 32 }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry { pub name: String, pub offset: u64, pub size: u64, pub flags: u32 }
#[derive(Debug)]
struct Block { start: u64, file_offset: u64, packed: usize, size: usize, flags: u32 }

pub struct Archive<R = File> {
    stream: R,
    pub version: u32,
    blocks: Vec<Block>,
    entries: Vec<Entry>,
    length: u64,
    cache: VecDeque<(usize, Vec<u8>)>,
    cache_bytes: usize,
}

impl Archive<File> {
    pub fn open(path: &Path) -> io::Result<Self> { Self::new(File::open(path)?) }
}
impl<R: Read + Seek> Archive<R> {
    pub fn new(mut stream: R) -> io::Result<Self> {
        let actual = stream.seek(SeekFrom::End(0))?;
        stream.seek(SeekFrom::Start(0))?;
        let signature = cstring(&mut stream)?;
        let version = be32(&mut stream)?;
        if signature != "UnityFS" || !matches!(version, 7 | 8) {
            return Err(invalid("Unsupported UnityFS header"));
        }
        cstring(&mut stream)?;
        cstring(&mut stream)?;
        let archive_size = be64(&mut stream)?;
        let encoded = be32(&mut stream)? as usize;
        let decoded = be32(&mut stream)? as usize;
        let flags = be32(&mut stream)?;
        if archive_size != actual || !(24..=MAX_INFO).contains(&decoded) ||
            encoded == 0 || encoded > encoded_limit(decoded) {
            return Err(invalid("Incorrect UnityFS header size"));
        }
        let first = align16(stream.stream_position()?)?;
        let at_end = flags & 0x80 != 0;
        let info_start = if at_end { actual.checked_sub(encoded as u64).ok_or_else(|| invalid("Invalid directory position"))? } else { first };
        let info_end = add(info_start, encoded as u64)?;
        if info_start < first || info_end > actual { return Err(invalid("UnityFS directory outside archive")); }
        stream.seek(SeekFrom::Start(info_start))?;
        let mut packed = vec![0; encoded];
        stream.read_exact(&mut packed)?;
        let mut info = Cursor::new(decode(packed, decoded, flags)?);
        info.set_position(16);
        let count = be32(&mut info)? as usize;
        if count > (decoded - 24) / 10 { return Err(invalid("Invalid UnityFS block count")); }
        let mut data_start = if at_end { first } else { info_end };
        if flags & 0x200 != 0 { data_start = align16(data_start)?; }
        let data_end = if at_end { info_start } else { actual };
        let mut blocks = Vec::with_capacity(count);
        let mut length = 0u64;
        for _ in 0..count {
            let size = be32(&mut info)? as usize;
            let packed = be32(&mut info)? as usize;
            let flags = be16(&mut info)? as u32;
            if size == 0 || size > MAX_BLOCK || packed == 0 || packed > encoded_limit(size) {
                return Err(invalid("Invalid UnityFS block size"));
            }
            blocks.push(Block { start: length, file_offset: data_start, packed, size, flags });
            length = add(length, size as u64)?;
            data_start = add(data_start, packed as u64)?;
        }
        if data_start > data_end { return Err(invalid("UnityFS block exceeds archive")); }
        let count = be32(&mut info)? as usize;
        if count > (decoded as u64 - info.position()) as usize / 21 { return Err(invalid("Invalid UnityFS entry count")); }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let offset = be64(&mut info)?;
            let size = be64(&mut info)?;
            let flags = be32(&mut info)?;
            let name = cstring(&mut info)?;
            if add(offset, size)? > length { return Err(invalid("UnityFS entry exceeds data range")); }
            entries.push(Entry { name, offset, size, flags });
        }
        Ok(Self { stream, version, blocks, entries, length, cache: VecDeque::new(), cache_bytes: 0 })
    }
    pub fn len(&self) -> u64 { self.length }
    pub fn is_empty(&self) -> bool { self.length == 0 }
    pub fn entries(&self) -> &[Entry] { &self.entries }
    pub fn clear_cache(&mut self) { self.cache.clear(); self.cache_bytes = 0; }
    pub fn cached_bytes(&self) -> usize { self.cache_bytes }

    fn block(&mut self, index: usize) -> io::Result<&[u8]> {
        if let Some(pos) = self.cache.iter().position(|(i, _)| *i == index) {
            let item = self.cache.remove(pos).expect("located block");
            self.cache.push_back(item);
        } else {
            let b = &self.blocks[index];
            self.stream.seek(SeekFrom::Start(b.file_offset))?;
            let mut data = vec![0; b.packed];
            self.stream.read_exact(&mut data)?;
            let decoded = decode(data, b.size, b.flags)?;
            while self.cache.len() >= MAX_CACHE_BLOCKS || self.cache_bytes + decoded.len() > MAX_CACHE_BYTES {
                let (_, old) = self.cache.pop_front().ok_or_else(|| invalid("Cache budget exceeded"))?;
                self.cache_bytes -= old.len();
            }
            self.cache_bytes += decoded.len();
            self.cache.push_back((index, decoded));
        }
        Ok(&self.cache.back().expect("cached block").1)
    }

    /// Exact positional read; no unchecked arithmetic or whole-archive allocation.
    pub fn read_at(&mut self, mut offset: u64, mut dest: &mut [u8]) -> io::Result<()> {
        if add(offset, dest.len() as u64)? > self.length { return Err(invalid("UnityFS read outside data")); }
        while !dest.is_empty() {
            let index = self.blocks.partition_point(|b| b.start <= offset).checked_sub(1).ok_or_else(|| invalid("UnityFS block missing"))?;
            let start = (offset - self.blocks[index].start) as usize;
            let data = self.block(index)?;
            let count = dest.len().min(data.len().checked_sub(start).filter(|&n| n > 0).ok_or_else(|| invalid("UnityFS read outside block"))?);
            dest[..count].copy_from_slice(&data[start..start+count]);
            offset += count as u64;
            dest = &mut dest[count..];
        }
        Ok(())
    }
    pub fn entry_reader(&mut self, index: usize) -> io::Result<EntryReader<'_, R>> {
        let entry = self.entries.get(index).ok_or_else(|| invalid("UnityFS entry index out of range"))?;
        let (start, length) = (entry.offset, entry.size);
        Ok(EntryReader { archive: self, start, length, position: 0 })
    }
}

pub struct EntryReader<'a, R> { archive: &'a mut Archive<R>, start: u64, length: u64, position: u64 }
impl<R: Read + Seek> Read for EntryReader<'_, R> {
    fn read(&mut self, dest: &mut [u8]) -> io::Result<usize> {
        let count = self.length.saturating_sub(self.position).min(dest.len() as u64) as usize;
        if count == 0 { return Ok(0); }
        self.archive.read_at(add(self.start, self.position)?, &mut dest[..count])?;
        self.position += count as u64;
        Ok(count)
    }
}
impl<R: Read + Seek> Seek for EntryReader<'_, R> {
    fn seek(&mut self, whence: SeekFrom) -> io::Result<u64> {
        let next = match whence {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.position.checked_add_signed(n),
            SeekFrom::End(n) => self.length.checked_add_signed(n),
        }.ok_or_else(|| invalid("Invalid UnityFS entry seek"))?;
        self.position = next;
        Ok(next)
    }
}
