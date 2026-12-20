//! Line framing for the owner-only local sockets (Dot and notifications).

use std::io::{BufRead, Read};

/// One line of at most `max` bytes, newline included if present.
pub fn read_bounded_line(reader: &mut impl BufRead, max: u64) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let n = reader.take(max + 1).read_until(b'\n', &mut line).ok()?;
    (n > 0 && line.len() as u64 <= max).then_some(line)
}

/// Like `read_bounded_line`, but only a newline-terminated message counts:
/// a peer that stopped mid-message is not answered or trusted.
pub fn read_complete_line(reader: &mut impl BufRead, max: u64) -> Option<Vec<u8>> {
    read_bounded_line(reader, max).filter(|line| line.ends_with(b"\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_bounded_and_complete() {
        let mut r: &[u8] = b"{\"ok\":true}\nrest";
        assert_eq!(read_complete_line(&mut r, 64).unwrap(), b"{\"ok\":true}\n");
        let mut r: &[u8] = b"{\"ok\":tr";
        assert!(read_complete_line(&mut r, 64).is_none());
        let mut r: &[u8] = b"{\"ok\":tr";
        assert!(read_bounded_line(&mut r, 64).is_some());
        let mut r: &[u8] = b"0123456789\n";
        assert!(read_bounded_line(&mut r, 4).is_none());
        let mut r: &[u8] = b"";
        assert!(read_bounded_line(&mut r, 4).is_none());
    }
}
