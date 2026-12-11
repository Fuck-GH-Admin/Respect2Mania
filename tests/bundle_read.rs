use respect2mania::bundle::Archive;
use std::io::{Cursor, Read, Seek, SeekFrom};

fn raw32(out: &mut Vec<u8>, x: u32) { out.extend(x.to_be_bytes()); }
fn raw64(out: &mut Vec<u8>, x: u64) { out.extend(x.to_be_bytes()); }
fn align(out: &mut Vec<u8>) { while out.len() % 16 != 0 { out.push(0); } }
// Fixture: a valid literal-only LZ4 block, not a production compressor.
fn literal(data: &[u8]) -> Vec<u8> {
    let mut out = vec![(data.len().min(15) as u8) << 4];
    if data.len() >= 15 {
        let mut extra = data.len() - 15;
        while extra >= 255 { out.push(255); extra -= 255; }
        out.push(extra as u8);
    }
    out.extend(data);
    out
}
fn fixture(tail: bool, compressed_info: bool, invalid_entry: bool) -> Vec<u8> {
    let first = b"ABCDE";
    let second = literal(b"FGHIJK");
    let mut info = vec![0; 16];
    raw32(&mut info, 2);
    raw32(&mut info, 5); raw32(&mut info, 5); info.extend(0u16.to_be_bytes());
    raw32(&mut info, 6); raw32(&mut info, second.len() as u32); info.extend(3u16.to_be_bytes());
    raw32(&mut info, 2);
    raw64(&mut info, 3); raw64(&mut info, if invalid_entry { 99 } else { 6 }); raw32(&mut info, 4);
    info.extend(b"CAB-fixture\0");
    raw64(&mut info, 9); raw64(&mut info, 2); raw32(&mut info, 0);
    info.extend(b"CAB-fixture.resS\0");
    let decoded = info.len() as u32;
    let info = if compressed_info { literal(&info) } else { info };
    let mut out = b"UnityFS\0".to_vec();
    raw32(&mut out, if tail { 8 } else { 7 });
    out.extend(b"2022.3\0test\0");
    let size_at = out.len();
    raw64(&mut out, 0);
    raw32(&mut out, info.len() as u32); raw32(&mut out, decoded);
    raw32(&mut out, 0x200 | if tail { 0x80 } else { 0 } | if compressed_info { 2 } else { 0 });
    align(&mut out);
    if !tail { out.extend(&info); align(&mut out); }
    out.extend(first); out.extend(second);
    if tail { out.extend(info); }
    let len = out.len() as u64;
    out[size_at..size_at+8].copy_from_slice(&len.to_be_bytes());
    out
}
#[test]
fn read_both_directory_locations_and_codecs() {
    for tail in [false,true] {
        for compressed in [false,true] {
            let mut a = Archive::new(Cursor::new(fixture(tail, compressed, false))).unwrap();
            assert_eq!(a.len(), 11);
            assert_eq!(a.entries()[0].flags, 4);
            assert_eq!(a.entries()[1].name, "CAB-fixture.resS");
            let mut buf = [0; 7];
            a.read_at(2, &mut buf).unwrap();
            assert_eq!(&buf, b"CDEFGHI");
            {
                let mut view = a.entry_reader(0).unwrap();
                let mut data = Vec::new();
                view.read_to_end(&mut data).unwrap();
                assert_eq!(&data, b"DEFGHI");
                view.seek(SeekFrom::End(-2)).unwrap();
                let mut end = [0; 2]; view.read_exact(&mut end).unwrap();
                assert_eq!(&end, b"HI");
                assert!(view.seek(SeekFrom::Start(0)).is_ok());
                assert!(view.seek(SeekFrom::Current(-1)).is_err());
                view.seek(SeekFrom::Start(99)).unwrap();
                assert_eq!(view.read(&mut end).unwrap(), 0);
            }
            assert_eq!(a.cached_bytes(), 11);
            a.clear_cache();
            assert_eq!(a.cached_bytes(), 0);
            assert!(a.read_at(10, &mut buf).is_err());
            assert!(a.read_at(u64::MAX, &mut buf).is_err());
        }
    }
}
#[test]
fn damaged_header_entry_and_compressed_block_rejected() {
    assert!(Archive::new(Cursor::new(vec![])).is_err());
    let mut data = fixture(false, true, false);
    data.pop();
    assert!(Archive::new(Cursor::new(data)).is_err());
    assert!(Archive::new(Cursor::new(fixture(true, false, true))).is_err());
    let mut data = fixture(false, false, false);
    let last = data.len() - 7;
    data[last] = 0xf0; // invalid LZ4 run length for this payload
    let mut a = Archive::new(Cursor::new(data)).unwrap();
    assert!(a.read_at(5, &mut [0; 6]).is_err());
}
