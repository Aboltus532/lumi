fn main() {
    // The plugin protocol, compiled without an external protoc.
    println!("cargo:rerun-if-changed=proto/astra/plugin.proto");
    let fds = protox::compile(["proto/astra/plugin.proto"], ["proto/astra"]).expect("plugin.proto must compile");
    tonic_build::configure()
        .build_server(true)
        .build_client(true)
        .compile_fds(fds)
        .expect("plugin.proto codegen");
    tauri_build::build()
}
