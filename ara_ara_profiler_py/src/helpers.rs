//! Error conversion and flexible table loading helpers (CSV path, raw text, rows).

use std::path::Path;

use ara_ara_profiler_core::prelude::*;
use pyo3::exceptions::{PyIOError, PyValueError};
use pyo3::prelude::*;

/// Maps [`DesbordanteError`] to an idiomatic Python exception.
pub fn to_py_err(err: DesbordanteError) -> PyErr {
    match err {
        DesbordanteError::Io(msg) => PyIOError::new_err(msg),
        DesbordanteError::EmptyDataset(msg) | DesbordanteError::InvalidConfig(msg) => {
            PyValueError::new_err(msg)
        }
    }
}

/// Parses a single-character separator string.
pub fn parse_sep(sep: &str) -> PyResult<char> {
    let mut chars = sep.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c != '\0' => Ok(c),
        _ => Err(PyValueError::new_err(format!(
            "separator must be a single non-null character, got {sep:?}"
        ))),
    }
}

/// Parses an AFD error measure name.
pub fn parse_measure(measure: &str) -> PyResult<AfdErrorMeasure> {
    AfdErrorMeasure::parse(measure).ok_or_else(|| {
        PyValueError::new_err(format!(
            "unknown AFD measure {measure:?}; expected one of: g1, g2, g3, rho, fi, tau, pdep, mu_plus"
        ))
    })
}

/// Loads a [`CsvData`] from a filesystem path.
pub fn load_csv_data(path: &str, sep: &str, has_header: bool, ragged: bool) -> PyResult<CsvData> {
    let cfg = CsvConfig {
        separator: parse_sep(sep)?,
        has_header,
    };
    let p = Path::new(path);
    if ragged {
        ara_ara_profiler_core::io::csv::read_ragged_csv_file(p, &cfg).map_err(to_py_err)
    } else {
        read_csv_file(p, &cfg).map_err(to_py_err)
    }
}

/// Builds a [`CsvData`] from Python headers and rows (used for DataFrames & lists).
pub fn csv_data_from_rows(name: &str, headers: Vec<String>, rows: Vec<Vec<String>>) -> CsvData {
    CsvData {
        name: name.to_string(),
        headers,
        rows,
    }
}

/// Computes Desbordante's exact `Fletcher16` hash over a list of `(lhs, rhs)` pairs.
pub fn compute_fletcher16(n_cols: usize, fds: &[(Vec<usize>, usize)]) -> PyResult<u32> {
    let mut converted = Vec::with_capacity(fds.len());
    for (lhs, rhs) in fds {
        if *rhs >= n_cols {
            return Err(PyValueError::new_err(format!(
                "rhs index {rhs} out of range for {n_cols} columns"
            )));
        }
        let mut set = ColSet::empty(n_cols);
        for &c in lhs {
            if c >= n_cols {
                return Err(PyValueError::new_err(format!(
                    "lhs index {c} out of range for {n_cols} columns"
                )));
            }
            set.insert(c);
        }
        converted.push(Fd::new(set, *rhs));
    }
    Ok(fletcher16_json(&converted))
}
