use prost::Message;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const DESCRIPTORS: &str = "protocol/livekit.pb";
    println!("cargo:rerun-if-changed={DESCRIPTORS}");
    let bytes = std::fs::read(DESCRIPTORS)?;
    let descriptors = prost_types::FileDescriptorSet::decode(bytes.as_slice())?;
    prost_build::Config::new().compile_fds(descriptors)?;
    Ok(())
}
