//! Generates the protobuf messages and the `Hub` service from the crate's own copy of
//! `proto/shruti/v1/shruti.proto` (so the crate can be packaged; `cargo xtask check` keeps it the
//! same as the published one), with the `protoc` this build brings along; and the file's
//! descriptor, for gRPC reflection.

use std::error::Error;
use std::io::Write;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("proto");
    let file = root.join("shruti/v1/shruti.proto");
    writeln!(
        std::io::stdout(),
        "cargo:rerun-if-changed={}",
        file.display()
    )?;
    let out = PathBuf::from(std::env::var("OUT_DIR")?);
    let mut config = prost_build::Config::new();
    let _same = config.protoc_executable(protoc_bin_vendored::protoc_bin_path()?);
    tonic_prost_build::configure()
        .build_transport(false)
        .file_descriptor_set_path(out.join("shruti_descriptor.bin"))
        .compile_with_config(config, &[file], &[root])?;
    Ok(())
}
