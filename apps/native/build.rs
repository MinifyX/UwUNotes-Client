fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("uwunotes.rc", embed_resource::NONE)
            .manifest_required()
            .expect("the icon resource compiles");
    }
}
