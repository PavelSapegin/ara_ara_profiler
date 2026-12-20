"""100% Safe Rust data profiling library (FD, AFD, UCC, IND, AR) for Python."""

from __future__ import annotations

import os
from pathlib import Path
from typing import Any, List, Optional, Sequence, Tuple, Union

from ._ara_ara_profiler import (
    AprioriResult,
    AssociationRule,
    Cfd,
    Fd,
    FrequentItemset,
    Ind,
    NaryInd,
    OrderDependency,
    Ucc,
    discover_ar_file as _discover_ar_file,
    discover_ar_rows as _discover_ar_rows,
    discover_cfds_file as _discover_cfds_file,
    discover_cfds_rows as _discover_cfds_rows,
    discover_fds_file as _discover_fds_file,
    discover_fds_rows as _discover_fds_rows,
    discover_inds_files as _discover_inds_files,
    discover_inds_rows as _discover_inds_rows,
    discover_nary_inds_files as _discover_nary_inds_files,
    discover_nary_inds_rows as _discover_nary_inds_rows,
    discover_ods_file as _discover_ods_file,
    discover_ods_rows as _discover_ods_rows,
    discover_uccs_file as _discover_uccs_file,
    discover_uccs_rows as _discover_uccs_rows,
    fletcher16,
)

TableInput = Union[str, os.PathLike, Any]


def _cell_to_str(value: Any) -> str:
    if value is None or (value != value):
        return ""
    return str(value)


def _normalize_single_table(
    table: TableInput,
) -> Tuple[Optional[str], Optional[Tuple[str, List[str], List[List[str]]]]]:
    """Accepts a CSV path, a pandas DataFrame, a polars DataFrame/LazyFrame, or a dict."""
    if isinstance(table, (str, os.PathLike)):
        return os.fspath(table), None
    # Duck-type polars.LazyFrame without requiring polars as a hard dependency.
    mod_name = type(table).__module__
    if mod_name.startswith("polars") and hasattr(table, "collect") and not hasattr(table, "rows"):
        table = table.collect()
    # Duck-type pandas.DataFrame without requiring pandas as a hard dependency.
    if hasattr(table, "columns") and hasattr(table, "itertuples"):
        headers = [str(c) for c in table.columns]
        rows = [
            [_cell_to_str(v) for v in row]
            for row in table.itertuples(index=False, name=None)
        ]
        return None, ("dataframe", headers, rows)
    # Duck-type polars.DataFrame without requiring polars as a hard dependency.
    if hasattr(table, "columns") and hasattr(table, "rows") and callable(table.rows):
        headers = [str(c) for c in table.columns]
        rows = [[_cell_to_str(v) for v in row] for row in table.rows()]
        return None, ("polars", headers, rows)
    if isinstance(table, dict):
        headers = [str(k) for k in table.keys()]
        cols = [list(v) for v in table.values()]
        n_rows = len(cols[0]) if cols else 0
        if any(len(c) != n_rows for c in cols):
            raise ValueError("all columns in dict table must have equal length")
        rows = [
            [_cell_to_str(cols[c][r]) for c in range(len(cols))]
            for r in range(n_rows)
        ]
        return None, ("dict", headers, rows)
    raise TypeError(
        f"unsupported table type {type(table).__name__!r}; "
        "expected path (str/Path), pandas DataFrame, polars DataFrame/LazyFrame, or dict[str, list]"
    )


def discover_fds(
    table: TableInput,
    *,
    algo: str = "tane",
    error: float = 0.0,
    measure: str = "g1",
    max_lhs: Optional[int] = None,
    sep: str = ",",
    has_header: bool = True,
) -> List[Fd]:
    """Discover functional dependencies (`tane`, `fd_mine`, or `fdep`)."""
    path, mem = _normalize_single_table(table)
    if path is not None:
        return _discover_fds_file(path, algo, error, measure, max_lhs, sep, has_header)
    name, headers, rows = mem  # type: ignore[misc]
    return _discover_fds_rows(headers, rows, algo, error, measure, max_lhs, name)


def discover_uccs(
    table: TableInput,
    *,
    sep: str = ",",
    has_header: bool = True,
) -> List[Ucc]:
    """Discover minimal Unique Column Combinations using HyUCC."""
    path, mem = _normalize_single_table(table)
    if path is not None:
        return _discover_uccs_file(path, sep, has_header)
    name, headers, rows = mem  # type: ignore[misc]
    return _discover_uccs_rows(headers, rows, name)


def discover_inds(
    tables: Sequence[TableInput],
    *,
    equal_nulls: bool = True,
    error: float = 0.0,
    sep: str = ",",
    has_header: bool = True,
) -> List[Ind]:
    """Discover exact or approximate unary INDs across one or more tables."""
    if not tables:
        raise ValueError("tables must not be empty")
    normalized = [_normalize_single_table(t) for t in tables]
    if all(p is not None for p, _ in normalized):
        paths = [p for p, _ in normalized if p is not None]
        return _discover_inds_files(paths, equal_nulls, error, sep, has_header)
    mem_tables: List[Tuple[str, List[str], List[List[str]]]] = []
    for idx, (p, mem) in enumerate(normalized):
        if mem is not None:
            name, headers, rows = mem
            mem_tables.append((f"{name}_{idx}", headers, rows))
        else:
            raise TypeError(
                "cannot mix CSV paths and in-memory tables in a single discover_inds call"
            )
    return _discover_inds_rows(mem_tables, equal_nulls, error)


def discover_ar(
    table: Union[str, os.PathLike, Sequence[Sequence[str]]],
    *,
    min_support: float = 0.1,
    min_confidence: float = 0.5,
    format: str = "tabular",
    first_column_tid: bool = False,
    tid_col: int = 0,
    item_col: int = 1,
    sep: str = ",",
    has_header: bool = False,
) -> AprioriResult:
    """Discover frequent itemsets and association rules using Apriori."""
    if isinstance(table, (str, os.PathLike)):
        return _discover_ar_file(
            os.fspath(table),
            min_support,
            min_confidence,
            format,
            first_column_tid,
            tid_col,
            item_col,
            sep,
            has_header,
        )
    rows = [["" if v is None else str(v) for v in row] for row in table]
    return _discover_ar_rows(
        rows, min_support, min_confidence, format, first_column_tid, tid_col, item_col
    )


class _BaseFdAlgo:
    _algo: str = "tane"

    def __init__(self) -> None:
        self._table: Optional[TableInput] = None
        self._sep: str = ","
        self._has_header: bool = True
        self._fds: List[Fd] = []

    def load_data(
        self, table: TableInput, *, sep: str = ",", has_header: bool = True
    ) -> None:
        self._table = table
        self._sep = sep
        self._has_header = has_header

    def get_fds(self) -> List[Fd]:
        return list(self._fds)

    def get_afds(self) -> List[Fd]:
        return list(self._fds)


class Tane(_BaseFdAlgo):
    """Desbordante-style wrapper for TANE (exact & approximate FD discovery)."""

    _algo = "tane"

    def execute(
        self,
        *,
        error: float = 0.0,
        measure: str = "g1",
        max_lhs: Optional[int] = None,
    ) -> List[Fd]:
        if self._table is None:
            raise RuntimeError("call load_data() before execute()")
        self._fds = discover_fds(
            self._table,
            algo="tane",
            error=error,
            measure=measure,
            max_lhs=max_lhs,
            sep=self._sep,
            has_header=self._has_header,
        )
        return list(self._fds)


class FdMine(_BaseFdAlgo):
    """Desbordante-style wrapper for FD-Mine."""

    _algo = "fd_mine"

    def execute(self) -> List[Fd]:
        if self._table is None:
            raise RuntimeError("call load_data() before execute()")
        self._fds = discover_fds(
            self._table,
            algo="fd_mine",
            sep=self._sep,
            has_header=self._has_header,
        )
        return list(self._fds)


class FDep(_BaseFdAlgo):
    """Desbordante-style wrapper for FDEP."""

    _algo = "fdep"

    def execute(self, *, max_lhs: Optional[int] = None) -> List[Fd]:
        if self._table is None:
            raise RuntimeError("call load_data() before execute()")
        self._fds = discover_fds(
            self._table,
            algo="fdep",
            max_lhs=max_lhs,
            sep=self._sep,
            has_header=self._has_header,
        )
        return list(self._fds)


class HyUCC:
    """Desbordante-style wrapper for HyUCC."""

    def __init__(self) -> None:
        self._table: Optional[TableInput] = None
        self._sep: str = ","
        self._has_header: bool = True
        self._uccs: List[Ucc] = []

    def load_data(
        self, table: TableInput, *, sep: str = ",", has_header: bool = True
    ) -> None:
        self._table = table
        self._sep = sep
        self._has_header = has_header

    def execute(self) -> List[Ucc]:
        if self._table is None:
            raise RuntimeError("call load_data() before execute()")
        self._uccs = discover_uccs(
            self._table, sep=self._sep, has_header=self._has_header
        )
        return list(self._uccs)

    def get_uccs(self) -> List[Ucc]:
        return list(self._uccs)


class Spider:
    """Desbordante-style wrapper for Spider (single/multi-table unary IND)."""

    def __init__(self) -> None:
        self._tables: Optional[Sequence[TableInput]] = None
        self._sep: str = ","
        self._has_header: bool = True
        self._equal_nulls: bool = True
        self._inds: List[Ind] = []

    def load_data(
        self,
        tables: Sequence[TableInput],
        *,
        equal_nulls: bool = True,
        sep: str = ",",
        has_header: bool = True,
    ) -> None:
        self._tables = tables
        self._equal_nulls = equal_nulls
        self._sep = sep
        self._has_header = has_header

    def execute(self, *, error: float = 0.0) -> List[Ind]:
        if self._tables is None:
            raise RuntimeError("call load_data() before execute()")
        self._inds = discover_inds(
            self._tables,
            equal_nulls=self._equal_nulls,
            error=error,
            sep=self._sep,
            has_header=self._has_header,
        )
        return list(self._inds)

    def get_inds(self) -> List[Ind]:
        return list(self._inds)


class Apriori:
    """Desbordante-style wrapper for Apriori (Association Rules)."""

    def __init__(self) -> None:
        self._table: Optional[Union[str, os.PathLike, Sequence[Sequence[str]]]] = None
        self._format: str = "tabular"
        self._first_column_tid: bool = False
        self._tid_col: int = 0
        self._item_col: int = 1
        self._sep: str = ","
        self._has_header: bool = False
        self._result: Optional[AprioriResult] = None

    def load_data(
        self,
        table: Union[str, os.PathLike, Sequence[Sequence[str]]],
        *,
        format: str = "tabular",
        first_column_tid: bool = False,
        tid_col: int = 0,
        item_col: int = 1,
        sep: str = ",",
        has_header: bool = False,
    ) -> None:
        self._table = table
        self._format = format
        self._first_column_tid = first_column_tid
        self._tid_col = tid_col
        self._item_col = item_col
        self._sep = sep
        self._has_header = has_header

    def execute(
        self, *, min_support: float = 0.1, min_confidence: float = 0.5
    ) -> AprioriResult:
        if self._table is None:
            raise RuntimeError("call load_data() before execute()")
        self._result = discover_ar(
            self._table,
            min_support=min_support,
            min_confidence=min_confidence,
            format=self._format,
            first_column_tid=self._first_column_tid,
            tid_col=self._tid_col,
            item_col=self._item_col,
            sep=self._sep,
            has_header=self._has_header,
        )
        return self._result

    def get_frequent_itemsets(self) -> List[FrequentItemset]:
        return list(self._result.frequent_itemsets) if self._result else []

    def get_ar(self) -> List[AssociationRule]:
        return list(self._result.rules) if self._result else []


def discover_nary_inds(
    tables: Sequence[TableInput],
    *,
    equal_nulls: bool = True,
    max_arity: Optional[int] = None,
    sep: str = ",",
    has_header: bool = True,
) -> List[NaryInd]:
    """Discover exact n-ary inclusion dependencies using MIND."""
    if not tables:
        raise ValueError("tables must not be empty")
    normalized = [_normalize_single_table(t) for t in tables]
    if all(p is not None for p, _ in normalized):
        paths = [p for p, _ in normalized if p is not None]
        return _discover_nary_inds_files(paths, equal_nulls, max_arity, sep, has_header)
    mem_tables: List[Tuple[str, List[str], List[List[str]]]] = []
    for idx, (_, mem) in enumerate(normalized):
        if mem is not None:
            name, headers, rows = mem
            mem_tables.append((f"{name}_{idx}", headers, rows))
        else:
            raise TypeError(
                "cannot mix CSV paths and in-memory tables in a single discover_nary_inds call"
            )
    return _discover_nary_inds_rows(mem_tables, equal_nulls, max_arity)


def discover_cfds(
    table: TableInput,
    *,
    min_support: int = 1,
    max_lhs: Optional[int] = None,
    sep: str = ",",
    has_header: bool = True,
) -> List[Cfd]:
    """Discover exact constant Conditional Functional Dependencies using CFDMiner."""
    path, mem = _normalize_single_table(table)
    if path is not None:
        return _discover_cfds_file(path, min_support, max_lhs, sep, has_header)
    name, headers, rows = mem  # type: ignore[misc]
    return _discover_cfds_rows(headers, rows, min_support, max_lhs, name)


def discover_ods(
    table: TableInput,
    *,
    max_lhs: Optional[int] = None,
    max_level: Optional[int] = None,
    sep: str = ",",
    has_header: bool = True,
) -> List[OrderDependency]:
    """Discover minimal Order Dependencies using ORDER."""
    path, mem = _normalize_single_table(table)
    if path is not None:
        return _discover_ods_file(path, max_lhs, max_level, sep, has_header)
    name, headers, rows = mem  # type: ignore[misc]
    return _discover_ods_rows(headers, rows, max_lhs, max_level, name)


class DepMiner(_BaseFdAlgo):
    """Desbordante-style wrapper for Dep-Miner."""

    _algo = "depminer"

    def execute(self) -> List[Fd]:
        if self._table is None:
            raise RuntimeError("call load_data() before execute()")
        self._fds = discover_fds(
            self._table, algo="depminer", sep=self._sep, has_header=self._has_header
        )
        return list(self._fds)


class FastFDs(_BaseFdAlgo):
    """Desbordante-style wrapper for FastFDs."""

    _algo = "fastfds"

    def execute(self) -> List[Fd]:
        if self._table is None:
            raise RuntimeError("call load_data() before execute()")
        self._fds = discover_fds(
            self._table, algo="fastfds", sep=self._sep, has_header=self._has_header
        )
        return list(self._fds)


class FUN(_BaseFdAlgo):
    """Desbordante-style wrapper for FUN."""

    _algo = "fun"

    def execute(self, *, max_lhs: Optional[int] = None) -> List[Fd]:
        if self._table is None:
            raise RuntimeError("call load_data() before execute()")
        self._fds = discover_fds(
            self._table,
            algo="fun",
            max_lhs=max_lhs,
            sep=self._sep,
            has_header=self._has_header,
        )
        return list(self._fds)


class HyFD(_BaseFdAlgo):
    """Desbordante-style wrapper for HyFD."""

    _algo = "hyfd"

    def execute(self, *, max_lhs: Optional[int] = None) -> List[Fd]:
        if self._table is None:
            raise RuntimeError("call load_data() before execute()")
        self._fds = discover_fds(
            self._table,
            algo="hyfd",
            max_lhs=max_lhs,
            sep=self._sep,
            has_header=self._has_header,
        )
        return list(self._fds)


class Mind:
    """Desbordante-style wrapper for MIND (exact n-ary IND discovery)."""

    def __init__(self) -> None:
        self._tables: Optional[Sequence[TableInput]] = None
        self._equal_nulls: bool = True
        self._sep: str = ","
        self._has_header: bool = True
        self._inds: List[NaryInd] = []

    def load_data(
        self,
        tables: Sequence[TableInput],
        *,
        equal_nulls: bool = True,
        sep: str = ",",
        has_header: bool = True,
    ) -> None:
        self._tables = tables
        self._equal_nulls = equal_nulls
        self._sep = sep
        self._has_header = has_header

    def execute(self, *, max_arity: Optional[int] = None) -> List[NaryInd]:
        if self._tables is None:
            raise RuntimeError("call load_data() before execute()")
        self._inds = discover_nary_inds(
            self._tables,
            equal_nulls=self._equal_nulls,
            max_arity=max_arity,
            sep=self._sep,
            has_header=self._has_header,
        )
        return list(self._inds)

    def get_inds(self) -> List[NaryInd]:
        return list(self._inds)


class CFDMiner:
    """Desbordante-style wrapper for CFDMiner."""

    def __init__(self) -> None:
        self._table: Optional[TableInput] = None
        self._sep: str = ","
        self._has_header: bool = True
        self._cfds: List[Cfd] = []

    def load_data(
        self, table: TableInput, *, sep: str = ",", has_header: bool = True
    ) -> None:
        self._table = table
        self._sep = sep
        self._has_header = has_header

    def execute(
        self, *, min_support: int = 1, max_lhs: Optional[int] = None
    ) -> List[Cfd]:
        if self._table is None:
            raise RuntimeError("call load_data() before execute()")
        self._cfds = discover_cfds(
            self._table,
            min_support=min_support,
            max_lhs=max_lhs,
            sep=self._sep,
            has_header=self._has_header,
        )
        return list(self._cfds)

    def get_cfds(self) -> List[Cfd]:
        return list(self._cfds)


class Order:
    """Desbordante-style wrapper for ORDER."""

    def __init__(self) -> None:
        self._table: Optional[TableInput] = None
        self._sep: str = ","
        self._has_header: bool = True
        self._ods: List[OrderDependency] = []

    def load_data(
        self, table: TableInput, *, sep: str = ",", has_header: bool = True
    ) -> None:
        self._table = table
        self._sep = sep
        self._has_header = has_header

    def execute(
        self, *, max_lhs: Optional[int] = None, max_level: Optional[int] = None
    ) -> List[OrderDependency]:
        if self._table is None:
            raise RuntimeError("call load_data() before execute()")
        self._ods = discover_ods(
            self._table,
            max_lhs=max_lhs,
            max_level=max_level,
            sep=self._sep,
            has_header=self._has_header,
        )
        return list(self._ods)

    def get_ods(self) -> List[OrderDependency]:
        return list(self._ods)


class _FdNamespace:
    Tane = Tane
    FdMine = FdMine
    FDep = FDep
    DepMiner = DepMiner
    FastFDs = FastFDs
    FUN = FUN
    HyFD = HyFD


class _UccNamespace:
    HyUCC = HyUCC


class _IndNamespace:
    Spider = Spider
    Mind = Mind


class _ArNamespace:
    Apriori = Apriori


class _CfdNamespace:
    CFDMiner = CFDMiner


class _OdNamespace:
    Order = Order


fd = _FdNamespace()
ucc = _UccNamespace()
ind = _IndNamespace()
ar = _ArNamespace()
cfd = _CfdNamespace()
od = _OdNamespace()

__all__ = [
    "Apriori",
    "AprioriResult",
    "AssociationRule",
    "CFDMiner",
    "Cfd",
    "DepMiner",
    "FDep",
    "FUN",
    "FastFDs",
    "Fd",
    "FdMine",
    "FrequentItemset",
    "HyFD",
    "HyUCC",
    "Ind",
    "Mind",
    "NaryInd",
    "Order",
    "OrderDependency",
    "Spider",
    "Tane",
    "Ucc",
    "ar",
    "cfd",
    "discover_ar",
    "discover_cfds",
    "discover_fds",
    "discover_inds",
    "discover_nary_inds",
    "discover_ods",
    "discover_uccs",
    "fd",
    "fletcher16",
    "ind",
    "od",
    "ucc",
]
