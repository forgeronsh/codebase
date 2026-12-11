use super::{TooLong, cost, split};

fn files(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// The budget that holds exactly `fixed` and `count` files of `name`'s size.
fn budget_for(fixed: usize, name: &str, count: usize) -> usize {
    fixed + count * cost(name)
}

#[test]
fn a_list_that_fits_is_one_batch_in_the_order_given() {
    let list = files(&["b.ts", "a.ts", "c.ts"]);
    let budget = budget_for(100, "a.ts", 3);
    let batches = split(100, &list, budget).unwrap();
    assert_eq!(batches, vec![vec!["b.ts", "a.ts", "c.ts"]]);
}

#[test]
fn a_list_past_the_budget_is_cut_in_path_order_into_the_fewest_batches() {
    let list = files(&["e.ts", "b.ts", "d.ts", "a.ts", "c.ts"]);
    let budget = budget_for(100, "a.ts", 3);
    let batches = split(100, &list, budget).unwrap();
    assert_eq!(
        batches,
        vec![vec!["a.ts", "b.ts", "c.ts"], vec!["d.ts", "e.ts"]]
    );
}

#[test]
fn every_file_is_in_exactly_one_batch_and_every_batch_fits() {
    let list: Vec<String> = (0..500)
        .map(|n| format!("src/dir{}/file{n}.ts", n % 7))
        .collect();
    let budget = 3000;
    let fixed = 120;
    let batches = split(fixed, &list, budget).unwrap();
    let mut seen: Vec<&str> = batches.iter().flatten().copied().collect();
    seen.sort_unstable();
    let mut expected: Vec<&str> = list.iter().map(String::as_str).collect();
    expected.sort_unstable();
    assert_eq!(seen, expected);
    for batch in &batches {
        let used: usize = fixed + batch.iter().map(|file| cost(file)).sum::<usize>();
        assert!(used <= budget, "a batch costs {used} of {budget}");
    }
    // Fewest: with one batch fewer, the total could not fit.
    let total: usize = fixed + list.iter().map(|file| cost(file)).sum::<usize>();
    assert!(batches.len() * (budget - fixed) >= total - fixed);
}

#[test]
fn a_file_that_alone_passes_the_budget_is_named() {
    let list = files(&["a.ts", "a/very/long/path/that/cannot/fit.ts", "b.ts"]);
    let budget = 100 + cost("a.ts") * 2;
    let error = split(100, &list, budget).unwrap_err();
    assert_eq!(error.file, "a/very/long/path/that/cannot/fit.ts");
    assert_eq!(
        error,
        TooLong {
            file: "a/very/long/path/that/cannot/fit.ts",
            cost: 100 + cost("a/very/long/path/that/cannot/fit.ts"),
        }
    );
}

#[test]
fn a_fixed_part_that_alone_fills_the_budget_leaves_no_room_for_a_file() {
    let list = files(&["a.ts"]);
    assert!(split(1000, &list, 1000).is_err());
}

#[test]
fn a_file_that_exactly_fills_the_budget_fits() {
    let list = files(&["a.ts"]);
    let batches = split(100, &list, 100 + cost("a.ts")).unwrap();
    assert_eq!(batches.len(), 1);
}
