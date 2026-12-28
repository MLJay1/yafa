//! Gives the Windows program its icon.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon/yafa.ico");
    #[cfg(windows)]
    embed_resource::compile("../../assets/icon/yafa.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("the program icon can be built in");
}
