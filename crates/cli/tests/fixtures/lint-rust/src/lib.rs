//! The three Rust defects of spike 01: an unused variable, a comparison with a boolean
//! literal, and a `&Vec` argument.

pub fn unused() -> u32 {
    let spare = 1;
    2
}

pub fn compare(flag: bool) -> bool {
    flag == true
}

pub fn total(values: &Vec<u32>) -> u32 {
    values.iter().sum()
}

#[cfg(test)]
mod tests {
    #[test]
    fn compares() {
        assert!(super::compare(true));
    }
}
