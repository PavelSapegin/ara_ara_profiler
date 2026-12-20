import os
from typing import Any, Dict, List, Optional, Sequence, Tuple, Union

TableInput = Union[str, os.PathLike[str], Any]

class Fd:
    lhs: List[int]
    rhs: int
    lhs_names: List[str]
    rhs_name: str
    error: float
    def to_dict(self) -> Dict[str, Any]: ...

class Ucc:
    indices: List[int]
    columns: List[str]
    def to_dict(self) -> Dict[str, Any]: ...

class Ind:
    lhs_table: int
    lhs_column: int
    rhs_table: int
    rhs_column: int
    lhs_name: str
    rhs_name: str
    error: float
    def to_dict(self) -> Dict[str, Any]: ...

class FrequentItemset:
    items: List[str]
    support: float
    def to_dict(self) -> Dict[str, Any]: ...

class AssociationRule:
    lhs: List[str]
    rhs: List[str]
    support: float
    confidence: float
    def to_dict(self) -> Dict[str, Any]: ...

class AprioriResult:
    frequent_itemsets: List[FrequentItemset]
    rules: List[AssociationRule]

def discover_fds(
    table: TableInput,
    *,
    algo: str = "tane",
    error: float = 0.0,
    measure: str = "g1",
    max_lhs: Optional[int] = None,
    sep: str = ",",
    has_header: bool = True,
) -> List[Fd]: ...

def discover_uccs(
    table: TableInput,
    *,
    sep: str = ",",
    has_header: bool = True,
) -> List[Ucc]: ...

def discover_inds(
    tables: Sequence[TableInput],
    *,
    equal_nulls: bool = True,
    error: float = 0.0,
    sep: str = ",",
    has_header: bool = True,
) -> List[Ind]: ...

def discover_ar(
    table: Union[str, os.PathLike[str], Sequence[Sequence[str]]],
    *,
    min_support: float = 0.1,
    min_confidence: float = 0.5,
    format: str = "tabular",
    first_column_tid: bool = False,
    tid_col: int = 0,
    item_col: int = 1,
    sep: str = ",",
    has_header: bool = False,
) -> AprioriResult: ...

def fletcher16(n_cols: int, fds: List[Tuple[List[int], int]]) -> int: ...

class Tane:
    def load_data(self, table: TableInput, *, sep: str = ",", has_header: bool = True) -> None: ...
    def execute(self, *, error: float = 0.0, measure: str = "g1", max_lhs: Optional[int] = None) -> List[Fd]: ...
    def get_fds(self) -> List[Fd]: ...
    def get_afds(self) -> List[Fd]: ...

class FdMine:
    def load_data(self, table: TableInput, *, sep: str = ",", has_header: bool = True) -> None: ...
    def execute(self) -> List[Fd]: ...
    def get_fds(self) -> List[Fd]: ...

class FDep:
    def load_data(self, table: TableInput, *, sep: str = ",", has_header: bool = True) -> None: ...
    def execute(self, *, max_lhs: Optional[int] = None) -> List[Fd]: ...
    def get_fds(self) -> List[Fd]: ...

class HyUCC:
    def load_data(self, table: TableInput, *, sep: str = ",", has_header: bool = True) -> None: ...
    def execute(self) -> List[Ucc]: ...
    def get_uccs(self) -> List[Ucc]: ...

class Spider:
    def load_data(self, tables: Sequence[TableInput], *, equal_nulls: bool = True, sep: str = ",", has_header: bool = True) -> None: ...
    def execute(self, *, error: float = 0.0) -> List[Ind]: ...
    def get_inds(self) -> List[Ind]: ...

class Apriori:
    def load_data(self, table: Union[str, os.PathLike[str], Sequence[Sequence[str]]], *, format: str = "tabular", first_column_tid: bool = False, tid_col: int = 0, item_col: int = 1, sep: str = ",", has_header: bool = False) -> None: ...
    def execute(self, *, min_support: float = 0.1, min_confidence: float = 0.5) -> AprioriResult: ...
    def get_frequent_itemsets(self) -> List[FrequentItemset]: ...
    def get_ar(self) -> List[AssociationRule]: ...

class fd:
    Tane = Tane
    FdMine = FdMine
    FDep = FDep

class ucc:
    HyUCC = HyUCC

class ind:
    Spider = Spider

class ar:
    Apriori = Apriori

class NaryInd:
    lhs_tables: List[int]
    lhs_columns: List[int]
    rhs_tables: List[int]
    rhs_columns: List[int]
    lhs_names: List[str]
    rhs_names: List[str]
    text: str
    def to_dict(self) -> Dict[str, Any]: ...

class Cfd:
    lhs_columns: List[int]
    lhs_patterns: List[Optional[str]]
    rhs_column: int
    rhs_pattern: Optional[str]
    support: int
    confidence: float
    text: str
    def to_dict(self) -> Dict[str, Any]: ...

class OrderDependency:
    lhs: List[int]
    rhs: List[int]
    lhs_names: List[str]
    rhs_names: List[str]
    text: str
    def to_dict(self) -> Dict[str, Any]: ...

def discover_nary_inds(
    tables: Sequence[TableInput],
    *,
    equal_nulls: bool = True,
    max_arity: Optional[int] = None,
    sep: str = ",",
    has_header: bool = True,
) -> List[NaryInd]: ...

def discover_cfds(
    table: TableInput,
    *,
    min_support: int = 1,
    max_lhs: Optional[int] = None,
    sep: str = ",",
    has_header: bool = True,
) -> List[Cfd]: ...

def discover_ods(
    table: TableInput,
    *,
    max_lhs: Optional[int] = None,
    max_level: Optional[int] = None,
    sep: str = ",",
    has_header: bool = True,
) -> List[OrderDependency]: ...

class DepMiner:
    def load_data(self, table: TableInput, *, sep: str = ",", has_header: bool = True) -> None: ...
    def execute(self) -> List[Fd]: ...
    def get_fds(self) -> List[Fd]: ...

class FastFDs:
    def load_data(self, table: TableInput, *, sep: str = ",", has_header: bool = True) -> None: ...
    def execute(self) -> List[Fd]: ...
    def get_fds(self) -> List[Fd]: ...

class FUN:
    def load_data(self, table: TableInput, *, sep: str = ",", has_header: bool = True) -> None: ...
    def execute(self, *, max_lhs: Optional[int] = None) -> List[Fd]: ...
    def get_fds(self) -> List[Fd]: ...

class HyFD:
    def load_data(self, table: TableInput, *, sep: str = ",", has_header: bool = True) -> None: ...
    def execute(self, *, max_lhs: Optional[int] = None) -> List[Fd]: ...
    def get_fds(self) -> List[Fd]: ...

class Mind:
    def load_data(self, tables: Sequence[TableInput], *, equal_nulls: bool = True, sep: str = ",", has_header: bool = True) -> None: ...
    def execute(self, *, max_arity: Optional[int] = None) -> List[NaryInd]: ...
    def get_inds(self) -> List[NaryInd]: ...

class CFDMiner:
    def load_data(self, table: TableInput, *, sep: str = ",", has_header: bool = True) -> None: ...
    def execute(self, *, min_support: int = 1, max_lhs: Optional[int] = None) -> List[Cfd]: ...
    def get_cfds(self) -> List[Cfd]: ...

class Order:
    def load_data(self, table: TableInput, *, sep: str = ",", has_header: bool = True) -> None: ...
    def execute(self, *, max_lhs: Optional[int] = None, max_level: Optional[int] = None) -> List[OrderDependency]: ...
    def get_ods(self) -> List[OrderDependency]: ...

class cfd:
    CFDMiner = CFDMiner

class od:
    Order = Order
