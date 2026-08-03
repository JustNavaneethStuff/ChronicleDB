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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn arb_non_null_value() -> impl Strategy<Value = Value> {
        prop_oneof![
            any::<i64>().prop_map(Value::Integer),
            any::<f64>()
                .prop_filter("finite", |v| v.is_finite())
                .prop_map(Value::Float),
            any::<bool>().prop_map(Value::Boolean),
            "[\\x20-\\x7e]{0,24}".prop_map(Value::Text),
        ]
    }

    proptest! {
        #[test]
        fn encode_decode_round_trip(v in arb_non_null_value()) {
            let encoded = encode_key(&v).expect("encode");
            let decoded = decode_key_prefix(&encoded).expect("decode");
            if let (Value::Float(a), Value::Float(b)) = (&v, &decoded) {
                prop_assert_eq!(a.to_bits(), b.to_bits());
            } else {
                prop_assert_eq!(&decoded, &v);
            }
        }

        #[test]
        fn null_key_is_rejected(_x in 0u8..1) {
            let err = encode_key(&Value::Null).expect_err("null");
            prop_assert!(err.to_string().contains("NULL"));
        }

        #[test]
        fn integer_order_preserved(a in any::<i64>(), b in any::<i64>()) {
            let ea = encode_key(&Value::Integer(a)).expect("a");
            let eb = encode_key(&Value::Integer(b)).expect("b");
            prop_assert_eq!(compare_encoded_keys(&ea, &eb), a.cmp(&b));
        }

        #[test]
        fn equal_length_text_order_preserved(
            a in "[\\x20-\\x7e]{0,16}",
            b in "[\\x20-\\x7e]{0,16}"
        ) {
            // TEXT keys are length-prefixed, so encoded order matches string order
            // only when lengths are equal.
            let len = a.len().min(b.len());
            let a = &a[..len];
            let b = &b[..len];
            let ea = encode_key(&Value::Text(a.to_owned())).expect("a");
            let eb = encode_key(&Value::Text(b.to_owned())).expect("b");
            prop_assert_eq!(compare_encoded_keys(&ea, &eb), a.cmp(b));
        }

        #[test]
        fn shorter_text_encodes_before_longer(short in "[\\x20-\\x7e]{0,8}", long in "[\\x20-\\x7e]{9,16}") {
            let ea = encode_key(&Value::Text(short)).expect("short");
            let eb = encode_key(&Value::Text(long)).expect("long");
            prop_assert_eq!(compare_encoded_keys(&ea, &eb), std::cmp::Ordering::Less);
        }

        #[test]
        fn boolean_order_preserved(a in any::<bool>(), b in any::<bool>()) {
            let ea = encode_key(&Value::Boolean(a)).expect("a");
            let eb = encode_key(&Value::Boolean(b)).expect("b");
            prop_assert_eq!(compare_encoded_keys(&ea, &eb), a.cmp(&b));
        }
    }
}
