//! Scalar SQL values and type metadata.
//!
//! ChronicleDB does not silently coerce unrelated types. Callers must convert
//! explicitly or reject incompatible values during validation.

use std::fmt;

/// Logical SQL data type supported in Phase 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DataType {
    /// 64-bit signed integer.
    Integer,
    /// 64-bit IEEE-754 floating point.
    Float,
    /// Boolean true/false.
    Boolean,
    /// UTF-8 text.
    Text,
}

impl DataType {
    /// Returns the canonical SQL type name.
    #[must_use]
    pub const fn sql_name(self) -> &'static str {
        match self {
            Self::Integer => "INTEGER",
            Self::Float => "FLOAT",
            Self::Boolean => "BOOLEAN",
            Self::Text => "TEXT",
        }
    }
}

impl fmt::Display for DataType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.sql_name())
    }
}

/// Runtime scalar value.
///
/// # Equality
///
/// * `NULL` is never equal to any value, including another `NULL`.
/// * Floating-point equality uses bit-exact comparison (`to_bits`) in Phase 1
///   so storage and expression evaluation stay deterministic. SQL-style
///   numeric comparison semantics may evolve later and will be documented.
#[derive(Debug, Clone)]
pub enum Value {
    /// SQL NULL.
    Null,
    /// Integer value.
    Integer(i64),
    /// Floating-point value.
    Float(f64),
    /// Boolean value.
    Boolean(bool),
    /// Text value.
    Text(String),
}

impl Value {
    /// Returns the non-null data type of this value, if any.
    #[must_use]
    pub fn data_type(&self) -> Option<DataType> {
        match self {
            Self::Null => None,
            Self::Integer(_) => Some(DataType::Integer),
            Self::Float(_) => Some(DataType::Float),
            Self::Boolean(_) => Some(DataType::Boolean),
            Self::Text(_) => Some(DataType::Text),
        }
    }

    /// Returns true when this value is SQL NULL.
    #[must_use]
    pub const fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// Returns whether this value may be stored in a column of `ty`.
    ///
    /// `NULL` is compatible with every column type; nullability constraints are
    /// enforced separately by the catalog/semantic layer.
    #[must_use]
    pub fn is_compatible_with(&self, ty: DataType) -> bool {
        match self {
            Self::Null => true,
            Self::Integer(_) => ty == DataType::Integer,
            Self::Float(_) => ty == DataType::Float,
            Self::Boolean(_) => ty == DataType::Boolean,
            Self::Text(_) => ty == DataType::Text,
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Integer(a), Self::Integer(b)) => a == b,
            (Self::Float(a), Self::Float(b)) => a.to_bits() == b.to_bits(),
            (Self::Boolean(a), Self::Boolean(b)) => a == b,
            (Self::Text(a), Self::Text(b)) => a == b,
            // NULL never equals any value (including NULL); mixed types never match.
            _ => false,
        }
    }
}

impl Eq for Value {}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("NULL"),
            Self::Integer(v) => write!(f, "{v}"),
            Self::Float(v) => write!(f, "{v}"),
            Self::Boolean(v) => write!(f, "{v}"),
            Self::Text(v) => write!(f, "'{v}'"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_is_never_equal() {
        assert_ne!(Value::Null, Value::Null);
        assert_ne!(Value::Null, Value::Integer(1));
    }

    #[test]
    fn float_equality_is_bit_exact() {
        assert_eq!(Value::Float(1.0), Value::Float(1.0));
        assert_ne!(Value::Float(-0.0), Value::Float(0.0));
    }

    #[test]
    fn compatibility_rules() {
        assert!(Value::Null.is_compatible_with(DataType::Text));
        assert!(Value::Integer(1).is_compatible_with(DataType::Integer));
        assert!(!Value::Integer(1).is_compatible_with(DataType::Text));
        assert!(!Value::Text("1".into()).is_compatible_with(DataType::Integer));
    }

    #[test]
    fn data_type_names() {
        assert_eq!(DataType::Integer.sql_name(), "INTEGER");
        assert_eq!(Value::Boolean(true).data_type(), Some(DataType::Boolean));
        assert_eq!(Value::Null.data_type(), None);
    }
}
