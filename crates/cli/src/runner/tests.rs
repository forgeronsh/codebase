use std::io::{self, Read};

use super::read_bounded;

#[test]
fn a_reader_without_end_is_read_up_to_the_limit_only() {
    // `io::repeat` never ends: reading it all would never return.
    let read = read_bounded(io::repeat(b'x'), 1000).unwrap();
    assert!(read.over, "the limit is passed");
    assert!(read.bytes.len() <= 1000, "held {} bytes", read.bytes.len());
    assert!(
        read.bytes.capacity() <= 1000,
        "reserved {} bytes",
        read.bytes.capacity()
    );
}

#[test]
fn output_at_the_limit_is_kept_whole() {
    let read = read_bounded(io::repeat(b'x').take(1000), 1000).unwrap();
    assert!(!read.over);
    assert_eq!(read.bytes.len(), 1000);

    let read = read_bounded(io::repeat(b'x').take(1001), 1000).unwrap();
    assert!(read.over);
}
