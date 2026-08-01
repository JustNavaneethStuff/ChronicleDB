//! Order-preserving key encoding for index entries.

use chronicle_common::{Error, Result, Value};

const TAG_INTEGER: u8 = 1;
const TAG_FLOAT: u8 = 2;
const TAG_BOOLEAN: u8 = 3;
const TAG_TEXT: u8 = 4;

/// Encodes a non-null value into an order-preserving key blob.
///
/// # Errors
///
/// Returns [`Error::Index`] for `NULL` keys.
pub fn encode_key(value: &Value) -> Result<Vec<u8>> {
    match value {
        Value::Null => Err(Error::Index("NULL keys are not indexed".to_owned())),
        Value::Integer(v) => {
            // Map i64 into an unsigned order-preserving space via wrapping arithmetic.
            #[allow(clippy::cast_sign_loss, clippy::cast_possible_wrap)]
            let ordered = (*v as u64) ^ (1_u64 << 63);
            let mut out = Vec::with_capacity(9);
            out.push(TAG_INTEGER);
            out.extend_from_slice(&ordered.to_be_bytes());
            Ok(out)
        }
        Value::Float(v) => {
            let bits = order_preserving_f64_bits(*v);
            let mut out = Vec::with_capacity(9);
            out.push(TAG_FLOAT);
            out.extend_from_slice(&bits.to_be_bytes());
            Ok(out)
        }
        Value::Boolean(v) => Ok(vec![TAG_BOOLEAN, u8::from(*v)]),
        Value::Text(v) => {
            let mut out = Vec::with_capacity(5 + v.len());
            out.push(TAG_TEXT);
            let len =
                u32::try_from(v.len()).map_err(|_| Error::Index("TEXT key too long".to_owned()))?;
            out.extend_from_slice(&len.to_be_bytes());
            out.extend_from_slice(v.as_bytes());
            Ok(out)
        }
    }
}

/// Decodes the indexed value from an encoded key (ignores any trailing RID bytes).
///
/// # Errors
///
/// Returns [`Error::Index`] for truncated or unknown tags.
pub fn decode_key_prefix(bytes: &[u8]) -> Result<Value> {
    let tag = *bytes
        .first()
        .ok_or_else(|| Error::Index("empty index key".to_owned()))?;
    match tag {
        TAG_INTEGER => {
            let raw = bytes
                .get(1..9)
                .ok_or_else(|| Error::Index("truncated integer key".to_owned()))?;
            let ordered = u64::from_be_bytes(raw.try_into().expect("len"));
            #[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
            let value = (ordered ^ (1_u64 << 63)) as i64;
            Ok(Value::Integer(value))
        }
        TAG_FLOAT => {
            let raw = bytes
                .get(1..9)
                .ok_or_else(|| Error::Index("truncated float key".to_owned()))?;
            let bits = u64::from_be_bytes(raw.try_into().expect("len"));
            Ok(Value::Float(f64::from_bits(restore_f64_bits(bits))))
        }
        TAG_BOOLEAN => {
            let b = *bytes
                .get(1)
                .ok_or_else(|| Error::Index("truncated boolean key".to_owned()))?;
            Ok(Value::Boolean(b != 0))
        }
        TAG_TEXT => {
            let len_bytes = bytes
                .get(1..5)
                .ok_or_else(|| Error::Index("truncated text key length".to_owned()))?;
            let len = usize::try_from(u32::from_be_bytes(len_bytes.try_into().expect("len")))
                .map_err(|_| Error::Index("text key length does not fit usize".to_owned()))?;
            let end = 5_usize
                .checked_add(len)
                .ok_or_else(|| Error::Index("text key length overflow".to_owned()))?;
            let slice = bytes
                .get(5..end)
                .ok_or_else(|| Error::Index("truncated text key".to_owned()))?;
            let text = std::str::from_utf8(slice)
                .map_err(|_| Error::Index("text key is not UTF-8".to_owned()))?
                .to_owned();
            Ok(Value::Text(text))
        }
        other => Err(Error::Index(format!("unknown index key tag {other}"))),
    }
}

/// Lexicographic compare of encoded keys (including any trailing payload).
#[must_use]
pub fn compare_encoded_keys(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    a.cmp(b)
}

fn order_preserving_f64_bits(value: f64) -> u64 {
    let bits = value.to_bits();
    if bits & (1_u64 << 63) == 0 {
        bits ^ (1_u64 << 63)
    } else {
        !bits
    }
}

fn restore_f64_bits(ordered: u64) -> u64 {
    if ordered & (1_u64 << 63) != 0 {
        ordered ^ (1_u64 << 63)
    } else {
        !ordered
    }
}
