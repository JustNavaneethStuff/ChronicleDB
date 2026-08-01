//! Persist and reload catalog metadata through the buffer pool.

use chronicle_common::{ColumnId, DataType, Error, IndexId, PageId, Result, TableId};
use chronicle_storage::{BufferPool, SlottedPage};

use crate::catalog::Catalog;
use crate::column::Column;
use crate::index_meta::TableIndex;
use crate::table::Table;

const CATALOG_MAGIC: &[u8; 4] = b"CATS";
const CATALOG_VERSION: u16 = 2;

/// Loads the catalog from the database file.
///
/// # Errors
///
/// Returns storage or catalog decode errors.
pub fn load_catalog(pool: &mut BufferPool) -> Result<Catalog> {
    let Some(root) = pool.catalog_root() else {
        return Ok(Catalog::new());
    };
    let frame = pool.pin(root)?;
    let result = (|| {
        let page = pool.get_page(frame)?;
        let bytes = page
            .get(chronicle_common::SlotId(0))
            .map_err(|_| Error::Catalog("catalog page is missing the catalog record".to_owned()))?;
        decode_catalog(bytes)
    })();
    pool.unpin(frame)?;
    result
}

/// Saves the catalog to disk, allocating a catalog page when needed.
///
/// # Errors
///
/// Returns storage errors when the catalog does not fit on one page or I/O fails.
pub fn save_catalog(pool: &mut BufferPool, catalog: &Catalog) -> Result<()> {
    let bytes = encode_catalog(catalog)?;
    let root = if let Some(root) = pool.catalog_root() {
        root
    } else {
        let root = pool.allocate_heap_page()?;
        pool.set_catalog_root(Some(root))?;
        root
    };

    let mut page = SlottedPage::new_heap(root, pool.page_size())?;
    page.insert(&bytes).map_err(|err| {
        if err.to_string().contains("insufficient space") {
            Error::Catalog(
                "catalog metadata exceeds a single page; split catalogs are not supported yet"
                    .to_owned(),
            )
        } else {
            err
        }
    })?;

    let frame = pool.pin(root)?;
    *pool.get_page_mut(frame)? = page;
    pool.mark_dirty(frame)?;
    pool.unpin(frame)?;
    Ok(())
}

fn encode_catalog(catalog: &Catalog) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    out.extend_from_slice(CATALOG_MAGIC);
    out.extend_from_slice(&CATALOG_VERSION.to_le_bytes());
    out.extend_from_slice(&catalog.next_table_id_value().to_le_bytes());
    out.extend_from_slice(&catalog.next_column_id_value().to_le_bytes());
    out.extend_from_slice(&catalog.next_index_id_value().to_le_bytes());
    let tables = catalog.tables_slice();
    let count = u32::try_from(tables.len())
        .map_err(|_| Error::Catalog("too many tables to persist".to_owned()))?;
    out.extend_from_slice(&count.to_le_bytes());
    for table in tables {
        out.extend_from_slice(&table.id.0.to_le_bytes());
        write_string(&mut out, &table.name)?;
        let col_count = u16::try_from(table.columns.len())
            .map_err(|_| Error::Catalog("too many columns to persist".to_owned()))?;
        out.extend_from_slice(&col_count.to_le_bytes());
        for column in &table.columns {
            out.extend_from_slice(&column.id.0.to_le_bytes());
            write_string(&mut out, &column.name)?;
            out.push(data_type_tag(column.data_type));
            let mut flags = 0_u8;
            if column.not_null {
                flags |= 1;
            }
            if column.primary_key {
                flags |= 2;
            }
            out.push(flags);
        }
        let page_count = u32::try_from(table.heap_pages.len())
            .map_err(|_| Error::Catalog("too many heap pages to persist".to_owned()))?;
        out.extend_from_slice(&page_count.to_le_bytes());
        for page_id in &table.heap_pages {
            out.extend_from_slice(&page_id.0.to_le_bytes());
        }
        let index_count = u16::try_from(table.indexes.len())
            .map_err(|_| Error::Catalog("too many indexes to persist".to_owned()))?;
        out.extend_from_slice(&index_count.to_le_bytes());
        for index in &table.indexes {
            out.extend_from_slice(&index.id.0.to_le_bytes());
            write_string(&mut out, &index.name)?;
            let col_idx = u16::try_from(index.column_index)
                .map_err(|_| Error::Catalog("index column index too large".to_owned()))?;
            out.extend_from_slice(&col_idx.to_le_bytes());
            out.push(u8::from(index.unique));
            out.extend_from_slice(&index.root.0.to_le_bytes());
        }
    }
    Ok(out)
}

fn decode_catalog(bytes: &[u8]) -> Result<Catalog> {
    let mut offset = 0_usize;
    let magic = read_exact::<4>(bytes, &mut offset)?;
    if &magic != CATALOG_MAGIC {
        return Err(Error::Catalog("invalid catalog magic".to_owned()));
    }
    let version = u16::from_le_bytes(read_exact::<2>(bytes, &mut offset)?);
    if version != 1 && version != 2 {
        return Err(Error::Catalog(format!(
            "unsupported catalog version {version}"
        )));
    }
    let next_table_id = u64::from_le_bytes(read_exact::<8>(bytes, &mut offset)?);
    let next_column_id = u64::from_le_bytes(read_exact::<8>(bytes, &mut offset)?);
    let next_index_id = if version >= 2 {
        u64::from_le_bytes(read_exact::<8>(bytes, &mut offset)?)
    } else {
        0
    };
    let table_count = usize::try_from(u32::from_le_bytes(read_exact::<4>(bytes, &mut offset)?))
        .map_err(|_| Error::Catalog("table count does not fit usize".to_owned()))?;

    let mut catalog = Catalog::new();
    for _ in 0..table_count {
        let table_id = TableId(u64::from_le_bytes(read_exact::<8>(bytes, &mut offset)?));
        let name = read_string(bytes, &mut offset)?;
        let col_count = usize::from(u16::from_le_bytes(read_exact::<2>(bytes, &mut offset)?));
        let mut columns = Vec::with_capacity(col_count);
        for _ in 0..col_count {
            let column_id = ColumnId(u64::from_le_bytes(read_exact::<8>(bytes, &mut offset)?));
            let col_name = read_string(bytes, &mut offset)?;
            let data_type = data_type_from_tag(read_u8(bytes, &mut offset)?)?;
            let flags = read_u8(bytes, &mut offset)?;
            columns.push(Column::new(
                column_id,
                col_name,
                data_type,
                flags & 1 != 0,
                flags & 2 != 0,
            ));
        }
        let page_count = usize::try_from(u32::from_le_bytes(read_exact::<4>(bytes, &mut offset)?))
            .map_err(|_| Error::Catalog("heap page count does not fit usize".to_owned()))?;
        let mut heap_pages = Vec::with_capacity(page_count);
        for _ in 0..page_count {
            let page = PageId(u32::from_le_bytes(read_exact::<4>(bytes, &mut offset)?));
            heap_pages.push(page);
        }
        let mut indexes = Vec::new();
        if version >= 2 {
            let index_count = usize::from(u16::from_le_bytes(read_exact::<2>(bytes, &mut offset)?));
            indexes.reserve(index_count);
            for _ in 0..index_count {
                let id = IndexId(u64::from_le_bytes(read_exact::<8>(bytes, &mut offset)?));
                let index_name = read_string(bytes, &mut offset)?;
                let column_index =
                    usize::from(u16::from_le_bytes(read_exact::<2>(bytes, &mut offset)?));
                let unique = read_u8(bytes, &mut offset)? != 0;
                let root = PageId(u32::from_le_bytes(read_exact::<4>(bytes, &mut offset)?));
                indexes.push(TableIndex {
                    id,
                    name: index_name,
                    column_index,
                    unique,
                    root,
                });
            }
        }
        catalog.restore_table(Table {
            id: table_id,
            name,
            columns,
            heap_pages,
            indexes,
            primary_key: None, // filled by restore_table
        })?;
    }
    catalog.set_id_counters(next_table_id, next_column_id, next_index_id);
    Ok(catalog)
}

fn write_string(out: &mut Vec<u8>, value: &str) -> Result<()> {
    let len = u16::try_from(value.len())
        .map_err(|_| Error::Catalog("identifier too long to persist".to_owned()))?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(value.as_bytes());
    Ok(())
}

fn read_string(bytes: &[u8], offset: &mut usize) -> Result<String> {
    let len = usize::from(u16::from_le_bytes(read_exact::<2>(bytes, offset)?));
    let end = offset
        .checked_add(len)
        .ok_or_else(|| Error::Catalog("catalog string overflow".to_owned()))?;
    let slice = bytes
        .get(*offset..end)
        .ok_or_else(|| Error::Catalog("truncated catalog string".to_owned()))?;
    *offset = end;
    std::str::from_utf8(slice)
        .map_err(|_| Error::Catalog("catalog string is not UTF-8".to_owned()))
        .map(str::to_owned)
}

fn read_u8(bytes: &[u8], offset: &mut usize) -> Result<u8> {
    let value = *bytes
        .get(*offset)
        .ok_or_else(|| Error::Catalog("truncated catalog byte".to_owned()))?;
    *offset += 1;
    Ok(value)
}

fn read_exact<const N: usize>(bytes: &[u8], offset: &mut usize) -> Result<[u8; N]> {
    let end = offset
        .checked_add(N)
        .ok_or_else(|| Error::Catalog("catalog offset overflow".to_owned()))?;
    let slice = bytes
        .get(*offset..end)
        .ok_or_else(|| Error::Catalog("truncated catalog payload".to_owned()))?;
    let mut arr = [0_u8; N];
    arr.copy_from_slice(slice);
    *offset = end;
    Ok(arr)
}

const fn data_type_tag(ty: DataType) -> u8 {
    match ty {
        DataType::Integer => 1,
        DataType::Float => 2,
        DataType::Boolean => 3,
        DataType::Text => 4,
    }
}

fn data_type_from_tag(tag: u8) -> Result<DataType> {
    match tag {
        1 => Ok(DataType::Integer),
        2 => Ok(DataType::Float),
        3 => Ok(DataType::Boolean),
        4 => Ok(DataType::Text),
        other => Err(Error::Catalog(format!("unknown column type tag {other}"))),
    }
}
