//! protobuf の記録を、定義がないまま番号で読む。

/// 1つのまとまり。
pub struct Record<'a>(Vec<(u64, Value<'a>)>);

enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

impl<'a> Record<'a> {
    /// 形が正しくなければ `None` を返す。
    pub fn read(mut bytes: &'a [u8]) -> Option<Self> {
        let mut fields = Vec::new();
        while !bytes.is_empty() {
            let key = varint(&mut bytes)?;
            let value = match key & 7 {
                0 => Value::Number(varint(&mut bytes)?),
                1 => Value::Bytes(take(&mut bytes, 8)?),
                2 => {
                    let length = varint(&mut bytes)?;
                    Value::Bytes(take(&mut bytes, usize::try_from(length).ok()?)?)
                }
                5 => Value::Bytes(take(&mut bytes, 4)?),
                _ => return None,
            };
            fields.push((key >> 3, value));
        }
        Some(Self(fields))
    }

    pub fn number(&self, id: u64) -> Option<u64> {
        self.0.iter().find_map(|(at, value)| match value {
            Value::Number(number) if *at == id => Some(*number),
            _ => None,
        })
    }

    /// 同じ番号のものを、並んでいる順に返す。
    pub fn all(&self, id: u64) -> impl Iterator<Item = &'a [u8]> {
        self.0.iter().filter_map(move |(at, value)| match value {
            Value::Bytes(bytes) if *at == id => Some(*bytes),
            _ => None,
        })
    }

    pub fn record(&self, id: u64) -> Option<Record<'a>> {
        self.all(id).next().and_then(Record::read)
    }

    /// なければ空の文字列を返す。
    pub fn text(&self, id: u64) -> String {
        let bytes = self.all(id).next().unwrap_or_default();
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// 可変長の整数を1つ読み、その分だけ進める。
pub fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut number = 0;
    for shift in (0..64).step_by(7) {
        let (byte, rest) = bytes.split_first()?;
        *bytes = rest;
        number |= u64::from(byte & 0x7f) << shift;
        if *byte < 0x80 {
            return Some(number);
        }
    }
    None
}

fn take<'a>(bytes: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
    let (taken, rest) = bytes.split_at_checked(length)?;
    *bytes = rest;
    Some(taken)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// 文字列か、まとまりを1つ書く。
    pub fn field(id: u64, value: impl AsRef<[u8]>) -> Vec<u8> {
        let value = value.as_ref();
        let mut bytes = encode(id << 3 | 2);
        bytes.extend(encode(value.len() as u64));
        bytes.extend(value);
        bytes
    }

    pub fn number(id: u64, value: u64) -> Vec<u8> {
        [encode(id << 3), encode(value)].concat()
    }

    fn encode(mut value: u64) -> Vec<u8> {
        let mut bytes = Vec::new();
        while value >= 0x80 {
            bytes.push((value & 0x7f) as u8 | 0x80);
            value >>= 7;
        }
        bytes.push(value as u8);
        bytes
    }

    #[test]
    fn values_are_found_by_number_and_broken_records_are_refused() {
        let bytes = [
            number(3, 512_000),
            field(1, "あ"),
            field(2, number(1, 7)),
            field(1, "い"),
        ]
        .concat();
        let record = Record::read(&bytes).unwrap();
        assert_eq!(record.number(3), Some(512_000));
        assert_eq!(record.text(1), "あ");
        assert_eq!(record.all(1).count(), 2);
        assert_eq!(record.record(2).unwrap().number(1), Some(7));
        assert_eq!((record.number(1), record.text(9)), (None, String::new()));

        assert!(Record::read(&bytes[..bytes.len() - 1]).is_none());
        assert!(Record::read(&[0xff; 12]).is_none());
        assert!(Record::read(b"\x0b").is_none());
    }
}
