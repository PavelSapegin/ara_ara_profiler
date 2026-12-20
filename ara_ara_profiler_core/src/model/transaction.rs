//! Transactional data model for Association Rule (AR) mining.
//!
//! Mirrors Desbordante's `model::TransactionalData` supporting both
//! **tabular** (one transaction per row, optional first-column TID) and
//! **singular** (`(tid, item)` pairs) CSV layouts.

use std::path::Path;

use crate::error::{DesbordanteError, Result};
use crate::io::csv::{read_ragged_csv_file, read_ragged_csv_str, CsvConfig, CsvData};
use crate::model::bitset::FxMap;

/// Input layout matching C++ `model::InputFormatType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionFormat {
    /// One transaction per row; optional first column is transaction ID.
    Tabular {
        /// Whether column 0 holds the transaction ID.
        first_column_tid: bool,
    },
    /// One `(tid, item)` pair per row.
    Singular {
        /// Column index holding transaction ID.
        tid_col: usize,
        /// Column index holding item name.
        item_col: usize,
    },
}

impl Default for TransactionFormat {
    fn default() -> Self {
        Self::Tabular {
            first_column_tid: false,
        }
    }
}

/// Interned transactional dataset ready for vertical bitset AR mining.
#[derive(Debug, Clone)]
pub struct TransactionalData {
    /// Item name universe indexed by item ID (`0..item_universe.len()`).
    pub item_universe: Vec<String>,
    /// Sorted, deduplicated item IDs per transaction (`0..num_transactions`).
    pub transactions: Vec<Vec<u32>>,
}

impl TransactionalData {
    /// Loads transactions from a CSV file.
    ///
    /// # Errors
    /// Returns an error if reading fails, format columns are out of bounds, or no transactions exist.
    pub fn from_csv_file(
        path: &Path,
        csv_cfg: &CsvConfig,
        format: TransactionFormat,
    ) -> Result<Self> {
        let data = read_ragged_csv_file(path, csv_cfg)?;
        Self::from_csv_data(&data, format)
    }

    /// Loads transactions from an in-memory CSV string.
    ///
    /// # Errors
    /// Returns an error if parsing fails or no transactions exist.
    pub fn from_csv_str(
        name: &str,
        input: &str,
        csv_cfg: &CsvConfig,
        format: TransactionFormat,
    ) -> Result<Self> {
        let data = read_ragged_csv_str(name, input, csv_cfg)?;
        Self::from_csv_data(&data, format)
    }

    /// Builds [`TransactionalData`] from parsed [`CsvData`].
    ///
    /// # Errors
    /// Returns [`DesbordanteError::EmptyDataset`] if zero transactions are found.
    pub fn from_csv_data(data: &CsvData, format: TransactionFormat) -> Result<Self> {
        let mut item_universe = Vec::new();
        let mut intern: FxMap<String, u32> = FxMap::default();
        let mut intern_item = |name: &str| -> u32 {
            if let Some(&id) = intern.get(name) {
                id
            } else {
                let id = item_universe.len() as u32;
                item_universe.push(name.to_string());
                intern.insert(name.to_string(), id);
                id
            }
        };

        let mut transactions: Vec<Vec<u32>> = Vec::new();

        match format {
            TransactionFormat::Tabular { first_column_tid } => {
                let start_col = usize::from(first_column_tid);
                let mut seen_tids: FxMap<u64, usize> = FxMap::default();
                for (row_idx, row) in data.rows.iter().enumerate() {
                    if row.is_empty() {
                        continue;
                    }
                    let tid: u64 = if first_column_tid {
                        row[0].parse().map_err(|e| {
                            DesbordanteError::InvalidConfig(format!(
                                "invalid TID '{}' on row {row_idx}: {e}",
                                row[0]
                            ))
                        })?
                    } else {
                        row_idx as u64
                    };
                    if seen_tids.contains_key(&tid) {
                        continue;
                    }
                    let mut items = Vec::with_capacity(row.len().saturating_sub(start_col));
                    for cell in &row[start_col..] {
                        if cell.is_empty() {
                            continue;
                        }
                        items.push(intern_item(cell));
                    }
                    items.sort_unstable();
                    items.dedup();
                    seen_tids.insert(tid, transactions.len());
                    transactions.push(items);
                }
            }
            TransactionFormat::Singular { tid_col, item_col } => {
                let mut tid_map: FxMap<u64, usize> = FxMap::default();
                for (row_idx, row) in data.rows.iter().enumerate() {
                    if tid_col >= row.len() || item_col >= row.len() {
                        continue;
                    }
                    let tid: u64 = row[tid_col].parse().map_err(|e| {
                        DesbordanteError::InvalidConfig(format!(
                            "invalid TID '{}' on row {row_idx}: {e}",
                            row[tid_col]
                        ))
                    })?;
                    let item = &row[item_col];
                    if item.is_empty() {
                        continue;
                    }
                    let id = intern_item(item);
                    let tx_idx = *tid_map.entry(tid).or_insert_with(|| {
                        let i = transactions.len();
                        transactions.push(Vec::new());
                        i
                    });
                    transactions[tx_idx].push(id);
                }
                for tx in &mut transactions {
                    tx.sort_unstable();
                    tx.dedup();
                }
            }
        }

        if transactions.is_empty() {
            return Err(DesbordanteError::EmptyDataset(
                "Got an empty dataset: AR mining is meaningless.".to_string(),
            ));
        }

        Ok(Self {
            item_universe,
            transactions,
        })
    }

    /// Number of transactions.
    #[inline]
    pub fn num_transactions(&self) -> usize {
        self.transactions.len()
    }

    /// Number of distinct items in the universe.
    #[inline]
    pub fn universe_size(&self) -> usize {
        self.item_universe.len()
    }
}
