const FILES: &[&str] = &[
    "net",
    "web",
    "signer",
    "fg-lode",
    "starling-block-v1",
    "starling-runtime",
    "starling-blk",
    "starling-counter",
    "fg-identity",
    "lode-id",
    "test-fault",
];
struct RestartCatalog {
    image: super::first_image::RestartImage,
    files: [Option<alloc::vec::Vec<u8>>; FILES.len()],
    _owner: Arc<job::Job>,
}
static CACHE: ferrix_sync::Once<RestartCatalog> = ferrix_sync::Once::new();

fn boot_file<T>(name: &[u8], read: impl FnOnce(&[u8]) -> T) -> Option<T> {
    let index = FILES.iter().position(|f| f.as_bytes() == name)?;
    CACHE.get()?.files[index].as_deref().map(read)
}

fn stage_catalog(bytes: &[u8], owner: Arc<job::Job>) -> Result<RestartCatalog, &'static str> {
    let mut files = core::array::from_fn(|_| None);
    let mut remaining = 4usize * 1024 * 1024;
    let mut image = None;
    for file in ferrix_cpio::Archive::new(bytes).entries() {
        let f = file.map_err(|_| "invalid archive")?;
        if !f.is_file() || !f.is_safe_path() {
            return Err("invalid file");
        }
        if f.name == "native-app" && image.is_none() {
            image = Some(super::first_image::RestartImage::stage(f.data)?);
            continue;
        }
        let i = FILES
            .iter()
            .position(|&n| n == f.name)
            .ok_or("unexpected file")?;
        if files[i].is_some() {
            return Err("duplicate file");
        }
        remaining = remaining.checked_sub(f.data.len()).ok_or("catalog size")?;
        files[i] = Some(fallible::try_to_vec(f.data).map_err(|_| "catalog allocation")?);
    }
    if files[..8].iter().any(Option::is_none) {
        return Err("missing file");
    }
    Ok(RestartCatalog {
        image: image.ok_or("missing app")?,
        files,
        _owner: owner,
    })
}

// Single boot supervisor. Finish the owned snapshot before publication.
// Sealing and reclamation run after dropping the archive lock.
fn prepare_cache() -> Result<(), &'static str> {
    use crate::object::quota::Resource;
    if CACHE.get().is_some() || !volume_mode() || option_env!("FERRIX_STARLING_STORE") != Some("1")
    {
        return Err("invalid cache mode");
    }
    let before = mm::free_frames();
    let owner = job::root()
        .new_child_as(true, true)
        .map_err(|_| "image job")?;
    if !owner.set_limit(Resource::Memory, 64 * 1024 * 1024)
        || !owner.set_limit(Resource::Objects, 4)
    {
        return Err("image limits");
    }
    let saved = sched::running_group();
    let target = owner.quota_index();
    sched::set_current_group(target);
    let result = (|| {
        if sched::running_group() != target {
            return Err("image group");
        }
        let catalog = mm::with_initrd(|a| stage_catalog(a, owner)).ok_or("missing archive")??;
        catalog.image.seal()?;
        Ok(catalog)
    })();
    sched::set_current_group(saved);
    if sched::running_group() != saved {
        return Err("restore group");
    }
    let catalog = result?;
    let staged = mm::free_frames();
    let _ = CACHE.call_once(|| catalog);
    let returned = mm::give_back_initrd().ok_or("archive release")?;
    crate::println!(
        "  IMG-CACHE ready KiB before={} staged={} returned={} free={}",
        before * 4,
        staged * 4,
        returned.frames * 4,
        mm::free_frames() * 4
    );
    Ok(())
}
