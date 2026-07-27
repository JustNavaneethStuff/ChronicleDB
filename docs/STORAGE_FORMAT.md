# Storage format

Phase 1 has no on-disk format yet. Defaults chosen for later phases:

- Default page size: **4096** bytes (`chronicle_common::DEFAULT_PAGE_SIZE`)
- Explicit little-endian binary layouts (to be documented with byte offsets in Phase 4)
- Hand-designed serialization (not general-purpose object serializers for core structures)

This file will be updated when the file header and page layout are implemented.
