//! Sets the linker flags a Node.js addon needs (on macOS, Node's symbols are found at load time).

fn main() {
    napi_build::setup();
}
