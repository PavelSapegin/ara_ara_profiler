use ara_ara_profiler_core::algorithms::ucc::verify_ucc;
use ara_ara_profiler_core::prelude::*;

#[test]
fn fd_tane_and_fd_mine_work_together() {
    let csv = "a,b,c,d\n1,10,x,p\n2,20,x,q\n3,30,y,p\n4,40,y,q\n";
    let rel = Relation::from_csv_str("t", csv, &CsvConfig::default()).unwrap();
    let fds = TaneEngine::discover(&rel, &TaneConfig::exact()).unwrap();
    assert!(fds.iter().any(|f| f.lhs.indices() == vec![0] && f.rhs == 1));
    let fm = FdMineEngine::discover(&rel).unwrap();
    assert!(fm.iter().any(|f| f.lhs.indices() == vec![0] && f.rhs == 1));
    assert!(fm.iter().any(|f| f.lhs.indices() == vec![1] && f.rhs == 0));
}

#[test]
fn hyucc_discovers_minimal_keys_and_handles_duplicates() {
    let csv = "a,b,c,d\n1,1,x,p\n1,2,x,q\n2,1,y,p\n2,2,y,q\n";
    let rel = Relation::from_csv_str("u", csv, &CsvConfig::default()).unwrap();
    let uccs: Vec<Vec<usize>> = HyUccEngine::discover(&rel)
        .unwrap()
        .into_iter()
        .map(|u| u.indices())
        .collect();
    // Minimal UCCs: {0,1}, {0,3}, {1,2}, {2,3}
    assert_eq!(uccs, vec![vec![0, 1], vec![0, 3], vec![1, 2], vec![2, 3]]);

    // Duplicate rows -> zero UCCs
    let dup = "a,b\n1,2\n1,2\n3,4\n";
    let rel_dup = Relation::from_csv_str("dup", dup, &CsvConfig::default()).unwrap();
    assert!(HyUccEngine::discover(&rel_dup).unwrap().is_empty());

    // Single unique column
    let pk = "id,val\n1,x\n2,x\n3,x\n";
    let rel_pk = Relation::from_csv_str("pk", pk, &CsvConfig::default()).unwrap();
    let pk_uccs: Vec<Vec<usize>> = HyUccEngine::discover(&rel_pk)
        .unwrap()
        .into_iter()
        .map(|u| u.indices())
        .collect();
    assert_eq!(pk_uccs, vec![vec![0]]);

    // Regression: no 1-column UCCs at all (all singletons invalidated by sampling)
    let deep = "a,b,c,d\n0,0,0,0\n0,0,1,1\n0,1,0,1\n0,1,1,0\n1,0,0,1\n1,0,1,0\n1,1,0,0\n1,1,1,1\n";
    let rel_deep = Relation::from_csv_str("deep", deep, &CsvConfig::default()).unwrap();
    let deep_uccs: Vec<Vec<usize>> = HyUccEngine::discover(&rel_deep)
        .unwrap()
        .into_iter()
        .map(|u| u.indices())
        .collect();
    assert_eq!(
        deep_uccs,
        vec![vec![0, 1, 2], vec![0, 1, 3], vec![0, 2, 3], vec![1, 2, 3]]
    );
}

#[test]
fn hyucc_handles_wide_schema_over_64_columns() {
    let n_cols = 70;
    let headers: Vec<String> = (0..n_cols).map(|i| format!("c{i}")).collect();
    let mut csv = headers.join(",") + "\n";
    for r in 0..8 {
        let row: Vec<String> = (0..n_cols)
            .map(|c| {
                if c == 68 {
                    r.to_string()
                } else {
                    (r % 2).to_string()
                }
            })
            .collect();
        csv.push_str(&row.join(","));
        csv.push('\n');
    }
    let rel = Relation::from_csv_str("w", &csv, &CsvConfig::default()).unwrap();
    let uccs = HyUccEngine::discover(&rel).unwrap();
    assert_eq!(uccs.len(), 1);
    assert_eq!(uccs[0].indices(), vec![68]);
    assert!(verify_ucc(&rel, &uccs[0].cols));
}

#[test]
fn spider_single_and_multi_table_exact_and_nulls() {
    let t1 = "id,fk\n1,a\n2,b\n3,a\n";
    let t2 = "code,name\na,alpha\nb,beta\nc,gamma\n";
    let doms =
        ColumnDomains::from_csv_strs(&[("t1", t1), ("t2", t2)], &CsvConfig::default()).unwrap();
    let inds = SpiderEngine::discover(&doms, &IndConfig::default()).unwrap();
    // (0, 1) [t1.fk] ⊆ (1, 0) [t2.code]
    assert!(inds
        .iter()
        .any(|i| i.lhs == ColumnRef::new(0, 1) && i.rhs == ColumnRef::new(1, 0) && i.error == 0.0));

    // Empty string NULL handling: equal_nulls=true vs false
    let nt = "a,b\n1,1\n2,2\n,\n";
    let doms_n = ColumnDomains::from_csv_strs(&[("n", nt)], &CsvConfig::default()).unwrap();
    let eq_true = SpiderEngine::discover(
        &doms_n,
        &IndConfig {
            equal_nulls: true,
            max_error: 0.0,
        },
    )
    .unwrap();
    assert_eq!(eq_true.len(), 2); // 0->1 and 1->0

    let eq_false = SpiderEngine::discover(
        &doms_n,
        &IndConfig {
            equal_nulls: false,
            max_error: 0.0,
        },
    )
    .unwrap();
    assert!(eq_false.is_empty());

    // Approximate IND: 1 out of 3 missing -> error = 1/3
    let at = "a,b\n1,1\n2,2\n3,9\n";
    let doms_a = ColumnDomains::from_csv_strs(&[("a", at)], &CsvConfig::default()).unwrap();
    let ainds = SpiderEngine::discover(
        &doms_a,
        &IndConfig {
            equal_nulls: true,
            max_error: 0.4,
        },
    )
    .unwrap();
    assert_eq!(ainds.len(), 2);
    assert!((ainds[0].error - (1.0 / 3.0)).abs() < 1e-12);
}

#[test]
fn spider_skips_all_null_columns_and_rejects_empty() {
    let csv = "a,b,c\n,1,1\n,2,2\n";
    let doms = ColumnDomains::from_csv_strs(&[("s", csv)], &CsvConfig::default()).unwrap();
    assert_eq!(doms.num_attributes(), 2); // col 0 skipped
    let inds = SpiderEngine::discover(&doms, &IndConfig::default()).unwrap();
    assert!(inds
        .iter()
        .all(|i| i.lhs.column_id != 0 && i.rhs.column_id != 0));
    assert_eq!(inds.len(), 2);

    assert!(ColumnDomains::from_csv_strs(&[], &CsvConfig::default()).is_err());
}

#[test]
fn fdep_matches_tane_and_handles_wide_schemas() {
    let csv = "a,b,c,d\n1,10,x,p\n1,10,x,q\n2,20,y,p\n2,20,y,q\n";
    let data = read_csv_str("f", csv, &CsvConfig::default()).unwrap();
    let rel = Relation::from_csv_data(data.clone()).unwrap();
    let tane_fds = TaneEngine::discover(&rel, &TaneConfig::exact()).unwrap();
    let fdep_fds = FdepEngine::discover(&data, usize::MAX).unwrap();
    assert_eq!(fletcher16_json(&tane_fds), fletcher16_json(&fdep_fds));

    // Schema > 64 cols (would UB/overflow C++ FDep shift)
    let n_cols = 70;
    let headers: Vec<String> = (0..n_cols).map(|i| format!("c{i}")).collect();
    let rows: Vec<Vec<String>> = (0..4)
        .map(|r| (0..n_cols).map(|_| format!("v{}", r % 2)).collect())
        .collect();
    let wide = CsvData {
        name: "wide".into(),
        headers,
        rows,
    };
    let wide_fds = FdepEngine::discover(&wide, 1).unwrap();
    assert!(!wide_fds.is_empty());
}

#[test]
fn apriori_discovers_exact_itemsets_and_rules() {
    let csv = "a,b,c\na,b,\na,c,\nb,c,\n";
    let tx = TransactionalData::from_csv_str(
        "tx",
        csv,
        &CsvConfig {
            separator: ',',
            has_header: false,
        },
        TransactionFormat::Tabular {
            first_column_tid: false,
        },
    )
    .unwrap();
    let out = AprioriEngine::discover(
        &tx,
        &AprioriConfig {
            min_support: 0.5,
            min_confidence: 0.6,
        },
    )
    .unwrap();
    // {a,b}, {a,c}, {b,c} each appear 2/4 = 0.5
    assert_eq!(out.frequent_itemsets.len(), 6);
    assert!(out.rules.iter().any(|r| r.lhs == vec!["a"]
        && r.rhs == vec!["b"]
        && (r.confidence - 2.0 / 3.0).abs() < 1e-12));
    assert!(AprioriEngine::discover(
        &tx,
        &AprioriConfig {
            min_support: 1.5,
            min_confidence: 0.5,
        }
    )
    .is_err());
}
