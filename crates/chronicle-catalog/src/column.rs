//! Column metadata.

use chronicle_common::{ColumnId, DataType};

/// In-memory column definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// Stable column identifier.
    pub id: ColumnId,
    /// Case-preserved column name from `CREATE TABLE`.
    pub name: String,
    /// Declared data type.
    pub data_type: DataType,
    /// Whether NULL values are forbidden.
    pub not_null: bool,
    /// Whether this column is the primary key.
    pub primary_key: bool,
}

impl Column {
    /// Creates a column definition.
    #[must_use]
    pub fn new(
        id: ColumnId,
        name: impl Into<String>,
        data_type: DataType,
        not_null: bool,
        primary_key: bool,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            data_type,
            not_null,
            primary_key,
        }
    }
}
