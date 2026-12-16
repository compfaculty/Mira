#![forbid(unsafe_code)]

use std::{
    env,
    fmt::Write as _,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

const USAGE: &str = "Usage: mira new <name> --mira-path <path-to-crates/mira>";

macro_rules! profile_file {
    ($path:literal) => {
        (
            $path,
            include_str!(concat!("../../../examples/reference-app/", $path)),
        )
    };
}

const PROFILE_FILES: &[(&str, &str)] = &[
    profile_file!("src/admin.rs"),
    profile_file!("src/admin/store.rs"),
    profile_file!("src/database.rs"),
    profile_file!("src/items.rs"),
    profile_file!("src/login_limit.rs"),
    profile_file!("src/migrations.rs"),
    profile_file!("src/sessions.rs"),
    profile_file!("src/totp.rs"),
    profile_file!("migrations/0001_readiness.surql"),
    profile_file!("migrations/0002_items.surql"),
    profile_file!("migrations/0003_sessions.surql"),
    profile_file!("migrations/0004_totp_enrollment.surql"),
    profile_file!("migrations/0005_totp_sign_in.surql"),
    profile_file!("migrations/0006_recovery_codes.surql"),
    profile_file!("migrations/0007_factor_reset.surql"),
    profile_file!("migrations/0008_admin_policy.surql"),
    profile_file!("migrations/0009_login_rate_limit.surql"),
    profile_file!("migrations/0010_admin_audit.surql"),
];

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mira: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [help] if help == "--help" || help == "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        [command, name, flag, path] if command == "new" && flag == "--mira-path" => {
            let name = name.to_str().filter(|name| valid_name(name)).ok_or_else(|| {
                invalid_input(
                    "use a project name of 1 to 64 lowercase ASCII letters, digits or hyphens, starting with a letter and avoiding Cargo build directory names",
                )
            })?;
            let destination = env::current_dir()?.join(name);
            scaffold(&destination, name, Path::new(path))?;
            println!("Created {name}");
            Ok(())
        }
        _ => Err(invalid_input(USAGE)),
    }
}

fn valid_name(name: &str) -> bool {
    name.len() <= 64
        && name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !matches!(name, "build" | "deps" | "examples" | "incremental")
}

fn scaffold(destination: &Path, name: &str, mira_path: &Path) -> io::Result<()> {
    let mira_path = mira_path
        .canonicalize()
        .map_err(|error| path_error(mira_path, error))?;
    if !mira_path.join("Cargo.toml").is_file() {
        return Err(invalid_input("pass the path to the local Mira crate"));
    }
    let mira_path = mira_path
        .to_str()
        .ok_or_else(|| invalid_input("the local Mira crate path must be UTF-8"))?;
    let manifest = include_str!("../templates/Cargo.toml.in")
        .replacen("@NAME@", name, 1)
        .replacen("@MIRA_PATH@", &toml_string(mira_path), 1);
    let readme = include_str!("../templates/README.md.in")
        .replace("@NAME@", name)
        .replace(
            "@FIRST_ROUTE@",
            include_str!("../../../docs/guides/first-route.md"),
        );
    let files = [
        ("Cargo.toml", manifest.as_str()),
        ("src/main.rs", include_str!("../templates/main.rs")),
        ("README.md", readme.as_str()),
        ("AGENTS.md", include_str!("../templates/AGENTS.md")),
        (
            "rust-toolchain.toml",
            include_str!("../../../rust-toolchain.toml"),
        ),
        (".gitignore", "/target/\n"),
    ];

    // Reserve the destination in one operation, including when two invocations race.
    fs::create_dir(destination).map_err(|error| path_error(destination, error))?;
    for directory in ["src", "src/admin", "migrations"] {
        let path = destination.join(directory);
        fs::create_dir(&path).map_err(|error| path_error(&path, error))?;
    }
    for (relative, contents) in files.into_iter().chain(PROFILE_FILES.iter().copied()) {
        let path = destination.join(relative);
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|mut file| file.write_all(contents.as_bytes()))
            .map_err(|error| path_error(&path, error))?;
    }
    Ok(())
}

fn toml_string(value: &str) -> String {
    let mut quoted = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\u{0}'..='\u{1f}' | '\u{7f}' => {
                // Writing to a String is infallible.
                let _ = write!(quoted, "\\u{:04X}", u32::from(character));
            }
            _ => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

fn invalid_input(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn path_error(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::toml_string;

    #[test]
    fn quotes_path_as_a_single_toml_value() {
        let path = "/checkouts/mira \"quoted\"\\name\t\n\u{7f}/é";
        let expected = r#""/checkouts/mira \"quoted\"\\name\u0009\u000A\u007F/é""#;
        assert_eq!(toml_string(path), expected);
    }
}
