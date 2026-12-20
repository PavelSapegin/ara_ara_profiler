//! PyO3 extension module `_ara_ara_profiler` exposing all 6 Safe Rust engines
//! with GIL release (`py.allow_threads`) during mining.

mod helpers;
mod types;

use ara_ara_profiler_core::prelude::*;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use helpers::{compute_fletcher16, csv_data_from_rows, load_csv_data, parse_measure, to_py_err};
use types::{PyAprioriResult, PyAssociationRule, PyFd, PyFrequentItemset, PyInd, PyUcc};

/// Runs FD discovery (`tane`, `fd_mine`, or `fdep`) on a CSV file path.
#[pyfunction]
#[pyo3(signature = (path, algo="tane", error=0.0, measure="g1", max_lhs=None, sep=",", has_header=true))]
fn discover_fds_file(
    py: Python<'_>,
    path: &str,
    algo: &str,
    error: f64,
    measure: &str,
    max_lhs: Option<usize>,
    sep: &str,
    has_header: bool,
) -> PyResult<Vec<PyFd>> {
    let data = load_csv_data(path, sep, has_header, false)?;
    run_fds_data(py, data, algo, error, measure, max_lhs)
}

/// Runs FD discovery on in-memory `(headers, rows)` (used for DataFrames & lists).
#[pyfunction]
#[pyo3(signature = (headers, rows, algo="tane", error=0.0, measure="g1", max_lhs=None, name="relation"))]
fn discover_fds_rows(
    py: Python<'_>,
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
    algo: &str,
    error: f64,
    measure: &str,
    max_lhs: Option<usize>,
    name: &str,
) -> PyResult<Vec<PyFd>> {
    let data = csv_data_from_rows(name, headers, rows);
    run_fds_data(py, data, algo, error, measure, max_lhs)
}

fn run_fds_data(
    py: Python<'_>,
    data: CsvData,
    algo: &str,
    error: f64,
    measure: &str,
    max_lhs: Option<usize>,
) -> PyResult<Vec<PyFd>> {
    let limit = max_lhs.unwrap_or(usize::MAX);
    let m = parse_measure(measure)?;
    let col_names = data.headers.clone();

    match algo {
        "tane" => {
            let cfg = TaneConfig {
                max_error: error,
                max_ucc_error: error,
                measure: m,
                max_lhs: limit,
            };
            let afds = py
                .allow_threads(|| {
                    let rel = Relation::from_csv_data(data)?;
                    TaneEngine::discover_afd(&rel, &cfg)
                })
                .map_err(to_py_err)?;
            let mut out: Vec<PyFd> = afds.iter().map(|a| PyFd::from_afd(a, &col_names)).collect();
            out.sort_by(|a, b| a.lhs.cmp(&b.lhs).then_with(|| a.rhs.cmp(&b.rhs)));
            Ok(out)
        }
        "fd_mine" => {
            let fds = py
                .allow_threads(|| {
                    let rel = Relation::from_csv_data(data)?;
                    FdMineEngine::discover(&rel)
                })
                .map_err(to_py_err)?;
            let mut out: Vec<PyFd> = fds.iter().map(|f| PyFd::from_fd(f, &col_names)).collect();
            out.sort_by(|a, b| a.lhs.cmp(&b.lhs).then_with(|| a.rhs.cmp(&b.rhs)));
            Ok(out)
        }
        "fdep" => {
            let fds = py
                .allow_threads(|| FdepEngine::discover(&data, limit))
                .map_err(to_py_err)?;
            let mut out: Vec<PyFd> = fds.iter().map(|f| PyFd::from_fd(f, &col_names)).collect();
            out.sort_by(|a, b| a.lhs.cmp(&b.lhs).then_with(|| a.rhs.cmp(&b.rhs)));
            Ok(out)
        }
        other => Err(PyValueError::new_err(format!(
            "unknown FD algorithm {other:?}; expected 'tane', 'fd_mine', or 'fdep'"
        ))),
    }
}

/// Runs HyUCC minimal Unique Column Combination discovery on a CSV file.
#[pyfunction]
#[pyo3(signature = (path, sep=",", has_header=true))]
fn discover_uccs_file(
    py: Python<'_>,
    path: &str,
    sep: &str,
    has_header: bool,
) -> PyResult<Vec<PyUcc>> {
    let data = load_csv_data(path, sep, has_header, false)?;
    run_uccs_data(py, data)
}

/// Runs HyUCC on in-memory `(headers, rows)`.
#[pyfunction]
#[pyo3(signature = (headers, rows, name="relation"))]
fn discover_uccs_rows(
    py: Python<'_>,
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
    name: &str,
) -> PyResult<Vec<PyUcc>> {
    let data = csv_data_from_rows(name, headers, rows);
    run_uccs_data(py, data)
}

fn run_uccs_data(py: Python<'_>, data: CsvData) -> PyResult<Vec<PyUcc>> {
    let col_names = data.headers.clone();
    let uccs = py
        .allow_threads(|| {
            let rel = Relation::from_csv_data(data)?;
            HyUccEngine::discover(&rel)
        })
        .map_err(to_py_err)?;
    Ok(uccs
        .iter()
        .map(|u| PyUcc::from_ucc(u, &col_names))
        .collect())
}

/// Runs Spider unary Inclusion Dependency discovery across one or more CSV files.
#[pyfunction]
#[pyo3(signature = (paths, equal_nulls=true, error=0.0, sep=",", has_header=true))]
fn discover_inds_files(
    py: Python<'_>,
    paths: Vec<String>,
    equal_nulls: bool,
    error: f64,
    sep: &str,
    has_header: bool,
) -> PyResult<Vec<PyInd>> {
    let mut datasets = Vec::with_capacity(paths.len());
    for p in &paths {
        datasets.push(load_csv_data(p, sep, has_header, false)?);
    }
    run_inds_data(py, datasets, equal_nulls, error)
}

/// Runs Spider across one or more in-memory `(name, headers, rows)` tables.
#[pyfunction]
#[pyo3(signature = (tables, equal_nulls=true, error=0.0))]
fn discover_inds_rows(
    py: Python<'_>,
    tables: Vec<(String, Vec<String>, Vec<Vec<String>>)>,
    equal_nulls: bool,
    error: f64,
) -> PyResult<Vec<PyInd>> {
    let datasets: Vec<CsvData> = tables
        .into_iter()
        .map(|(n, h, r)| csv_data_from_rows(&n, h, r))
        .collect();
    run_inds_data(py, datasets, equal_nulls, error)
}

fn run_inds_data(
    py: Python<'_>,
    datasets: Vec<CsvData>,
    equal_nulls: bool,
    error: f64,
) -> PyResult<Vec<PyInd>> {
    let table_names: Vec<String> = datasets.iter().map(|d| d.name.clone()).collect();
    let col_names: Vec<Vec<String>> = datasets.iter().map(|d| d.headers.clone()).collect();
    let cfg = IndConfig {
        equal_nulls,
        max_error: error,
    };
    let inds = py
        .allow_threads(|| {
            let doms = ColumnDomains::from_csv_datasets(&datasets)?;
            SpiderEngine::discover(&doms, &cfg)
        })
        .map_err(to_py_err)?;
    Ok(inds
        .iter()
        .map(|i| PyInd::from_ind(i, &table_names, &col_names))
        .collect())
}

/// Runs Apriori Association Rule mining on a CSV file (ragged rows supported).
#[pyfunction]
#[pyo3(signature = (path, min_support=0.1, min_confidence=0.5, format="tabular", first_column_tid=false, tid_col=0, item_col=1, sep=",", has_header=false))]
#[allow(clippy::too_many_arguments)]
fn discover_ar_file(
    py: Python<'_>,
    path: &str,
    min_support: f64,
    min_confidence: f64,
    format: &str,
    first_column_tid: bool,
    tid_col: usize,
    item_col: usize,
    sep: &str,
    has_header: bool,
) -> PyResult<PyAprioriResult> {
    let data = load_csv_data(path, sep, has_header, true)?;
    let fmt = parse_tx_format(format, first_column_tid, tid_col, item_col)?;
    run_ar_data(py, data, fmt, min_support, min_confidence)
}

/// Runs Apriori on in-memory transaction rows (`list[list[str]]`).
#[pyfunction]
#[pyo3(signature = (rows, min_support=0.1, min_confidence=0.5, format="tabular", first_column_tid=false, tid_col=0, item_col=1))]
#[allow(clippy::too_many_arguments)]
fn discover_ar_rows(
    py: Python<'_>,
    rows: Vec<Vec<String>>,
    min_support: f64,
    min_confidence: f64,
    format: &str,
    first_column_tid: bool,
    tid_col: usize,
    item_col: usize,
) -> PyResult<PyAprioriResult> {
    let data = csv_data_from_rows("transactions", Vec::new(), rows);
    let fmt = parse_tx_format(format, first_column_tid, tid_col, item_col)?;
    run_ar_data(py, data, fmt, min_support, min_confidence)
}

fn parse_tx_format(
    format: &str,
    first_column_tid: bool,
    tid_col: usize,
    item_col: usize,
) -> PyResult<TransactionFormat> {
    match format {
        "tabular" => Ok(TransactionFormat::Tabular { first_column_tid }),
        "singular" => Ok(TransactionFormat::Singular { tid_col, item_col }),
        other => Err(PyValueError::new_err(format!(
            "unknown format {other:?}; expected 'tabular' or 'singular'"
        ))),
    }
}

fn run_ar_data(
    py: Python<'_>,
    data: CsvData,
    fmt: TransactionFormat,
    min_support: f64,
    min_confidence: f64,
) -> PyResult<PyAprioriResult> {
    let cfg = AprioriConfig {
        min_support,
        min_confidence,
    };
    let out = py
        .allow_threads(|| {
            let tx = TransactionalData::from_csv_data(&data, fmt)?;
            AprioriEngine::discover(&tx, &cfg)
        })
        .map_err(to_py_err)?;
    Ok(PyAprioriResult {
        frequent_itemsets: out
            .frequent_itemsets
            .into_iter()
            .map(|f| PyFrequentItemset {
                items: f.items,
                support: f.support,
            })
            .collect(),
        rules: out
            .rules
            .into_iter()
            .map(|r| PyAssociationRule {
                lhs: r.lhs,
                rhs: r.rhs,
                support: r.support,
                confidence: r.confidence,
            })
            .collect(),
    })
}

/// Computes Desbordante's exact `Fletcher16` hash for a list of `(lhs, rhs)` pairs.
#[pyfunction]
fn fletcher16(n_cols: usize, fds: Vec<(Vec<usize>, usize)>) -> PyResult<u32> {
    compute_fletcher16(n_cols, &fds)
}

#[pymodule]
fn _ara_ara_profiler(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyFd>()?;
    m.add_class::<PyUcc>()?;
    m.add_class::<PyInd>()?;
    m.add_class::<PyFrequentItemset>()?;
    m.add_class::<PyAssociationRule>()?;
    m.add_class::<PyAprioriResult>()?;
    m.add_function(wrap_pyfunction!(discover_fds_file, m)?)?;
    m.add_function(wrap_pyfunction!(discover_fds_rows, m)?)?;
    m.add_function(wrap_pyfunction!(discover_uccs_file, m)?)?;
    m.add_function(wrap_pyfunction!(discover_uccs_rows, m)?)?;
    m.add_function(wrap_pyfunction!(discover_inds_files, m)?)?;
    m.add_function(wrap_pyfunction!(discover_inds_rows, m)?)?;
    m.add_function(wrap_pyfunction!(discover_ar_file, m)?)?;
    m.add_function(wrap_pyfunction!(discover_ar_rows, m)?)?;
    m.add_function(wrap_pyfunction!(fletcher16, m)?)?;
    Ok(())
}
