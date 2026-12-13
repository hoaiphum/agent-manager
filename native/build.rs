use std::{env, fs, path::PathBuf, process::Command};

fn resource_compiler() -> PathBuf {
    if let Some(path) = env::var_os("RC") {
        return PathBuf::from(path);
    }

    let root = env::var_os("WindowsSdkDir").map(PathBuf::from).or_else(|| {
        env::var_os("ProgramFiles(x86)")
            .map(|dir| PathBuf::from(dir).join("Windows Kits").join("10"))
    });
    let sdk_bin = root.map(|root| root.join("bin"));
    let tool_arch = match env::var("HOST").as_deref() {
        Ok(host) if host.starts_with("aarch64") => "arm64",
        Ok(host) if host.starts_with("i686") => "x86",
        _ => "x64",
    };
    if let Some(bin) = sdk_bin {
        let mut versions: Vec<_> = fs::read_dir(bin)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let version: Vec<u32> = entry
                    .file_name()
                    .to_str()?
                    .split('.')
                    .map(str::parse)
                    .collect::<Result<_, _>>()
                    .ok()?;
                let exe = entry.path().join(tool_arch).join("rc.exe");
                exe.is_file().then_some((version, exe))
            })
            .collect();
        versions.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        if let Some((_, path)) = versions.into_iter().next() {
            return path;
        }
    }
    PathBuf::from("rc.exe")
}

fn main() {
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let assets = root.join("assets");
    let icon = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app-icon.res");

    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=assets/app-icon.rc");
    println!("cargo:rerun-if-changed=assets/agent-manager.ico");
    println!("cargo:rerun-if-env-changed=RC");
    println!("cargo:rerun-if-env-changed=WindowsSdkDir");

    let status = Command::new(resource_compiler())
        .current_dir(&assets)
        .arg("/nologo")
        .arg("/fo")
        .arg(&icon)
        .arg(assets.join("app-icon.rc"))
        .status()
        .expect(
            "Windows SDK resource compiler rc.exe was not found; install Windows SDK or set RC",
        );
    assert!(
        status.success(),
        "rc.exe could not embed the Agent Manager icon"
    );

    println!("cargo:rustc-link-arg-bin=agent-manager={}", icon.display());
    println!("cargo:rustc-link-arg-bin=agent-manager=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bin=agent-manager=/MANIFESTINPUT:{}",
        root.join("app.manifest").display()
    );
}
