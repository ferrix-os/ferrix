use super::*;

#[test]
fn manifest_keeps_order_width_duplicates_and_embedded_nuls() {
    let names = Catalog::names::<3>(b"\na\nlong\nabc\na\0b\na\n");
    assert!(names.eq([*b"a\0\0", *b"abc", *b"a\0b", *b"a\0\0"]));
    assert_eq!(Catalog::name_bytes(b"a\0b"), b"a");
    assert_eq!(Catalog::name_bytes(b"abc"), b"abc");
}

#[test]
fn restart_reads_every_piece_in_order_or_fails() {
    let mut calls = 0;
    let hash = Catalog::fingerprint(
        b"a",
        &[1, 2],
        &[2, 1],
        1024,
        |&image, page, offset, piece| {
            let n = calls;
            assert_eq!(
                (image, page, offset),
                (1 + n / 4, (n as u64 / 2) % 2, n % 2 * 512)
            );
            piece.fill(image as u8);
            calls += 1;
            Some(())
        },
    );
    assert_eq!(calls, 6);
    assert_eq!(
        hash,
        Some(fnv(fnv(0xaf63_dc4c_8601_ec8c, &[1; 2048]), &[2; 1024]))
    );
    assert_eq!(
        Catalog::fingerprint(b"", &[()], &[1], 4096, |_, _, _, _| None),
        None
    );
}
