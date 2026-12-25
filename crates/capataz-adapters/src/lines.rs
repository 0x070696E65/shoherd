//! 追記されていくファイルから、書き終わった行だけを読む。

use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};

/// これより長い行は、内容を読まずに飛ばす。
const MAX_LINE: usize = 32 * 1024 * 1024;
const BUFFER: usize = 256 * 1024;

/// `start` から `end` までの行を順に渡し、次に読む位置を返す。
///
/// 改行で終わらない最後の行は書いている途中とみなし、次回に回す。
pub fn read_lines<R: Read + Seek>(
    file: R,
    start: u64,
    end: u64,
    each: impl FnMut(&[u8]),
) -> io::Result<u64> {
    let len = end.saturating_sub(start);
    // 増えた分は、ふつう数 KB しかない。
    let buffer = usize::try_from(len).map_or(BUFFER, |len| len.clamp(1, BUFFER));
    let mut reader = BufReader::with_capacity(buffer, file);
    reader.seek(SeekFrom::Start(start))?;
    let read = each_line(reader.take(len), each)?;
    Ok(start + read)
}

/// 先頭から順にしか読めないもの（展開しながら読む zstd など）の行を渡し、読んだ長さを返す。
pub fn each_line(mut reader: impl BufRead, mut each: impl FnMut(&[u8])) -> io::Result<u64> {
    let mut position = 0;
    let mut line = Vec::new();
    let mut skipped = 0;
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            return Ok(position);
        }
        let newline = chunk.iter().position(|byte| *byte == b'\n');
        let used = newline.map_or(chunk.len(), |at| at + 1);
        if skipped > 0 || line.len() + used > MAX_LINE {
            skipped += line.len() + used;
            line = Vec::new();
        } else {
            line.extend_from_slice(&chunk[..used]);
        }
        reader.consume(used);

        if newline.is_some() {
            position += (line.len() + skipped) as u64;
            if skipped == 0 {
                each(line.trim_ascii());
            }
            line.clear();
            skipped = 0;
        }
    }
}

/// `at` 以降で最初に行が始まる位置。
pub fn next_line_start<R: Read + Seek>(mut file: R, at: u64, end: u64) -> io::Result<u64> {
    if at == 0 {
        return Ok(0);
    }
    // 1つ前のバイトが改行なら、`at` がそのまま行の始まりになる。
    file.seek(SeekFrom::Start(at - 1))?;
    let mut reader = BufReader::new(file.take(end - (at - 1)));
    let mut position = at - 1;
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            return Ok(end);
        }
        if let Some(found) = chunk.iter().position(|byte| *byte == b'\n') {
            return Ok(position + found as u64 + 1);
        }
        let used = chunk.len();
        position += used as u64;
        reader.consume(used);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn read(text: &[u8], start: u64) -> (Vec<String>, u64) {
        let mut lines = Vec::new();
        let next = read_lines(Cursor::new(text), start, text.len() as u64, |line| {
            lines.push(String::from_utf8_lossy(line).into_owned());
        })
        .unwrap();
        (lines, next)
    }

    #[test]
    fn unfinished_last_line_is_left_for_the_next_read() {
        let (lines, next) = read(b"one\ntwo\nthr", 0);
        assert_eq!(lines, ["one", "two"]);
        assert_eq!(next, 8);
        let (lines, next) = read(b"one\ntwo\nthree\n", next);
        assert_eq!(lines, ["three"]);
        assert_eq!(next, 14);
    }

    #[test]
    fn oversized_line_is_skipped_without_losing_the_position() {
        let mut text = b"a\n".to_vec();
        text.extend(vec![b'x'; MAX_LINE + 10]);
        text.extend(b"\nb\n");
        let (lines, next) = read(&text, 0);
        assert_eq!(lines, ["a", "b"]);
        assert_eq!(next, text.len() as u64);
    }

    #[test]
    fn tail_starts_at_a_line_boundary() {
        let text = b"one\ntwo\nthree\n";
        let start = |at| next_line_start(Cursor::new(text), at, text.len() as u64).unwrap();
        assert_eq!(
            [start(0), start(1), start(4), start(5), start(9)],
            [0, 4, 4, 8, 14]
        );
    }
}
