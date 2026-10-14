fn main() {
    let mut cmd = capnpc::CompilerCommand::new();
    cmd.src_prefix("schemas").file("schemas/glyph.capnp");

    #[cfg(windows)]
    {
        if let Ok(capnp_env) = std::env::var("CAPNP").or_else(|_| std::env::var("CAPNP_PATH")) {
            if std::path::Path::new(&capnp_env).exists() {
                cmd.capnp_executable(capnp_env);
            }
        } else {
            let in_path = std::process::Command::new("capnp")
                .arg("--version")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);

            if !in_path {
                let mut candidates = Vec::new();

                if let Ok(runner_temp) = std::env::var("RUNNER_TEMP") {
                    let rt = std::path::PathBuf::from(runner_temp).join("capnp");
                    if let Ok(entries) = std::fs::read_dir(&rt) {
                        for entry in entries.flatten() {
                            let p = entry.path().join("capnp.exe");
                            if p.exists() {
                                candidates.push(p);
                            }
                        }
                    }
                }

                candidates.push(std::path::PathBuf::from(r"C:\Distrib\capnp\capnp.exe"));
                candidates
                    .push(std::path::PathBuf::from(r"C:\ProgramData\chocolatey\bin\capnp.exe"));

                // Chocolatey lib directory fallback
                let choco_lib =
                    std::path::Path::new(r"C:\ProgramData\chocolatey\lib\capnproto\tools");
                if let Ok(entries) = std::fs::read_dir(choco_lib) {
                    for entry in entries.flatten() {
                        let p = entry.path().join("capnp.exe");
                        if p.exists() {
                            candidates.push(p);
                        }
                    }
                }

                // WinGet directory in USERPROFILE
                if let Ok(user_profile) = std::env::var("USERPROFILE") {
                    let winget_root = std::path::PathBuf::from(user_profile)
                        .join(r"AppData\Local\Microsoft\WinGet\Packages");
                    if let Ok(entries) = std::fs::read_dir(&winget_root) {
                        for entry in entries.flatten() {
                            let name = entry.file_name();
                            if !name.to_string_lossy().starts_with("capnproto.capnproto") {
                                continue;
                            }
                            if let Ok(subentries) = std::fs::read_dir(entry.path()) {
                                for subentry in subentries.flatten() {
                                    let p = subentry.path().join("capnp.exe");
                                    if p.exists() {
                                        candidates.push(p);
                                    }
                                }
                            }
                        }
                    }
                }

                for candidate in candidates {
                    if candidate.exists() {
                        cmd.capnp_executable(candidate);
                        break;
                    }
                }
            }
        }
    }

    cmd.run().expect("compiling glyph Cap'n Proto schemas");
}
