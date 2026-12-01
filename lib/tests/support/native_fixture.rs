//! Compile the shared header-based C fixture for an explicit native target.
use std::path::{Path, PathBuf};

pub fn compile(
    dir: &Path,
    name: &str,
    version: &str,
    extra: &[(&str, &str)],
    target: &str,
) -> PathBuf {
    // Also used by maintained extension crates exercising the SDK host.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|path| {
            path.join("extension-abi/include/ga4gh_extension.h")
                .is_file()
        })
        .expect("workspace C fixture header");
    let output = dir.join(format!("{name}-{version}{}", std::env::consts::DLL_SUFFIX));
    let mut build = cc::Build::new();
    build
        .cargo_metadata(false)
        .host(target)
        .target(target)
        .opt_level(0)
        .out_dir(dir);
    let compiler = build.get_compiler();
    let mut command = compiler.to_command();
    if compiler.is_like_msvc() {
        command.args(["/LD", "/W4"]);
        command.arg(format!("/Fe:{}", output.display()));
        command.arg(format!(
            "/I{}",
            root.join("extension-abi/include").display()
        ));
    } else {
        command
            .arg(if cfg!(target_os = "macos") {
                "-dynamiclib"
            } else {
                "-shared"
            })
            .arg("-fPIC")
            .arg("-o")
            .arg(&output)
            .arg("-I")
            .arg(root.join("extension-abi/include"));
    }
    for (key, value) in [
        ("PLUGIN_NAME", format!("\"{name}\"")),
        ("PLUGIN_VERSION", format!("\"{version}\"")),
        ("TARGET_TRIPLE", format!("\"{target}\"")),
    ]
    .iter()
    .map(|(a, b)| (*a, b.as_str()))
    .chain(extra.iter().copied())
    {
        command.arg(format!(
            "{}{}={}",
            if compiler.is_like_msvc() { "/D" } else { "-D" },
            key,
            value
        ));
    }
    let result = command
        .arg(root.join("lib/tests/fixtures/native-extension/extension.c"))
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    output
}
