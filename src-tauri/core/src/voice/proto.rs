//! The messages between the app and the voice helper process. One frame is two lengths (4 bytes each, little endian), a
//! JSON head and optional raw bytes (a recording). They travel over a loopback socket, not the helper's stdout, because
//! the native engine prints to stdout now and then and that must never be mistaken for a message.

use serde_json::Value;
use std::io::{self, Read, Write};

pub const MAX_HEAD: usize = 1024 * 1024;
pub const MAX_BIN: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub head: Value,
    pub bin: Vec<u8>,
}

pub fn write_frame(w: &mut impl Write, head: &Value, bin: &[u8]) -> io::Result<()> {
    let h = serde_json::to_vec(head).map_err(io::Error::other)?;
    if h.len() > MAX_HEAD || bin.len() > MAX_BIN {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "frame too large"));
    }
    let mut all = Vec::with_capacity(8 + h.len() + bin.len());
    all.extend_from_slice(&(h.len() as u32).to_le_bytes());
    all.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    all.extend_from_slice(&h);
    all.extend_from_slice(bin);
    w.write_all(&all)?;
    w.flush()
}

pub fn read_frame(r: &mut impl Read) -> io::Result<Frame> {
    let mut lens = [0u8; 8];
    r.read_exact(&mut lens)?;
    let hl = u32::from_le_bytes(lens[0..4].try_into().unwrap()) as usize;
    let bl = u32::from_le_bytes(lens[4..8].try_into().unwrap()) as usize;
    if hl == 0 || hl > MAX_HEAD || bl > MAX_BIN {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "bad frame size"));
    }
    let mut h = vec![0u8; hl];
    r.read_exact(&mut h)?;
    let mut bin = vec![0u8; bl];
    r.read_exact(&mut bin)?;
    let head = serde_json::from_slice(&h).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad frame head"))?;
    Ok(Frame { head, bin })
}

pub fn f32s_to_bytes(x: &[f32]) -> Vec<u8> {
    let mut v = Vec::with_capacity(x.len() * 4);
    for s in x {
        v.extend_from_slice(&s.to_le_bytes());
    }
    v
}

pub fn bytes_to_f32s(b: &[u8]) -> Option<Vec<f32>> {
    if b.len() % 4 != 0 {
        return None;
    }
    Some(b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn frames_round_trip_with_and_without_bytes() {
        let mut buf = Vec::new();
        write_frame(&mut buf, &json!({"type": "hear", "id": 3}), &f32s_to_bytes(&[0.5, -1.0])).unwrap();
        write_frame(&mut buf, &json!({"type": "ready"}), &[]).unwrap();
        let mut r = &buf[..];
        let a = read_frame(&mut r).unwrap();
        assert_eq!(a.head["id"], 3);
        assert_eq!(bytes_to_f32s(&a.bin).unwrap(), [0.5, -1.0]);
        let b = read_frame(&mut r).unwrap();
        assert_eq!((b.head["type"].as_str(), b.bin.len()), (Some("ready"), 0));
        assert!(read_frame(&mut r).is_err(), "end of stream");
    }

    #[test]
    fn oversized_and_broken_frames_are_refused() {
        let mut buf = Vec::new();
        assert!(write_frame(&mut buf, &json!({}), &vec![0u8; MAX_BIN + 1]).is_err());
        let mut huge = Vec::new();
        huge.extend_from_slice(&((MAX_HEAD + 1) as u32).to_le_bytes());
        huge.extend_from_slice(&0u32.to_le_bytes());
        assert!(read_frame(&mut &huge[..]).is_err());
        let mut junk = Vec::new();
        junk.extend_from_slice(&3u32.to_le_bytes());
        junk.extend_from_slice(&0u32.to_le_bytes());
        junk.extend_from_slice(b"{{{");
        assert_eq!(read_frame(&mut &junk[..]).unwrap_err().kind(), io::ErrorKind::InvalidData);
        let mut cut = Vec::new();
        write_frame(&mut cut, &json!({"a": 1}), &[1, 2, 3, 4]).unwrap();
        cut.truncate(cut.len() - 2);
        assert!(read_frame(&mut &cut[..]).is_err());
    }

    #[test]
    fn float_bytes_need_a_whole_number_of_samples() {
        assert!(bytes_to_f32s(&[1, 2, 3]).is_none());
        assert_eq!(bytes_to_f32s(&[]).unwrap(), Vec::<f32>::new());
    }
}
