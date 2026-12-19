//! Tests for the newline-delimited transports.

use std::io::Cursor;

use crate::transport::{Frame, MemoryTransport, StdioTransport, Transport};

fn reader(bytes: &[u8], max: usize) -> StdioTransport<Cursor<Vec<u8>>, Vec<u8>> {
    StdioTransport::with_max_line(Cursor::new(bytes.to_vec()), Vec::new(), max)
}

fn message(text: &str) -> Frame {
    Frame::Message(text.to_owned())
}

#[test]
fn lines_become_messages() {
    let mut t = reader(b"one\ntwo\r\nthree", 100);
    assert_eq!(t.read_frame().unwrap(), Some(message("one")));
    assert_eq!(t.read_frame().unwrap(), Some(message("two")));
    assert_eq!(t.read_frame().unwrap(), Some(message("three")));
    assert_eq!(t.read_frame().unwrap(), None);
}

#[test]
fn an_empty_input_is_the_end() {
    assert_eq!(reader(b"", 10).read_frame().unwrap(), None);
}

#[test]
fn blank_lines_are_empty_messages() {
    let mut t = reader(b"\n\nx\n", 10);
    assert_eq!(t.read_frame().unwrap(), Some(message("")));
    assert_eq!(t.read_frame().unwrap(), Some(message("")));
    assert_eq!(t.read_frame().unwrap(), Some(message("x")));
}

#[test]
fn a_line_over_the_limit_is_reported_and_skipped() {
    let mut t = reader(b"0123456789ABC\nok\n", 10);
    assert_eq!(t.read_frame().unwrap(), Some(Frame::Oversized));
    assert_eq!(t.read_frame().unwrap(), Some(message("ok")));
}

#[test]
fn a_line_exactly_at_the_limit_is_accepted() {
    let mut t = reader(b"0123456789\n01234567890\n", 10);
    assert_eq!(t.read_frame().unwrap(), Some(message("0123456789")));
    assert_eq!(t.read_frame().unwrap(), Some(Frame::Oversized));
}

#[test]
fn an_oversized_last_line_without_newline_is_reported() {
    let mut t = reader(b"01234567890123", 10);
    assert_eq!(t.read_frame().unwrap(), Some(Frame::Oversized));
    assert_eq!(t.read_frame().unwrap(), None);
}

#[test]
fn invalid_utf8_is_reported_and_reading_goes_on() {
    let mut t = reader(b"a\xffb\nok\n", 100);
    assert_eq!(t.read_frame().unwrap(), Some(Frame::NotUtf8));
    assert_eq!(t.read_frame().unwrap(), Some(message("ok")));
}

#[test]
fn memory_is_not_bounded_by_a_huge_line() {
    let big = vec![b'x'; 1 << 20];
    let mut t = StdioTransport::with_max_line(
        std::io::BufReader::with_capacity(16, Cursor::new(big)),
        Vec::new(),
        100,
    );
    assert_eq!(t.read_frame().unwrap(), Some(Frame::Oversized));
}

#[test]
fn lines_are_written_with_a_newline_and_flushed() {
    let mut t = reader(b"", 10);
    t.write_line("{\"a\":1}").unwrap();
    t.write_line("{}").unwrap();
    assert_eq!(t.into_writer(), b"{\"a\":1}\n{}\n");
}

#[test]
fn the_default_limit_is_one_mebibyte() {
    let t = StdioTransport::new(Cursor::new(Vec::<u8>::new()), Vec::new());
    assert_eq!(t.max_line(), 1 << 20);
}

#[test]
fn the_memory_transport_replays_and_records() {
    let mut t = MemoryTransport::new(&["a", "b"]);
    assert_eq!(t.read_frame().unwrap(), Some(message("a")));
    t.write_line("out").unwrap();
    assert_eq!(t.read_frame().unwrap(), Some(message("b")));
    assert_eq!(t.read_frame().unwrap(), None);
    assert_eq!(t.output, ["out"]);
}
