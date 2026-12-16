#!/bin/bash
set -euo pipefail
export RUSTC_BOOTSTRAP=1
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d "$W/catalog.XXXXXXXX")
cd "$tmp"
export TMPDIR="$tmp"
gcc -Wall -Werror -include stddef.h -include stdint.h -include sqlite3.h -c "$here/catalog.c" -o catalog.o
cat > check.rs <<'RUST'
#![feature(core_io_borrowed_buf,borrowed_buf_init)]
#![allow(dead_code)]
fn unsupported<T>()->std::io::Result<T>{Err(std::io::ErrorKind::Unsupported.into())}
RUST
sed -e '1d;s/crate::/std::/g; /    sys::{/,/^    },/c\    time::{SystemTime,UNIX_EPOCH},' -e 's/checked_add_duration(\&Duration/checked_add(Duration/;s/sub_time(\&UNIX_EPOCH)/duration_since(UNIX_EPOCH)/' "$here/ferrix-fs.rs" >>check.rs
cat >>check.rs <<'RUST'
fn rw(path:&str)->File{
 let mut o=OpenOptions::new();o.read(true);o.write(true);o.create(true);
 File::open(Path::new(path),&o).unwrap()
}
fn bytes(f:&File)->Vec<u8>{
 f.seek(SeekFrom::Start(0)).unwrap();
 let mut out=vec![0;8192];let n=f.read(&mut out).unwrap();out.truncate(n);out
}
fn main(){
 let p=Path::new("/server/config");
 if std::env::args().nth(1).unwrap()=="recover"{
 assert_eq!(bytes(&rw("server/config")),b"toml\0test");
 assert_eq!(readdir(Path::new("/server")).unwrap().count(),2);
 let rows=bytes(&rw("/server/append"));assert_eq!(rows.len(),128);
 for i in 0..4{assert_eq!(rows.iter().filter(|&&b|b==i).count(),32)}
 remove_dir_all(Path::new("/server")).unwrap();
 assert!(!exists(p).unwrap());println!("PASS restart, binary data, concurrent append, recursive removal");return
 }
 DirBuilder::new().mkdir(Path::new("server")).unwrap();
 let old=rw("server/config");old.write(b"old").unwrap();
 let new=rw("/server/tmp");new.write(b"toml").unwrap();
 new.seek(SeekFrom::Start(5)).unwrap();new.write(b"test").unwrap();
 rename(Path::new("server/tmp"),p).unwrap();
 assert_eq!(bytes(&old),b"old");
 let other=rw("/server/./config");
 assert_eq!(bytes(&other),b"toml\0test");
 new.lock_shared().unwrap();assert!(matches!(other.try_lock(),Err(TryLockError::WouldBlock)));
 other.try_lock_shared().unwrap();other.unlock().unwrap();new.unlock().unwrap();
 other.try_lock().unwrap();other.unlock().unwrap();
 let jobs:Vec<_>=(0..4).map(|i|std::thread::spawn(move||{
 let mut o=OpenOptions::new();o.append(true);o.create(true);
 let file=File::open(Path::new("server/append"),&o).unwrap();
 for _ in 0..32{file.write(&[i]).unwrap();}
 })).collect();for j in jobs{j.join().unwrap()}
 assert!(rename(Path::new("server"),Path::new("server/subdir")).is_err());
 assert_eq!(rw("/server/append").file_attr().unwrap().len,128);
 println!("PASS atomic replacement, sparse write, lock exclusion, directory cycle rejection");
 edit(6,0,"",false,0).unwrap();
 edit(4,with(|fs|fs.id("/server/config")).unwrap(),"",false,0).unwrap();
 std::process::exit(0)
}
RUST
rustc --edition 2024 check.rs -C link-arg=catalog.o -C link-arg=-lsqlite3
./check write
./check recover
python3 - <<'PY'
import sqlite3
c=sqlite3.connect('fx-catalog.db')
assert c.execute('pragma integrity_check').fetchone()==('ok',)
assert c.execute('select name from files').fetchall()==[('/',)]
print('PASS independent SQLite integrity and orphan reclamation')
PY
