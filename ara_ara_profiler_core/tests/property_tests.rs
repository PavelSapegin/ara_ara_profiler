use std::collections::HashSet;

use ara_ara_profiler_core::algorithms::ucc::verify_ucc;
use ara_ara_profiler_core::prelude::*;
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(50))]

    #[test]
    fn hyucc_returns_exact_minimal_uccs(
        rows in prop::collection::vec(prop::collection::vec(0u32..3, 5), 2..20)
    ) {
        let n_cols = 5;
        let headers: Vec<String> = (0..n_cols).map(|i| format!("c{i}")).collect();
        let str_rows: Vec<Vec<String>> = rows
            .iter()
            .map(|r| r.iter().map(ToString::to_string).collect())
            .collect();
        let rel = Relation::from_csv_data(CsvData {
            name: "p".into(),
            headers,
            rows: str_rows,
        }).unwrap();
        let uccs = HyUccEngine::discover(&rel).unwrap();

        // 1. Soundness & minimality of every returned UCC
        for u in &uccs {
            prop_assert!(verify_ucc(&rel, &u.cols), "Non-unique UCC: {u}");
            for drop_c in u.cols.iter() {
                let mut smaller = u.cols.clone();
                smaller.remove(drop_c);
                prop_assert!(!verify_ucc(&rel, &smaller), "Non-minimal UCC: {u}");
            }
        }
        // 2. Completeness against brute-force over all 2^5 - 1 non-empty subsets
        for mask in 1u32..(1u32 << n_cols) {
            let mut cs = ColSet::empty(n_cols);
            for b in 0..n_cols {
                if (mask >> b) & 1 != 0 {
                    cs.insert(b);
                }
            }
            if verify_ucc(&rel, &cs) {
                prop_assert!(
                    uccs.iter().any(|u| u.cols.is_subset_of(&cs)),
                    "Missing UCC covering {cs}"
                );
            }
        }
    }

    #[test]
    fn spider_exact_inds_match_set_inclusion(
        rows in prop::collection::vec(prop::collection::vec(0u32..4, 4), 1..25)
    ) {
        let n_cols = 4;
        let headers: Vec<String> = (0..n_cols).map(|i| format!("c{i}")).collect();
        let str_rows: Vec<Vec<String>> = rows
            .iter()
            .map(|r| r.iter().map(|v| format!("v{v}")).collect())
            .collect();
        let data = CsvData { name: "s".into(), headers, rows: str_rows };
        let doms = ColumnDomains::from_csv_datasets(&[data]).unwrap();
        let inds = SpiderEngine::discover(&doms, &IndConfig::default()).unwrap();
        let sets: Vec<HashSet<u32>> = (0..n_cols)
            .map(|c| rows.iter().map(|r| r[c]).collect())
            .collect();

        for a in 0..n_cols {
            for b in 0..n_cols {
                if a == b { continue; }
                let expected = sets[a].is_subset(&sets[b]);
                let found = inds.iter().any(|i| i.lhs.column_id == a && i.rhs.column_id == b);
                prop_assert_eq!(found, expected, "IND {} -> {} mismatch", a, b);
            }
        }
    }
}
