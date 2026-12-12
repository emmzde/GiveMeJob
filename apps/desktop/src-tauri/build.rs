// Public builds never read or embed provider keys. Emmy uses runtime credentials only.
fn main() {
    tauri_build::build()
}
