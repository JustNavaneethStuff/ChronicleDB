//! Binary encoding for heap tuple payloads.
//!
//! # Layout (little-endian)
//!
//! ```text
//! u16 codec_version (=1)
//! u16 column_count
//! repeated column_count times:
//!   u8  tag (0=NULL, 1=INTEGER, 2=FLOAT, 3=BOOLEAN, 4=TEXT)
//!   payload depending on tag
//! ```

use chronicle_common::{Error, Result, Value};

/// Current row codec version.
pub const ROW_CODEC_VERSION: u16 = 1;

const TAG_NULL: u8 = 0;
const TAG_INTEGER: u8 = 1;
const TAG_FLOAT: u8 = 2;
const TAG_BOOLEAN: u8 = 3;
const TAG_TEXT: u8 = 4;

/// Encodes a row of values into a heap record.
///
/// # Errors
///
/// Returns [`Error::Storage`] when the encoded size would overflow.
pub fn encode_row(values: &[Value]) -> Result<Vec<u8>> {
    let column_count = u16::try_from(values.len())
        .map_err(|_| Error::Storage("row has too many columns for the codec".to_owned()))?;
    let mut out = Vec::new();
    write_u16(&mut out, ROW_CODEC_VERSION);
    write_u16(&mut out, column_count);
    for value in values {
        match value {
            Value::Null => out.push(TAG_NULL),
            Value::Integer(v) => {
                out.push(TAG_INTEGER);
                out.extend_from_slice(&v.to_le_bytes());
            }
            Value::Float(v) => {
                out.push(TAG_FLOAT);
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
            Value::Boolean(v) => {
                out.push(TAG_BOOLEAN);
                out.push(u8::from(*v));
            }
            Value::Text(v) => {
                out.push(TAG_TEXT);
                let len = u32::try_from(v.len())
                    .map_err(|_| Error::Storage("TEXT value exceeds u32 length".to_owned()))?;
                out.extend_from_slice(&len.to_le_bytes());
                out.extend_from_slice(v.as_bytes());
            }
        }
    }
    Ok(out)
}

/// Decodes a heap record into values.
///
/// # Errors
///
/// Returns [`Error::Storage`] for truncated or invalid payloads.
pub fn decode_row(bytes: &[u8]) -> Result<Vec<Value>> {
    let mut offset = 0_usize;
    let version = read_u16(bytes, &mut offset)?;
    if version != ROW_CODEC_VERSION {
        return Err(Error::Storage(format!(
            "unsupported row codec version {version}"
        )));
    }
    let count = usize::from(read_u16(bytes, &mut offset)?);
    let mut values = Vec::with_capacity(count);
    for _ in 0..count {
        let tag = read_u8(bytes, &mut offset)?;
        let value = match tag {
            TAG_NULL => Value::Null,
            TAG_INTEGER => {
                let raw = read_exact::<8>(bytes, &mut offset)?;
                Value::Integer(i64::from_le_bytes(raw))
            }
            TAG_FLOAT => {
                let raw = read_exact::<8>(bytes, &mut offset)?;
                Value::Float(f64::from_bits(u64::from_le_bytes(raw)))
            }
            TAG_BOOLEAN => {
                let b = read_u8(bytes, &mut offset)?;
                match b {
                    0 => Value::Boolean(false),
                    1 => Value::Boolean(true),
                    other => {
                        return Err(Error::Storage(format!(
                            "invalid boolean tag payload {other}"
                        )));
                    }
                }
            }
            TAG_TEXT => {
                let len = usize::try_from(read_u32(bytes, &mut offset)?)
                    .map_err(|_| Error::Storage("TEXT length does not fit usize".to_owned()))?;
                let end = offset
                    .checked_add(len)
                    .ok_or_else(|| Error::Storage("text length overflow".to_owned()))?;
                let slice = bytes.get(offset..end).ok_or_else(|| {
                    Error::Storage("truncated TEXT value in row codec".to_owned())
                })?;
                offset = end;
                let text = std::str::from_utf8(slice)
                    .map_err(|_| Error::Storage("TEXT value is not valid UTF-8".to_owned()))?
                    .to_owned();
                Value::Text(text)
            }
            other => {
                return Err(Error::Storage(format!("unknown row value tag {other}")));
            }
        };
        values.push(value);
    }
    if offset != bytes.len() {
        return Err(Error::Storage(
            "trailing bytes after encoded row".to_owned(),
        ));
    }
    Ok(values)
}

fn write_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn read_u8(bytes: &[u8], offset: &mut usize) -> Result<u8> {
    let value = *bytes
        .get(*offset)
        .ok_or_else(|| Error::Storage("truncated row codec byte".to_owned()))?;
    *offset += 1;
    Ok(value)
}

fn read_u16(bytes: &[u8], offset: &mut usize) -> Result<u16> {
    let raw = read_exact::<2>(bytes, offset)?;
    Ok(u16::from_le_bytes(raw))
}

fn read_u32(bytes: &[u8], offset: &mut usize) -> Result<u32> {
    let raw = read_exact::<4>(bytes, offset)?;
    Ok(u32::from_le_bytes(raw))
}

fn read_exact<const N: usize>(bytes: &[u8], offset: &mut usize) -> Result<[u8; N]> {
    let end = offset
        .checked_add(N)
        .ok_or_else(|| Error::Storage("row codec offset overflow".to_owned()))?;
    let slice = bytes
        .get(*offset..end)
        .ok_or_else(|| Error::Storage("truncated row codec payload".to_owned()))?;
    let mut arr = [0_u8; N];
    arr.copy_from_slice(slice);
    *offset = end;
    Ok(arr)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn arb_value() -> impl Strategy<Value = Value> {
        prop_oneof![
            Just(Value::Null),
            any::<i64>().prop_map(Value::Integer),
            any::<f64>().prop_map(Value::Float),
            any::<bool>().prop_map(Value::Boolean),
            "[\\x20-\\x7e]{0,24}".prop_map(Value::Text),
        ]
    }

    #[test]
    fn round_trip_all_types() {
        let row = vec![
            Value::Null,
            Value::Integer(-7),
            Value::Float(1.5),
            Value::Boolean(true),
            Value::Text("hi".into()),
        ];
        let bytes = encode_row(&row).unwrap();
        let decoded = decode_row(&bytes).unwrap();
        assert_eq!(decoded.len(), row.len());
        assert!(decoded[0].is_null());
        assert_eq!(&decoded[1..], &row[1..]);
    }

    proptest! {
        #[test]
        fn encode_decode_round_trip(row in prop::collection::vec(arb_value(), 0..8)) {
            let bytes = encode_row(&row).expect("encode");
            let decoded = decode_row(&bytes).expect("decode");
            prop_assert_eq!(decoded.len(), row.len());
            for (left, right) in decoded.iter().zip(row.iter()) {
                match (left, right) {
                    (Value::Null, Value::Null) => {}
                    (Value::Float(a), Value::Float(b)) => {
                        prop_assert_eq!(a.to_bits(), b.to_bits());
                    }
                    _ => prop_assert_eq!(left, right),
                }
            }
        }
    }
}
