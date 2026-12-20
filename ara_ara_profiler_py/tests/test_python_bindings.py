import json
import os
import subprocess
import tempfile
from pathlib import Path

import pytest

import ara_ara_profiler as ara

# Optional parity suite against a local unmodified desbordante-core checkout/build.
# Set ARA_DESBORDANTE_ROOT to e.g. ~/Desktop/mywork/desbordante_rust_v2 to enable.
_ROOT_ENV = os.environ.get("ARA_DESBORDANTE_ROOT", "")
ROOT = Path(_ROOT_ENV).expanduser() if _ROOT_ENV else None
DATA = (ROOT / "desbordante-core" / "test_input_data") if ROOT else None
SYNTH = (ROOT / "synth_data") if ROOT else None
CPP = (ROOT / "build-cpp" / "baseline_runner_v3") if ROOT else None
HAS_UPSTREAM = bool(CPP and CPP.exists() and DATA and DATA.exists())


def test_fd_all_algos_and_afd_standalone(tmp_path: Path):
    csv_path = tmp_path / "emp.csv"
    csv_path.write_text(
        "id,dept,city,bonus\n"
        "1,eng,berlin,100\n"
        "2,eng,berlin,100\n"
        "3,ops,munich,200\n"
        "4,ops,munich,250\n"
        "5,hr,berlin,100\n",
        encoding="utf-8",
    )
    for algo_name in ("tane", "fd_mine", "fdep"):
        fds = ara.discover_fds(csv_path, algo=algo_name)
        assert any(f.lhs_names == ["dept"] and f.rhs_name == "city" for f in fds)
        assert isinstance(fds[0].to_dict(), dict)

    # Approximate FD (dept -> bonus has 1 exception among 5 rows)
    afds = ara.discover_fds(csv_path, algo="tane", error=0.25, measure="g1")
    assert any(f.lhs_names == ["dept"] and f.rhs_name == "bonus" for f in afds)

    # Class-based API
    tane = ara.fd.Tane()
    tane.load_data(csv_path)
    assert len(tane.execute()) > 0
    assert len(tane.get_fds()) > 0


def test_dict_and_dataframe_duck_typing():
    table = {"id": [1, 2, 3], "dept": ["eng", "eng", "ops"], "city": ["a", "a", "b"]}
    fds = ara.discover_fds(table)
    assert any(f.lhs_names == ["dept"] and f.rhs_name == "city" for f in fds)
    uccs = ara.discover_uccs(table)
    assert [u.columns for u in uccs] == [["id"]]

    # Minimal pandas.DataFrame duck type (no pandas dependency required)
    class FakeDF:
        columns = ["id", "dept", "city"]

        def itertuples(self, index=False, name=None):
            return iter([(1, "eng", "a"), (2, "eng", "a"), (3, "ops", "b")])

    assert [u.indices for u in ara.discover_uccs(FakeDF())] == [[0]]


def test_hyucc_class_standalone(tmp_path: Path):
    csv_path = tmp_path / "keys.csv"
    csv_path.write_text(
        "a,b,c\n"
        "1,x,10\n"
        "1,y,20\n"
        "2,x,20\n",
        encoding="utf-8",
    )
    alg = ara.ucc.HyUCC()
    alg.load_data(csv_path)
    uccs = alg.execute()
    col_sets = {tuple(u.columns) for u in uccs}
    assert ("a", "b") in col_sets
    assert ("a", "c") in col_sets
    assert isinstance(uccs[0].to_dict(), dict)


def test_spider_multi_table_and_nulls_standalone(tmp_path: Path):
    p1 = tmp_path / "orders.csv"
    p2 = tmp_path / "users.csv"
    p1.write_text("user_id,note\n1,a\n2,\n", encoding="utf-8")
    p2.write_text("id,name\n1,alice\n2,bob\n3,carol\n", encoding="utf-8")

    alg = ara.ind.Spider()
    alg.load_data([p1, p2], equal_nulls=True)
    inds = alg.execute()
    assert any(
        i.lhs_name.endswith("user_id") and i.rhs_name.endswith("id") and i.error == 0.0
        for i in inds
    )

    # Null equality toggle on single table
    nulls = tmp_path / "nulls.csv"
    nulls.write_text("a,b\n1,1\n,\n", encoding="utf-8")
    eq_true = ara.discover_inds([nulls], equal_nulls=True)
    eq_false = ara.discover_inds([nulls], equal_nulls=False)
    assert len(eq_true) >= len(eq_false)

    # In-memory multi-table
    t1 = {"fk": ["a", "b"]}
    t2 = {"pk": ["a", "b", "c"]}
    mem_inds = ara.discover_inds([t1, t2])
    assert any(i.lhs_table == 0 and i.rhs_table == 1 and i.error == 0.0 for i in mem_inds)


def test_apriori_file_and_in_memory_standalone(tmp_path: Path):
    # Ragged transactional CSV without header
    tx = tmp_path / "baskets.csv"
    tx.write_text(
        "milk,bread,butter\n"
        "milk,bread\n"
        "milk,butter\n"
        "bread,butter\n"
        "milk\n",
        encoding="utf-8",
    )
    alg = ara.ar.Apriori()
    alg.load_data(tx, has_header=False)
    res = alg.execute(min_support=0.4, min_confidence=0.6)
    assert len(res.frequent_itemsets) >= 6
    assert len(res.rules) > 0
    assert len(alg.get_ar()) == len(res.rules)
    assert isinstance(res.rules[0].to_dict(), dict)

    # In-memory ragged baskets
    baskets = [["a", "b", "c"], ["a", "b"], ["a", "c"], ["b", "c"]]
    mem = ara.discover_ar(baskets, min_support=0.5, min_confidence=0.6)
    assert len(mem.frequent_itemsets) == 6
    assert any(r.lhs == ["a"] and r.rhs == ["b"] for r in mem.rules)


def test_fletcher16_and_error_handling(tmp_path: Path):
    csv_path = tmp_path / "tiny.csv"
    csv_path.write_text("a,b\n1,2\n", encoding="utf-8")

    h = ara.fletcher16(2, [([0], 1)])
    assert isinstance(h, int)

    with pytest.raises(ValueError):
        ara.discover_fds(csv_path, error=2.0)
    with pytest.raises(ValueError):
        ara.discover_fds(csv_path, algo="nope")
    with pytest.raises(ValueError):
        ara.discover_fds(csv_path, measure="bad")
    with pytest.raises(IOError):
        ara.discover_fds(tmp_path / "nonexistent.csv")
    with pytest.raises(RuntimeError):
        ara.fd.Tane().execute()


@pytest.mark.skipif(not HAS_UPSTREAM, reason="ARA_DESBORDANTE_ROOT baseline not configured")
def test_upstream_tane_afd_hashes():
    assert DATA is not None
    path = DATA / "TestFD.csv"
    for measure, err, expected_hash in [
        ("pdep", 0.3, 29253),
        ("tau", 0.01, 21731),
        ("mu_plus", 0.01, 21731),
        ("rho", 0.01, 21731),
    ]:
        algo = ara.fd.Tane()
        algo.load_data(path)
        fds = algo.execute(error=err, measure=measure)
        h = ara.fletcher16(6, [(f.lhs, f.rhs) for f in fds])
        assert h == expected_hash, f"{measure}@{err}: {h} != {expected_hash}"


@pytest.mark.skipif(not HAS_UPSTREAM, reason="ARA_DESBORDANTE_ROOT baseline not configured")
def test_upstream_hyucc_large_parity():
    assert SYNTH is not None and CPP is not None
    path = SYNTH / "bench_ucc_12c_10k.csv"
    alg = ara.ucc.HyUCC()
    alg.load_data(path)
    uccs = alg.execute()
    assert len(uccs) == 263
    with tempfile.NamedTemporaryFile(suffix=".json") as tmp:
        subprocess.run([str(CPP), str(path), "hyucc", "--dump-json", tmp.name], check=True)
        cpp_set = {tuple(x) for x in json.load(open(tmp.name, encoding="utf-8"))["items"]}
    assert {tuple(u.indices) for u in uccs} == cpp_set


def test_all_new_fd_algos_agree_standalone(tmp_path: Path):
    csv_path = tmp_path / "emp.csv"
    csv_path.write_text(
        "id,dept,city,bonus\n"
        "1,eng,berlin,100\n"
        "2,eng,berlin,100\n"
        "3,ops,munich,200\n"
        "4,ops,munich,250\n"
        "5,hr,berlin,100\n",
        encoding="utf-8",
    )
    ref = {(tuple(f.lhs), f.rhs) for f in ara.discover_fds(csv_path, algo="tane")}
    for algo_name in ("depminer", "fastfds", "fun", "hyfd"):
        got = {(tuple(f.lhs), f.rhs) for f in ara.discover_fds(csv_path, algo=algo_name)}
        assert got == ref, f"{algo_name} mismatch: {got} != {ref}"
    for cls in (ara.fd.DepMiner, ara.fd.FastFDs, ara.fd.FUN, ara.fd.HyFD):
        inst = cls()
        inst.load_data(csv_path)
        assert {(tuple(f.lhs), f.rhs) for f in inst.execute()} == ref


def test_mind_cfd_order_standalone(tmp_path: Path):
    # MIND n-ary IND
    t1 = {"a": [1, 2], "b": [10, 20], "c": [100, 200]}
    t2 = {"x": [1, 2, 3], "y": [10, 20, 30], "z": [100, 200, 300]}
    nary = ara.discover_nary_inds([t1, t2], max_arity=3)
    assert any("(0, [0, 1, 2]) -> (1, [0, 1, 2])" == i.text for i in nary)
    assert isinstance(nary[0].to_dict(), dict)
    mind = ara.ind.Mind()
    mind.load_data([t1, t2])
    assert len(mind.execute(max_arity=2)) > 0

    # CFDMiner
    cfd_csv = tmp_path / "cfd.csv"
    cfd_csv.write_text(
        "outlook,wind,play\n"
        "sunny,weak,no\n"
        "sunny,strong,no\n"
        "overcast,weak,yes\n"
        "overcast,strong,yes\n"
        "rain,weak,yes\n"
        "rain,strong,no\n",
        encoding="utf-8",
    )
    cfds = ara.discover_cfds(cfd_csv, min_support=2, max_lhs=2)
    assert any(c.text == "{(0, overcast)} -> (2, yes)" for c in cfds)
    assert isinstance(cfds[0].to_dict(), dict)
    miner = ara.cfd.CFDMiner()
    miner.load_data(cfd_csv)
    assert len(miner.execute(min_support=2, max_lhs=2)) == len(cfds)

    # ORDER
    od_csv = tmp_path / "od.csv"
    od_csv.write_text(
        "a,b,c\n"
        "1,10,x\n"
        "2,20,x\n"
        "3,30,y\n"
        "4,40,y\n",
        encoding="utf-8",
    )
    ods = ara.discover_ods(od_csv)
    assert any(o.lhs == [0] and o.rhs == [1] for o in ods)
    assert isinstance(ods[0].to_dict(), dict)
    ord_alg = ara.od.Order()
    ord_alg.load_data(od_csv)
    assert len(ord_alg.execute()) == len(ods)


def test_polars_duck_typing():
    # Minimal polars.DataFrame duck type (no polars dependency required)
    class FakePolarsDF:
        columns = ["id", "dept", "city"]

        def rows(self):
            return [
                (1, "eng", "berlin"),
                (2, "eng", "berlin"),
                (3, "ops", None),
                (4, "hr", float("nan")),
            ]

    df = FakePolarsDF()
    fds = ara.discover_fds(df, algo="tane")
    assert any(f.lhs_names == ["dept"] and f.rhs_name == "city" for f in fds)
    assert [u.columns for u in ara.discover_uccs(df)] == [["id"]]
    assert len(ara.discover_cfds(df, min_support=2)) >= 1
    assert isinstance(ara.discover_ods(df), list)

    # Minimal polars.LazyFrame duck type (module name starts with "polars")
    class FakeLazy:
        __module__ = "polars.lazyframe.frame"

        def collect(self):
            return df

    assert [u.indices for u in ara.discover_uccs(FakeLazy())] == [[0]]

    # Multi-table IND with fake Polars DataFrames
    class FakePolarsRight:
        columns = ["uid"]

        def rows(self):
            return [(1,), (2,), (3,), (4,)]

    nary = ara.discover_nary_inds([df, FakePolarsRight()], max_arity=1)
    assert any(i.lhs_columns == [0] and i.rhs_columns == [0] for i in nary)


def test_real_polars_if_installed():
    pl = pytest.importorskip("polars")
    df = pl.DataFrame(
        {"id": [1, 2, 3], "dept": ["eng", "eng", "ops"], "city": ["berlin", "berlin", "munich"]}
    )
    assert [u.columns for u in ara.discover_uccs(df)] == [["id"]]
    assert [u.columns for u in ara.discover_uccs(df.lazy())] == [["id"]]
    fds = ara.discover_fds(df, algo="hyfd")
    assert any(f.lhs_names == ["dept"] and f.rhs_name == "city" for f in fds)
