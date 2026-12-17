extern crate alloc;
mod vfs;
use vfs::{DIR, Fs, LINK, REG};
const IMAGE: &[u8] = include_bytes!(concat!(env!("BOARD_BUILD"), "/INITRD.IMG"));
fn mounted() -> Fs<'static> {
    Fs::mount(IMAGE, b"").unwrap()
}
#[test]
fn rejects_broken_archives() {
    for i in [0, 6, 110, IMAGE.len() - 1, IMAGE.len() - 124] {
        let mut bad = IMAGE.to_vec();
        bad[i] = 0xff;
        assert!(Fs::mount(&bad, b"").is_err())
    }
    for n in [0, 1, 109, IMAGE.len() - 1] {
        assert!(Fs::mount(&IMAGE[..n], b"").is_err())
    }
    let mut bad = IMAGE.to_vec();
    bad[110..113].copy_from_slice(b"../");
    assert!(Fs::mount(&bad, b"").is_err());
}
#[test]
fn paths_links_and_rollback() {
    let mut fs = mounted();
    assert_eq!(fs.create(0, b"/", DIR, &[]), Err(-17));
    fs.create(0, b"/tmp/vfs/", DIR, &[]).unwrap();
    fs.create(0, b"/tmp/vfs/deep", DIR, &[]).unwrap();
    let tmp = fs.walk(0, b"/tmp", true).unwrap();
    assert_eq!(fs.walk(tmp, b"../../..", true), Ok(0));
    let f = fs.create(tmp, b"a", REG, &[]).unwrap();
    fs.create(tmp, b"b", LINK, b"a").unwrap();
    assert_eq!(fs.walk(tmp, b"b", true), Ok(f));
    assert_eq!(fs.rename(tmp, b"a", tmp, b"b"), Err(-17));
    assert_eq!(fs.walk(tmp, b"a", true), Ok(f));
    fs.create(tmp, b"x", LINK, b"x").unwrap();
    assert_eq!(fs.walk(tmp, b"x", true), Err(-40));
    assert_eq!(fs.open(0, 0, b"/bin/sh", 1, 0), Err(-30));
}
#[test]
fn shared_offsets_cloexec_and_unlink() {
    let mut fs = mounted();
    let a = fs.open(0, 0, b"/tmp/f", 66, 0o666).unwrap() as u64;
    let file = fs.ctx[0].fd(a).unwrap().clone();
    fs.write(&file, b"abcdef").unwrap();
    file.pos.set(0);
    let b = fs.ctx[0].dup(a, 10, false, true).unwrap() as u64;
    fs.ctx[1] = fs.ctx[0].clone();
    let mut buf = [0; 2];
    fs.read(fs.ctx[1].fd(b).unwrap(), &mut buf).unwrap();
    assert_eq!(&buf, b"ab");
    fs.read(&file, &mut buf).unwrap();
    assert_eq!(&buf, b"cd");
    fs.ctx[1].exec();
    assert!(fs.ctx[1].fd(b).is_err());
    assert!(fs.ctx[0].fd(b).is_ok());
    fs.unlink(0, b"/tmp/f", false).unwrap();
    assert_eq!(fs.walk(0, b"/tmp/f", true), Err(-2));
    fs.read(&file, &mut buf).unwrap();
    assert_eq!(&buf, b"ef");
}
#[test]
fn truncate_and_exhaust() {
    let mut fs = mounted();
    let a = fs.open(0, 0, b"/tmp/f", 66, 0o600).unwrap() as u64;
    let file = fs.ctx[0].fd(a).unwrap().clone();
    fs.write(&file, &[1; 8193]).unwrap();
    fs.open(0, 0, b"/tmp/f", 513, 0).unwrap();
    assert_eq!(fs.size(file.node), 0);
    while fs.ctx[0].dup(a, 0, false, false).is_ok() {}
    assert_eq!(fs.open(0, 0, b"/tmp/new", 66, 0), Err(-24));
    assert_eq!(fs.walk(0, b"/tmp/new", true), Err(-2));
}
#[test]
fn devfs_and_directory() {
    let mut fs = mounted();
    let mut buf = [1; 32];
    let fd = fs.open(0, 0, b"/dev/zero", 0, 0).unwrap();
    assert_eq!(fs.read(fs.ctx[0].fd(fd as u64).unwrap(), &mut buf), Ok(32));
    assert_eq!(buf, [0; 32]);
    let fd = fs.open(0, 0, b"/dev/null", 2, 0).unwrap();
    let f = fs.ctx[0].fd(fd as u64).unwrap().clone();
    assert_eq!(fs.write(&f, b"abc"), Ok(3));
    assert_eq!(fs.read(&f, &mut buf), Ok(0));
    let fd = fs.open(0, 0, b"/proc/self", 0x10000, 0).unwrap();
    let f = fs.ctx[0].fd(fd as u64).unwrap();
    assert_eq!(fs.dents(f, &mut buf[..8]), Err(-22));
    assert_eq!(fs.dents(f, &mut buf), Ok(24));
    assert_eq!(&buf[19..24], b"maps\0");
}
