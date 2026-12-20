//! 100% Safe Rust modular data profiling core inspired by **Desbordante**.
//!
//! Organized identically to `desbordante-core` (`io`, `model`, `algorithms::{fd, ucc, ind}`)
//! with owned, `Send + Sync` result types and a single [`DesbordanteError`] enum so
//! Python bindings (`PyO3`) can wrap every engine with minimal boilerplate.
//!
//! # Example
//! ```
//! use ara_ara_profiler_core::prelude::*;
//!
//! let csv = "id,dept,city\n1,eng,berlin\n2,eng,berlin\n3,ops,munich\n";
//! let rel = Relation::from_csv_str("emp", csv, &CsvConfig::default()).unwrap();
//! let fds = TaneEngine::discover(&rel, &TaneConfig::exact()).unwrap();
//! let uccs = HyUccEngine::discover(&rel).unwrap();
//! let doms = ColumnDomains::from_csv_strs(&[("emp", csv)], &CsvConfig::default()).unwrap();
//! let inds = SpiderEngine::discover(&doms, &IndConfig::default()).unwrap();
//!
//! assert!(fds.iter().any(|f| f.lhs.indices() == vec![1] && f.rhs == 2));
//! assert_eq!(uccs.len(), 1);
//! assert_eq!(uccs[0].indices(), vec![0]);
//! assert!(inds.is_empty());
//! ```

#![forbid(unsafe_code)]

pub mod algorithms;
pub mod error;
pub mod io;
pub mod model;

pub use error::{DesbordanteError, Result};

/// Clean prelude designed for ergonomic Rust and future `PyO3` wrappers.
pub mod prelude {
    pub use crate::algorithms::ar::{
        apriori::AprioriOutput, AprioriConfig, AprioriEngine, AssociationRule, FrequentItemset,
    };
    pub use crate::algorithms::cfd::{Cfd, CfdMinerConfig, CfdMinerEngine};
    pub use crate::algorithms::fd::{
        fletcher16_json, Afd, AfdErrorMeasure, DepMinerEngine, FastFdsEngine, Fd, FdMineEngine,
        FdepEngine, FunConfig, FunEngine, HyFdConfig, HyFdEngine, TaneConfig, TaneEngine,
    };
    pub use crate::algorithms::ind::{
        ColumnRef, Ind, IndConfig, MindConfig, MindEngine, NaryInd, SpiderEngine,
    };
    pub use crate::algorithms::od::{OrderConfig, OrderDependency, OrderEngine};
    pub use crate::algorithms::ucc::{ucc_signature, HyUccEngine, Ucc};
    pub use crate::error::{DesbordanteError, Result};
    pub use crate::io::csv::{read_csv_file, read_csv_str, CsvConfig, CsvData};
    pub use crate::model::{
        ColSet, ColumnDomain, ColumnDomains, PositionListIndex, Relation, TransactionFormat,
        TransactionalData,
    };
}
