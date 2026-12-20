<div align="center">

<img src="assets/mascot.jpg" alt="ara_ara_profiler anime mascot banner" width="100%" />

# ✨ `ara_ara_profiler` ✨

*«Ara Ara~ Коухай, я нашла твои функциональные зависимости... и твой утекающий бюджет на C++ (｡•̀ᴗ-)✧»*

[![Rust Safe](https://img.shields.io/badge/Rust-100%25_Safe_%7C_forbid(unsafe)-orange?style=for-the-badge&logo=rust)](ara_ara_profiler_core/src/lib.rs)
[![Python PyO3](https://img.shields.io/badge/Python-3.9%2B_%7C_PyO3_0.25-3776AB?style=for-the-badge&logo=python&logoColor=white)](ara_ara_profiler_py/)
[![Algorithms](https://img.shields.io/badge/Algos-13_%2F_~32_ported-ff69b4?style=for-the-badge)](#что-умеет-наша-вайфу)
[![Parity](https://img.shields.io/badge/Parity-42%2F42_Py_%7C_621%2F621_CLI-2ea44f?style=for-the-badge)](docs/benchmarks.md)
[![Vibe Coded](https://img.shields.io/badge/Vibe--Coded-Чисто_ради_фана-9b59b6?style=for-the-badge)](#большой-дисклеймер-senpai-read-this)
[![License: AGPL v3](https://img.shields.io/badge/License-AGPL_v3-blue?style=for-the-badge)](LICENSE)

**Несерьёзный фановый пет-проект:** переписываем часть алгоритмов профилирования данных из легенды [`Desbordante/desbordante-core`](https://github.com/Desbordante/desbordante-core) на **100% Safe Rust** с Python-обёрткой — просто чтобы покайфовать, побенчить и посмотреть, насколько бодро оно побежит (づ￣ ³￣)づ

</div>

---

## ⚠️ Большой дисклеймер (Senpai, read this!)

<p align="center"><img src="assets/chibi_disclaimer.jpg" alt="No warranty chibi mascot" width="520" /></p>

> [!WARNING]
> **ЭТО ПРОСТО ОГРОМНЫЙ РОФЛ И ФАНОВЫЙ ВАЙБ-КОДИНГ. НОЛЬ ОТВЕТСТВЕННОСТИ.**
>
> - Этот репозиторий создан **исключительно ради развлечения, любопытства и экспериментов с Rust + PyO3**.
> - **Никаких гарантий, никакого SLA, никакой ответственности** за ваши таблицы, продакшен, дипломы или нервы. *Use at your own risk (as-is, как есть, на свой страх и риск).*
> - Мы **НЕ пытаемся соревноваться, заменять или критиковать** оригинальный [**Desbordante**](https://github.com/Desbordante/desbordante-core). Там сидят настоящие профессионалы, исследователи и авторы серьёзного академического/индустриального инструмента с ~32 алгоритмами, а я просто сижу вечером, пью чаёк и вайб-кожу 13 из них с аниме-маскотом.
> - Огромный **респект** команде Desbordante — без их открытого кода, датасетов и регрессионных тестов этой игрушки бы вообще не было! 💜
> - Ну и да... если оно вдруг случайно оказывается быстрее на бенчмарках — *это не мы хвастаемся, это компилятор Rust краснеет и отводит взгляд* (⁄ ⁄>⁄ ▽ ⁄<⁄ ⁄).

---

## 🎀 Что умеет наша вайфу?

<p align="center"><img src="assets/chibi_algorithms.jpg" alt="Algorithms chibi mascot" width="560" /></p>

Реализовано **13 алгоритмов в 6 семействах** (из ~32 майнеров / 21 семейства в оригинальном `desbordante-core`). Всё под `#![forbid(unsafe_code)]`, **0 `unsafe`**, **0 предупреждений `clippy -D warnings`**, GIL отпускается через `py.allow_threads`.

| Семейство | Алгоритм | Что ищет | Класс / API в Python |
|---|---|---|---|
| **FD / AFD** | `TANE` | Точные + **все 8 приближённых метрик** (`g1`, `g2`, `g3`, `rho`, `fi`, `tau`, `pdep`, `mu_plus`) | `ara.fd.Tane` / `discover_fds(..., algo="tane")` |
| **FD** | `FD-Mine` | Функциональные зависимости с отсечением эквивалентностей | `ara.fd.FdMine` / `discover_fds(..., algo="fd_mine")` |
| **FD** | `FDEP` | Bottom-up / negative-cover поиск FD | `ara.fd.FDep` / `discover_fds(..., algo="fdep")` |
| **FD** | `Dep-Miner` | Agree-sets и `CmaxSet` поиск FD | `ara.fd.DepMiner` / `discover_fds(..., algo="depminer")` |
| **FD** | `FastFDs` | Depth-first difference-sets поиск FD | `ara.fd.FastFDs` / `discover_fds(..., algo="fastfds")` |
| **FD** | `FUN` | Free-sets и quasi-closure поиск FD | `ara.fd.FUN` / `discover_fds(..., algo="fun")` |
| **FD** | `HyFD` | Флагманский гибридный (sampling + validation) FD | `ara.fd.HyFD` / `discover_fds(..., algo="hyfd")` |
| **UCC** | `HyUCC` | Минимальные уникальные комбинации колонок (ключи) | `ara.ucc.HyUCC` / `discover_uccs(...)` |
| **IND** | `Spider` | Унарные зависимости включения (exact/approx, multi-table, `equal_nulls`) | `ara.ind.Spider` / `discover_inds(...)` |
| **IND** | `MIND` | Многоатрибутные (n-ary) зависимости включения | `ara.ind.Mind` / `discover_nary_inds(...)` |
| **CFD** | `CFDMiner` | Константные условные функциональные зависимости | `ara.cfd.CFDMiner` / `discover_cfds(...)` |
| **OD** | `ORDER` | Зависимости порядка (с полным выводом типов и дат!) | `ara.od.Order` / `discover_ods(...)` |
| **AR** | `Apriori` | Частые наборы и ассоциативные правила (`u64` TID-битсеты, ragged CSV) | `ara.ar.Apriori` / `discover_ar(...)` |

Поддерживаются входы: **путь к CSV** (`str`/`Path`), duck-typed **`pandas.DataFrame`**, **`polars.DataFrame` / `LazyFrame`** (без жёстких зависимостей!), **`dict[str, list]`**, а для Apriori ещё и **`list[list[str]]`** с разной длиной строк!

---

## ⚡ Бенчмарки (без магии и накруток)

<p align="center"><img src="assets/chibi_benchmarks.jpg" alt="Benchmarks chibi mascot" width="560" /></p>

Сравнивали **через Python** (`CSV → Rust → Python-объекты`) против **реальной немодифицированной C++20 сборки** `desbordante-core` (`-O3 -march=native`, `LOAD_MS + EXEC_MS`).

- **Паритет:** **42 / 42** в Python-матрице (`max_abs_error = 2.442e-15`) + **567 / 567** (волна 1) + **54 / 54** (волна 2, всего **621 / 621** проверок в CLI-свипах против настоящего C++20!).
- **Скорость:** быстрее C++ `TOTAL_MS` в **41 из 42** сценариев! (Единственный паритет — крошечный `breast-cancer-w` в `hyucc`: `2.58` vs `2.54 ms`, `0.99×` — честно не прячем!)

### Избранные хайлайты

| Алгоритм | Датасет | Python total | C++ total | Ускорение |
|---|---|---:|---:|---:|
| `TANE` (`fi@0.3`) | `fd_10c_10k` (`10k×10`) | **74.27 ms** | 2877.80 ms | **38.75×** 🔥 |
| `FDEP` | `CIPublicHighway700` (`769×18`) | **9.80 ms** | 63.83 ms | **6.51×** |
| `TANE` (`rho@0.3`) | `fd_10c_10k` (`10k×10`) | **35.64 ms** | 207.14 ms | **5.81×** |
| `FD-Mine` | `fd_10c_10k` (`10k×10`) | **118.99 ms** | 559.28 ms | **4.70×** |
| `TANE` (exact) | `fd_10c_10k` (`10k×10`) | **69.64 ms** | 302.81 ms | **4.35×** |
| `Apriori` | `ar_25k_30i` (`25k` корзин) | **15.85 ms** | 60.87 ms | **3.84×** |
| `HyUCC` | `ucc_12c_25k` (`25k×12`) | **134.96 ms** | 442.73 ms | **3.28×** |
| `FUN` | `bench_10c_4k` (`4k×10`) | **21.71 ms** | 444.69 ms | **20.48×** 🔥 |
| `Dep-Miner` | `CIPublicHighway700` (`769×18`) | **2.68 ms** | 23.90 ms | **8.93×** |
| `ORDER` | `WDC_satellites` (`173×8`) | **0.47 ms** | 1.84 ms | **3.90×** |
| `FastFDs` | `WDC_satellites` (`173×8`) | **0.56 ms** | 2.08 ms | **3.71×** |
| `MIND` | `ind_2t` (all arities) | **57.96 ms** | 192.08 ms | **3.31×** |
| `HyFD` | `fd_12c_20k` (`20k×12`) | **149.42 ms** | 338.38 ms | **2.26×** |
| `Spider` | `ind 2×25k×6` | **40.21 ms** | 77.63 ms | **1.93×** |

### А что по памяти? (совсем честно!)

- На всех **FD-движках** Rust жрёт в **2.3×–3.1× меньше RAM** (`fd_12c_20k`: **`110.99 MB`** Rust vs **`324.96 MB`** C++).
- Python добавляет фиксированные **`~12.7 MB`** на старт интерпретатора.
- На больших **`Spider` (`2×100k`: `102.36` vs `36.12 MB`), `Apriori` (`50k`) и `HyUCC` (`25k`)** Rust пока ест в **`2×–2.8×` больше памяти**, потому что `src/io/csv.rs` ещё не потоковый и держит в пике сырые строки + распарсенную таблицу + интерн-пул.

👉 Полные таблицы (42 Python-сценария + 54 прогона волны 2 + изолированный Peak RSS): **[`docs/benchmarks.md`](docs/benchmarks.md)**.

---

## 🔍 Прикольные штуки, замеченные в оригинале (с уважением!)

Пока изучали алгоритмы, чтобы честно повторить поведение до последнего бита, случайно наткнулись на несколько забавных мест в `desbordante-core` (в Rust-версии постарались обойти, сохранив 100% паритет там, где того требуют регрессионные хэши вроде `kG1`):

- `afd_metric_calculator.cpp:228-237` — квадратичный `std::set_intersection` с временными векторами на каждой паре кластеров (отсюда и `38.75×` на `fi@0.3`!).
- `afd_metric_calculator.cpp:130` — глубокое копирование `std::deque<std::vector<int>>` на каждом ребре решётки в `CalculateRhoMeasure`.
- `position_list_index.cpp:150-176` — свежий `unordered_map` на каждый `Probe()`, а в строках `154-163` лог про `NULLPTR`/OOB и разыменование следом.
- `lattice_level.cpp:54` — опечатка самопересечения `vertex1->GetRhsCandidates().intersects(vertex1->GetRhsCandidates())`.
- `tane_common.cpp:73-78` — вложенный `O(V²)` цикл инвалидации ключей в `Prune`.
- `fdep.cpp:62` — `(2 << n) - 1` (сдвиг UB при `n >= 63` колонках).
- `depminer.cpp:187-189` — `intersection.intersects(q)` возвращает `bool` и не мутирует `intersection`, так что в `CheckJoin` результат просто выкидывается.
- `order.cpp:255, 277` — `operator[]` / `erase` на `unordered_map` и `unordered_set` прямо во время итерации по ним.
- `hyfd.cpp` — ранний выход при `num_invalid > 0.01 * num_valid` на уровнях 0–1 (когда `comparison_suggestions` ещё пуст).
- `mind.cpp:150-191` — `TestCandidate` не проверяет `equal_nulls` (безопасно для exact, но ловушка для approx).
- `fastfds.cpp` — инвертированный `Column::operator>` и пересчёт покрытия внутри компаратора `std::set`.

---

## 🚀 Быстрый старт

### Требования
- **Rust** (`rustup`, стабильная ветка, edition 2021)
- **Python 3.9+** и **`maturin`** (для Python-пакета)

### Установка Python-пакета из исходников

```bash
git clone https://github.com/PavelSapegin/ara_ara_profiler.git
cd ara_ara_profiler

python3 -m venv .venv
source .venv/bin/activate
pip install maturin pytest

cd ara_ara_profiler_py
maturin develop --release
pytest -v tests/
```

### Примеры на Python

```python
import ara_ara_profiler as ara

# 1. Функциональные зависимости (функциональный стиль)
table = {
    "id": [1, 2, 3, 4],
    "dept": ["eng", "eng", "ops", "ops"],
    "city": ["berlin", "berlin", "munich", "munich"],
}
for fd in ara.discover_fds(table, algo="tane"):
    print(fd.lhs_names, "->", fd.rhs_name)

# 2. Приближённые FD (в стиле Desbordante)
tane = ara.fd.Tane()
tane.load_data("data.csv")
afds = tane.execute(error=0.1, measure="fi")

# 3. Уникальные комбинации колонок (HyUCC)
uccs = ara.discover_uccs(table)
print([u.columns for u in uccs])  # [['id']]

# 4. Унарные зависимости включения (Spider)
inds = ara.discover_inds(["orders.csv", "users.csv"], equal_nulls=True)

# 5. Ассоциативные правила (Apriori — поддерживает ragged-списки!)
baskets = [["milk", "bread", "butter"], ["milk", "bread"], ["milk", "butter"], ["bread", "butter"]]
res = ara.discover_ar(baskets, min_support=0.5, min_confidence=0.6)
print([r.to_dict() for r in res.rules])
```

### Rust Core & CLI

```bash
cd ara_ara_profiler_core
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo test --doc
cargo run --release -- --help
```

---

## 🗂 Структура репозитория

```text
ara_ara_profiler/
├── assets/mascot.jpg            # Та самая аниме-тянка (Ferris hairpin + Python ribbon)
├── ara_ara_profiler_core/       # 100% Safe Rust ядро + CLI (#![forbid(unsafe_code)])
│   ├── src/
│   │   ├── algorithms/{fd,ucc,ind,cfd,od,ar}/
│   │   ├── io/csv.rs
│   │   ├── model/{bitset,domain,pli,table,transaction}.rs
│   │   ├── error.rs
│   │   ├── lib.rs
│   │   └── main.rs
│   └── tests/{unit_tests,property_tests}.rs
├── ara_ara_profiler_py/         # Python-обёртка на PyO3 + maturin
│   ├── python/ara_ara_profiler/ # __init__.py, __init__.pyi, py.typed
│   ├── src/{lib,helpers,types}.rs
│   └── tests/test_python_bindings.py
├── docs/benchmarks.md           # Полные 42 сценария + изолированный Peak RSS
├── .github/workflows/ci.yml     # CI: fmt, clippy, cargo test, maturin + pytest
└── LICENSE                      # AGPL-3.0-or-later
```

---

## 🧪 Опциональная проверка паритета с настоящим `desbordante-core`

В CI крутятся полностью автономные тесты. Если у вас локально собран оригинальный `desbordante-core` и обёртка `baseline_runner_v3`, можно включить дополнительные тесты сверки:

```bash
ARA_DESBORDANTE_ROOT=/path/to/sandbox pytest -v ara_ara_profiler_py/tests/
```

---

## 🗺 Roadmap & Issues (как идёт вайб-разработка)

Работа ведётся в ветке **`dev`** через Pull Request'ы и GitHub Issues:

- [#1 — Поддержка `polars.DataFrame` / `LazyFrame`](https://github.com/PavelSapegin/ara_ara_profiler/issues/1) *(готово в `dev`!)*
- [#2 — Потоковый CSV-ридер для снижения Peak RSS на `Spider`/`HyUCC`/`Apriori`](https://github.com/PavelSapegin/ara_ara_profiler/issues/2)
- [#3 — Волна 3 алгоритмов (`dfd`, `pyro`, `pyroucc`, `faida`, `afem`, `des`)](https://github.com/PavelSapegin/ara_ara_profiler/issues/3)

## 📜 Лицензия и респекты

- Распространяется под **[AGPL-3.0-or-later](LICENSE)** — как и оригинальный [**Desbordante/desbordante-core**](https://github.com/Desbordante/desbordante-core).
- Все алгоритмические идеи, концепция API и референсные тесты вдохновлены командой **Desbordante**. Ещё раз огромный респект профессионалам — этот проект существует чисто «по приколу»!

<div align="center">

*Если понравилось — поставь ⭐ и улыбнись, коухай! (っ˘ω˘ς )*

</div>
