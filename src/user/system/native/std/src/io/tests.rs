use super::*;

#[test]
fn cursor_overwrites_and_zero_fills_gaps() {
    let mut cursor = Cursor::new(b"abc".to_vec());
    let _ = cursor.seek(SeekFrom::Start(1)).unwrap();
    cursor.write_all(b"XY").unwrap();
    let _ = cursor.seek(SeekFrom::End(1)).unwrap();
    cursor.write_all(b"!").unwrap();
    cursor.rewind().unwrap();
    let mut bytes = [0; 5];
    cursor.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"aXY\0!");
    assert_eq!(
        cursor.read_exact(&mut [0]).unwrap_err().kind(),
        ErrorKind::UnexpectedEof
    );
}

#[test]
fn cursor_refuses_impossible_positions() {
    let mut cursor = Cursor::new(Vec::new());
    assert!(cursor.seek(SeekFrom::Current(-1)).is_err());
    cursor.set_position(u64::MAX);
    assert!(cursor.seek(SeekFrom::Current(1)).is_err());
    assert!(cursor.write(b"x").is_err());
    assert!(cursor.into_inner().is_empty());
}

#[test]
fn split_lines_across_small_buffers() {
    for len in 1..16 {
        let source = BufReader::with_capacity(len, "αβ\r\nline\n\nend".as_bytes());
        let lines = source.lines().collect::<Result<Vec<_>>>().unwrap();
        assert_eq!(lines, ["αβ", "line", "", "end"]);
    }
}

#[test]
fn utf8_error_leaves_output_unchanged() {
    let mut output = String::from("prefix");
    let mut input = &b"bad\xff"[..];
    assert_eq!(
        input.read_to_string(&mut output).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    assert_eq!(output, "prefix");
}

#[test]
fn chain_take_and_copy_stop_at_the_limit() {
    let mut reader = b"abc".as_slice().chain(b"def".as_slice()).take(5);
    let mut output = Vec::new();
    assert_eq!(copy(&mut reader, &mut output).unwrap(), 5);
    assert_eq!(&output, b"abcde");
    assert_eq!(reader.limit(), 0);
}

#[test]
fn a_full_sink_refuses_the_tail() {
    let mut dest = [0; 3];
    assert_eq!(
        dest.as_mut_slice().write_all(b"abcd").unwrap_err().kind(),
        ErrorKind::WriteZero
    );
    assert_eq!(&dest, b"abc");
}

#[test]
fn buffered_log_keeps_a_partial_utf8_sequence() {
    let mut line = stdio::LineBuffer::new();
    let mut text = String::new();
    let mut emit = |part: &str| text.push_str(part);
    line.write("abc💡xyz".as_bytes(), 4, &mut emit);
    line.flush(&mut emit);
    assert_eq!(text, "abc💡xyz");
}
