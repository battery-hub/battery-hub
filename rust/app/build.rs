// Embeds the Electron app's pre-rendered tray pictures (assets/tray/*.png) into the binary,
// so the Rust app shows exactly the same icons and needs no files beside the .exe.
use std::fmt::Write as _;
use std::path::PathBuf;

// "" is the plain battery; the rest are hub_core::icons::TRAY_KINDS.
const KINDS: [&str; 10] = ["", "mouse-", "keyboard-", "headset-", "controller-", "mic-", "speaker-", "camera-", "pen-", "plug-"];

fn main() {
    let tray_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/tray").canonicalize().expect("assets/tray");
    let mut code = String::from("pub fn tray_png(file: &str) -> Option<&'static [u8]> {\n    match file {\n");
    for kind in KINDS {
        let mut names: Vec<String> = (0..=100).step_by(5).map(|n| n.to_string()).collect();
        names.push("charging".into());
        names.push("offline".into());
        for n in names {
            let file = format!("tray-{kind}{n}.png");
            let path = tray_dir.join(&file);
            assert!(path.exists(), "missing {}", path.display());
            writeln!(code, "        {file:?} => Some(include_bytes!({:?})),", path.display().to_string()).unwrap();
        }
    }
    code.push_str("        _ => None,\n    }\n}\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("tray_images.rs");
    std::fs::write(out, code).unwrap();
    println!("cargo:rerun-if-changed=../../assets/tray");

    tauri_build::build()
}
