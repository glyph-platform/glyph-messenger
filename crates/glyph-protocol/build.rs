fn main() {
    let mut cmd = capnpc::CompilerCommand::new();
    cmd.src_prefix("schemas").file("schemas/glyph.capnp");

    #[cfg(windows)]
    {
        let in_path = std::process::Command::new("capnp")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);

        if !in_path {
            let user_profile = std::env::var("USERPROFILE").unwrap_or_default();
            let winget_path = format!(
                r"{}\AppData\Local\Microsoft\WinGet\Packages\capnproto.capnproto_Microsoft.Winget.Source_8wekyb3d8bbwe\capnproto-tools-win32-1.1.0\capnp.exe",
                user_profile
            );
            let candidates = [
                r"C:\Distrib\capnp\capnp.exe".to_string(),
                winget_path,
            ];
            for candidate in candidates {
                if std::path::Path::new(&candidate).exists() {
                    cmd.capnp_executable(candidate);
                    break;
                }
            }
        }
    }

    cmd.run().expect("compiling glyph Cap'n Proto schemas");
}
