// Bundled native plugins. Rust pulls their dependencies into the final
// link. Only the ABI entry points are renamed, in temporary rlib copies.
extern crate mumble_friends;
extern crate mumble_live_doc;
unsafe extern "C" {
    fn fx_friends_version()->u32;
    fn fx_live_doc_version()->u32;
    static fx_friends_header:u8;
    static fx_live_doc_header:u8;
}
fn exports(name:&[u8],version:unsafe extern "C" fn()->u32,header:*const u8)->Option<*const ()>{
    match name{
        b"__mumble_plugin_abi_version"=>Some(version as *const ()),
        b"_1as_0lib_1header_0root_bmodule_bloader"=>Some(header.cast()),
        _=>None,
    }
}
fn friends(name:&[u8])->Option<*const ()>{
    exports(name,fx_friends_version,&raw const fx_friends_header)
}
fn live_doc(name:&[u8])->Option<*const ()>{
    exports(name,fx_live_doc_version,&raw const fx_live_doc_header)
}
fn install_bundled(){
    use std::{fs,path::Path};
    fs::create_dir_all("/plugins").unwrap();
    // Discovery files identify prelinked code. Never map uploaded bytes.
    let marker=b"Ferrix static plugin v1\n";
    for (path,resolve) in [
        ("/plugins/libmumble_friends.so",friends as fn(&[u8])->Option<*const ()>),
        ("/plugins/libmumble_live_doc.so",live_doc)
    ]{
        if !Path::new(path).try_exists().unwrap(){fs::write(path,marker).unwrap();}
        assert_eq!(fs::read(path).unwrap(),marker);
        // SAFETY: the two resolvers expose the unmodified macro-generated
        // ABI probe and LibHeader from exactly one pinned archive each.
        unsafe{libloading::register_ferrix_library(path,resolve).unwrap()}
    }
    if !Path::new("/server.toml").try_exists().unwrap(){
        fs::write("/server.toml",b"[services.plugins.options]\nplugins_dir = \"/plugins\"\n\"plugin.fancy-live-doc.public_url\" = \"wss://live.ferrix-os.org:64740\"\n").unwrap();
    }
}
