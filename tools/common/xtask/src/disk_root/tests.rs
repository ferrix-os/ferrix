use super::*;

/// A system in small: a program the kernel starts, a driver, a program of the
/// system's, and a file bigger than one extent of the page cache's writeback.
fn system() -> Vec<u8> {
    let big: Vec<u8> = (0..3_000_000_u32).map(|at| (at % 251) as u8).collect();
    initramfs::plain(
        &[
            ".",
            "bin",
            "dev",
            "etc",
            "etc/ferrix",
            "lib",
            "lib/drivers",
            "sbin",
        ],
        &[
            ("sbin/linuxd", 0o755, b"a server"),
            ("lib/drivers/MANIFEST", 0o644, b"blk\n"),
            ("etc/ferrix/partitions", 0o644, b"rows"),
            ("etc/passwd", 0o644, b"root"),
            ("bin/big", 0o755, &big),
            ("sbinary", 0o644, b"not in sbin"),
        ],
    )
    .unwrap()
}

#[test]
fn the_boot_archive_holds_what_starts_the_root_and_no_more() {
    let small = boot_archive(&system()).unwrap();
    let names: Vec<&str> = initramfs::entries(&small)
        .unwrap()
        .iter()
        .map(|entry| entry.name)
        .collect();
    for name in [
        "sbin/linuxd",
        "lib/drivers/MANIFEST",
        "etc/ferrix/partitions",
        "etc",
        "dev",
    ] {
        assert!(names.contains(&name), "{name} is not in {names:?}");
    }
    for name in ["bin", "bin/big", "etc/passwd", "sbinary"] {
        assert!(!names.contains(&name), "{name} is in {names:?}");
    }
}

/// The volume read back by a second mount: every file as the archive has it,
/// owned as the archive says whoever runs this, and the stamp the kernel
/// would compare; and `btrfs check`, where there is one, finds no fault.
#[test]
fn a_disk_s_root_holds_the_system_and_its_stamp() {
    let directory = std::env::temp_dir().join(format!("ferrix-disk-root-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let (esp, out) = (directory.join("esp"), directory.join("disk"));
    std::fs::write(&esp, vec![0_u8; 1 << 20]).unwrap();
    let system = system();
    let region = lay_out(&out, &esp, 512 << 20).unwrap();
    let _ = fill(&out, &region, &system, b"the archive carried").unwrap();
    check(&out, &region, Arch::X86_64).unwrap();

    let volume = Volume {
        file: Arc::new(Mutex::new(
            OpenOptions::new()
                .read(true)
                .write(true)
                .open(&out)
                .unwrap(),
        )),
        region,
    };
    let mounted = RwBtrfs::mount(
        volume,
        0,
        Arc::new(HeapStorage::new(region.length)),
        Arc::new(Still),
        &SpinParker,
        |_| {},
    )
    .unwrap();
    let ns = Namespace::new(mounted, Arc::new(SpinParker));
    let ctx = ns.context();
    let read = |path: &str| {
        let at = ns.resolve(&ctx, None, path.as_bytes(), true).unwrap();
        let inode = at.inode().unwrap();
        let about = inode.metadata();
        let mut bytes = vec![0_u8; about.size as usize];
        let mut done = 0;
        while done < bytes.len() {
            let read = inode.read_at(done as u64, &mut bytes[done..]).unwrap();
            assert!(read > 0, "{path} ends at {done}");
            done += read;
        }
        assert_eq!((about.uid, about.gid), (0, 0), "{path}");
        bytes
    };
    for entry in initramfs::entries(&system).unwrap() {
        if !entry.data.is_empty() {
            assert!(
                read(&format!("/{}", entry.name)) == entry.data,
                "{}",
                entry.name
            );
        }
    }
    let stamp = read("/.ferrix-initramfs");
    assert_eq!(stamp, stamp_of_the_kernel(b"the archive carried"));
    std::fs::remove_dir_all(&directory).unwrap();
}

/// The stamp as `root_disk.rs` writes it, said again: its format is the
/// kernel's to change.
fn stamp_of_the_kernel(archive: &[u8]) -> Vec<u8> {
    format!("{:x} {:08x}\n", archive.len(), crc32c(archive)).into_bytes()
}

#[test]
fn a_disk_too_small_for_its_partitions_is_refused() {
    let directory = std::env::temp_dir().join(format!("ferrix-disk-small-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let esp = directory.join("esp");
    std::fs::write(&esp, vec![0_u8; 4 << 20]).unwrap();
    let refused = lay_out(&directory.join("disk"), &esp, 5 << 20).unwrap_err();
    assert!(refused.to_string().contains("hold no root"), "{refused}");
    std::fs::remove_dir_all(&directory).unwrap();
}

/// `path`, open to read and write.
fn open(path: &Path) -> File {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap()
}

/// A disk is taken away only when that is asked for, and the root `run` keeps
/// and one something else writes never.
#[test]
fn an_old_disk_stays_unless_it_is_to_be_replaced() {
    let directory = std::env::temp_dir().join(format!("ferrix-disk-old-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let (disk, kept) = (directory.join("disk"), directory.join("root.img"));
    make_way(&disk, false, &kept).unwrap();
    std::fs::write(&disk, vec![1_u8; 4096]).unwrap();
    std::fs::write(&kept, vec![2_u8; 4096]).unwrap();
    let refused = make_way(&disk, false, &kept).unwrap_err().to_string();
    assert!(refused.contains("--reset-root replaces it"), "{refused}");
    let roundabout = directory.join(".").join("root.img");
    let refused = make_way(&roundabout, true, &kept).unwrap_err().to_string();
    assert!(refused.contains("the root `run` keeps"), "{refused}");
    assert_eq!(std::fs::read(&disk).unwrap(), vec![1_u8; 4096]);
    assert_eq!(std::fs::read(&kept).unwrap(), vec![2_u8; 4096]);

    // The rest asks `qemu-io`, which a machine that only builds may lack.
    if Command::new("qemu-io").arg("--version").output().is_err() {
        assert!(make_way(&disk, true, &kept).is_err(), "not known free");
        assert!(disk.exists());
    } else {
        let held = Held::take(&disk).unwrap();
        let refused = make_way(&disk, true, &kept).unwrap_err().to_string();
        assert!(refused.contains("another xtask"), "{refused}");
        assert!(refresh(&disk, &[], &[]).is_err());
        assert!(disk.exists());
        drop(held);
        make_way(&disk, true, &kept).unwrap();
        assert!(!disk.exists());
    }
    std::fs::remove_dir_all(&directory).unwrap();
}

/// A development key among the files that go on the volume alone is refused, as
/// one in the initramfs is: the boot archive does not hold them.
#[test]
fn a_development_key_on_the_volume_is_refused() {
    let key = signing::a_development_key();
    let planted = initramfs::plain(
        &["."],
        &[("sbin/init", 0o755, b"init"), ("etc/key", 0o644, &key)],
    )
    .unwrap();
    assert!(refuse_keys(&system()).is_ok());
    assert!(refuse_keys(&planted).is_err());
    let small = boot_archive(&planted).unwrap();
    assert!(signing::refuse_in_image(&[], &small).is_ok());
}

/// A kept root: a second system over it changes what the system carries and
/// leaves what a user put there, and the same one again writes nothing.
#[test]
fn a_kept_root_takes_a_new_system_and_keeps_a_user_s_files() {
    let path = std::env::temp_dir().join(format!("ferrix-kept-root-{}", std::process::id()));
    let file = File::create(&path).unwrap();
    file.set_len(512 << 20).unwrap();
    let region = Region {
        start: 0,
        length: 512 << 20,
    };
    let one = initramfs::plain(
        &["."],
        &[("motd", 0o644, b"one"), ("mine", 0o644, b"user's")],
    );
    assert_eq!(fill(&path, &region, &one.unwrap(), b"a").unwrap(), 9);
    let two = initramfs::plain(&["."], &[("motd", 0o644, b"second")]).unwrap();
    assert_eq!(refresh_held(open(&path), &two, b"b").unwrap(), 6);
    assert_eq!(
        refresh_held(open(&path), &two, b"b").unwrap(),
        0,
        "it has it already"
    );
    assert_eq!(
        refresh_held(open(&path), &two, b"c").unwrap(),
        0,
        "only the kernel's stamp"
    );

    let mounted = RwBtrfs::mount(
        Volume {
            file: Arc::new(Mutex::new(
                OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&path)
                    .unwrap(),
            )),
            region,
        },
        0,
        Arc::new(HeapStorage::new(region.length)),
        Arc::new(Still),
        &SpinParker,
        |_| {},
    )
    .unwrap();
    let ns = Namespace::new(mounted, Arc::new(SpinParker));
    let ctx = ns.context();
    for (name, holds) in [
        (&b"/motd"[..], &b"second"[..]),
        (b"/mine", b"user's"),
        (STAMP, stamp(b"c").as_bytes()),
    ] {
        let mut bytes = [0_u8; 64];
        let inode = ns.resolve(&ctx, None, name, true).unwrap().inode().unwrap();
        let read = inode.read_at(0, &mut bytes).unwrap();
        assert_eq!(&bytes[..read], holds);
    }
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn a_root_in_memory_is_seen_among_the_kernel_options() {
    let with = |options: &[&str]| {
        asks_for_memory(&Args {
            kernel_options: options.iter().map(|&option| option.to_owned()).collect(),
            ..Args::default()
        })
    };
    assert!(!with(&[]));
    assert!(with(&["ferrix.root=tmpfs"]));
    assert!(with(&["ferrix.checks=skip ferrix.root=tmpfs"]));
    assert!(!with(&["ferrix.root=btrfs"]));
    // The first of two, as the kernel takes it.
    assert!(with(&["ferrix.root=tmpfs", "ferrix.root=btrfs"]));
}
