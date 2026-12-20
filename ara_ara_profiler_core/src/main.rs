//! Unified CLI runner for Desbordante Safe Rust engines (`tane`, `fd_mine`, `hyucc`, `spider`).

#![forbid(unsafe_code)]

use std::env;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::Instant;

use ara_ara_profiler_core::prelude::*;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        eprintln!(
            "Usage: {} <csv_path>[,<csv2>...] <tane|fd_mine|fdep|depminer|fastfds|fun|hyfd|hyucc|spider|mind|apriori|cfd_miner|order> [--sep C] [--no-header] [--error E] [--measure M] [--max-lhs K] [--max-arity K] [--minsup S] [--minconf C] [--first-col-tid] [--not-equal-nulls] [--runs R] [--dump-json PATH]",
            args[0]
        );
        std::process::exit(1);
    }

    let paths_arg = &args[1];
    let algo = args[2].as_str();
    let mut csv_cfg = CsvConfig::default();
    let mut error_limit = 0.0f64;
    let mut measure = AfdErrorMeasure::G1;
    let mut max_lhs = usize::MAX;
    let mut equal_nulls = true;
    let mut max_arity: Option<usize> = None;
    let mut minsup = 0.1f64;
    let mut minconf = 0.5f64;
    let mut first_col_tid = false;
    let mut runs = 1usize;
    let mut dump_json: Option<String> = None;

    let mut i = 3;
    while i < args.len() {
        match args[i].as_str() {
            "--sep" => {
                i += 1;
                csv_cfg.separator = args[i].chars().next().unwrap_or(',');
            }
            "--no-header" => csv_cfg.has_header = false,
            "--not-equal-nulls" => equal_nulls = false,
            "--first-col-tid" => first_col_tid = true,
            "--minsup" => {
                i += 1;
                minsup = args[i].parse().expect("valid --minsup");
            }
            "--minconf" => {
                i += 1;
                minconf = args[i].parse().expect("valid --minconf");
            }
            "--error" => {
                i += 1;
                error_limit = args[i].parse().expect("valid --error");
            }
            "--measure" => {
                i += 1;
                measure = AfdErrorMeasure::parse(&args[i]).expect("valid --measure");
            }
            "--max-lhs" => {
                i += 1;
                max_lhs = args[i].parse().expect("valid --max-lhs");
            }
            "--max-arity" => {
                i += 1;
                max_arity = Some(args[i].parse().expect("valid --max-arity"));
            }
            "--runs" => {
                i += 1;
                runs = args[i].parse().expect("valid --runs");
            }
            "--dump-json" => {
                i += 1;
                dump_json = Some(args[i].clone());
            }
            other => {
                eprintln!("Unknown arg: {other}");
                std::process::exit(1);
            }
        }
        i += 1;
    }

    match algo {
        "tane" | "fd_mine" | "fdep" | "depminer" | "fastfds" | "fun" | "hyfd" => run_fd(
            Path::new(paths_arg),
            algo,
            &csv_cfg,
            measure,
            error_limit,
            max_lhs,
            runs,
            dump_json.as_deref(),
        ),
        "apriori" => run_apriori(
            Path::new(paths_arg),
            &csv_cfg,
            first_col_tid,
            minsup,
            minconf,
            runs,
            dump_json.as_deref(),
        ),
        "hyucc" => run_hyucc(Path::new(paths_arg), &csv_cfg, runs, dump_json.as_deref()),
        "mind" => {
            let paths: Vec<&Path> = paths_arg.split(',').map(Path::new).collect();
            run_mind(
                &paths,
                &csv_cfg,
                equal_nulls,
                max_arity,
                runs,
                dump_json.as_deref(),
            );
        }
        "cfd_miner" => run_cfd_miner(
            Path::new(paths_arg),
            &csv_cfg,
            minsup.max(1.0) as usize,
            max_lhs,
            runs,
            dump_json.as_deref(),
        ),
        "order" => run_order(Path::new(paths_arg), &csv_cfg, runs, dump_json.as_deref()),
        "spider" => {
            let paths: Vec<&Path> = paths_arg.split(',').map(Path::new).collect();
            run_spider(
                &paths,
                &csv_cfg,
                equal_nulls,
                error_limit,
                runs,
                dump_json.as_deref(),
            );
        }
        other => panic!("Unknown algo: {other}"),
    }
}

#[allow(clippy::too_many_arguments)]
fn run_fd(
    csv_path: &Path,
    algo: &str,
    csv_cfg: &CsvConfig,
    measure: AfdErrorMeasure,
    error_limit: f64,
    max_lhs: usize,
    runs: usize,
    dump_json: Option<&str>,
) {
    let mut load_t = Vec::with_capacity(runs);
    let mut exec_t = Vec::with_capacity(runs);
    let mut last_afds = Vec::new();
    let mut meta = (0usize, 0usize, 0u32);

    for r in 0..runs {
        let t0 = Instant::now();
        let (n_rows, n_cols, afds) = if algo == "fdep" {
            let csv = read_csv_file(csv_path, csv_cfg).expect("load CSV");
            let t1 = Instant::now();
            let fds = FdepEngine::discover(&csv, max_lhs).expect("fdep");
            let t2 = Instant::now();
            load_t.push((t1 - t0).as_secs_f64() * 1000.0);
            exec_t.push((t2 - t1).as_secs_f64() * 1000.0);
            (
                csv.rows.len(),
                csv.headers.len(),
                fds.into_iter()
                    .map(|f| Afd::new(f.lhs, f.rhs, 0.0))
                    .collect(),
            )
        } else {
            let rel = Relation::from_csv_file(csv_path, csv_cfg).expect("load CSV");
            let t1 = Instant::now();
            let afds = match algo {
                "tane" => {
                    let cfg = TaneConfig {
                        max_error: error_limit,
                        max_ucc_error: error_limit,
                        measure,
                        max_lhs,
                    };
                    TaneEngine::discover_afd(&rel, &cfg).expect("tane")
                }
                "fd_mine" => FdMineEngine::discover(&rel)
                    .expect("fd_mine")
                    .into_iter()
                    .map(|f| Afd::new(f.lhs, f.rhs, 0.0))
                    .collect(),
                "depminer" => DepMinerEngine::discover(&rel)
                    .expect("depminer")
                    .into_iter()
                    .map(|f| Afd::new(f.lhs, f.rhs, 0.0))
                    .collect(),
                "fastfds" => FastFdsEngine::discover(&rel)
                    .expect("fastfds")
                    .into_iter()
                    .map(|f| Afd::new(f.lhs, f.rhs, 0.0))
                    .collect(),
                "fun" => FunEngine::discover_with_config(&rel, &FunConfig { max_lhs })
                    .expect("fun")
                    .into_iter()
                    .map(|f| Afd::new(f.lhs, f.rhs, 0.0))
                    .collect(),
                "hyfd" => {
                    let cfg = HyFdConfig {
                        max_lhs: (max_lhs != usize::MAX).then_some(max_lhs),
                        ..HyFdConfig::default()
                    };
                    HyFdEngine::discover(&rel, &cfg)
                        .expect("hyfd")
                        .into_iter()
                        .map(|f| Afd::new(f.lhs, f.rhs, 0.0))
                        .collect()
                }
                other => unreachable!("unexpected fd algo: {other}"),
            };
            let t2 = Instant::now();
            load_t.push((t1 - t0).as_secs_f64() * 1000.0);
            exec_t.push((t2 - t1).as_secs_f64() * 1000.0);
            (rel.num_rows(), rel.num_columns(), afds)
        };
        if r + 1 == runs {
            let mut s = afds;
            s.sort_by(|a, b| {
                a.lhs
                    .indices()
                    .cmp(&b.lhs.indices())
                    .then(a.rhs.cmp(&b.rhs))
            });
            let fds: Vec<Fd> = s.iter().map(Afd::as_fd).collect();
            meta = (n_rows, n_cols, fletcher16_json(&fds));
            last_afds = s;
        }
    }
    let (load_ms, exec_ms, rss) = (median(&mut load_t), median(&mut exec_t), read_peak_rss_mb());
    println!(
        "ALGO={algo} MEASURE={} ERR={error_limit:.3} ROWS={} COLS={} LOAD_MS={load_ms:.3} EXEC_MS={exec_ms:.3} TOTAL_MS={:.3} PEAK_RSS_MB={rss:.3} COUNT={} HASH={}",
        measure.as_str(), meta.0, meta.1, load_ms + exec_ms, last_afds.len(), meta.2
    );
    if let Some(p) = dump_json {
        let mut w = BufWriter::new(File::create(p).expect("create json"));
        writeln!(
            w,
            "{{\"algo\": \"{algo}\", \"hash\": {}, \"count\": {}, \"items\": [",
            meta.2,
            last_afds.len()
        )
        .unwrap();
        for (i, a) in last_afds.iter().enumerate() {
            let lhs: Vec<String> = a.lhs.iter().map(|x| x.to_string()).collect();
            let err = if a.error.is_nan() {
                "null".to_string()
            } else {
                format!("{:.17}", a.error)
            };
            let sep = if i + 1 < last_afds.len() { "," } else { "" };
            writeln!(
                w,
                "  {{\"lhs\": [{}], \"rhs\": {}, \"error\": {err}}}{sep}",
                lhs.join(", "),
                a.rhs
            )
            .unwrap();
        }
        writeln!(w, "]}}").unwrap();
    }
}

fn run_hyucc(csv_path: &Path, csv_cfg: &CsvConfig, runs: usize, dump_json: Option<&str>) {
    let mut load_t = Vec::with_capacity(runs);
    let mut exec_t = Vec::with_capacity(runs);
    let mut last_uccs = Vec::new();
    let mut meta = (0usize, 0usize, 0u64);

    for r in 0..runs {
        let t0 = Instant::now();
        let rel = Relation::from_csv_file(csv_path, csv_cfg).expect("load CSV");
        let t1 = Instant::now();
        let uccs = HyUccEngine::discover(&rel).expect("hyucc");
        let t2 = Instant::now();
        load_t.push((t1 - t0).as_secs_f64() * 1000.0);
        exec_t.push((t2 - t1).as_secs_f64() * 1000.0);
        if r + 1 == runs {
            meta = (rel.num_rows(), rel.num_columns(), ucc_signature(&uccs));
            last_uccs = uccs;
        }
    }
    let (load_ms, exec_ms, rss) = (median(&mut load_t), median(&mut exec_t), read_peak_rss_mb());
    println!(
        "ALGO=hyucc ROWS={} COLS={} LOAD_MS={load_ms:.3} EXEC_MS={exec_ms:.3} TOTAL_MS={:.3} PEAK_RSS_MB={rss:.3} COUNT={} HASH={}",
        meta.0, meta.1, load_ms + exec_ms, last_uccs.len(), meta.2
    );
    if let Some(p) = dump_json {
        let mut w = BufWriter::new(File::create(p).expect("create json"));
        writeln!(
            w,
            "{{\"algo\": \"hyucc\", \"hash\": {}, \"count\": {}, \"items\": [",
            meta.2,
            last_uccs.len()
        )
        .unwrap();
        for (i, u) in last_uccs.iter().enumerate() {
            let cols: Vec<String> = u.indices().iter().map(ToString::to_string).collect();
            let sep = if i + 1 < last_uccs.len() { "," } else { "" };
            writeln!(w, "  [{}]{sep}", cols.join(", ")).unwrap();
        }
        writeln!(w, "]}}").unwrap();
    }
}

fn run_spider(
    paths: &[&Path],
    csv_cfg: &CsvConfig,
    equal_nulls: bool,
    max_error: f64,
    runs: usize,
    dump_json: Option<&str>,
) {
    let mut load_t = Vec::with_capacity(runs);
    let mut exec_t = Vec::with_capacity(runs);
    let mut last_inds = Vec::new();
    let mut n_attrs = 0usize;

    for r in 0..runs {
        let t0 = Instant::now();
        let doms = ColumnDomains::from_csv_files(paths, csv_cfg).expect("load domains");
        let t1 = Instant::now();
        let cfg = IndConfig {
            equal_nulls,
            max_error,
        };
        let inds = SpiderEngine::discover(&doms, &cfg).expect("spider");
        let t2 = Instant::now();
        load_t.push((t1 - t0).as_secs_f64() * 1000.0);
        exec_t.push((t2 - t1).as_secs_f64() * 1000.0);
        if r + 1 == runs {
            n_attrs = doms.num_attributes();
            last_inds = inds;
        }
    }
    let (load_ms, exec_ms, rss) = (median(&mut load_t), median(&mut exec_t), read_peak_rss_mb());
    println!(
        "ALGO=spider EQ_NULLS={equal_nulls} ERR={max_error:.3} TABLES={} ATTRS={n_attrs} LOAD_MS={load_ms:.3} EXEC_MS={exec_ms:.3} TOTAL_MS={:.3} PEAK_RSS_MB={rss:.3} COUNT={}",
        paths.len(), load_ms + exec_ms, last_inds.len()
    );
    if let Some(p) = dump_json {
        let mut w = BufWriter::new(File::create(p).expect("create json"));
        writeln!(
            w,
            "{{\"algo\": \"spider\", \"count\": {}, \"items\": [",
            last_inds.len()
        )
        .unwrap();
        for (i, ind) in last_inds.iter().enumerate() {
            let sep = if i + 1 < last_inds.len() { "," } else { "" };
            writeln!(
                w,
                "  {{\"lhs_t\": {}, \"lhs_c\": {}, \"rhs_t\": {}, \"rhs_c\": {}, \"error\": {:.17}}}{sep}",
                ind.lhs.table_id, ind.lhs.column_id, ind.rhs.table_id, ind.rhs.column_id, ind.error
            )
            .unwrap();
        }
        writeln!(w, "]}}").unwrap();
    }
}

fn run_apriori(
    csv_path: &Path,
    csv_cfg: &CsvConfig,
    first_column_tid: bool,
    min_support: f64,
    min_confidence: f64,
    runs: usize,
    dump_json: Option<&str>,
) {
    let mut load_t = Vec::with_capacity(runs);
    let mut exec_t = Vec::with_capacity(runs);
    let mut last_out: Option<AprioriOutput> = None;
    let mut meta = (0usize, 0usize);
    let fmt = TransactionFormat::Tabular { first_column_tid };
    let cfg = AprioriConfig {
        min_support,
        min_confidence,
    };

    for r in 0..runs {
        let t0 = Instant::now();
        let tx = TransactionalData::from_csv_file(csv_path, csv_cfg, fmt).expect("load tx");
        let t1 = Instant::now();
        let out = AprioriEngine::discover(&tx, &cfg).expect("apriori");
        let t2 = Instant::now();
        load_t.push((t1 - t0).as_secs_f64() * 1000.0);
        exec_t.push((t2 - t1).as_secs_f64() * 1000.0);
        if r + 1 == runs {
            meta = (tx.num_transactions(), tx.universe_size());
            last_out = Some(out);
        }
    }
    let out = last_out.expect("ran once");
    let (load_ms, exec_ms, rss) = (median(&mut load_t), median(&mut exec_t), read_peak_rss_mb());
    println!(
        "ALGO=apriori MINSUP={min_support:.3} MINCONF={min_confidence:.3} TX={} ITEMS={} LOAD_MS={load_ms:.3} EXEC_MS={exec_ms:.3} TOTAL_MS={:.3} PEAK_RSS_MB={rss:.3} FREQ={} RULES={}",
        meta.0, meta.1, load_ms + exec_ms, out.frequent_itemsets.len(), out.rules.len()
    );
    if let Some(p) = dump_json {
        let mut w = BufWriter::new(File::create(p).expect("create json"));
        writeln!(w, "{{\"algo\": \"apriori\", \"freq\": [").unwrap();
        for (i, fi) in out.frequent_itemsets.iter().enumerate() {
            let items: Vec<String> = fi
                .items
                .iter()
                .map(|s| format!("\"{}\"", s.replace('"', "\\\"")))
                .collect();
            let sep = if i + 1 < out.frequent_itemsets.len() {
                ","
            } else {
                ""
            };
            writeln!(
                w,
                "  {{\"items\": [{}], \"support\": {:.17}}}{sep}",
                items.join(", "),
                fi.support
            )
            .unwrap();
        }
        writeln!(w, "], \"rules\": [").unwrap();
        for (i, rule) in out.rules.iter().enumerate() {
            let lhs: Vec<String> = rule
                .lhs
                .iter()
                .map(|s| format!("\"{}\"", s.replace('"', "\\\"")))
                .collect();
            let rhs: Vec<String> = rule
                .rhs
                .iter()
                .map(|s| format!("\"{}\"", s.replace('"', "\\\"")))
                .collect();
            let sep = if i + 1 < out.rules.len() { "," } else { "" };
            writeln!(
                w,
                "  {{\"lhs\": [{}], \"rhs\": [{}], \"support\": {:.17}, \"confidence\": {:.17}}}{sep}",
                lhs.join(", "), rhs.join(", "), rule.support, rule.confidence
            ).unwrap();
        }
        writeln!(w, "]}}").unwrap();
    }
}

fn median(vals: &mut [f64]) -> f64 {
    vals.sort_by(f64::total_cmp);
    vals[vals.len() / 2]
}

fn read_peak_rss_mb() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("VmHWM:"))
                .and_then(|r| r.split_whitespace().next())
                .and_then(|k| k.parse::<f64>().ok())
                .map(|kb| kb / 1024.0)
        })
        .unwrap_or(0.0)
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn run_mind(
    paths: &[&Path],
    csv_cfg: &CsvConfig,
    equal_nulls: bool,
    max_arity: Option<usize>,
    runs: usize,
    dump_json: Option<&str>,
) {
    let mut load_t = Vec::with_capacity(runs);
    let mut exec_t = Vec::with_capacity(runs);
    let mut last_items = Vec::new();
    let cfg = MindConfig {
        equal_nulls,
        max_arity,
    };
    for r in 0..runs {
        let t0 = Instant::now();
        let datasets: Vec<CsvData> = paths
            .iter()
            .map(|p| read_csv_file(p, csv_cfg).expect("load CSV"))
            .collect();
        let t1 = Instant::now();
        let inds = MindEngine::discover(&datasets, &cfg).expect("mind");
        let t2 = Instant::now();
        load_t.push((t1 - t0).as_secs_f64() * 1000.0);
        exec_t.push((t2 - t1).as_secs_f64() * 1000.0);
        if r + 1 == runs {
            last_items = inds.iter().map(ToString::to_string).collect();
            last_items.sort();
        }
    }
    let (lm, em) = (median(&mut load_t), median(&mut exec_t));
    println!(
        "ALGO=mind LOAD_MS={lm:.3} EXEC_MS={em:.3} TOTAL_MS={:.3} PEAK_RSS_MB={:.3} COUNT={}",
        lm + em,
        read_peak_rss_mb(),
        last_items.len()
    );
    if let Some(path) = dump_json {
        let mut w = BufWriter::new(File::create(path).expect("create json"));
        let items: Vec<String> = last_items
            .iter()
            .map(|s| format!("\"{}\"", json_escape(s)))
            .collect();
        writeln!(
            w,
            "{{\"algo\": \"mind\", \"count\": {}, \"items\": [{}]}}",
            last_items.len(),
            items.join(", ")
        )
        .unwrap();
    }
}

fn run_cfd_miner(
    csv_path: &Path,
    csv_cfg: &CsvConfig,
    min_support: usize,
    max_lhs: usize,
    runs: usize,
    dump_json: Option<&str>,
) {
    let mut load_t = Vec::with_capacity(runs);
    let mut exec_t = Vec::with_capacity(runs);
    let mut last_items = Vec::new();
    let cfg = CfdMinerConfig {
        min_support,
        max_lhs,
    };
    for r in 0..runs {
        let t0 = Instant::now();
        let csv = read_csv_file(csv_path, csv_cfg).expect("load CSV");
        let t1 = Instant::now();
        let cfds = CfdMinerEngine::discover(&csv, &cfg).expect("cfd_miner");
        let t2 = Instant::now();
        load_t.push((t1 - t0).as_secs_f64() * 1000.0);
        exec_t.push((t2 - t1).as_secs_f64() * 1000.0);
        if r + 1 == runs {
            last_items = cfds.iter().map(ToString::to_string).collect();
            last_items.sort();
        }
    }
    let (lm, em) = (median(&mut load_t), median(&mut exec_t));
    println!(
        "ALGO=cfd_miner LOAD_MS={lm:.3} EXEC_MS={em:.3} TOTAL_MS={:.3} PEAK_RSS_MB={:.3} COUNT={}",
        lm + em,
        read_peak_rss_mb(),
        last_items.len()
    );
    if let Some(path) = dump_json {
        let mut w = BufWriter::new(File::create(path).expect("create json"));
        let items: Vec<String> = last_items
            .iter()
            .map(|s| format!("\"{}\"", json_escape(s)))
            .collect();
        writeln!(
            w,
            "{{\"algo\": \"cfd_miner\", \"count\": {}, \"items\": [{}]}}",
            last_items.len(),
            items.join(", ")
        )
        .unwrap();
    }
}

fn run_order(csv_path: &Path, csv_cfg: &CsvConfig, runs: usize, dump_json: Option<&str>) {
    let mut load_t = Vec::with_capacity(runs);
    let mut exec_t = Vec::with_capacity(runs);
    let mut last_items = Vec::new();
    let cfg = OrderConfig::default();
    for r in 0..runs {
        let t0 = Instant::now();
        let csv = read_csv_file(csv_path, csv_cfg).expect("load CSV");
        let t1 = Instant::now();
        let ods = OrderEngine::discover(&csv, &cfg).expect("order");
        let t2 = Instant::now();
        load_t.push((t1 - t0).as_secs_f64() * 1000.0);
        exec_t.push((t2 - t1).as_secs_f64() * 1000.0);
        if r + 1 == runs {
            last_items = ods.iter().map(ToString::to_string).collect();
            last_items.sort();
        }
    }
    let (lm, em) = (median(&mut load_t), median(&mut exec_t));
    println!(
        "ALGO=order LOAD_MS={lm:.3} EXEC_MS={em:.3} TOTAL_MS={:.3} PEAK_RSS_MB={:.3} COUNT={}",
        lm + em,
        read_peak_rss_mb(),
        last_items.len()
    );
    if let Some(path) = dump_json {
        let mut w = BufWriter::new(File::create(path).expect("create json"));
        let items: Vec<String> = last_items
            .iter()
            .map(|s| format!("\"{}\"", json_escape(s)))
            .collect();
        writeln!(
            w,
            "{{\"algo\": \"order\", \"count\": {}, \"items\": [{}]}}",
            last_items.len(),
            items.join(", ")
        )
        .unwrap();
    }
}
