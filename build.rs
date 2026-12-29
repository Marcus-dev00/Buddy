fn main() {
    println!("cargo:rerun-if-changed=res/app.rc");
    println!("cargo:rerun-if-changed=res/app.manifest");
    println!("cargo:rerun-if-changed=res/buddy.ico");
    #[cfg(target_os = "windows")]
    {
        embed_resource::compile("res/app.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
