//! Frozen Python result classes with clean `__repr__`, `__str__`, and `.to_dict()`.

use pyo3::prelude::*;
use pyo3::types::PyDict;

use ara_ara_profiler_core::prelude::*;

/// Exact or approximate functional dependency (`LHS -> rhs`).
#[pyclass(name = "Fd", frozen)]
#[derive(Clone, Debug)]
pub struct PyFd {
    #[pyo3(get)]
    pub lhs: Vec<usize>,
    #[pyo3(get)]
    pub rhs: usize,
    #[pyo3(get)]
    pub lhs_names: Vec<String>,
    #[pyo3(get)]
    pub rhs_name: String,
    #[pyo3(get)]
    pub error: f64,
}

impl PyFd {
    pub fn from_afd(afd: &Afd, col_names: &[String]) -> Self {
        let lhs = afd.lhs.indices();
        let lhs_names = lhs.iter().map(|&i| col_names[i].clone()).collect();
        let rhs_name = col_names[afd.rhs].clone();
        Self {
            lhs,
            rhs: afd.rhs,
            lhs_names,
            rhs_name,
            error: afd.error,
        }
    }

    pub fn from_fd(fd: &Fd, col_names: &[String]) -> Self {
        let lhs = fd.lhs.indices();
        let lhs_names = lhs.iter().map(|&i| col_names[i].clone()).collect();
        let rhs_name = col_names[fd.rhs].clone();
        Self {
            lhs,
            rhs: fd.rhs,
            lhs_names,
            rhs_name,
            error: 0.0,
        }
    }
}

#[pymethods]
impl PyFd {
    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        d.set_item("lhs", &self.lhs)?;
        d.set_item("rhs", self.rhs)?;
        d.set_item("lhs_names", &self.lhs_names)?;
        d.set_item("rhs_name", &self.rhs_name)?;
        d.set_item("error", self.error)?;
        Ok(d)
    }

    fn __str__(&self) -> String {
        if self.error == 0.0 {
            format!("[{}] -> {}", self.lhs_names.join(", "), self.rhs_name)
        } else {
            format!(
                "[{}] -> {} (err={:.6})",
                self.lhs_names.join(", "),
                self.rhs_name,
                self.error
            )
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "Fd(lhs={:?}, rhs={}, error={})",
            self.lhs, self.rhs, self.error
        )
    }
}

/// Minimal Unique Column Combination (`UCC`).
#[pyclass(name = "Ucc", frozen)]
#[derive(Clone, Debug)]
pub struct PyUcc {
    #[pyo3(get)]
    pub indices: Vec<usize>,
    #[pyo3(get)]
    pub columns: Vec<String>,
}

impl PyUcc {
    pub fn from_ucc(ucc: &Ucc, col_names: &[String]) -> Self {
        let indices = ucc.indices();
        let columns = indices.iter().map(|&i| col_names[i].clone()).collect();
        Self { indices, columns }
    }
}

#[pymethods]
impl PyUcc {
    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        d.set_item("indices", &self.indices)?;
        d.set_item("columns", &self.columns)?;
        Ok(d)
    }

    fn __str__(&self) -> String {
        format!("[{}]", self.columns.join(", "))
    }

    fn __repr__(&self) -> String {
        format!(
            "Ucc(indices={:?}, columns={:?})",
            self.indices, self.columns
        )
    }
}

/// Unary Inclusion Dependency (`lhs ⊆ rhs`).
#[pyclass(name = "Ind", frozen)]
#[derive(Clone, Debug)]
pub struct PyInd {
    #[pyo3(get)]
    pub lhs_table: usize,
    #[pyo3(get)]
    pub lhs_column: usize,
    #[pyo3(get)]
    pub rhs_table: usize,
    #[pyo3(get)]
    pub rhs_column: usize,
    #[pyo3(get)]
    pub lhs_name: String,
    #[pyo3(get)]
    pub rhs_name: String,
    #[pyo3(get)]
    pub error: f64,
}

impl PyInd {
    pub fn from_ind(ind: &Ind, table_names: &[String], col_names: &[Vec<String>]) -> Self {
        let lhs_name = format!(
            "{}.{}",
            table_names[ind.lhs.table_id], col_names[ind.lhs.table_id][ind.lhs.column_id]
        );
        let rhs_name = format!(
            "{}.{}",
            table_names[ind.rhs.table_id], col_names[ind.rhs.table_id][ind.rhs.column_id]
        );
        Self {
            lhs_table: ind.lhs.table_id,
            lhs_column: ind.lhs.column_id,
            rhs_table: ind.rhs.table_id,
            rhs_column: ind.rhs.column_id,
            lhs_name,
            rhs_name,
            error: ind.error,
        }
    }
}

#[pymethods]
impl PyInd {
    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        d.set_item("lhs_table", self.lhs_table)?;
        d.set_item("lhs_column", self.lhs_column)?;
        d.set_item("rhs_table", self.rhs_table)?;
        d.set_item("rhs_column", self.rhs_column)?;
        d.set_item("lhs_name", &self.lhs_name)?;
        d.set_item("rhs_name", &self.rhs_name)?;
        d.set_item("error", self.error)?;
        Ok(d)
    }

    fn __str__(&self) -> String {
        if self.error == 0.0 {
            format!("{} <= {}", self.lhs_name, self.rhs_name)
        } else {
            format!(
                "{} <= {} (err={:.6})",
                self.lhs_name, self.rhs_name, self.error
            )
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "Ind(lhs=({}, {}), rhs=({}, {}), error={})",
            self.lhs_table, self.lhs_column, self.rhs_table, self.rhs_column, self.error
        )
    }
}

/// Frequent itemset discovered by Apriori.
#[pyclass(name = "FrequentItemset", frozen)]
#[derive(Clone, Debug)]
pub struct PyFrequentItemset {
    #[pyo3(get)]
    pub items: Vec<String>,
    #[pyo3(get)]
    pub support: f64,
}

#[pymethods]
impl PyFrequentItemset {
    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        d.set_item("items", &self.items)?;
        d.set_item("support", self.support)?;
        Ok(d)
    }

    fn __str__(&self) -> String {
        format!("{{{}}} (sup={:.4})", self.items.join(", "), self.support)
    }

    fn __repr__(&self) -> String {
        format!(
            "FrequentItemset(items={:?}, support={})",
            self.items, self.support
        )
    }
}

/// Association rule (`lhs => rhs`) discovered by Apriori.
#[pyclass(name = "AssociationRule", frozen)]
#[derive(Clone, Debug)]
pub struct PyAssociationRule {
    #[pyo3(get)]
    pub lhs: Vec<String>,
    #[pyo3(get)]
    pub rhs: Vec<String>,
    #[pyo3(get)]
    pub support: f64,
    #[pyo3(get)]
    pub confidence: f64,
}

#[pymethods]
impl PyAssociationRule {
    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        d.set_item("lhs", &self.lhs)?;
        d.set_item("rhs", &self.rhs)?;
        d.set_item("support", self.support)?;
        d.set_item("confidence", self.confidence)?;
        Ok(d)
    }

    fn __str__(&self) -> String {
        format!(
            "{{{}}} => {{{}}} (sup={:.4}, conf={:.4})",
            self.lhs.join(", "),
            self.rhs.join(", "),
            self.support,
            self.confidence
        )
    }

    fn __repr__(&self) -> String {
        format!(
            "AssociationRule(lhs={:?}, rhs={:?}, support={}, confidence={})",
            self.lhs, self.rhs, self.support, self.confidence
        )
    }
}

/// Combined output of [`discover_ar`].
#[pyclass(name = "AprioriResult", frozen)]
#[derive(Clone, Debug)]
pub struct PyAprioriResult {
    #[pyo3(get)]
    pub frequent_itemsets: Vec<PyFrequentItemset>,
    #[pyo3(get)]
    pub rules: Vec<PyAssociationRule>,
}

#[pymethods]
impl PyAprioriResult {
    fn __repr__(&self) -> String {
        format!(
            "AprioriResult(frequent_itemsets={}, rules={})",
            self.frequent_itemsets.len(),
            self.rules.len()
        )
    }
}

/// Multi-attribute (n-ary) Inclusion Dependency (`lhs ⊆ rhs`) discovered by MIND.
#[pyclass(name = "NaryInd", frozen)]
#[derive(Clone, Debug)]
pub struct PyNaryInd {
    #[pyo3(get)]
    pub lhs_tables: Vec<usize>,
    #[pyo3(get)]
    pub lhs_columns: Vec<usize>,
    #[pyo3(get)]
    pub rhs_tables: Vec<usize>,
    #[pyo3(get)]
    pub rhs_columns: Vec<usize>,
    #[pyo3(get)]
    pub lhs_names: Vec<String>,
    #[pyo3(get)]
    pub rhs_names: Vec<String>,
    #[pyo3(get)]
    pub text: String,
}

impl PyNaryInd {
    pub fn from_nary(ind: &NaryInd, table_names: &[String], col_names: &[Vec<String>]) -> Self {
        let lhs_tables = ind.lhs.iter().map(|c| c.table_id).collect();
        let lhs_columns = ind.lhs.iter().map(|c| c.column_id).collect();
        let rhs_tables = ind.rhs.iter().map(|c| c.table_id).collect();
        let rhs_columns = ind.rhs.iter().map(|c| c.column_id).collect();
        let lhs_names = ind
            .lhs
            .iter()
            .map(|c| {
                format!(
                    "{}.{}",
                    table_names[c.table_id], col_names[c.table_id][c.column_id]
                )
            })
            .collect();
        let rhs_names = ind
            .rhs
            .iter()
            .map(|c| {
                format!(
                    "{}.{}",
                    table_names[c.table_id], col_names[c.table_id][c.column_id]
                )
            })
            .collect();
        Self {
            lhs_tables,
            lhs_columns,
            rhs_tables,
            rhs_columns,
            lhs_names,
            rhs_names,
            text: ind.to_string(),
        }
    }
}

#[pymethods]
impl PyNaryInd {
    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        d.set_item("lhs_tables", &self.lhs_tables)?;
        d.set_item("lhs_columns", &self.lhs_columns)?;
        d.set_item("rhs_tables", &self.rhs_tables)?;
        d.set_item("rhs_columns", &self.rhs_columns)?;
        d.set_item("lhs_names", &self.lhs_names)?;
        d.set_item("rhs_names", &self.rhs_names)?;
        d.set_item("text", &self.text)?;
        Ok(d)
    }

    fn __str__(&self) -> String {
        self.text.clone()
    }

    fn __repr__(&self) -> String {
        format!("NaryInd({:?})", self.text)
    }
}

/// Conditional Functional Dependency (CFD) discovered by CFDMiner.
#[pyclass(name = "Cfd", frozen)]
#[derive(Clone, Debug)]
pub struct PyCfd {
    #[pyo3(get)]
    pub lhs_columns: Vec<usize>,
    #[pyo3(get)]
    pub lhs_patterns: Vec<Option<String>>,
    #[pyo3(get)]
    pub rhs_column: usize,
    #[pyo3(get)]
    pub rhs_pattern: Option<String>,
    #[pyo3(get)]
    pub support: usize,
    #[pyo3(get)]
    pub confidence: f64,
    #[pyo3(get)]
    pub text: String,
}

impl PyCfd {
    pub fn from_cfd(cfd: &Cfd) -> Self {
        Self {
            lhs_columns: cfd.lhs_columns.clone(),
            lhs_patterns: cfd.lhs_patterns.clone(),
            rhs_column: cfd.rhs_column,
            rhs_pattern: cfd.rhs_pattern.clone(),
            support: cfd.support,
            confidence: cfd.confidence,
            text: cfd.to_string(),
        }
    }
}

#[pymethods]
impl PyCfd {
    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        d.set_item("lhs_columns", &self.lhs_columns)?;
        d.set_item("lhs_patterns", &self.lhs_patterns)?;
        d.set_item("rhs_column", self.rhs_column)?;
        d.set_item("rhs_pattern", &self.rhs_pattern)?;
        d.set_item("support", self.support)?;
        d.set_item("confidence", self.confidence)?;
        d.set_item("text", &self.text)?;
        Ok(d)
    }

    fn __str__(&self) -> String {
        self.text.clone()
    }

    fn __repr__(&self) -> String {
        format!("Cfd({:?}, support={})", self.text, self.support)
    }
}

/// Order Dependency (`[lhs...] ~> [rhs...]`) discovered by ORDER.
#[pyclass(name = "OrderDependency", frozen)]
#[derive(Clone, Debug)]
pub struct PyOrderDependency {
    #[pyo3(get)]
    pub lhs: Vec<usize>,
    #[pyo3(get)]
    pub rhs: Vec<usize>,
    #[pyo3(get)]
    pub lhs_names: Vec<String>,
    #[pyo3(get)]
    pub rhs_names: Vec<String>,
    #[pyo3(get)]
    pub text: String,
}

impl PyOrderDependency {
    pub fn from_od(od: &OrderDependency, col_names: &[String]) -> Self {
        let lhs_names = od.lhs.iter().map(|&i| col_names[i].clone()).collect();
        let rhs_names = od.rhs.iter().map(|&i| col_names[i].clone()).collect();
        Self {
            lhs: od.lhs.clone(),
            rhs: od.rhs.clone(),
            lhs_names,
            rhs_names,
            text: od.to_string(),
        }
    }
}

#[pymethods]
impl PyOrderDependency {
    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        d.set_item("lhs", &self.lhs)?;
        d.set_item("rhs", &self.rhs)?;
        d.set_item("lhs_names", &self.lhs_names)?;
        d.set_item("rhs_names", &self.rhs_names)?;
        d.set_item("text", &self.text)?;
        Ok(d)
    }

    fn __str__(&self) -> String {
        self.text.clone()
    }

    fn __repr__(&self) -> String {
        format!("OrderDependency(lhs={:?}, rhs={:?})", self.lhs, self.rhs)
    }
}
