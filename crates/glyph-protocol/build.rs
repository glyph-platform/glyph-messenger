fn main() {
    capnpc::CompilerCommand::new()
        .src_prefix("schemas")
        .file("schemas/glyph.capnp")
        .run()
        .expect("compiling glyph Cap'n Proto schemas");
}
